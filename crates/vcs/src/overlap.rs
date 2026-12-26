//! Net worktree changes for comparing concurrent tasks.

use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::{Change, DIFF_BYTES, RepositoryStamp, Rev, repository_stamp};

#[cfg(test)]
mod tests;

const TIMEOUT: Duration = Duration::from_secs(3);
const INVENTORY_BYTES: usize = 16 << 20;

pub struct Inventory {
    root: PathBuf,
    stamp: Arc<RepositoryStamp>,
    base: String,
    trusted_base: bool,
    pub complete: bool,
    pub paths: BTreeMap<String, FileChange>,
}

pub struct TextEdit {
    ranges: Vec<OldRange>,
    metadata: Metadata,
    stamp: Arc<RepositoryStamp>,
    base: String,
    preimage: String,
    config: Vec<Option<Metadata>>,
}

impl TextEdit {
    pub fn touches(&self, other: &Self) -> bool {
        let mut right = other.ranges.iter().peekable();
        for left in &self.ranges {
            while let Some(r) = right.peek() {
                if left.touches(**r) {
                    return true;
                }
                if r.last >= left.first {
                    break;
                }
                right.next();
            }
        }
        false
    }
}

pub struct FileChange {
    pub change: Change,
    old_blob: String,
    old_mode: String,
    new_mode: String,
}

impl FileChange {
    pub fn is_regular_edit(&self) -> bool {
        self.change.status == "M"
            && self.old_mode == self.new_mode
            && matches!(self.old_mode.as_str(), "100644" | "100755")
    }
}

impl Inventory {
    pub fn rev(&self) -> Rev {
        Rev::Base(self.base.clone())
    }

    /// The recorded starting commit, when it could be verified.
    pub fn base(&self) -> Option<&str> {
        self.trusted_base.then_some(&self.base)
    }

    fn still_current(&self) -> bool {
        repository_stamp(&self.root).as_ref() == Some(self.stamp.as_ref())
    }

    /// Whether this edit is a candidate for a plain patch against the base.
    pub fn preimage(&self, path: &str) -> Option<&str> {
        self.base()?;
        let file = self.paths.get(path)?;
        file.is_regular_edit().then_some(&file.old_blob)
    }

    pub async fn text_edit(&self, path: &str) -> Option<TextEdit> {
        let old = self.preimage(path)?;
        let file = self.paths.get(path)?;
        if !self.still_current() {
            return None;
        }
        let config = self.patch_config(path)?;
        let (root, name) = (self.root.clone(), path.to_owned());
        let (bytes, metadata) = tokio::task::spawn_blocking(move || sample(&root, &name))
            .await
            .ok()??;
        let new = git(
            &self.root,
            &["hash-object", "--no-filters", "--stdin"],
            128,
            Some(&bytes),
        )
        .await?;
        let new = oid(&new)?;
        let patch = git(
            &self.root,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--no-relative",
                "--ignore-submodules=none",
                "--no-color",
                "--diff-algorithm=myers",
                "--no-indent-heuristic",
                "--unified=0",
                "--inter-hunk-context=0",
                "--output-indicator-new=+",
                "--output-indicator-old=-",
                "--output-indicator-context= ",
                "--full-index",
                "--patch",
                &self.base,
                "--",
                path,
            ],
            DIFF_BYTES,
            None,
        )
        .await?;
        let after = confined_metadata(&self.root, path).filter(Metadata::is_file)?;
        // Both the working file sample and Git's patch must describe the same
        // bytes. Filters, concurrent edits and structural changes can disagree.
        if !same_file(&metadata, &after)
            || !self.config_matches(path, &config)
            || !self.still_current()
        {
            return None;
        }
        Some(TextEdit {
            ranges: patch_ranges(&patch, old, new, &file.old_mode)?,
            metadata,
            stamp: self.stamp.clone(),
            base: self.base.clone(),
            preimage: old.into(),
            config,
        })
    }

    pub fn still_matches(&self, path: &str, edit: &TextEdit) -> bool {
        self.base() == Some(&edit.base)
            && self.preimage(path) == Some(&edit.preimage)
            && self.stamp == edit.stamp
            && confined_metadata(&self.root, path)
                .filter(Metadata::is_file)
                .is_some_and(|now| same_file(&edit.metadata, &now))
            && self.config_matches(path, &edit.config)
            && self.still_current()
    }

    fn patch_config(&self, path: &str) -> Option<Vec<Option<Metadata>>> {
        // An edit of .gitattributes can change whether Git reads a file as
        // text without touching the file itself, HEAD or the index.
        let file = self.root.join(path);
        file.parent()?
            .ancestors()
            .take_while(|dir| dir.starts_with(&self.root))
            .map(|dir| dir.join(".gitattributes"))
            .chain(self.stamp.patch_config_files())
            .map(|file| match fs::metadata(file) {
                Ok(meta) => Some(Some(meta)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Some(None),
                Err(_) => None,
            })
            .collect()
    }

    fn config_matches(&self, path: &str, original: &[Option<Metadata>]) -> bool {
        self.patch_config(path).is_some_and(|current| {
            original.len() == current.len()
                && original.iter().zip(current.iter()).all(|(before, after)| {
                    match (before, after) {
                        (Some(before), Some(after)) => same_file(before, after),
                        (None, None) => true,
                        _ => false,
                    }
                })
        })
    }
}

