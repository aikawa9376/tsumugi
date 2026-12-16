//! The merge readiness of a worktree or a task folder, told to the phone.
//!
//! The facts are read here, once per ask and only when asked, and judged by
//! the function the window judges its readiness with
//! ([`tsumugi_core::details::readiness_report`]); nothing of the judgement is
//! decided in this file but how each fact was read and what it links to.

use std::path::{Path, PathBuf};

use tsumugi_core::details::{
    CheckKind, CheckReport, CheckTone, NO_PULL_REQUEST, NOT_A_WORKTREE, ReadinessAction,
    ReadinessInput, Reading, SourceState, gate_reading, readiness_report,
};
use tsumugi_model::github::{Checks, Item, Listing, Outcome, Thread};
use tsumugi_model::repository::{Listing as Git, Rev, Spot};
use tsumugi_protocol::{
    Answer, LocalReview, MobileCheck, MobileCheckKind, MobileCounts, MobileLink, MobileReadiness,
    MobileReadinessTarget, MobileSource, MobileSummary, MobileTaskWorktree, MobileTone,
    UnmergedWorktree,
};

use super::readiness::{TaskWorktree, local_review, task_worktree_list};
use crate::gate::Lookup;
use crate::settings::Settings;
use crate::watch::Watched;

/// What the pull requests of a repository were last read as, if they were.
type Pulls = Result<Vec<Item>, String>;

/// Where the facts come from: the host's own, or a test's.
pub(super) struct Sources {
    pub settings: Settings,
    /// Where the gate keeps its verdicts.
    pub gate_root: PathBuf,
    /// Where the local review's comments are kept.
    pub review_dir: PathBuf,
}

impl Sources {
    fn host() -> Self {
        Sources {
            settings: crate::settings::current(),
            gate_root: crate::gate::folder(),
            review_dir: crate::paths::instance_state(),
        }
    }
}

pub(super) async fn read(watched: &Watched, path: PathBuf) -> Result<Answer, String> {
    let sources = Sources::host();
    let task = watched
        .host()
        .work()
        .tree()
        .local_issues
        .iter()
        .any(|issue| issue.project.is_some() && issue.dir == path);
    let read = if task {
        task_folder(&path, watched.task_overlaps(&path)).await
    } else {
        let cached = |root: &Path| {
            watched
                .host()
                .work()
                .tree()
                .github
                .get(root)
                .and_then(|repository| repository.read(Listing::Pulls).cloned())
        };
        worktree(&path, &sources, &cached).await?
    };
    Ok(Answer::MobileReadiness(Box::new(read)))
}

async fn task_folder(
    folder: &Path,
    overlaps: Vec<tsumugi_protocol::TaskOverlap>,
) -> MobileReadiness {
    let listed = task_worktree_list(folder).await;
    let unmerged: Option<Vec<UnmergedWorktree>> = listed.as_ref().and_then(|(all, unread)| {
        let unmerged: Vec<_> = all
            .iter()
            .filter(|worktree| worktree.ahead.is_some_and(|ahead| ahead > 0))
            .map(|worktree| UnmergedWorktree {
                path: worktree.path.clone(),
                repository: worktree.repository.clone(),
            })
            .collect();
        // What was not read may hold more to merge: only a complete list says none.
        (!unmerged.is_empty() || !unread).then_some(unmerged)
    });
    let input = ReadinessInput {
        files: Reading::NotApplicable(NOT_A_WORKTREE),
        branch: Reading::NotApplicable(NOT_A_WORKTREE),
        gate: Reading::NotApplicable(NOT_A_WORKTREE),
        github_checks: Reading::NotApplicable(NOT_A_WORKTREE),
        local_comments: Reading::NotApplicable(NOT_A_WORKTREE),
        github_threads: Reading::NotApplicable(NOT_A_WORKTREE),
        task: match &unmerged {
            Some(unmerged) => Reading::Read(unmerged),
            None => Reading::Unavailable("The task's worktrees could not all be read".into()),
        },
        overlaps: &overlaps,
    };
    let report = readiness_report(input);
    let context = Links {
        unmerged: unmerged.as_deref().unwrap_or_default(),
        ..Links::default()
    };
    let mut read = answer(
        folder,
        MobileReadinessTarget::TaskFolder,
        None,
        &report,
        &context,
    );
    read.worktrees = listed
        .map(|(all, _)| all.into_iter().map(task_worktree).collect())
        .unwrap_or_default();
    read.overlaps = overlaps;
    read
}

