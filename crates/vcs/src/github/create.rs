//! Opening a pull request for the branch a worktree has checked out: the
//! branch is pushed, then `gh` creates the pull request, so the login stays
//! `gh`'s.

use std::path::Path;

use serde::Deserialize;
use tsumugi_model::github::{LinkedPull, PullKey, PullStage};

use super::{PullSummary, Remote};

use crate::git::git_read;
use crate::{Error, run_read, run_write, write};

/// A pull request to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPull {
    /// The branch it merges into; the repository's default branch when none.
    pub base: Option<String>,
    pub title: String,
    pub body: String,
    pub draft: bool,
}

/// A pull request that was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub number: u64,
    pub url: String,
}

/// Push the branch the worktree at `path` has checked out and open a pull
/// request for it. It fails, with nothing created, when `gh` is missing or
/// logged out, when the branch has a pull request open already, and when the
/// push is refused.
pub async fn create(path: &Path, new: &NewPull) -> Result<Created, Error> {
    create_with("gh", path, new).await
}

/// [`create`], running `gh` as the program `gh`.
async fn create_with(gh: &str, path: &Path, new: &NewPull) -> Result<Created, Error> {
    if new.title.trim().is_empty() {
        return Err(failed("the pull request title is empty".into()));
    }
    authenticate(gh, path).await?;
    let branch = git_read(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .map(|b| b.trim().to_string())
        .map_err(|_| failed("HEAD is not on a branch; check one out first".into()))?;
    if let Some(base) = &new.base
        && base.trim_start_matches("origin/") == branch
    {
        return Err(failed(format!(
            "the base is {branch}, the branch itself; choose another base"
        )));
    }
    let listed = run_read(
        gh,
        &[
            "pr",
            "list",
            "--head",
            &branch,
            "--state",
            "open",
            "--limit",
            "1",
            "--json",
            "number,url",
        ],
        Some(path),
    )
    .await
    .map_err(|e| failed(explain(&e)))?;
    if let Some(open) = open_pull(&listed) {
        return Err(failed(format!(
            "{branch} has a pull request open already: #{} {}",
            open.number, open.url
        )));
    }
    write::push(path, false).await.map_err(push_failed)?;
    create_pushed(gh, path, &branch, new, None).await
}

/// Publish a draft for the branch at the commit the work host checked.
/// The host serializes calls for the repository through link recording.
/// `before_push` lets the host check the gate again after the GitHub reads.
pub async fn publish_draft(
    path: &Path,
    remote: &Remote,
    branch: &str,
    commit: &str,
    new: &NewPull,
    before_push: impl FnOnce() -> Result<(), String>,
) -> Result<LinkedPull, Error> {
    publish_draft_with("gh", path, remote, branch, commit, new, before_push).await
}

async fn publish_draft_with(
    gh: &str,
    path: &Path,
    remote: &Remote,
    branch: &str,
    commit: &str,
    new: &NewPull,
    before_push: impl FnOnce() -> Result<(), String>,
) -> Result<LinkedPull, Error> {
    if !new.draft {
        return Err(failed("only a draft can be handed off".into()));
    }
    if new.title.trim().is_empty() {
        return Err(failed("the pull request title is empty".into()));
    }
    authenticate(gh, path).await?;
    let repo = format!("--repo={}", remote.slug);
    let base = match new.base.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(base) => base.to_owned(),
        None => run_read(
            gh,
            &[
                "repo",
                "view",
                &repo,
                "--json",
                "defaultBranchRef",
                "--jq",
                ".defaultBranchRef.name",
            ],
            Some(path),
        )
        .await
        .map_err(|e| failed(explain(&e)))?
        .trim()
        .to_owned(),
    };
    if base.is_empty() || base == "null" {
        return Err(failed("GitHub returned no default branch".into()));
    }
    if base == branch {
        return Err(failed(format!(
            "the base is {branch}, the branch itself; choose another base"
        )));
    }
    let fields = format!(
        "{},headRefOid,baseRefName,isCrossRepository",
        super::PULL_SUMMARY_FIELDS
    );
    let listed = run_read(
        gh,
        &[
            "pr",
            "list",
            &repo,
            &format!("--head={branch}"),
            "--state=open",
            "--limit=100",
            "--json",
            &fields,
        ],
        Some(path),
    )
    .await
    .map_err(|e| failed(explain(&e)))?;
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Existing {
        #[serde(flatten)]
        pull: PullSummary,
        head_ref_oid: String,
        base_ref_name: String,
        #[serde(default)]
        is_cross_repository: bool,
    }
    let listed: Vec<Existing> = serde_json::from_str(&listed).map_err(|e| {
        failed(format!(
            "gh printed an unreadable pull request listing: {e}"
        ))
    })?;
    let mut matching = None;
    for open in listed.into_iter().filter(|p| !p.is_cross_repository) {
        if open.head_ref_oid == commit && open.base_ref_name == base {
            matching = Some(open.pull.link(&remote.slug).map_err(failed)?);
        } else {
            return Err(failed(format!(
                "{branch} has a pull request open already: #{} {} (base {}, head {})",
                open.pull.number, open.pull.url, open.base_ref_name, open.head_ref_oid
            )));
        }
    }
    if let Some(link) = matching {
        return Ok(link);
    }
    before_push().map_err(failed)?;
    let refspec = format!("{commit}:refs/heads/{branch}");
    run_write(
        "git",
        &[
            "push",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            &remote.name,
            &refspec,
        ],
        Some(path),
    )
    .await
    .map_err(push_failed)?;
    let new = NewPull {
        base: Some(base),
        ..new.clone()
    };
    let opened = create_pushed(gh, path, branch, &new, Some(&repo)).await?;
    Ok(LinkedPull {
        key: PullKey {
            repository: remote.slug.clone(),
            number: opened.number,
        },
        title: new.title.trim().into(),
        url: opened.url,
        stage: Some(PullStage::Draft),
        stale: false,
    })
}