#[derive(Clone, Copy)]
pub enum Baseline<'a> {
    /// The task started this worktree at the given commit.
    Recorded(&'a str),
    /// A worker checkout shares this starting point if it descends from it.
    Inherited(&'a str),
    Unknown,
}

/// Read both sides of the index without asking Git to update it. Rename detection is
/// disabled because both endpoints independently occupy a relative path.
pub async fn inventory(
    root: &Path,
    repository: &Path,
    baseline: Baseline<'_>,
) -> Option<Inventory> {
    // `git diff` refreshes the index it reads and writes it back when a file
    // is stat-dirty yet clean in content, `GIT_OPTIONAL_LOCKS` or not. Such a
    // reading moves the stamp it was taken against by its own hand, and the
    // index it leaves is refreshed, so one more reading settles. Someone
    // else changing the repository during both is left unread.
    for _ in 0..2 {
        let read = read_inventory(root, repository, baseline).await?;
        if read.still_current() {
            return Some(read);
        }
    }
    None
}

async fn read_inventory(
    root: &Path,
    repository: &Path,
    baseline: Baseline<'_>,
) -> Option<Inventory> {
    let stamp = repository_stamp(root)?;
    if !stamp.is_in(repository) {
        return None;
    }
    let head = git(root, &["rev-parse", "--verify", "HEAD^{commit}"], 128, None).await;
    let head = head.as_deref().and_then(oid);
    let known = match baseline {
        Baseline::Recorded(base) | Baseline::Inherited(base) => Some(base),
        Baseline::Unknown => None,
    };
    let resolved = match known.filter(|base| oid(base.as_bytes()) == Some(*base)) {
        Some(base) if head == Some(base) => Some(base.to_owned()),
        Some(base) if matches!(baseline, Baseline::Recorded(_)) => {
            let commit = format!("{base}^{{commit}}");
            git(root, &["rev-parse", "--verify", &commit], 128, None)
                .await
                .as_deref()
                .and_then(oid)
                .map(str::to_owned)
        }
        Some(base) if let Some(head) = head => git(
            root,
            &["merge-base", "--is-ancestor", base, head],
            128,
            None,
        )
        .await
        .map(|_| base.to_owned()),
        _ => None,
    };
    let trusted_base = resolved.is_some();
    let base = match resolved {
        Some(base) => base,
        None => fallback_base(root, head).await?,
    };

    let args = [
        "diff",
        "--raw",
        "--no-abbrev",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--ignore-submodules=none",
        "--ita-invisible-in-index",
        &base,
        "--",
    ];
    let (tracked, untracked) = tokio::join!(
        git(root, &args, INVENTORY_BYTES, None),
        git(
            root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            INVENTORY_BYTES,
            None
        ),
    );
    let (tracked, untracked) = (tracked?, untracked?);
    let mut result = Inventory {
        root: root.into(),
        stamp: Arc::new(stamp),
        base,
        trusted_base,
        complete: trusted_base || known.is_none(),
        paths: BTreeMap::new(),
    };
    {
        let mut items = nul_fields(&tracked)?;
        while let Some(header) = items.next() {
            let Some(change) = items.next().and_then(|path| raw_change(header, path)) else {
                result.complete = false;
                continue;
            };
            result
                .paths
                .entry(change.change.path.clone())
                .and_modify(|old| old.change.status = "UU".into())
                .or_insert(change);
        }
    }
    {
        for bytes in nul_fields(&untracked)? {
            let Some(path) = relative(bytes) else {
                result.complete = false;
                continue;
            };
            if let Some(old) = result.paths.get(path) {
                if old.change.status != "D" {
                    result.complete = false;
                    continue;
                }
                match restored(root, old).await {
                    Some(true) => {
                        result.paths.remove(path);
                        continue;
                    }
                    Some(false) => {}
                    None => {
                        result.complete = false;
                        result.paths.remove(path);
                        continue;
                    }
                }
            }
            result.paths.insert(
                path.into(),
                FileChange {
                    change: Change {
                        path: path.into(),
                        status: "??".into(),
                        from: None,
                    },
                    old_blob: String::new(),
                    old_mode: String::new(),
                    new_mode: String::new(),
                },
            );
        }
    }
    Some(result)
}

async fn fallback_base(root: &Path, head: Option<&str>) -> Option<String> {
    let head = head?;
    let default = git(
        root,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
        4096,
        None,
    )
    .await;
    let default = default
        .as_deref()
        .and_then(|name| std::str::from_utf8(name).ok())
        .map(str::trim_end);
    let own = crate::branch::base_ref(root).await;
    let named = own.as_deref().into_iter().chain(default);
    for branch in named.chain(crate::branch::DEFAULT_BASES) {
        if let Some(base) = git(root, &["merge-base", "--", branch, head], 128, None).await
            && let Some(base) = oid(&base)
        {
            return Some(base.into());
        }
    }
    Some(head.into())
}

fn nul_fields(out: &[u8]) -> Option<impl Iterator<Item = &[u8]>> {
    let contents = if out.is_empty() {
        out
    } else {
        out.strip_suffix(b"\0")?
    };
    Some(
        contents
            .split(|b| *b == 0)
            .take(if out.is_empty() { 0 } else { usize::MAX }),
    )
}

fn raw_change(header: &[u8], path: &[u8]) -> Option<FileChange> {
    let mut fields = std::str::from_utf8(header)
        .ok()?
        .strip_prefix(':')?
        .split(' ');
    let old_mode = fields.next()?.to_owned();
    let new_mode = fields.next()?.to_owned();
    let old_blob = oid(fields.next()?.as_bytes())?.to_owned();
    oid(fields.next()?.as_bytes())?;
    let status = match fields.next()? {
        "U" => "UU",
        status @ ("A" | "D" | "M" | "T" | "X" | "B") => status,
        _ => return None,
    };
    Some(FileChange {
        change: Change {
            path: relative(path)?.into(),
            status: status.into(),
            from: None,
        },
        old_blob,
        old_mode,
        new_mode,
    })
}

fn relative(bytes: &[u8]) -> Option<&str> {
    let path = std::str::from_utf8(bytes).ok()?.trim_end_matches('/');
    (!path.is_empty()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then_some(path)
}

fn oid(bytes: &[u8]) -> Option<&str> {
    let id = std::str::from_utf8(bytes).ok()?.trim_end_matches('\n');
    (matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

/// Git reports a staged removal and a recreated file separately. The saved
/// file can restore the original content without restoring the index.
async fn restored(root: &Path, old: &FileChange) -> Option<bool> {
    let path = &old.change.path;
    let metadata = confined_metadata(root, path)?;
    let mode = if metadata.is_symlink() {
        "120000"
    } else if metadata.is_file() {
        file_mode(&metadata)
    } else {
        return Some(false);
    };
    if mode != old.old_mode {
        let filemode = git(
            root,
            &["config", "--bool", "--get", "core.filemode"],
            128,
            None,
        )
        .await;
        if mode == "120000"
            || old.old_mode == "120000"
            || !matches!(old.old_mode.as_str(), "100644" | "100755")
            || filemode.as_deref() != Some(b"false\n")
        {
            return Some(false);
        }
    }
    let hash = if metadata.is_symlink() {
        let target = fs::read_link(root.join(path)).ok()?;
        git(
            root,
            &["hash-object", "--no-filters", "--stdin"],
            128,
            Some(target.as_os_str().as_encoded_bytes()),
        )
        .await?
    } else {
        let attr = format!("--path={path}");
        git(root, &["hash-object", &attr, "--", path], 128, None).await?
    };
    let after = confined_metadata(root, path)?;
    same_file(&metadata, &after).then_some(oid(&hash) == Some(&old.old_blob))
}

#[cfg(unix)]
fn file_mode(metadata: &Metadata) -> &'static str {
    use std::os::unix::fs::MetadataExt;
    if metadata.mode() & 0o100 == 0 {
        "100644"
    } else {
        "100755"
    }
}

#[cfg(not(unix))]
fn file_mode(_: &Metadata) -> &'static str {
    "100644"
}

fn confined_metadata(root: &Path, path: &str) -> Option<Metadata> {
    let file = root.join(path);
    let parent = file.parent()?;
    let canonical = tsumugi_sys::fs::canonicalize(parent).ok()?;
    let root_on_disk = tsumugi_sys::fs::canonicalize(root).ok()?;
    if canonical != root_on_disk.join(parent.strip_prefix(root).ok()?) {
        return None;
    }
    fs::symlink_metadata(file).ok()
}

fn sample(root: &Path, path: &str) -> Option<(Vec<u8>, Metadata)> {
    let metadata = confined_metadata(root, path).filter(Metadata::is_file)?;
    if metadata.len() > DIFF_BYTES as u64 {
        return None;
    }
    let path = root.join(path);
    #[cfg(unix)]
    let file = {
        use tsumugi_sys::fs::{O_NOFOLLOW, O_NONBLOCK, OpenOptionsExt};
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW | O_NONBLOCK)
            .open(path)
            .ok()?
    };
    #[cfg(windows)]
    let file = tsumugi_sys::fs::open_regular_no_follow(&path).ok()?;
    let opened = file.metadata().ok().filter(Metadata::is_file)?;
    if !same_file(&metadata, &opened) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(DIFF_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= DIFF_BYTES && !bytes.contains(&0)).then_some((bytes, metadata))
}

fn same_file(before: &Metadata, after: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (
            before.dev(),
            before.ino(),
            before.ctime(),
            before.ctime_nsec(),
            before.mode(),
        ) != (
            after.dev(),
            after.ino(),
            after.ctime(),
            after.ctime_nsec(),
            after.mode(),
        ) {
            return false;
        }
    }
    before.len() == after.len()
        && before
            .modified()
            .ok()
            .zip(after.modified().ok())
            .is_some_and(|(a, b)| a == b)
}