fn task_worktree(worktree: TaskWorktree) -> MobileTaskWorktree {
    MobileTaskWorktree {
        repository_name: worktree
            .repository
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        unmerged: worktree.ahead.is_some_and(|ahead| ahead > 0),
        path: worktree.path,
        repository: worktree.repository,
        branch: worktree.branch,
        ahead: worktree.ahead,
    }
}

/// The readiness of a worktree: its working copy and branch are read once, its
/// head is the commit all of it is judged for, and what GitHub says is read
/// from the host's cache of pull requests, or once on its own when the
/// cache holds none.
pub(super) async fn worktree(
    path: &Path,
    sources: &Sources,
    cached_pulls: &(dyn Fn(&Path) -> Option<Pulls> + Sync),
) -> Result<MobileReadiness, String> {
    let Some(tree) = tsumugi_vcs::inspect(path).await else {
        return Err(format!(
            "{} is neither a Git worktree nor a task folder",
            path.display()
        ));
    };
    let (files, branch) = tokio::join!(
        crate::details::load(Spot::Files(Rev::WorkingCopy), path),
        crate::details::load(Spot::Branch, path),
    );
    let head = files.revision.as_ref().map(|revision| revision.id.clone());
    let files_read = match files.listing {
        Ok(Git::Files(files)) => Reading::Read(files),
        Ok(_) => Reading::Unavailable("The working copy could not be read".into()),
        Err(reason) => Reading::Unavailable(reason),
    };
    let branch_read = match branch.listing {
        Ok(Git::Branch(branch)) => Reading::Read(*branch),
        Ok(_) => Reading::Unavailable("The branch could not be read".into()),
        Err(reason) => Reading::Unavailable(reason),
    };
    let branch_name = match &branch_read {
        Reading::Read(branch) => match &branch.head {
            tsumugi_model::repository::Head::Branch(name) => Some(name.clone()),
            tsumugi_model::repository::Head::Detached(_) => None,
        },
        _ => tree.branch.clone(),
    };
    let (gate, comments, pull) = tokio::join!(
        crate::gate::lookup_in(&sources.gate_root, path, &sources.settings, head.as_deref()),
        {
            let (dir, kept) = (sources.review_dir.clone(), path.to_path_buf());
            super::blocking(move || crate::review_comments::load(&dir, &kept))
        },
        pull_request(&tree.repo, branch_name.as_deref(), cached_pulls),
    );
    let gate_read = match &gate {
        Lookup::NotConfigured => Reading::NotConfigured(tsumugi_core::details::NO_GATE),
        Lookup::Read(read) => Reading::Read(read),
        Lookup::Unreadable(reason) => Reading::Unavailable(reason.clone()),
    };
    let review: Result<LocalReview, String> = comments.map(local_review);

    let input = ReadinessInput {
        files: map(&files_read, |files| files.as_slice()),
        branch: map(&branch_read, |branch| branch),
        gate: gate_reading(gate_read, head.as_deref()),
        github_checks: match &pull.checks {
            Reading::Read(checks) => Reading::Read(checks),
            Reading::NotConfigured(text) => Reading::NotConfigured(text),
            Reading::NotApplicable(text) => Reading::NotApplicable(text),
            Reading::Unavailable(reason) => Reading::Unavailable(reason.clone()),
        },
        local_comments: match &review {
            Ok(review) => Reading::Read(review.open),
            Err(reason) => Reading::Unavailable(reason.clone()),
        },
        github_threads: pull.threads.clone(),
        task: Reading::NotApplicable(tsumugi_core::details::NOT_A_TASK),
        overlaps: &[],
    };
    let report = readiness_report(input);
    let context = Links {
        pull: Some(&pull),
        first_review: review.as_ref().ok().and_then(|review| review.first.clone()),
        unmerged: &[],
    };
    Ok(answer(
        path,
        MobileReadinessTarget::Worktree,
        head,
        &report,
        &context,
    ))
}

