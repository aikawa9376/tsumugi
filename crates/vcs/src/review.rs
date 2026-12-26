//! Structural diff output is display text, never a unified patch.

use crate::{
    Change, DIFF_BYTES, DiffKind, DiffLine, Error, READ_LIMIT, Rev, git, run_bounded,
    run_command_head,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

pub async fn file_diff(
    path: &Path,
    rev: Option<&str>,
    change: &Change,
    lines: usize,
) -> Result<Vec<DiffLine>, Error> {
    file_diff_with(path, rev, change, lines, "difft").await
}

pub(crate) async fn file_diff_with(
    path: &Path,
    rev: Option<&str>,
    change: &Change,
    lines: usize,
    program: &str,
) -> Result<Vec<DiffLine>, Error> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        structural(path, rev, change, lines, program),
    )
    .await;
    if let Ok(Some(text)) = output {
        return Ok(text
            .lines()
            .take(lines)
            .map(|text| DiffLine {
                kind: DiffKind::Difft,
                text: text.into(),
            })
            .collect());
    }
    git::file_diff(path, rev, change, lines).await
}

async fn structural(
    path: &Path,
    rev: Option<&str>,
    change: &Change,
    lines: usize,
    program: &str,
) -> Option<String> {
    if let Some(id) = rev {
        let parents = crate::run_head(
            "git",
            &[
                "-C",
                path.to_str()?,
                "rev-list",
                "--parents",
                "--max-count=1",
                id,
                "--",
            ],
            None,
            1,
            4096,
        )
        .await
        .ok()?;
        if parents.split_whitespace().count() > 2 {
            // A pair of snapshots cannot represent Git's combined merge diff.
            return None;
        }
    }
    let added = change.status == "??" || change.status.starts_with('A');
    let old = if added {
        Vec::new()
    } else {
        let name = change.from.as_deref().unwrap_or(&change.path);
        let base = rev.map_or_else(|| "HEAD".into(), |id| format!("{id}^"));
        blob(path, &format!("{base}:{name}")).await?
    };
    let new = match rev {
        Some(_) if change.status == "D" => Vec::new(),
        Some(id) => blob(path, &format!("{id}:{}", change.path)).await?,
        None => {
            let file = path.join(&change.path);
            match std::fs::symlink_metadata(&file) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Ok(meta) if meta.file_type().is_symlink() => {
                    let target = std::fs::read_link(&file).ok()?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::ffi::OsStringExt;
                        target.into_os_string().into_vec()
                    }
                    #[cfg(not(unix))]
                    {
                        target.to_string_lossy().as_bytes().to_vec()
                    }
                }
                Ok(meta) if meta.is_file() && meta.len() <= DIFF_BYTES as u64 => {
                    use std::io::Read;
                    let mut bytes = Vec::new();
                    std::fs::File::open(file)
                        .ok()?
                        .take(DIFF_BYTES as u64 + 1)
                        .read_to_end(&mut bytes)
                        .ok()?;
                    bytes
                }
                _ => return None,
            }
        }
    };
    if old.len() > DIFF_BYTES || new.len() > DIFF_BYTES {
        return None;
    }
    if old == new {
        // A rename or mode change still matters when its bytes are unchanged.
        return None;
    }
    let temp = tempfile::tempdir().ok()?;
    let left = temp.path().join("old");
    let right = temp.path().join("new");
    std::fs::write(&left, &old).ok()?;
    std::fs::write(&right, &new).ok()?;
    // Git's positional format supplies the display path while both inputs
    // stay private snapshots. No configured Git diff driver is executed.
    let mut command = Command::new(program);
    command
        .args(OPTIONS)
        .arg("--")
        .arg(change.shown())
        .arg(&left)
        .args(["0000000", if added { "000000" } else { "100644" }])
        .arg(&right)
        .args([
            "0000000",
            if change.status.trim() == "D" {
                "000000"
            } else {
                "100644"
            },
        ])
        .env_remove("DFT_EXIT_CODE")
        .env_remove("DFT_CHECK_ONLY");
    run_command_head(command, "difft", lines, DIFF_BYTES)
        .await
        .ok()
}

