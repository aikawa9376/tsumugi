//! Merge readiness for the Android app: the checks the window's readiness
//! component judges, with what the work host could read of each, told for a
//! worktree or a task folder without a window.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::repository::Rev;

use crate::TaskOverlap;

/// What a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileReadinessTarget {
    Worktree,
    TaskFolder,
}

/// How a check stands, as the window colours it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileTone {
    Blocker,
    Warning,
    Okay,
}

/// What a check is about, the same on every client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileCheckKind {
    WorkingCopy,
    Conflicts,
    Base,
    Gate,
    GithubChecks,
    LocalReview,
    GithubReview,
    TaskWorktrees,
    Overlap,
}

/// What the work host could read of a check's facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileSource {
    /// Read: the check has a tone and counts.
    Read,
    /// The repository does not use it, as one with no gate.
    NotConfigured,
    /// It does not apply, as a pull request check of a branch with no open
    /// pull request.
    NotApplicable,
    /// It could not be read, for this short reason.
    Unavailable { reason: String },
}

/// Where a check can be opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileLink {
    /// The open pull request of the branch.
    PullRequest { url: String },
    /// A failed GitHub check's details or log, as the cache holds its address.
    CheckLog { name: String, url: String },
    /// The pull request whose unresolved review threads are counted.
    ReviewThreads { url: String },
    /// The change of the local review to open in the phone's Review: the
    /// first with an open comment, the working copy when none is named.
    LocalReview { rev: Option<Rev> },
    /// A worktree of the task, whose readiness is asked for by its path.
    TaskWorktree { path: PathBuf },
}

/// One check of the window's readiness component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileCheck {
    pub kind: MobileCheckKind,
    pub label: String,
    pub text: String,
    /// None unless the check was read: a check that was not is not a passed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<MobileTone>,
    pub source: MobileSource,
    /// The check is still running or queued, and `tone` is `Warning` so that
    /// an app that does not know this field still reads it as not ready. An
    /// app that does draws it as work in progress, not as a warning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<MobileLink>,
    /// Why the addresses of this check could not be read, when they could
    /// not: `links` may then lack some. Without it and without links, there
    /// is none to give.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links_unreadable: Option<String>,
    /// The run's output is kept in a terminal of the desktop, where the
    /// phone cannot read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub log_on_desktop: bool,
}

/// What the read checks come to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileSummary {
    pub tone: MobileTone,
    /// Only pending checks stand between the path and ready: `tone` is
    /// `Warning` for an app that does not know this field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileCounts {
    pub blockers: usize,
    /// The warnings and the pending checks together, as every app has counted
    /// what keeps a path from being ready.
    pub warnings: usize,
}

/// A worktree of a task, whether or not it has commits to merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileTaskWorktree {
    pub path: PathBuf,
    pub repository: PathBuf,
    pub repository_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Commits ahead of its base; none when it could not be compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<usize>,
    pub unmerged: bool,
}

