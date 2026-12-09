//! The worktree's file states, kept in Git's per-worktree ref namespace.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tsumugi_model::SessionId;

use crate::worktree::sync::Index;

type Result<T> = std::result::Result<T, String>;

const REF_ROOT: &str = "refs/worktree/tsumugi/turns";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Start,
    Turn,
    BeforeRewind,
}

impl Kind {
    fn subject(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Turn => "Turn",
            Self::BeforeRewind => "Before rewind",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub number: u64,
    pub kind: Kind,
    pub commit: String,
    pub at_ms: u64,
}

struct Ref {
    name: String,
    commit: String,
    tree: String,
    at_ms: u64,
    subject: String,
}

impl Ref {
    fn snapshot(&self) -> Option<Snapshot> {
        let number = self.name.rsplit('/').next()?.parse().ok()?;
        let kind = match self.subject.as_str() {
            "Start" => Kind::Start,
            "Turn" => Kind::Turn,
            "Before rewind" => Kind::BeforeRewind,
            _ => return None,
        };
        Some(Snapshot {
            number,
            kind,
            commit: self.commit.clone(),
            at_ms: self.at_ms,
        })
    }
}

/// Where Git keeps this checkout and its worktree-specific refs.
pub async fn location(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if crate::Backend::of(dir).is_none() {
        return None;
    }
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        crate::worktree::sync::git_command(dir, None)
            .args(["rev-parse", "--show-toplevel", "--absolute-git-dir"])
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let (worktree, git_dir) = text.strip_suffix('\n')?.rsplit_once('\n')?;
    Some((worktree.into(), git_dir.into()))
}

/// The caller serializes changes to snapshots and rewinds in this worktree.
pub struct TurnSnapshots<'a> {
    dir: &'a Path,
    prefix: String,
    in_git_dir: bool,
}

impl<'a> TurnSnapshots<'a> {
    pub fn new(dir: &'a Path, session: SessionId) -> Self {
        Self {
            dir,
            prefix: format!("{REF_ROOT}/{session}/"),
            in_git_dir: false,
        }
    }

    /// Save the starting files before the agent can be given a prompt.
    pub async fn prepare(&self) -> Result<()> {
        if self.refs().await?.is_empty() {
            let (_, tree) = self.files().await?;
            self.append(0, &tree, Kind::Start, true).await?;
        }
        Ok(())
    }

    pub async fn capture(&self) -> Result<Option<Snapshot>> {
        let mut refs = self.refs().await?;
        if refs.is_empty() {
            // A session already running when the host gained snapshots may
            // first be heard at its stop. Use the committed tree in that case.
            let tree = match self
                .git(&["rev-parse", "--verify", "HEAD^{tree}"], None, None)
                .await
            {
                Ok(tree) => tree.trim().to_owned(),
                Err(_) => self
                    .git(
                        &["hash-object", "-w", "-t", "tree", "--stdin"],
                        None,
                        Some(b""),
                    )
                    .await?
                    .trim()
                    .to_owned(),
            };
            self.append(0, &tree, Kind::Start, true).await?;
            refs = self.refs().await?;
        }
        let (_, tree) = self.files().await?;
        if self.current(&refs).is_some_and(|last| last.tree == tree) {
            return Ok(None);
        }
        let number = next(&refs)?;
        self.append(number, &tree, Kind::Turn, true).await?;
        Ok(self
            .refs()
            .await?
            .iter()
            .find_map(|r| r.snapshot().filter(|s| s.number == number)))
    }

    pub async fn list(&self) -> Result<Vec<Snapshot>> {
        let mut snapshots: Vec<_> = self
            .refs()
            .await?
            .iter()
            .filter_map(Ref::snapshot)
            .collect();
        snapshots.sort_by_key(|shot| shot.number);
        if snapshots.len() == 1 {
            snapshots.clear();
        }
        Ok(snapshots)
    }