/// Inclusive boundaries between old lines. An insertion occupies a single
/// boundary and changes immediately on either side touch that boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OldRange {
    first: u32,
    last: u32,
}

impl OldRange {
    fn touches(self, other: Self) -> bool {
        self.first <= other.last && other.first <= self.last
    }
}

fn span(word: &[u8]) -> Option<(u32, u32)> {
    let s = std::str::from_utf8(word).ok()?;
    let (line, count) = s.split_once(',').unwrap_or((s, "1"));
    Some((line.parse().ok()?, count.parse().ok()?))
}

fn old_range(word: &[u8]) -> Option<OldRange> {
    let (line, count) = span(word.strip_prefix(b"-")?)?;
    let first = if count == 0 {
        line
    } else {
        line.checked_sub(1)?
    };
    Some(OldRange {
        first,
        last: first.checked_add(count)?,
    })
}

fn patch_ranges(patch: &[u8], old: &str, new: &str, mode: &str) -> Option<Vec<OldRange>> {
    if old == new || patch.contains(&0) {
        return None;
    }
    let mut lines = patch.strip_suffix(b"\n")?.split(|b| *b == b'\n');
    lines.next()?.strip_prefix(b"diff --git ")?;
    if lines.next()? != format!("index {old}..{new} {mode}").as_bytes() {
        return None;
    }
    lines.next()?.strip_prefix(b"--- ")?;
    lines.next()?.strip_prefix(b"+++ ")?;
    let mut ranges: Vec<OldRange> = Vec::new();
    let mut counts = (0_u32, 0_u32);
    let mut content = false;
    for line in lines {
        match line.first()? {
            b'@' if counts == (0, 0) => {
                let mut fields = line.strip_prefix(b"@@ ")?.split(|b| *b == b' ');
                let old = old_range(fields.next()?)?;
                let (_, new) = span(fields.next()?.strip_prefix(b"+")?)?;
                if fields.next()? != b"@@" {
                    return None;
                }
                counts = (old.last - old.first, new);
                if counts == (0, 0) || ranges.last().is_some_and(|prior| prior.last > old.first) {
                    return None;
                }
                ranges.push(old);
                content = false;
            }
            b'-' => {
                counts.0 = counts.0.checked_sub(1)?;
                content = true;
            }
            b'+' => {
                counts.1 = counts.1.checked_sub(1)?;
                content = true;
            }
            b'\\' if content && line == b"\\ No newline at end of file" => content = false,
            _ => return None,
        }
    }
    (counts == (0, 0) && !ranges.is_empty()).then_some(ranges)
}

