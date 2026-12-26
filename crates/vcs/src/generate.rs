//! What an agent is shown to write a commit message or a pull request: read
//! from the worktree with Git, and changing nothing in it.

use std::fmt::Write;
use std::path::Path;

use tsumugi_model::repository::Compared;
use tsumugi_model::{CommitContext, PullContext, ReviewGuideContext};

use crate::branch;
use crate::git::{git_long_read, git_read};
use crate::{Change, DiffKind, DiffLine, Error, Rev, Revision};

const UNQUOTED: &str = "core.quotepath=false";

fn failed(why: impl Into<String>) -> Error {
    Error::Failed {
        program: "git".into(),
        stderr: why.into(),
    }
}

/// The branch checked out, or `(detached)`.
async fn branch_name(path: &Path) -> String {
    git_read(path, &["symbolic-ref", "--short", "-q", "HEAD"])
        .await
        .map(|out| out.trim().to_string())
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "(detached)".into())
}

/// What a commit of the staged changes is written from. Nothing staged is
/// an error, since there would be nothing to write a message for.
pub async fn commit_context(path: &Path) -> Result<CommitContext, Error> {
    let files = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "diff",
            "--cached",
            "--name-status",
            "-M",
            "--no-ext-diff",
        ],
    )
    .await?;
    if files.trim().is_empty() {
        return Err(failed("Nothing is staged to write a commit message for"));
    }
    let patch = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "diff",
            "--cached",
            "-M",
            "--no-ext-diff",
            "--no-color",
        ],
    )
    .await?;
    Ok(CommitContext {
        branch: branch_name(path).await,
        staged_files: files,
        staged_patch: patch,
    })
}

/// What a pull request of the branch checked out is written from: the commits
/// and changes it has over its base, as the Changes list compares them. A
/// branch that cannot be compared says why.
pub async fn pull_context(path: &Path) -> Result<PullContext, Error> {
    let comparison = branch::compare(path, None).await;
    let (base, merge_base) = match (&comparison.status, &comparison.base, &comparison.merge_base) {
        (Compared::Ready, Some(base), Some(merge_base)) => (base.clone(), merge_base.clone()),
        (Compared::Ready, _, _) => {
            return Err(failed(
                "The branch has no commit to open a pull request for",
            ));
        }
        (Compared::NoBase(why) | Compared::Unrelated(why) | Compared::Failed(why), _, _) => {
            return Err(failed(why.clone()));
        }
        (Compared::Unborn, _, _) => {
            return Err(failed(
                "The branch has no commit to open a pull request for",
            ));
        }
    };
    if comparison.ahead == 0 {
        return Err(failed(format!(
            "The branch has no commit over {base} to open a pull request for"
        )));
    }
    let range = format!("{merge_base}..HEAD");
    let commits = git_long_read(
        path,
        &[
            "log",
            "--oneline",
            "--no-decorate",
            "--no-show-signature",
            &range,
        ],
    )
    .await?;
    let stat = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "diff",
            "--stat",
            "-M",
            "--no-ext-diff",
            "--no-color",
            &merge_base,
            "HEAD",
        ],
    )
    .await?;
    let patch = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "diff",
            "-M",
            "--no-ext-diff",
            "--no-color",
            &merge_base,
            "HEAD",
        ],
    )
    .await?;
    let last: Revision = crate::git::revision(path, "HEAD").await?;
    let (title, body) = match last.description.split_once('\n') {
        Some((title, body)) => (title.trim().to_string(), body.trim().to_string()),
        None => (last.description.trim().to_string(), String::new()),
    };
    Ok(PullContext {
        branch: branch_name(path).await,
        base,
        current_title: title,
        current_body: body,
        commit_summary: commits,
        changed_files: stat,
        patch,
    })
}

/// A changed file and the line diff the review tab reads for it.
pub struct ReviewFile {
    pub change: Change,
    pub lines: Vec<DiffLine>,
    pub digest: String,
}

impl ReviewFile {
    pub fn hunk_count(&self) -> usize {
        self.lines
            .iter()
            .filter(|line| line.kind == DiffKind::Hunk)
            .count()
    }
}