fn map<'a, T, U: ?Sized>(
    reading: &'a Reading<T>,
    with: impl FnOnce(&'a T) -> &'a U,
) -> Reading<&'a U> {
    match reading {
        Reading::Read(value) => Reading::Read(with(value)),
        Reading::NotConfigured(text) => Reading::NotConfigured(text),
        Reading::NotApplicable(text) => Reading::NotApplicable(text),
        Reading::Unavailable(reason) => Reading::Unavailable(reason.clone()),
    }
}

/// What was read of the open pull request of a branch.
#[derive(Debug)]
pub(super) struct PullFacts {
    checks: Reading<Checks>,
    threads: Reading<usize>,
    /// The pull request's page.
    url: Option<String>,
    /// The failed checks' details addresses the pull request's thread tells.
    check_links: Vec<(String, String)>,
    /// Why the addresses could not be read, when they could not.
    links_unreadable: Option<String>,
}

impl PullFacts {
    fn without(checks: Reading<Checks>, threads: Reading<usize>) -> Self {
        PullFacts {
            checks,
            threads,
            url: None,
            check_links: Vec::new(),
            links_unreadable: None,
        }
    }

    fn none(text: &'static str) -> Self {
        Self::without(Reading::NotApplicable(text), Reading::NotApplicable(text))
    }

    fn unavailable(reason: &str) -> Self {
        Self::without(
            Reading::Unavailable(reason.into()),
            Reading::Unavailable(reason.into()),
        )
    }
}

/// The open pull request of `branch` in the repository at `root`, from the
/// cache of pull requests when it holds a read, else asked of GitHub once.
async fn pull_request(
    root: &Path,
    branch: Option<&str>,
    cached: &(dyn Fn(&Path) -> Option<Pulls> + Sync),
) -> PullFacts {
    let Some(branch) = branch else {
        return PullFacts::none(NO_PULL_REQUEST);
    };
    let pulls = match cached(root) {
        Some(read) => read,
        None => match tsumugi_vcs::github::remote(root).await {
            Some(remote) => tsumugi_vcs::github::list(root, &remote.slug, Listing::Pulls).await,
            None => return PullFacts::none("The repository is not on GitHub"),
        },
    };
    let found = match found_pull(pulls, branch) {
        Found::Open(open) => open,
        Found::None => return PullFacts::none(NO_PULL_REQUEST),
        Found::Unread(reason) => return PullFacts::unavailable(&reason),
    };
    let thread = tsumugi_vcs::github::thread(root, Listing::Pulls, found.number).await;
    with_thread(found, thread)
}

/// What a listing says of the branch's pull request.
enum Found {
    Open(OpenPull),
    None,
    Unread(String),
}

struct OpenPull {
    number: u64,
    url: String,
    checks: Checks,
}

fn found_pull(pulls: Pulls, branch: &str) -> Found {
    match pulls {
        Err(reason) => Found::Unread(reason),
        Ok(items) => items
            .into_iter()
            .find_map(|item| {
                let pull = item.pull?;
                (pull.head == branch).then_some(OpenPull {
                    number: item.number,
                    url: item.url,
                    checks: pull.checks,
                })
            })
            .map_or(Found::None, Found::Open),
    }
}