async fn authenticate(gh: &str, path: &Path) -> Result<(), Error> {
    match run_read(gh, &["auth", "status"], Some(path)).await {
        Ok(_) => {}
        Err(Error::Spawn { .. }) => {
            return Err(failed(
                "gh is not installed on the machine that holds the worktree".into(),
            ));
        }
        Err(Error::Failed { .. }) => {
            return Err(failed(
                "gh is not logged in to GitHub; run `gh auth login` on the machine that holds the worktree".into(),
            ));
        }
    }
    Ok(())
}

fn failed(stderr: String) -> Error {
    Error::Failed {
        program: "gh".into(),
        stderr,
    }
}

fn push_failed(error: Error) -> Error {
    match error {
        Error::Failed { stderr, .. } => Error::Failed {
            program: "git".into(),
            stderr: format!("push failed, no pull request was created: {stderr}"),
        },
        other => other,
    }
}

async fn create_pushed(
    gh: &str,
    path: &Path,
    branch: &str,
    new: &NewPull,
    repo: Option<&str>,
) -> Result<Created, Error> {
    let args = create_args(branch, new);
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    args.extend(repo);
    let out = run_write(gh, &args, Some(path))
        .await
        .map_err(|e| failed(format!("the branch was pushed, but {}", explain(&e))))?;
    created(&out).ok_or_else(|| {
        failed(format!(
            "the branch was pushed, but gh printed no pull request address: {}",
            out.trim()
        ))
    })
}

/// The arguments of `gh pr create`. A value is joined to its flag with `=`,
/// so a title or a body that starts with `-` is not read as a flag.
fn create_args(branch: &str, new: &NewPull) -> Vec<String> {
    let mut args: Vec<String> = ["pr", "create", "--head", branch]
        .into_iter()
        .map(String::from)
        .collect();
    if let Some(base) = new.base.as_deref().filter(|b| !b.trim().is_empty()) {
        args.push(format!("--base={}", base.trim()));
    }
    args.push(format!("--title={}", new.title.trim()));
    args.push(format!("--body={}", new.body));
    if new.draft {
        args.push("--draft".into());
    }
    args
}

/// Why `gh` failed, from its own words.
fn explain(error: &Error) -> String {
    match error {
        Error::Failed { stderr, .. } => stderr
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("; "),
        e => e.to_string(),
    }
}

/// The pull request `gh pr list --json number,url` printed first, if any.
fn open_pull(out: &str) -> Option<Created> {
    #[derive(Deserialize)]
    struct Listed {
        number: u64,
        url: String,
    }
    let listed: Vec<Listed> = serde_json::from_str(out).ok()?;
    listed.into_iter().next().map(|l| Created {
        number: l.number,
        url: l.url,
    })
}

