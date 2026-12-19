//! The worktree's merge checks and the places that show each check in full.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dioxus::prelude::*;
use tsumugi_core::content::Tab;
use tsumugi_core::details::{
    CheckTone, Component, ReadinessAction, branch_pull, is_task_folder, readiness,
};
use tsumugi_core::msg::Msg;
use tsumugi_model::EnvironmentId;
use tsumugi_model::github::{Listing, Outcome, Thread};
use tsumugi_model::repository::{Rev, Spot};
use tsumugi_protocol::{
    Answer, Ask, ReadinessRead, TaskOverlap, TaskOverlapLevel, TaskOverlapSide,
};

use crate::bridge::AppCtx;
use crate::icons::{Icon, IconView};

#[component]
pub(super) fn ReadinessView() -> Element {
    let app = use_context::<AppCtx>();
    let details = app.details.read();
    let Some(worktree) = details
        .shown
        .worktree
        .clone()
        .filter(|_| details.shown.open)
    else {
        return rsx! {};
    };
    let environment = details.shown.environment.clone();
    let hosts = app.hosts.read();
    let work = hosts.work(&environment);
    let repository = tsumugi_core::tree::listed(work)
        .workspace_of(&worktree)
        .is_some_and(|workspace| workspace.git);
    if repository || is_task_folder(work, &worktree) {
        rsx! {
            PathReadiness {
                key: "{environment:?}-{worktree.display()}",
                environment, worktree
            }
        }
    } else {
        rsx! {}
    }
}

#[component]
fn PathReadiness(environment: EnvironmentId, worktree: PathBuf) -> Element {
    let app = use_context::<AppCtx>();
    let mut read = use_signal(|| None::<ReadinessRead>);
    use_future({
        let environment = environment.clone();
        let worktree = worktree.clone();
        move || {
            let environment = environment.clone();
            let worktree = worktree.clone();
            async move {
                let mut polling = Polling::default();
                loop {
                    let ask = Ask::Readiness {
                        worktree: worktree.clone(),
                    };
                    let answer = app.ask_in(&environment, ask).await;
                    if polling.settle(answer) {
                        read.set(polling.shown.clone());
                    }
                    tokio::time::sleep(polling.wait).await;
                }
            }
        }
    });
    let ready = read.read();
    let Some(read) = ready.as_ref() else {
        return rsx! {};
    };
    let details = app.details.read();
    let hosts = app.hosts.read();
    let pull = branch_pull(&details, hosts.work(&environment));
    if let Some((root, number)) = pull {
        rsx! {
            PullReadiness { key: "{root.display()}-{number}", environment, worktree, read: read.clone(), root, number }
        }
    } else {
        draw(app, &environment, &worktree, read, None)
    }
}

/// The first wait between two reads of the checks, and the longest one.
const FIRST_WAIT: Duration = Duration::from_secs(3);
const LONGEST_WAIT: Duration = Duration::from_secs(12);

/// What the checks last read were, and how long to wait before reading them
/// again.
#[derive(Debug)]
struct Polling {
    shown: Option<ReadinessRead>,
    wait: Duration,
    failed: bool,
}

impl Default for Polling {
    fn default() -> Self {
        Self {
            shown: None,
            wait: FIRST_WAIT,
            failed: false,
        }
    }
}

impl Polling {
    /// Takes an answer; whether what is shown changed. A failed read leaves
    /// it as it was: a host failing for a moment must not blank checks that
    /// were showing.
    fn settle(&mut self, answer: Answer) -> bool {
        let Answer::Readiness(next) = answer else {
            self.failed = true;
            self.wait = FIRST_WAIT;
            return false;
        };
        let changed = self.shown.as_ref() != Some(&next);
        if changed || self.failed {
            self.wait = FIRST_WAIT;
        } else {
            self.wait = (self.wait * 2).min(LONGEST_WAIT);
        }
        self.failed = false;
        if changed {
            self.shown = Some(next);
        }
        changed
    }
}

#[component]
fn PullReadiness(
    environment: EnvironmentId,
    worktree: PathBuf,
    read: ReadinessRead,
    root: PathBuf,
    number: u64,
) -> Element {
    let app = use_context::<AppCtx>();
    let thread =
        super::github::use_thread(environment.clone(), root.clone(), Listing::Pulls, number);
    let thread = thread.read();
    let pull = Pull {
        root: &root,
        number,
        thread: thread.as_ref().and_then(|thread| thread.as_ref().ok()),
    };
    draw(app, &environment, &worktree, &read, Some(pull))
}

struct Pull<'a> {
    root: &'a Path,
    number: u64,
    thread: Option<&'a Thread>,
}