    pub async fn rewind(
        &self,
        number: u64,
        before_apply: impl std::future::Future<Output = Result<()>>,
    ) -> Result<()> {
        let refs = self.refs().await?;
        let restore = refs
            .iter()
            .find(|r| r.name == format!("{}{number}", self.prefix))
            .ok_or_else(|| "The turn snapshot is no longer available".to_owned())?;
        let (index, current) = self.files().await?;
        if current == restore.tree {
            return Ok(());
        }
        let changed = self
            .git(
                &[
                    "diff-tree",
                    "-r",
                    "--raw",
                    "--no-renames",
                    &current,
                    &restore.tree,
                ],
                None,
                None,
            )
            .await?;
        if changed
            .lines()
            .filter_map(|line| line.strip_prefix(':'))
            .any(|line| {
                line.starts_with("160000 ") || line.split_whitespace().nth(1) == Some("160000")
            })
        {
            return Err("Rewinding would change a nested Git repository".into());
        }
        before_apply.await?;
        self.protect_ignored(&current, &restore.tree).await?;
        self.append(next(&refs)?, &current, Kind::BeforeRewind, false)
            .await?;
        // The temporary index already represents the files on disk. A
        // two-tree merge checks for obstructions before updating them.
        self.git(
            &["read-tree", "-m", "-u", &current, &restore.tree],
            Some(&index),
            None,
        )
        .await?;
        self.git(&["update-ref", &self.cursor(), &restore.commit], None, None)
            .await?;
        Ok(())
    }

    async fn protect_ignored(&self, current: &str, target: &str) -> Result<()> {
        let added = self
            .output(
                &[
                    "diff-tree",
                    "-r",
                    "--name-only",
                    "-z",
                    "--no-renames",
                    "--diff-filter=A",
                    current,
                    target,
                ],
                None,
                None,
            )
            .await?;
        if added.is_empty() {
            return Ok(());
        }
        let ignored = self
            .output(
                &[
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "-z",
                ],
                None,
                None,
            )
            .await?;
        let added: BTreeSet<_> = paths(&added).collect();
        let ignored: BTreeSet<_> = paths(&ignored).collect();
        if ignored.iter().any(|path| has_path_or_parent(path, &added))
            || added.iter().any(|path| has_path_or_parent(path, &ignored))
        {
            return Err("Rewinding would overwrite an ignored file".into());
        }
        Ok(())
    }

    /// Retire the refs even if the checkout moved after they were kept.
    pub async fn retire_at(git_dir: &'a Path, session: SessionId) -> Result<()> {
        let mut snapshots = Self::new(git_dir, session);
        snapshots.in_git_dir = true;
        snapshots.retire().await
    }

    async fn retire(&self) -> Result<()> {
        let refs = self.refs().await?;
        if !refs.is_empty() {
            let commands: String = refs
                .iter()
                .map(|r| format!("delete {} {}\n", r.name, r.commit))
                .collect();
            self.git(&["update-ref", "--stdin"], None, Some(commands.as_bytes()))
                .await?;
        }
        Ok(())
    }

    fn cursor(&self) -> String {
        format!("{}current", self.prefix)
    }