/// The pull request `gh pr create` printed the address of: its last line.
fn created(out: &str) -> Option<Created> {
    let url = out.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let number = url
        .rsplit_once("/pull/")?
        .1
        .trim_end_matches('/')
        .parse()
        .ok()?;
    Some(Created {
        number,
        url: url.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new() -> NewPull {
        NewPull {
            base: Some("main".into()),
            title: " core: add it ".into(),
            body: "Why.\n\n- one".into(),
            draft: true,
        }
    }

    #[test]
    fn the_arguments_join_values_to_their_flags_so_a_dash_is_not_a_flag() {
        let args = create_args(
            "feature",
            &NewPull {
                title: "-x".into(),
                body: "--draft".into(),
                draft: false,
                ..new()
            },
        );
        assert_eq!(
            args,
            [
                "pr",
                "create",
                "--head",
                "feature",
                "--base=main",
                "--title=-x",
                "--body=--draft"
            ]
        );
    }

    #[test]
    fn a_draft_is_asked_for_and_a_blank_base_is_the_default_branch() {
        let args = create_args(
            "feature",
            &NewPull {
                base: Some("  ".into()),
                ..new()
            },
        );
        assert!(args.contains(&"--draft".to_string()));
        assert!(args.contains(&"--title=core: add it".to_string()));
        assert!(!args.iter().any(|a| a.starts_with("--base")));
    }

    #[test]
    fn the_pull_request_created_is_read_from_the_last_line() {
        assert_eq!(
            created("\nCreating pull request\nhttps://github.com/o/r/pull/12\n"),
            Some(Created {
                number: 12,
                url: "https://github.com/o/r/pull/12".into()
            })
        );
        assert_eq!(created("no address"), None);
        assert_eq!(created(""), None);
    }

    #[test]
    fn a_pull_request_open_already_is_read_from_the_listing() {
        assert_eq!(open_pull("[]"), None);
        assert_eq!(
            open_pull(r#"[{"number":3,"url":"https://github.com/o/r/pull/3"}]"#),
            Some(Created {
                number: 3,
                url: "https://github.com/o/r/pull/3".into()
            })
        );
    }

    #[cfg(unix)]
    mod with_a_fake_gh {
        use super::*;

        fn git_in(dir: &Path, args: &[&str]) {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=a", "-c", "user.email=a@b"])
                .args(args)
                .current_dir(dir)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        }

        /// A worktree on branch `feature` whose `origin` is a bare repository.
        fn worktree() -> (tempfile::TempDir, std::path::PathBuf) {
            let dir = tempfile::tempdir().unwrap();
            let remote = dir.path().join("remote.git");
            let work = dir.path().join("work");
            std::fs::create_dir_all(&work).unwrap();
            git_in(dir.path(), &["init", "-q", "--bare", "remote.git"]);
            git_in(&work, &["init", "-q", "-b", "feature"]);
            std::fs::write(work.join("a"), "a").unwrap();
            git_in(&work, &["add", "a"]);
            git_in(&work, &["commit", "-q", "-m", "a"]);
            git_in(
                &work,
                &["remote", "add", "origin", remote.to_str().unwrap()],
            );
            (dir, work)
        }

        /// A `gh` that answers the way `script` says; `log` collects its calls.
        fn gh(dir: &Path, script: &str) -> String {
            let path = dir.join("gh");
            crate::testing::program(
                &path,
                &format!(
                    "#!/bin/sh\necho \"$@\" >> \"{}/calls\"\n{script}\n",
                    dir.display()
                ),
            );
            path.to_str().unwrap().into()
        }

        const HAPPY: &str = r#"case "$1 $2" in
  "auth status") exit 0;;
  "pr list") echo '[]';;
  "pr create") echo "https://github.com/o/r/pull/9";;
esac"#;

        fn calls(dir: &Path) -> String {
            std::fs::read_to_string(dir.join("calls")).unwrap_or_default()
        }

        #[tokio::test]
        async fn the_branch_is_pushed_and_then_the_pull_request_is_created() {
            let (dir, work) = worktree();
            let gh = gh(dir.path(), HAPPY);
            let made = create_with(&gh, &work, &new()).await.unwrap();
            assert_eq!(made.number, 9);
            let pushed = git_in_out(&dir.path().join("remote.git"), &["branch", "--list"]);
            assert!(pushed.contains("feature"), "{pushed}");
            assert!(calls(dir.path()).contains("pr create --head feature --base=main"));
        }

        fn git_in_out(dir: &Path, args: &[&str]) -> String {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into()
        }

        #[tokio::test]
        async fn a_gh_that_is_not_logged_in_fails_before_anything_is_pushed() {
            let (dir, work) = worktree();
            let gh = gh(dir.path(), "exit 1");
            let error = create_with(&gh, &work, &new()).await.unwrap_err();
            assert!(error.to_string().contains("gh auth login"), "{error}");
            assert_eq!(git_in_out(&dir.path().join("remote.git"), &["branch"]), "");
        }

        #[tokio::test]
        async fn a_missing_gh_says_it_is_not_installed() {
            let (dir, work) = worktree();
            let missing = dir.path().join("none").to_str().unwrap().to_string();
            let error = create_with(&missing, &work, &new()).await.unwrap_err();
            assert!(error.to_string().contains("not installed"), "{error}");
        }

        #[tokio::test]
        async fn a_branch_with_a_pull_request_open_is_refused_and_not_pushed() {
            let (dir, work) = worktree();
            let gh = gh(
                dir.path(),
                r#"case "$1 $2" in
  "pr list") echo '[{"number":4,"url":"https://github.com/o/r/pull/4"}]';;
esac"#,
            );
            let error = create_with(&gh, &work, &new()).await.unwrap_err();
            assert!(error.to_string().contains("open already: #4"), "{error}");
            assert_eq!(git_in_out(&dir.path().join("remote.git"), &["branch"]), "");
            assert!(!calls(dir.path()).contains("pr create"));
        }

        #[tokio::test]
        async fn a_refused_push_creates_nothing_and_says_so() {
            let (dir, work) = worktree();
            git_in(
                &work,
                &["remote", "set-url", "origin", "/nonexistent/remote.git"],
            );
            let gh = gh(dir.path(), HAPPY);
            let error = create_with(&gh, &work, &new()).await.unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("push failed, no pull request was created"),
                "{error}"
            );
            assert!(!calls(dir.path()).contains("pr create"));
        }

        #[tokio::test]
        async fn a_pull_request_gh_refused_says_the_branch_was_pushed() {
            let (dir, work) = worktree();
            let gh = gh(
                dir.path(),
                r#"case "$1 $2" in
  "pr list") echo '[]';;
  "pr create") echo "GraphQL: no commits between main and feature" >&2; exit 1;;