fn draw(
    app: AppCtx,
    environment: &EnvironmentId,
    worktree: &Path,
    read: &ReadinessRead,
    pull: Option<Pull<'_>>,
) -> Element {
    let details = app.details.read();
    let hosts = app.hosts.read();
    let readings = app.readings.read();
    let work = hosts.joined(environment, &readings);
    let threads = pull.as_ref().and_then(|p| p.thread?.open_review_threads);
    let report = readiness(&details, work, read, threads);
    let Some((summary_tone, summary)) = report.summary_with_warnings(read.task_overlaps.len())
    else {
        return rsx! {};
    };
    let github_checks = pull.as_ref().and_then(|p| {
        let page = tsumugi_core::tree::github_page(
            hosts.work(environment),
            p.root,
            Listing::Pulls,
            p.number,
        )?;
        Some(format!("{}/checks", page.trim_end_matches('/')))
    });
    let open_diff = |rev| Msg::OpenDiff {
        environment: environment.clone(),
        worktree: worktree.to_path_buf(),
        spot: Spot::Files(rev),
        neovim: false,
        line: None,
    };
    let open_tab = |thing| Msg::Show {
        thing,
        place: None,
        how: None,
    };
    let check_page = || {
        github_checks.as_ref().map(|url| Msg::OpenLink {
            environment: environment.clone(),
            url: url.clone(),
            modifier: false,
        })
    };
    rsx! {
        div { class: "details-block readiness", "aria-label": "Readiness",
            div { class: "readiness-summary",
                {glyph(summary_tone)}
                strong { "{summary}" }
            }
            for overlap in &read.task_overlaps {
                {
                    let [a, b] = &overlap.sides;
                    rsx! {
                        OverlapWarning {
                            key: "{a.worktree.display()}-{b.worktree.display()}-{overlap.path}",
                            environment: environment.clone(),
                            overlap: overlap.clone(),
                        }
                    }
                }
            }
            for row in report.rows {
                {
                    let children = rsx! {
                        {glyph(row.tone)}
                        span { class: "readiness-label", "{row.label}" }
                        span { class: "readiness-value", "{row.text}" }
                    };
                    let mut failing = Vec::new();
                    let action = match row.action {
                        Some(ReadinessAction::Changes) => Some(Msg::DetailsShowComponent(Component::Changes)),
                        Some(ReadinessAction::Gate(resource)) => {
                            tsumugi_core::tree::terminals(hosts.work(environment)).iter()
                                .find(|terminal| terminal.resource_id == resource)
                                .map(|terminal| open_tab(Tab::Terminal(environment.clone(), terminal.id)))
                        }
                        Some(ReadinessAction::GithubChecks(names)) => {
                            failing = names;
                            check_page()
                        }
                        Some(ReadinessAction::LocalReview) => {
                            let rev = read.local_review.as_ref().and_then(|review| review.first.clone());
                            Some(open_diff(rev.unwrap_or(Rev::WorkingCopy)))
                        }
                        Some(ReadinessAction::GithubReview) => {
                            tsumugi_core::details::branch(&details, work)
                                .and_then(|branch| branch.comparison.merge_base)
                                .map(|base| open_diff(Rev::Base(base)))
                                .or_else(|| pull.as_ref().map(|p| Msg::OpenRow {
                                    item: tsumugi_core::tree::nav::Item::GitHubItem(
                                        environment.clone(), p.root.to_path_buf(), Listing::Pulls, p.number,
                                    ),
                                    how: None,
                                    take_keys: true,
                                }))
                        }
                        Some(ReadinessAction::Cleanup(path)) =>
                            Some(Msg::OpenWorktreeCleanup { environment: environment.clone(), path }),
                        None => None,
                    };
                    rsx! {
                        div { key: "{row.label}",
                            if let Some(message) = action {
                                button { class: "readiness-row", r#type: "button",
                                    onmousedown: move |event| event.stop_propagation(),
                                    onclick: move |_| app.dispatch(message.clone()),
                                    {children}
                                }
                            } else {
                                div { class: "readiness-row", {children} }
                            }
                            for (index, name) in failing.into_iter().enumerate() {
                                {
                                    let show = pull.as_ref().and_then(|p| {
                                        let check = p.thread?.checks.iter()
                                            .find(|c| c.name == name && c.outcome == Outcome::Failed)?;
                                        Tab::check_log(environment.clone(), p.root.to_path_buf(), p.number, check)
                                            .map(open_tab)
                                    }).or_else(check_page);
                                    rsx! {
                                        if let Some(message) = show {
                                            button { key: "{index}-{name}",
                                                class: "readiness-check github-check-failed github-check-link",
                                                r#type: "button", title: "Read the check's log",
                                                onmousedown: move |event| event.stop_propagation(),
                                                onclick: move |_| app.dispatch(message.clone()),
                                                "{name}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn OverlapWarning(environment: EnvironmentId, overlap: TaskOverlap) -> Element {
    let app = use_context::<AppCtx>();
    let level = tsumugi_core::details::overlap_label(overlap.level);
    let class = match overlap.level {
        TaskOverlapLevel::File => "",
        TaskOverlapLevel::Lines => "readiness-overlap-lines",
    };
    let reason = tsumugi_core::details::overlap_reason(overlap.reason);
    rsx! {
        div { class: "readiness-overlap {class}",
            div { class: "readiness-row",
                {glyph(CheckTone::Warning)}
                span { class: "readiness-label", "{level}" }
                strong { class: "readiness-value", "{overlap.path}" }
            }
            div { class: "readiness-overlap-actions",
                span { "{reason}" }
                for side in &overlap.sides {
                    {
                        let message = overlap_diff(&environment, side);
                        rsx! {
                            button {
                                class: "github-check-link",
                                r#type: "button",
                                title: "Open task #{side.number}'s diff in {side.worktree.display()}",
                                onmousedown: move |event| event.stop_propagation(),
                                onclick: move |_| app.dispatch(message.clone()),
                                "#{side.number}"
                            }
                        }
                    }
                }
            }
        }
    }
}

fn overlap_diff(environment: &EnvironmentId, side: &TaskOverlapSide) -> Msg {
    Msg::OpenDiff {
        environment: environment.clone(),
        worktree: side.worktree.clone(),
        spot: Spot::Lines(side.rev.clone(), side.change.clone()),
        neovim: false,
        line: None,
    }
}

fn glyph(tone: CheckTone) -> Element {
    let icon = match tone {
        CheckTone::Blocker => Icon::X,
        CheckTone::Warning => Icon::AlertTriangle,
        CheckTone::Pending => Icon::Loader,
        CheckTone::Okay => Icon::Check,
    };
    let tone = tsumugi_core::tone::readiness(tone).class();
    rsx! { span { class: "state-glyph {tone}", "aria-hidden": "true", IconView { icon, size: 14 } } }
}

#[cfg(test)]
#[test]
fn task_overlap_links_target_each_sides_worktree_and_changed_path() {
    use tsumugi_model::repository::Change;
    let environment = EnvironmentId::new("host");
    for (number, worktree, base, status) in [
        (1, "/first/worker", "left", "D"),
        (2, "/second/repo", "right", "??"),
    ] {
        let change = Change {
            path: "file[1]".into(),
            status: status.into(),
            from: None,
        };
        let side = TaskOverlapSide {
            number,
            worktree: worktree.into(),
            rev: Rev::Base(base.into()),
            change: change.clone(),
        };
        let Msg::OpenDiff {
            environment: target,
            worktree: path,
            spot,
            ..
        } = overlap_diff(&environment, &side)
        else {
            panic!("expected a diff")
        };
        assert_eq!(target, environment);
        assert_eq!(path, PathBuf::from(worktree));
        assert_eq!(spot, Spot::Lines(Rev::Base(base.into()), change));
    }
}

#[cfg(test)]
mod polling_tests {
    use super::*;

    fn read(open: usize) -> Answer {
        Answer::Readiness(ReadinessRead {
            local_review: Some(tsumugi_protocol::LocalReview { open, first: None }),
            ..ReadinessRead::default()
        })
    }

    fn refused() -> Answer {
        Answer::Failed {
            text: "host unreachable".into(),
        }
    }

    fn seconds(polling: &Polling) -> u64 {
        polling.wait.as_secs()
    }

    #[test]
    fn a_failed_read_keeps_the_checks_last_read() {
        let mut polling = Polling::default();
        assert!(polling.settle(read(2)));
        let shown = polling.shown.clone();
        assert!(!polling.settle(refused()));
        assert_eq!(polling.shown, shown);
        assert!(shown.is_some());
    }

    #[test]
    fn a_failed_read_before_any_read_draws_nothing() {
        let mut polling = Polling::default();
        assert!(!polling.settle(refused()));
        assert_eq!(polling.shown, None);
        assert!(polling.settle(read(0)));
        assert!(polling.shown.is_some());
    }

    #[test]
    fn reads_that_find_the_checks_unchanged_wait_longer_up_to_a_limit() {
        let mut polling = Polling::default();
        assert_eq!(seconds(&polling), 3);
        assert!(polling.settle(read(1)));
        assert_eq!(seconds(&polling), 3);
        let mut waits = Vec::new();
        for _ in 0..5 {
            assert!(!polling.settle(read(1)));
            waits.push(seconds(&polling));
        }
        assert_eq!(waits, [6, 12, 12, 12, 12]);
    }

    #[test]
    fn a_change_or_a_read_after_a_failure_brings_back_the_first_wait() {
        let mut polling = Polling::default();
        polling.settle(read(1));
        polling.settle(read(1));
        polling.settle(read(1));
        assert_eq!(seconds(&polling), 12);
        assert!(polling.settle(read(2)));
        assert_eq!(seconds(&polling), 3);
        polling.settle(read(2));
        assert_eq!(seconds(&polling), 6);
        polling.settle(refused());
        assert_eq!(seconds(&polling), 3);
        assert!(!polling.settle(read(2)));
        assert_eq!(seconds(&polling), 3);
        polling.settle(read(2));
        assert_eq!(seconds(&polling), 6);
    }
}