    fn current<'r>(&self, refs: &'r [Ref]) -> Option<&'r Ref> {
        let cursor = self.cursor();
        refs.iter().find(|r| r.name == cursor)
    }

    async fn refs(&self) -> Result<Vec<Ref>> {
        let format =
            "--format=%(refname)%09%(objectname)%09%(tree)%09%(committerdate:unix)%09%(subject)";
        let list = self
            .git(&["for-each-ref", format, &self.prefix], None, None)
            .await?;
        Ok(list
            .lines()
            .filter_map(|line| {
                let mut fields = line.splitn(5, '\t');
                Some(Ref {
                    name: fields.next()?.into(),
                    commit: fields.next()?.into(),
                    tree: fields.next()?.into(),
                    at_ms: fields
                        .next()?
                        .parse::<u64>()
                        .unwrap_or_default()
                        .saturating_mul(1000),
                    subject: fields.next()?.into(),
                })
            })
            .collect())
    }

    async fn files(&self) -> Result<(Index, String)> {
        let index = Index::new(self.dir).await?;
        // Seed membership from the real index. Feeding staged entries rather
        // than copying its file leaves behind flags such as assume-unchanged
        // and skip-worktree, which would suppress changes on disk.
        let entries = self
            .output(&["ls-files", "--stage", "-z"], None, None)
            .await?;
        self.git(
            &["update-index", "-z", "--index-info"],
            Some(&index),
            Some(&entries),
        )
        .await?;
        self.git(&["add", "--all", "--", "."], Some(&index), None)
            .await?;
        let tree = self.git(&["write-tree"], Some(&index), None).await?;
        Ok((index, tree.trim().to_owned()))
    }

    async fn append(&self, number: u64, tree: &str, kind: Kind, current: bool) -> Result<()> {
        let commit = self
            .git(&["commit-tree", tree, "-m", kind.subject()], None, None)
            .await?;
        let mut commands = format!("create {}{number} {}\n", self.prefix, commit.trim());
        if current {
            commands.push_str(&format!("update {} {}\n", self.cursor(), commit.trim()));
        }
        self.git(&["update-ref", "--stdin"], None, Some(commands.as_bytes()))
            .await?;
        Ok(())
    }

    async fn git(
        &self,
        args: &[&str],
        index: Option<&Index>,
        input: Option<&[u8]>,
    ) -> Result<String> {
        String::from_utf8(self.output(args, index, input).await?)
            .map_err(|_| "git returned invalid UTF-8".to_owned())
    }

    async fn output(
        &self,
        args: &[&str],
        index: Option<&Index>,
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let mut command = crate::worktree::sync::git_command(self.dir, index);
        if self.in_git_dir {
            command.arg("--git-dir=.");
        }
        command
            .args([
                "-c",
                "core.sparseCheckout=false",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env("GIT_AUTHOR_NAME", "Tsumugi")
            .env("GIT_AUTHOR_EMAIL", "tsumugi@localhost")
            .env("GIT_COMMITTER_NAME", "Tsumugi")
            .env("GIT_COMMITTER_EMAIL", "tsumugi@localhost")
            .env_remove("GIT_AUTHOR_DATE")
            .env_remove("GIT_COMMITTER_DATE")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = tokio::time::timeout(Duration::from_secs(60), run(&mut command, input))
            .await
            .map_err(|_| format!("git {} timed out", args[0]))?
            .map_err(|error| format!("cannot run git {}: {error}", args[0]))?;
        if !output.status.success() {
            return Err(format!(
                "git {} failed: {}",
                args[0],
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(output.stdout)
    }
}

fn paths(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
}

fn has_path_or_parent(path: &[u8], paths: &BTreeSet<&[u8]>) -> bool {
    paths.contains(path)
        || path
            .iter()
            .enumerate()
            .any(|(i, byte)| *byte == b'/' && paths.contains(&path[..i]))
}

fn next(refs: &[Ref]) -> Result<u64> {
    refs.iter()
        .filter_map(|r| r.snapshot().map(|shot| shot.number))
        .max()
        .unwrap_or_default()
        .checked_add(1)
        .ok_or_else(|| "Too many turn snapshots".to_owned())
}

async fn run(command: &mut Command, input: Option<&[u8]>) -> std::io::Result<std::process::Output> {
    let mut child = command.spawn()?;
    let stdin = child.stdin.take();
    let write = async {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            stdin.write_all(input).await?;
        }
        Ok::<(), std::io::Error>(())
    };
    let (output, written) = tokio::join!(child.wait_with_output(), write);
    let output = output?;
    if output.status.success() {
        written?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests;