/// The readiness of a path, judged for the commit it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileReadiness {
    pub path: PathBuf,
    pub target: MobileReadinessTarget,
    /// The commit the checks were judged for; none when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// When the work host read, in milliseconds since the Unix epoch.
    pub read_at_ms: u64,
    pub counts: MobileCounts,
    /// None while no check was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<MobileSummary>,
    pub checks: Vec<MobileCheck>,
    /// Of a task folder, each worktree the task manages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktrees: Vec<MobileTaskWorktree>,
    /// Of a task folder, the changes it shares with other active tasks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlaps: Vec<TaskOverlap>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Ask, TaskOverlapLevel, TaskOverlapReason, TaskOverlapSide};
    use tsumugi_model::repository::Change;

    fn check(kind: MobileCheckKind, source: MobileSource) -> MobileCheck {
        MobileCheck {
            kind,
            label: "label".into(),
            text: "text".into(),
            tone: None,
            source,
            pending: false,
            links: Vec::new(),
            links_unreadable: None,
            log_on_desktop: false,
        }
    }

    fn sample() -> MobileReadiness {
        let side = |number| TaskOverlapSide {
            number,
            worktree: "/t/api".into(),
            rev: Rev::WorkingCopy,
            change: Change {
                status: " M".into(),
                path: "src/lib.rs".into(),
                from: None,
            },
        };
        MobileReadiness {
            path: "/t".into(),
            target: MobileReadinessTarget::TaskFolder,
            head: Some("abc".into()),
            read_at_ms: 1_700_000_000_000,
            counts: MobileCounts {
                blockers: 1,
                warnings: 2,
            },
            summary: Some(MobileSummary {
                tone: MobileTone::Blocker,
                pending: false,
                text: "1 blocker, 2 warnings".into(),
            }),
            checks: vec![
                MobileCheck {
                    tone: Some(MobileTone::Blocker),
                    links: vec![
                        MobileLink::PullRequest {
                            url: "https://github.com/o/r/pull/1".into(),
                        },
                        MobileLink::CheckLog {
                            name: "test".into(),
                            url: "https://github.com/o/r/actions/runs/1/job/2".into(),
                        },
                        MobileLink::ReviewThreads {
                            url: "https://github.com/o/r/pull/1".into(),
                        },
                        MobileLink::LocalReview {
                            rev: Some(Rev::Commit("abc".into())),
                        },
                        MobileLink::LocalReview { rev: None },
                        MobileLink::TaskWorktree {
                            path: "/t/api".into(),
                        },
                    ],
                    links_unreadable: Some("gh is not logged in".into()),
                    log_on_desktop: true,
                    ..check(MobileCheckKind::Gate, MobileSource::Read)
                },
                check(MobileCheckKind::WorkingCopy, MobileSource::NotConfigured),
                check(MobileCheckKind::GithubChecks, MobileSource::NotApplicable),
                check(
                    MobileCheckKind::GithubReview,
                    MobileSource::Unavailable {
                        reason: "offline".into(),
                    },
                ),
                check(MobileCheckKind::Conflicts, MobileSource::Read),
                check(MobileCheckKind::Base, MobileSource::Read),
                check(MobileCheckKind::LocalReview, MobileSource::Read),
                check(MobileCheckKind::TaskWorktrees, MobileSource::Read),
                check(MobileCheckKind::Overlap, MobileSource::Read),
            ],
            worktrees: vec![MobileTaskWorktree {
                path: "/t/api".into(),
                repository: "/repo/api".into(),
                repository_name: "api".into(),
                branch: Some("task".into()),
                ahead: Some(2),
                unmerged: true,
            }],
            overlaps: vec![TaskOverlap {
                path: "src/lib.rs".into(),
                level: TaskOverlapLevel::Lines,
                reason: TaskOverlapReason::TouchingLines,
                sides: [side(1), side(2)],
            }],
        }
    }

    #[test]
    fn a_check_and_a_summary_tell_pending_only_when_it_is_and_old_payloads_read_as_not() {
        let pending = MobileCheck {
            tone: Some(MobileTone::Warning),
            pending: true,
            ..check(MobileCheckKind::Gate, MobileSource::Read)
        };
        let wire = serde_json::to_value(&pending).unwrap();
        assert_eq!(wire["pending"], true);
        assert_eq!(wire["tone"], "warning");
        assert_eq!(
            serde_json::from_value::<MobileCheck>(wire).unwrap(),
            pending
        );

        let settled = check(MobileCheckKind::Gate, MobileSource::Read);
        let wire = serde_json::to_value(&settled).unwrap();
        assert!(wire.get("pending").is_none());
        assert!(!serde_json::from_value::<MobileCheck>(wire).unwrap().pending);

        let old = serde_json::json!({
            "kind": "gate", "label": "Gate", "text": "Running",
            "tone": "warning", "source": "read",
        });
        assert!(!serde_json::from_value::<MobileCheck>(old).unwrap().pending);

        let summary = MobileSummary {
            tone: MobileTone::Warning,
            pending: true,
            text: "1 pending".into(),
        };
        let wire = serde_json::to_value(&summary).unwrap();
        assert_eq!(
            serde_json::from_value::<MobileSummary>(wire).unwrap(),
            summary
        );
        let old = serde_json::json!({"tone": "warning", "text": "1 warning"});
        assert!(
            !serde_json::from_value::<MobileSummary>(old)
                .unwrap()
                .pending
        );
    }

    #[test]
    fn the_ask_and_the_answer_round_trip_and_the_ask_does_not_mutate() {
        let ask = Ask::ReadMobileReadiness {
            path: "/repo/topic".into(),
        };
        assert!(!ask.mutates());
        assert_eq!(crate::decode::<Ask>(&crate::encode(&ask)).unwrap(), ask);
        let answer = Answer::MobileReadiness(Box::new(sample()));
        assert_eq!(
            crate::decode::<Answer>(&crate::encode(&answer)).unwrap(),
            answer
        );
    }

    #[test]
    fn every_kind_tone_source_target_and_link_round_trips_and_no_tag_collides_with_a_field() {
        let kinds = [
            MobileCheckKind::WorkingCopy,
            MobileCheckKind::Conflicts,
            MobileCheckKind::Base,
            MobileCheckKind::Gate,
            MobileCheckKind::GithubChecks,
            MobileCheckKind::LocalReview,
            MobileCheckKind::GithubReview,
            MobileCheckKind::TaskWorktrees,
            MobileCheckKind::Overlap,
        ];
        let sources = [
            MobileSource::Read,
            MobileSource::NotConfigured,
            MobileSource::NotApplicable,
            MobileSource::Unavailable {
                reason: "why".into(),
            },
        ];
        let mut readiness = sample();
        readiness.checks.clear();
        for (index, kind) in kinds.into_iter().enumerate() {
            for source in sources.clone() {
                let mut one = check(kind, source);
                one.tone = [
                    None,
                    Some(MobileTone::Blocker),
                    Some(MobileTone::Warning),
                    Some(MobileTone::Okay),
                ][index % 4];
                readiness.checks.push(one);
            }
        }
        for target in [
            MobileReadinessTarget::Worktree,
            MobileReadinessTarget::TaskFolder,
        ] {
            readiness.target = target;
            let answer = Answer::MobileReadiness(Box::new(readiness.clone()));
            let wire = crate::encode(&answer);
            assert_eq!(crate::decode::<Answer>(&wire).unwrap(), answer, "{wire}");
            // The answer is tagged `type`; none of its own fields is.
            let value: serde_json::Value = serde_json::from_str(wire.trim()).unwrap();
            assert_eq!(value["type"], "mobile_readiness");
            assert_eq!(value["target"], serde_json::json!(target));
            assert!(value["checks"][0].get("type").is_none());
        }
        let wire = serde_json::to_value(sample()).unwrap();
        assert!(wire["checks"][0]["tone"] == "blocker");
        assert!(wire["checks"][1].get("tone").is_none());
    }

    #[test]
    fn a_reading_without_optional_fields_reads_back_with_the_defaults() {
        let wire = serde_json::json!({
            "path": "/r",
            "target": "worktree",
            "read_at_ms": 5,
            "counts": {"blockers": 0, "warnings": 0},
            "checks": [{"kind": "gate", "label": "Gate", "text": "x", "source": "not_configured"}],
        });
        let read: MobileReadiness = serde_json::from_value(wire).unwrap();
        assert_eq!(read.head, None);
        assert_eq!(read.summary, None);
        assert!(read.worktrees.is_empty() && read.overlaps.is_empty());
        let check = &read.checks[0];
        assert_eq!(check.tone, None);
        assert!(
            check.links.is_empty() && check.links_unreadable.is_none() && !check.log_on_desktop
        );
    }
}