async fn blob(path: &Path, object: &str) -> Option<Vec<u8>> {
    blob_upto(path, object, DIFF_BYTES).await
}

/// The blob `object` names, if it is at most `max` bytes.
pub(crate) async fn blob_upto(path: &Path, object: &str, max: usize) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Git);
    let mut child = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["cat-file", "blob", object])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.len() > max {
        let _ = child.kill().await;
        return None;
    }
    child.wait().await.ok()?.success().then_some(bytes)
}

const OPTIONS: &[&str] = &[
    "--color=always",
    "--display=inline",
    "--width=100",
    "--byte-limit=1048576",
    "--graph-limit=1000000",
];

/// Git's full line counts for a worktree review, independent of how many
/// lines the reader draws. Rename counts are filed under the destination.
pub async fn worktree_line_counts(
    worktree: &Path,
    base: Option<&str>,
) -> Result<BTreeMap<String, (u32, u32)>, Error> {
    let rev = base.map_or(Rev::WorkingCopy, |base| Rev::Base(base.to_owned()));
    let mut counts = BTreeMap::new();
    let files = crate::view::files(worktree, &rev).await?;
    if files.iter().any(|file| file.status != "??") {
        let stats = crate::git::git_long_read(
            worktree,
            &[
                "diff",
                "--numstat",
                "-z",
                "-M",
                "--no-ext-diff",
                "--no-textconv",
                base.unwrap_or("HEAD"),
                "--",
            ],
        )
        .await?;
        let mut records = stats.split_terminator('\0');
        while let Some(record) = records.next() {
            let Some((added, removed, path)) = numstat(record) else {
                continue;
            };
            let path = if path.is_empty() {
                records.next(); // The source of a rename.
                let Some(dest) = records.next() else { break };
                dest
            } else {
                path
            };
            counts.insert(path.to_string(), (added, removed));
        }
    }
    for file in files.into_iter().filter(|file| file.status == "??") {
        let counts_for_file = untracked_counts(worktree, &file.path).await?;
        counts.insert(file.path, counts_for_file);
    }
    Ok(counts)
}

fn numstat(record: &str) -> Option<(u32, u32, &str)> {
    let mut fields = record.splitn(3, '\t');
    let added = fields.next()?.parse().unwrap_or(0);
    let removed = fields.next()?.parse().unwrap_or(0);
    Some((added, removed, fields.next()?))
}

async fn untracked_counts(
    worktree: &std::path::Path,
    path: &str,
) -> Result<(u32, u32), crate::Error> {
    let out = run_bounded(
        "git",
        Command::new("git")
            .args([
                "diff",
                "--no-index",
                "--numstat",
                "-z",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                "/dev/null",
                path,
            ])
            .current_dir(worktree),
        READ_LIMIT,
    )
    .await?;
    // A no-index comparison returns 1 when it found a change.
    if !out.status.success() && out.status.code() != Some(1) {
        return Err(crate::Error::Failed {
            program: "git".into(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(numstat(&text).map_or((0, 0), |(added, removed, _)| (added, removed)))
}

#[cfg(test)]
mod line_counts_tests {
    use super::*;

    #[tokio::test]
    async fn review_counts_include_untracked_unicode_renames_and_binary_files() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let run = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .unwrap();
            assert!(result.status.success(), "{args:?}: {result:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(root.join("old.rs"), "fn old() {}\n".repeat(12)).unwrap();
        std::fs::write(root.join("binary"), b"\0old").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "initial"]);

        run(&["mv", "old.rs", "メモ.rs"]);
        std::fs::write(
            root.join("メモ.rs"),
            format!("{}fn new() {{}}\n", "fn old() {}\n".repeat(11)),
        )
        .unwrap();
        std::fs::write(root.join("untracked"), "one\ntwo").unwrap();
        std::fs::write(root.join("binary"), b"\0new").unwrap();

        let base = crate::git::commit_id(root, "HEAD").await.unwrap();
        let counts = worktree_line_counts(root, Some(&base)).await.unwrap();
        assert_eq!(counts["メモ.rs"], (1, 1));
        assert_eq!(counts["untracked"], (2, 0));
        assert_eq!(counts["binary"], (0, 0));
        assert!(!counts.contains_key("old.rs"));
    }
}