/// Keep failure and clipping distinct from empty output. Neither can prove
/// that a path was absent or that a patch was complete.
async fn git(root: &Path, args: &[&str], cap: usize, input: Option<&[u8]>) -> Option<Vec<u8>> {
    tokio::time::timeout(TIMEOUT, async {
        let mut command = Command::new("git");
        command
            .current_dir(root)
            .args([
                "--literal-pathspecs",
                "--no-replace-objects",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.safecrlf=false",
            ])
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("LC_ALL", "C")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for variable in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_GLOB_PATHSPECS",
            "GIT_NOGLOB_PATHSPECS",
            "GIT_ICASE_PATHSPECS",
        ] {
            command.env_remove(variable);
        }
        tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Git);
        let mut child = command.spawn().ok()?;
        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take()?;
        let stderr = child.stderr.take()?;
        let write = async {
            if let (Some(input), Some(mut pipe)) = (input, stdin.take()) {
                pipe.write_all(input).await?;
            }
            Ok::<_, io::Error>(())
        };
        let (status, out, err, ()) = tokio::try_join!(
            child.wait(),
            bounded(stdout, cap),
            bounded(stderr, 8192),
            write,
        )
        .ok()?;
        (status.success() && err.is_empty()).then_some(out)
    })
    .await
    .ok()?
}

async fn bounded(read: impl AsyncRead + Unpin, cap: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    read.take(cap as u64 + 1).read_to_end(&mut bytes).await?;
    if bytes.len() > cap {
        return Err(io::Error::other("Git output exceeds the observation limit"));
    }
    Ok(bytes)
}