/// The pull request's facts, with what its thread adds: the unresolved
/// review threads and the failed checks' addresses. A thread that could not
/// be read leaves the checks the listing counted and says why the rest is
/// missing.
fn with_thread(found: OpenPull, thread: Result<Thread, String>) -> PullFacts {
    let url = (!found.url.is_empty()).then_some(found.url);
    match thread {
        Ok(thread) => PullFacts {
            threads: match thread.open_review_threads {
                Some(open) => Reading::Read(open),
                None => Reading::Unavailable("Review threads could not be read completely".into()),
            },
            check_links: thread
                .checks
                .iter()
                .filter(|check| check.outcome == Outcome::Failed && !check.link.is_empty())
                .map(|check| (check.name.clone(), check.link.clone()))
                .collect(),
            checks: Reading::Read(found.checks),
            url,
            links_unreadable: None,
        },
        Err(reason) => PullFacts {
            threads: Reading::Unavailable(reason.clone()),
            check_links: Vec::new(),
            checks: Reading::Read(found.checks),
            url,
            links_unreadable: Some(reason),
        },
    }
}

/// What the links of the checks are made from.
#[derive(Default)]
struct Links<'a> {
    pull: Option<&'a PullFacts>,
    first_review: Option<Rev>,
    unmerged: &'a [UnmergedWorktree],
}

fn answer(
    path: &Path,
    target: MobileReadinessTarget,
    head: Option<String>,
    report: &tsumugi_core::details::ReadinessReport,
    links: &Links<'_>,
) -> MobileReadiness {
    MobileReadiness {
        path: path.to_path_buf(),
        target,
        head,
        read_at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64),
        counts: MobileCounts {
            blockers: report.blockers(),
            // A pending check keeps a path from being ready, as every app
            // has counted it.
            warnings: report.warnings() + report.pending(),
        },
        summary: report.summary().map(|(tone, text)| MobileSummary {
            tone: tone_of(tone),
            pending: tone == CheckTone::Pending,
            text,
        }),
        checks: report
            .checks
            .iter()
            .map(|check| mobile_check(check, links))
            .collect(),
        worktrees: Vec::new(),
        overlaps: Vec::new(),
    }
}

fn mobile_check(check: &CheckReport, links: &Links<'_>) -> MobileCheck {
    let mut mobile = MobileCheck {
        kind: kind_of(check.kind),
        label: check.label.into(),
        text: check.text.clone(),
        tone: check.tone.map(tone_of),
        pending: check.tone == Some(CheckTone::Pending),
        source: match &check.source {
            SourceState::Read => MobileSource::Read,
            SourceState::NotConfigured => MobileSource::NotConfigured,
            SourceState::NotApplicable => MobileSource::NotApplicable,
            SourceState::Unavailable(reason) => MobileSource::Unavailable {
                reason: reason.clone(),
            },
        },
        links: Vec::new(),
        links_unreadable: None,
        log_on_desktop: false,
    };
    if check.source != SourceState::Read {
        return mobile;
    }
    let pull = links.pull;
    let page = pull.and_then(|pull| pull.url.clone());
    match &check.action {
        Some(ReadinessAction::Gate(_)) => {
            // Only a failure with a terminal opens one, and the run's output
            // stays in that terminal of the desktop.
            mobile.log_on_desktop = true;
        }
        Some(ReadinessAction::GithubChecks(failing)) => {
            if let Some(url) = page {
                mobile.links.push(MobileLink::PullRequest { url });
            }
            if let Some(pull) = pull {
                for (name, url) in &pull.check_links {
                    if failing.contains(name) {
                        mobile.links.push(MobileLink::CheckLog {
                            name: name.clone(),
                            url: url.clone(),
                        });
                    }
                }
                mobile.links_unreadable = pull.links_unreadable.clone();
            }
        }
        Some(ReadinessAction::GithubReview) => {
            if let Some(url) = page {
                mobile.links.push(MobileLink::ReviewThreads { url });
            }
            mobile.links_unreadable = pull.and_then(|pull| pull.links_unreadable.clone());
        }
        Some(ReadinessAction::LocalReview) => mobile.links.push(MobileLink::LocalReview {
            rev: links.first_review.clone(),
        }),
        Some(ReadinessAction::Cleanup(_)) => {
            mobile.links = links
                .unmerged
                .iter()
                .map(|worktree| MobileLink::TaskWorktree {
                    path: worktree.path.clone(),
                })
                .collect();
        }
        Some(ReadinessAction::Changes) | None => {}
    }
    mobile
}