pub async fn review_diff(path: &Path, rev: &Rev, lines: usize) -> Result<Vec<ReviewFile>, Error> {
    let commit = |id| crate::git::commit_id(path, id);
    let resolved = match rev {
        Rev::WorkingCopy => Rev::WorkingCopy,
        Rev::Commit(id) => Rev::Commit(commit(id).await?),
        Rev::Base(id) => Rev::Base(commit(id).await?),
        Rev::Branch(id) => Rev::Range(commit(id).await?, commit("HEAD").await?),
        Rev::Range(from, to) => Rev::Range(commit(from).await?, commit(to).await?),
    };
    let mut files = Vec::new();
    for change in crate::view::files(path, &resolved).await? {
        let (mut diff, identity) = crate::git::guide_file(path, &resolved, &change, lines).await?;
        crate::view::name_file(&mut diff, &change.path);
        // Preserve hunk changes too. The extra header identifies the part of
        // the patch this line diff could not show.
        diff.push(DiffLine {
            kind: DiffKind::Context,
            text: identity,
        });
        let digest = tsumugi_model::review::digest(&diff);
        diff.pop();
        files.push(ReviewFile {
            digest,
            change,
            lines: diff,
        });
    }
    Ok(files)
}

/// Supplement the line diff with the branch, commit messages, and a catalog
/// of paths and hunk counts, including files with no text hunks.
pub async fn review_context(
    path: &Path,
    rev: &Rev,
    files: &[ReviewFile],
) -> Result<ReviewGuideContext, Error> {
    let (base, range, count) = match rev {
        Rev::WorkingCopy => (String::new(), String::new(), "-n0"),
        Rev::Commit(id) => (String::new(), id.clone(), "-n1"),
        Rev::Branch(id) | Rev::Base(id) => {
            let comparison = branch::compare(path, None).await;
            let base = comparison
                .base
                .filter(|_| comparison.merge_base.as_ref() == Some(id))
                .unwrap_or_else(|| id.clone());
            (base, format!("{id}..HEAD"), "-n40")
        }
        Rev::Range(from, to) => (from.clone(), format!("{from}..{to}"), "-n40"),
    };
    let commit_summary = if range.is_empty() {
        String::new()
    } else {
        git_long_read(
            path,
            &[
                "log",
                count,
                "--oneline",
                "--no-decorate",
                "--no-show-signature",
                "--end-of-options",
                &range,
                "--",
            ],
        )
        .await?
    };
    let mut changed_files = String::new();
    let mut patch = String::new();
    for file in files {
        let path = serde_json::to_string(&file.change.path).expect("a path string is JSON");
        let _ = writeln!(
            changed_files,
            "{path} [{}] ({} hunks)",
            file.change.status,
            file.hunk_count()
        );
        let _ = writeln!(patch, "diff -- {path}");
        let mut hunk = 0;
        for line in &file.lines {
            if line.kind == DiffKind::File {
                continue;
            }
            if line.kind == DiffKind::Hunk {
                hunk += 1;
                let _ = writeln!(patch, "# Hunk {hunk}");
            }
            let _ = writeln!(patch, "{}", line.text);
        }
    }
    Ok(ReviewGuideContext {
        branch: branch_name(path).await,
        base_branch: base,
        commit_summary,
        changed_files,
        patch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        run(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("a.rs"), "fn old() {}\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "initial"]);
        dir
    }

    fn run(dir: &tempfile::TempDir, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    #[tokio::test]
    async fn a_review_guide_reads_the_open_change_and_keeps_its_file_names() {
        use crate::{DiffKind, Rev};

        let dir = repo();
        let base = crate::git::commit_id(dir.path(), "HEAD").await.unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn committed() {}\n").unwrap();
        run(&dir, &["commit", "-qam", "Committed"]);
        std::fs::write(dir.path().join("a.rs"), "fn working() {}\n").unwrap();
        std::fs::write(dir.path().join("a b メモ.rs"), "new\n").unwrap();
        let branch = Rev::Base(base);
        let files = review_diff(dir.path(), &branch, crate::DIFF_LINES)
            .await
            .unwrap();
        assert_eq!(
            files
                .iter()
                .map(|f| f.change.path.as_str())
                .collect::<Vec<_>>(),
            ["a b メモ.rs", "a.rs"]
        );
        assert!(
            files[0]
                .lines
                .iter()
                .any(|l| l.kind == DiffKind::Added && l.text == "+new")
        );
        assert!(files[1].lines.iter().any(|l| l.text == "-fn old() {}"));
        assert!(files[1].lines.iter().any(|l| l.text == "+fn working() {}"));
        let context = review_context(dir.path(), &branch, &files).await.unwrap();
        assert!(context.commit_summary.contains("Committed"));
        assert!(
            context
                .changed_files
                .contains("\"a b メモ.rs\" [??] (1 hunks)")
        );
        assert!(context.patch.contains("# Hunk 1\n@@"));
        let commit = Rev::Commit("HEAD".into());
        let files = review_diff(dir.path(), &commit, crate::DIFF_LINES)
            .await
            .unwrap();
        assert_eq!(files.len(), 1);
        assert!(
            files[0]
                .lines
                .iter()
                .any(|l| l.text == "+fn committed() {}")
        );
        assert!(!files[0].lines.iter().any(|l| l.text.contains("working")));
    }

    /// A worktree `work`, made from `parent` which is a commit ahead of
    /// `main`, with a commit of its own.
    fn made_from_a_parent() -> (tempfile::TempDir, tempfile::TempDir, std::path::PathBuf) {
        let dir = repo();
        run(&dir, &["switch", "-q", "-c", "parent"]);
        std::fs::write(dir.path().join("parent.rs"), "p\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "parent work"]);
        run(&dir, &["switch", "-q", "main"]);
        let keep = tempfile::tempdir().unwrap();
        let work = keep.path().join("work");
        run(
            &dir,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "work",
                work.to_str().unwrap(),
                "parent",
            ],
        );
        run(&dir, &["config", "branch.work.tsumugiOriginBase", "parent"]);
        std::fs::write(work.join("mine.rs"), "m\n").unwrap();
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=a", "-c", "user.email=a@b"])
            .args(["add", "."])
            .current_dir(&work)
            .output()
            .unwrap();
        assert!(out.status.success());
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=a", "-c", "user.email=a@b"])
            .args(["commit", "-qm", "mine"])
            .current_dir(&work)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        (dir, keep, work)
    }

    #[tokio::test]
    async fn a_pull_request_draft_and_a_guide_read_the_base_the_worktree_was_made_from() {
        let (_dir, _keep, work) = made_from_a_parent();

        let pull = pull_context(&work).await.unwrap();
        assert_eq!(pull.base, "parent");
        assert!(pull.changed_files.contains("mine.rs"));
        assert!(!pull.changed_files.contains("parent.rs"));

        let merge_base = crate::git::commit_id(&work, "parent").await.unwrap();
        let guide = review_context(&work, &Rev::Base(merge_base), &[])
            .await
            .unwrap();
        assert_eq!(guide.base_branch, "parent");
    }

    #[tokio::test]
    async fn a_pull_request_draft_reads_the_base_chosen_before_the_one_it_was_made_from() {
        let (dir, _keep, work) = made_from_a_parent();
        run(&dir, &["config", "branch.work.tsumugiBase", "main"]);

        let pull = pull_context(&work).await.unwrap();

        assert_eq!(pull.base, "main");
        assert!(pull.changed_files.contains("parent.rs"));
    }

    #[tokio::test]
    async fn a_review_guide_detects_binary_edits_and_edits_beyond_the_display_limit() {
        let dir = repo();
        std::fs::write(dir.path().join("tracked.bin"), b"\0before").unwrap();
        run(&dir, &["add", "tracked.bin"]);
        run(&dir, &["commit", "-qm", "Track binary"]);
        let read = || review_diff(dir.path(), &Rev::WorkingCopy, 6);
        for (name, data) in [
            ("text.rs", "line\n".repeat(200).into_bytes()),
            ("new.bin", b"\0first".to_vec()),
            ("tracked.bin", b"\0first".to_vec()),
        ] {
            std::fs::write(dir.path().join(name), data).unwrap();
        }
        let first = read().await.unwrap();
        for (name, data) in [
            (
                "text.rs",
                format!("{}tail\n", "line\n".repeat(199)).into_bytes(),
            ),
            ("new.bin", b"\0second".to_vec()),
            ("tracked.bin", b"\0second".to_vec()),
        ] {
            std::fs::write(dir.path().join(name), data).unwrap();
        }
        let second = read().await.unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(first.len(), second.len());
        for (before, after) in first.iter().zip(second.iter()) {
            assert_eq!(before.change.path, after.change.path);
            assert_eq!(before.lines, after.lines);
            assert_ne!(before.digest, after.digest, "{}", before.change.path);
        }
    }

    #[tokio::test]
    async fn a_review_guide_detects_changed_hunks_even_when_the_blobs_stay_the_same() {
        let dir = repo();
        std::fs::write(dir.path().join("a.rs"), "one\ntwo\nthree\n").unwrap();
        run(&dir, &["commit", "-qam", "Three lines"]);
        std::fs::write(dir.path().join("a.rs"), "one\nchanged\nthree\n").unwrap();
        let read = || review_diff(dir.path(), &Rev::WorkingCopy, crate::DIFF_LINES);
        let before = read().await.unwrap();
        run(&dir, &["config", "diff.context", "0"]);
        let after = read().await.unwrap();
        assert_ne!(before[0].lines, after[0].lines);
        assert_ne!(before[0].digest, after[0].digest);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_review_guide_and_the_tab_both_show_an_untracked_symlink_as_a_link() {
        let dir = repo();
        std::os::unix::fs::symlink("a.rs", dir.path().join("link")).unwrap();
        let files = review_diff(dir.path(), &Rev::WorkingCopy, crate::DIFF_LINES)
            .await
            .unwrap();
        let view = crate::Repo::open(dir.path())
            .load(
                &crate::Spot::Stream(Rev::WorkingCopy),
                crate::Limits {
                    diff_lines: crate::DIFF_LINES,
                    log_commits: 10,
                },
            )
            .await;
        let crate::Listing::Diff(lines) = view.listing.unwrap() else {
            panic!("expected a line diff");
        };
        assert_eq!(files[0].lines, lines);
        assert!(lines.iter().any(|line| line.text == "+a.rs"));
    }

    #[tokio::test]
    async fn a_commit_message_is_written_from_what_is_staged_and_not_from_what_is_not() {
        let dir = repo();
        std::fs::write(dir.path().join("a.rs"), "fn staged() {}\n").unwrap();
        std::fs::write(dir.path().join("日本語.rs"), "fn other() {}\n").unwrap();
        run(&dir, &["add", "a.rs"]);
        std::fs::write(
            dir.path().join("a.rs"),
            "fn staged() {}\nfn unstaged() {}\n",
        )
        .unwrap();
        let context = commit_context(dir.path()).await.unwrap();
        assert_eq!(context.branch, "main");
        assert!(context.staged_files.contains("M\ta.rs"), "{context:?}");
        assert!(context.staged_patch.contains("+fn staged"));
        assert!(!context.staged_patch.contains("unstaged"));
        assert!(!context.staged_files.contains("日本語"));
    }

    #[tokio::test]
    async fn nothing_staged_is_said_before_an_agent_is_asked() {
        let dir = repo();
        std::fs::write(dir.path().join("a.rs"), "changed\n").unwrap();
        let wrong = commit_context(dir.path()).await.unwrap_err().to_string();
        assert!(wrong.contains("Nothing is staged"), "{wrong}");
    }

    #[tokio::test]
    async fn a_pull_request_is_written_from_what_the_branch_has_over_its_base() {
        let dir = repo();
        run(&dir, &["checkout", "-q", "-b", "feature"]);
        std::fs::write(dir.path().join("b.rs"), "fn added() {}\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "core: add b\n\nBecause."]);
        let context = pull_context(dir.path()).await.unwrap();
        assert_eq!(context.branch, "feature");
        assert_eq!(context.base, "main");
        assert!(
            context.commit_summary.contains("core: add b"),
            "{context:?}"
        );
        assert!(!context.commit_summary.contains("initial"));
        assert!(context.changed_files.contains("b.rs"));
        assert!(context.patch.contains("+fn added"));
        assert_eq!(context.current_title, "core: add b");
        assert_eq!(context.current_body, "Because.");
    }

    #[tokio::test]
    async fn a_branch_with_nothing_over_its_base_is_not_written_a_pull_request() {
        let dir = repo();
        run(&dir, &["checkout", "-q", "-b", "feature"]);
        let wrong = pull_context(dir.path()).await.unwrap_err().to_string();
        assert!(wrong.contains("no commit over main"), "{wrong}");
    }
}