esac"#,
            );
            let error = create_with(&gh, &work, &new()).await.unwrap_err();
            let text = error.to_string();
            assert!(text.contains("was pushed"), "{text}");
            assert!(text.contains("no commits between"), "{text}");
        }

        #[tokio::test]
        async fn a_draft_pushes_the_checked_commit_even_if_head_moves() {
            let (dir, work) = worktree();
            let commit = git_in_out(&work, &["rev-parse", "HEAD"]).trim().to_string();
            let gh = gh(
                dir.path(),
                r#"case "$1 $2" in
  "auth status") exit 0;;
  "repo view") echo main;;
  "pr list")
    git -c user.name=a -c user.email=a@b commit --allow-empty -qm later
    echo '[]';;
  "pr create") echo "https://github.com/o/r/pull/9";;
esac"#,
            );
            let link = publish_draft_with(
                &gh,
                &work,
                &test_remote(),
                "feature",
                &commit,
                &NewPull {
                    base: None,
                    ..new()
                },
                || Ok(()),
            )
            .await
            .unwrap();
            assert_eq!(link.stage, Some(PullStage::Draft));
            assert_eq!(
                git_in_out(&dir.path().join("remote.git"), &["rev-parse", "feature"]).trim(),
                commit
            );
            assert_ne!(git_in_out(&work, &["rev-parse", "HEAD"]).trim(), commit);
            let called = calls(dir.path());
            assert!(
                called.contains("--base=main")
                    && called.contains("--draft")
                    && called.contains("--title=core: add it")
            );
        }

        #[tokio::test]
        async fn an_existing_ready_pull_is_returned_only_for_the_same_base_and_commit() {
            let (dir, work) = worktree();
            let commit = git_in_out(&work, &["rev-parse", "HEAD"]).trim().to_string();
            let gh = gh(
                dir.path(),
                &format!(
                    r#"case "$1 $2" in
  "pr list") echo '[{{"number":4,"url":"https://github.com/o/r/pull/4","title":"Existing","headRefOid":"{commit}","baseRefName":"main","state":"OPEN","isDraft":false,"reviewRequests":[]}}]' ;;
esac"#
                ),
            );
            let remote = test_remote();
            let read =
                publish_draft_with(&gh, &work, &remote, "feature", &commit, &new(), || Ok(()))
                    .await
                    .unwrap();
            assert_eq!((read.key.number, read.stage), (4, Some(PullStage::Open)));
            for (base, sha) in [("other", commit.as_str()), ("main", "another")] {
                let ask = NewPull {
                    base: Some(base.into()),
                    ..new()
                };
                let error =
                    publish_draft_with(&gh, &work, &remote, "feature", sha, &ask, || Ok(()))
                        .await
                        .unwrap_err();
                assert!(error.to_string().contains("open already: #4"), "{error}");
            }
            assert_eq!(git_in_out(&dir.path().join("remote.git"), &["branch"]), "");
            assert!(!calls(dir.path()).contains("pr create"));
        }

        #[tokio::test]
        async fn a_retry_after_a_lost_creation_answer_finds_the_draft() {
            let (dir, work) = worktree();
            let commit = git_in_out(&work, &["rev-parse", "HEAD"]).trim().to_string();
            let gh = gh(
                dir.path(),
                &format!(
                    r#"case "$1 $2" in
  "pr list")
    if [ -f "{state}/opened" ]; then
      echo '[{{"number":10,"url":"https://github.com/o/r/pull/10","title":"Draft","headRefOid":"{commit}","baseRefName":"main","state":"OPEN","isDraft":true,"reviewRequests":[]}}]'
    else
      echo '[]'
    fi;;
  "pr create") touch "{state}/opened"; exit 1;;
esac"#,
                    state = dir.path().display()
                ),
            );
            let remote = test_remote();
            let first =
                publish_draft_with(&gh, &work, &remote, "feature", &commit, &new(), || Ok(()))
                    .await
                    .unwrap_err();
            assert!(first.to_string().contains("branch was pushed"));
            let retry =
                publish_draft_with(&gh, &work, &remote, "feature", &commit, &new(), || Ok(()))
                    .await
                    .unwrap();
            assert_eq!(retry.key.number, 10);
            assert_eq!(
                calls(dir.path())
                    .lines()
                    .filter(|s| s.starts_with("pr create"))
                    .count(),
                1
            );
        }

        #[tokio::test]
        async fn a_gate_rerun_detected_after_the_github_read_prevents_the_push() {
            let (dir, work) = worktree();
            let commit = git_in_out(&work, &["rev-parse", "HEAD"]).trim().to_string();
            let gh = gh(dir.path(), HAPPY);
            let error = publish_draft_with(
                &gh,
                &work,
                &test_remote(),
                "feature",
                &commit,
                &new(),
                || {
                    assert!(calls(dir.path()).contains("pr list"));
                    Err("The gate is still active".into())
                },
            )
            .await
            .unwrap_err();
            assert!(
                error.to_string().contains("gate is still active"),
                "{error}"
            );
            assert_eq!(git_in_out(&dir.path().join("remote.git"), &["branch"]), "");
            assert!(!calls(dir.path()).contains("pr create"));
        }

        fn test_remote() -> super::super::Remote {
            super::super::Remote {
                name: "origin".into(),
                slug: "o/r".into(),
            }
        }

        #[tokio::test]
        async fn an_empty_title_or_the_branch_as_its_own_base_is_refused() {
            let (dir, work) = worktree();
            let gh = gh(dir.path(), HAPPY);
            let empty = NewPull {
                title: "  ".into(),
                ..new()
            };
            assert!(create_with(&gh, &work, &empty).await.is_err());
            let same = NewPull {
                base: Some("feature".into()),
                ..new()
            };
            let error = create_with(&gh, &work, &same).await.unwrap_err();
            assert!(error.to_string().contains("the branch itself"), "{error}");
            assert!(!calls(dir.path()).contains("pr create"));
        }
    }
}