fn tone_of(tone: CheckTone) -> MobileTone {
    match tone {
        CheckTone::Blocker => MobileTone::Blocker,
        // An app that does not know `pending` shows it amber, as it did.
        CheckTone::Warning | CheckTone::Pending => MobileTone::Warning,
        CheckTone::Okay => MobileTone::Okay,
    }
}

fn kind_of(kind: CheckKind) -> MobileCheckKind {
    match kind {
        CheckKind::WorkingCopy => MobileCheckKind::WorkingCopy,
        CheckKind::Conflicts => MobileCheckKind::Conflicts,
        CheckKind::Base => MobileCheckKind::Base,
        CheckKind::Gate => MobileCheckKind::Gate,
        CheckKind::GithubChecks => MobileCheckKind::GithubChecks,
        CheckKind::LocalReview => MobileCheckKind::LocalReview,
        CheckKind::GithubReview => MobileCheckKind::GithubReview,
        CheckKind::TaskWorktrees => MobileCheckKind::TaskWorktrees,
        CheckKind::Overlap => MobileCheckKind::Overlap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::settings::RepositoryGate;
    use tsumugi_model::github::{Check, Pull};

    fn commit(dir: &Path, message: &str) -> String {
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["commit", "-q", "--allow-empty", "-m", message]);
        git(&["rev-parse", "HEAD"])
    }

    fn sources(root: &Path) -> Sources {
        Sources {
            settings: Settings::default(),
            gate_root: root.join("gate"),
            review_dir: root.join("review"),
        }
    }

    fn no_cache(_: &Path) -> Option<Pulls> {
        None
    }

    fn check(read: &MobileReadiness, kind: MobileCheckKind) -> &MobileCheck {
        read.checks.iter().find(|check| check.kind == kind).unwrap()
    }

    #[tokio::test]
    async fn a_worktree_is_judged_for_the_head_it_read_with_sources_and_counts() {
        let root = tempfile::tempdir().unwrap();
        let primary = crate::testing::repository(root.path());
        let path = root.path().join("topic");
        tsumugi_vcs::worktree::create_at(&primary, &path, "topic", Some("main"))
            .await
            .unwrap();
        let head = commit(&path, "work");
        std::fs::write(path.join("new.txt"), "x").unwrap();

        let read = worktree(&path, &sources(root.path()), &no_cache)
            .await
            .unwrap();
        assert_eq!(read.target, MobileReadinessTarget::Worktree);
        assert_eq!(read.head, Some(head));
        assert!(read.read_at_ms > 0);

        let copy = check(&read, MobileCheckKind::WorkingCopy);
        assert_eq!(copy.source, MobileSource::Read);
        assert_eq!(copy.text, "0 changed, 1 untracked");
        assert_eq!(copy.tone, Some(MobileTone::Warning));
        let base = check(&read, MobileCheckKind::Base);
        assert_eq!(base.text, "0 commits behind");
        assert_eq!(base.tone, Some(MobileTone::Okay));
        // No gate, no GitHub remote, no task: nothing to count and nothing passed.
        let gate = check(&read, MobileCheckKind::Gate);
        assert_eq!(
            (gate.source.clone(), gate.tone),
            (MobileSource::NotConfigured, None)
        );
        for kind in [
            MobileCheckKind::GithubChecks,
            MobileCheckKind::GithubReview,
            MobileCheckKind::TaskWorktrees,
        ] {
            let check = check(&read, kind);
            assert_eq!(check.source, MobileSource::NotApplicable, "{kind:?}");
            assert_eq!(check.tone, None, "{kind:?}");
        }
        let local = check(&read, MobileCheckKind::LocalReview);
        assert_eq!(local.source, MobileSource::Read);
        assert_eq!(local.links, [MobileLink::LocalReview { rev: None }]);
        assert_eq!(
            (read.counts.blockers, read.counts.warnings),
            (0, 1),
            "{:?}",
            read.checks
        );
        assert_eq!(
            read.summary,
            Some(MobileSummary {
                tone: MobileTone::Warning,
                pending: false,
                text: "1 warning".into()
            })
        );
        assert!(read.worktrees.is_empty() && read.overlaps.is_empty());
    }

    #[tokio::test]
    async fn the_gate_is_the_verdict_for_the_head_read_and_a_new_commit_never_inherits_a_pass() {
        let root = tempfile::tempdir().unwrap();
        let primary = crate::testing::repository(root.path());
        let path = root.path().join("topic");
        tsumugi_vcs::worktree::create_at(&primary, &path, "topic", Some("main"))
            .await
            .unwrap();
        let mut sources = sources(root.path());
        sources.settings.gate.repositories.push(RepositoryGate {
            path: primary.to_string_lossy().into_owned(),
            command: "true".into(),
            known_failures: Vec::new(),
        });
        let verdict = |commit: &str| crate::gate::Report {
            commit: commit.into(),
            passed: true,
            exit: Some(0),
            failed: Vec::new(),
            known: Vec::new(),
            terminal: None,
            tail: String::new(),
        };
        let first = commit(&path, "first");
        let key = |commit: &str| crate::gate::Key {
            primary: primary.clone(),
            commit: commit.into(),
        };
        crate::gate::keep_status(&sources.gate_root, &key(&first), &Ok(verdict(&first))).unwrap();

        let read = worktree(&path, &sources, &no_cache).await.unwrap();
        let gate = check(&read, MobileCheckKind::Gate);
        assert_eq!(
            (gate.text.as_str(), gate.tone),
            ("Passed", Some(MobileTone::Okay))
        );
        assert_eq!(read.head, Some(first));

        let second = commit(&path, "second");
        let read = worktree(&path, &sources, &no_cache).await.unwrap();
        let gate = check(&read, MobileCheckKind::Gate);
        assert_eq!(
            (gate.text.as_str(), gate.tone),
            ("Never run on HEAD", Some(MobileTone::Warning))
        );
        assert_eq!(read.head, Some(second));
    }

    #[test]
    fn a_pending_check_is_told_pending_and_stays_a_warning_for_an_app_that_does_not_know() {
        let report = readiness_report(ReadinessInput {
            gate: Reading::Read(&tsumugi_protocol::GateStatus::Running),
            ..ReadinessInput::unread()
        });
        let read = answer(
            Path::new("/w"),
            MobileReadinessTarget::Worktree,
            None,
            &report,
            &Links::default(),
        );
        let gate = check(&read, MobileCheckKind::Gate);
        assert_eq!((gate.tone, gate.pending), (Some(MobileTone::Warning), true));
        assert_eq!(read.counts.warnings, 1);
        assert_eq!(
            read.summary,
            Some(MobileSummary {
                tone: MobileTone::Warning,
                pending: true,
                text: "1 pending".into()
            })
        );
    }

    #[tokio::test]
    async fn a_directory_that_is_no_worktree_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let error = worktree(root.path(), &sources(root.path()), &no_cache)
            .await
            .unwrap_err();
        assert!(error.contains("neither a Git worktree nor a task folder"));
    }

    #[tokio::test]
    async fn a_task_folder_lists_every_worktree_with_its_branch_and_commits_ahead() {
        let root = tempfile::tempdir().unwrap();
        let primary = crate::testing::repository(root.path());
        let task = root.path().join("task");
        std::fs::create_dir(&task).unwrap();
        let (changed, clean) = (task.join("api-worker"), task.join("api"));
        for (path, name) in [(&changed, "task-worker"), (&clean, "task")] {
            tsumugi_vcs::worktree::create_at(&primary, path, name, Some("main"))
                .await
                .unwrap();
        }
        commit(&changed, "work");

        let read = task_folder(&task, Vec::new()).await;
        assert_eq!(read.target, MobileReadinessTarget::TaskFolder);
        assert_eq!(read.head, None);
        // Sorted by path, ahead or not.
        assert_eq!(
            read.worktrees,
            [
                MobileTaskWorktree {
                    path: clean,
                    repository: primary.clone(),
                    repository_name: "api".into(),
                    branch: Some("task".into()),
                    ahead: Some(0),
                    unmerged: false,
                },
                MobileTaskWorktree {
                    path: changed.clone(),
                    repository: primary,
                    repository_name: "api".into(),
                    branch: Some("task-worker".into()),
                    ahead: Some(1),
                    unmerged: true,
                },
            ]
        );
        let tasks = check(&read, MobileCheckKind::TaskWorktrees);
        assert_eq!(tasks.text, "1 worktree unmerged");
        assert_eq!(tasks.tone, Some(MobileTone::Warning));
        assert_eq!(tasks.links, [MobileLink::TaskWorktree { path: changed }]);
        for kind in [MobileCheckKind::WorkingCopy, MobileCheckKind::Gate] {
            assert_eq!(check(&read, kind).source, MobileSource::NotApplicable);
        }
        assert_eq!((read.counts.blockers, read.counts.warnings), (0, 1));
    }

    fn pull_item(number: u64, head: &str, checks: Checks) -> Item {
        Item {
            number,
            url: format!("https://github.com/o/r/pull/{number}"),
            pull: Some(Pull {
                head: head.into(),
                checks,
                ..Pull::default()
            }),
            ..Item::default()
        }
    }

    fn failing() -> Checks {
        Checks {
            passed: 1,
            failed: 1,
            pending: 0,
            failing: vec!["test".into(), "lint".into()],
        }
    }

    #[test]
    fn the_pull_request_is_found_by_its_branch_and_a_failed_listing_is_unavailable() {
        let listing = Ok(vec![
            pull_item(3, "other", Checks::default()),
            pull_item(7, "topic", failing()),
        ]);
        assert!(matches!(found_pull(listing, "topic"), Found::Open(open) if open.number == 7));
        assert!(matches!(found_pull(Ok(Vec::new()), "topic"), Found::None));
        assert!(matches!(
            found_pull(Err("gh: not logged in".into()), "topic"),
            Found::Unread(reason) if reason == "gh: not logged in"
        ));
    }

    fn open_pull() -> OpenPull {
        OpenPull {
            number: 7,
            url: "https://github.com/o/r/pull/7".into(),
            checks: failing(),
        }
    }

    #[test]
    fn a_thread_tells_the_review_threads_and_the_addresses_of_the_failed_checks() {
        let check = |name: &str, outcome, link: &str| Check {
            name: name.into(),
            outcome,
            link: link.into(),
            ..Check::default()
        };
        let thread = Thread {
            checks: vec![
                check(
                    "test",
                    Outcome::Failed,
                    "https://github.com/o/r/actions/runs/1/job/2",
                ),
                check("lint", Outcome::Failed, ""),
                check("build", Outcome::Passed, "https://github.com/o/r/runs/3"),
            ],
            open_review_threads: Some(2),
            ..Thread::default()
        };
        let facts = with_thread(open_pull(), Ok(thread));
        assert_eq!(facts.threads, Reading::Read(2));
        assert_eq!(facts.links_unreadable, None);
        let report = readiness_report(ReadinessInput {
            github_checks: Reading::Read(match &facts.checks {
                Reading::Read(checks) => checks,
                _ => unreachable!(),
            }),
            github_threads: facts.threads.clone(),
            ..ReadinessInput::unread()
        });
        let links = Links {
            pull: Some(&facts),
            ..Links::default()
        };
        let checks = mobile_check(
            report
                .checks
                .iter()
                .find(|c| c.kind == CheckKind::GithubChecks)
                .unwrap(),
            &links,
        );
        assert_eq!(checks.tone, Some(MobileTone::Blocker));
        // The failed check without an address has none; one with an address
        // that did not fail is not offered.
        assert_eq!(
            checks.links,
            [
                MobileLink::PullRequest {
                    url: "https://github.com/o/r/pull/7".into()
                },
                MobileLink::CheckLog {
                    name: "test".into(),
                    url: "https://github.com/o/r/actions/runs/1/job/2".into()
                },
            ]
        );
        assert_eq!(checks.links_unreadable, None);
        let review = mobile_check(
            report
                .checks
                .iter()
                .find(|c| c.kind == CheckKind::GithubReview)
                .unwrap(),
            &links,
        );
        assert_eq!(review.text, "2 threads unresolved");
        assert_eq!(
            review.links,
            [MobileLink::ReviewThreads {
                url: "https://github.com/o/r/pull/7".into()
            }]
        );
    }

    #[test]
    fn a_thread_that_cannot_be_read_leaves_the_counted_checks_and_says_why_links_are_missing() {
        let facts = with_thread(open_pull(), Err("rate limited".into()));
        assert_eq!(facts.threads, Reading::Unavailable("rate limited".into()));
        assert_eq!(facts.links_unreadable.as_deref(), Some("rate limited"));
        assert!(matches!(facts.checks, Reading::Read(_)));
        let report = readiness_report(ReadinessInput {
            github_checks: Reading::Read(&failing()),
            github_threads: facts.threads.clone(),
            ..ReadinessInput::unread()
        });
        let links = Links {
            pull: Some(&facts),
            ..Links::default()
        };
        let mobile: Vec<_> = report
            .checks
            .iter()
            .map(|check| mobile_check(check, &links))
            .collect();
        let checks = mobile
            .iter()
            .find(|c| c.kind == MobileCheckKind::GithubChecks)
            .unwrap();
        assert_eq!(checks.tone, Some(MobileTone::Blocker));
        assert_eq!(checks.links_unreadable.as_deref(), Some("rate limited"));
        assert_eq!(
            checks.links.len(),
            1,
            "only the pull request's own page is known"
        );
        let review = mobile
            .iter()
            .find(|c| c.kind == MobileCheckKind::GithubReview)
            .unwrap();
        assert_eq!(
            review.source,
            MobileSource::Unavailable {
                reason: "rate limited".into()
            }
        );
        assert_eq!(review.tone, None);
    }

    #[test]
    fn a_failed_gate_with_a_terminal_says_its_log_is_on_the_desktop_and_links_nowhere() {
        let terminal = tsumugi_model::TerminalResourceId::new();
        let status = tsumugi_protocol::GateStatus::Failed {
            terminal: Some(terminal),
        };
        let report = readiness_report(ReadinessInput {
            gate: Reading::Read(&status),
            ..ReadinessInput::unread()
        });
        let gate = mobile_check(&report.checks[3], &Links::default());
        assert_eq!(gate.kind, MobileCheckKind::Gate);
        assert!(gate.log_on_desktop);
        assert!(gate.links.is_empty() && gate.links_unreadable.is_none());
        assert_eq!(gate.tone, Some(MobileTone::Blocker));
        let failed = tsumugi_protocol::GateStatus::Failed { terminal: None };
        let report = readiness_report(ReadinessInput {
            gate: Reading::Read(&failed),
            ..ReadinessInput::unread()
        });
        assert!(!mobile_check(&report.checks[3], &Links::default()).log_on_desktop);
    }
}
