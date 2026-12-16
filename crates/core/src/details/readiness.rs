//! The merge-readiness judgement, free of any window.
//!
//! The details panel's readiness component and the work host's answer to the
//! phone both judge the facts they read with [`readiness_report`], so that
//! the rows, texts, tones and summary agree and no threshold is written twice.

use tsumugi_model::repository::{Branch, Change, Compared};
use tsumugi_protocol::{
    GateRead, GateStatus, TaskOverlap, TaskOverlapLevel, TaskOverlapReason, UnmergedWorktree,
};

use super::panel::{CheckTone, ReadinessAction};

/// What a repository without a gate says of its gate check.
pub const NO_GATE: &str = "No gate is set for this repository";
/// What a branch without an open pull request says of the checks of one.
pub const NO_PULL_REQUEST: &str = "No open pull request";
/// What a worktree says of the checks of a task folder.
pub const NOT_A_TASK: &str = "Not a task folder";
/// What a path that is not a worktree says of the checks of one.
pub const NOT_A_WORKTREE: &str = "Not a worktree";

/// What a check is about, as no label is: the same on every client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckKind {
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

/// What could be read of a check's facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceState {
    /// Read: the check has a tone and counts.
    Read,
    /// The repository does not use it, as one with no gate.
    NotConfigured,
    /// It does not apply here, as a pull request check of a branch with no
    /// open pull request.
    NotApplicable,
    /// It could not be read, for this short reason.
    Unavailable(String),
}

/// One fact of the judgement, as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading<T> {
    Read(T),
    NotConfigured(&'static str),
    NotApplicable(&'static str),
    Unavailable(String),
}

impl<T> Reading<T> {
    pub fn unread() -> Self {
        Reading::Unavailable("Not read yet".into())
    }

    /// An unread fact where `read` is none.
    pub fn from_option(read: Option<T>) -> Self {
        read.map_or_else(Self::unread, Reading::Read)
    }

    fn value(&self) -> Option<&T> {
        match self {
            Reading::Read(value) => Some(value),
            _ => None,
        }
    }

    fn absent(&self) -> Option<(SourceState, String)> {
        match self {
            Reading::Read(_) => None,
            Reading::NotConfigured(text) => Some((SourceState::NotConfigured, (*text).into())),
            Reading::NotApplicable(text) => Some((SourceState::NotApplicable, (*text).into())),
            Reading::Unavailable(reason) => {
                Some((SourceState::Unavailable(reason.clone()), reason.clone()))
            }
        }
    }
}

/// What was read to judge a path's readiness: a fact that was not read says
/// why not, and is not a passed check.
pub struct ReadinessInput<'a> {
    pub files: Reading<&'a [Change]>,
    pub branch: Reading<&'a Branch>,
    pub gate: Reading<&'a GateStatus>,
    pub github_checks: Reading<&'a tsumugi_model::github::Checks>,
    pub local_comments: Reading<usize>,
    pub github_threads: Reading<usize>,
    pub task: Reading<&'a [UnmergedWorktree]>,
    pub overlaps: &'a [TaskOverlap],
}

impl ReadinessInput<'_> {
    /// Nothing read, the overlaps none.
    pub fn unread() -> Self {
        ReadinessInput {
            files: Reading::unread(),
            branch: Reading::unread(),
            gate: Reading::unread(),
            github_checks: Reading::unread(),
            local_comments: Reading::unread(),
            github_threads: Reading::unread(),
            task: Reading::unread(),
            overlaps: &[],
        }
    }
}

/// One check of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub kind: CheckKind,
    pub label: &'static str,
    pub text: String,
    /// None unless the check was read.
    pub tone: Option<CheckTone>,
    pub source: SourceState,
    pub action: Option<ReadinessAction>,
}

impl CheckReport {
    fn read(
        kind: CheckKind,
        label: &'static str,
        text: String,
        tone: CheckTone,
        action: Option<ReadinessAction>,
    ) -> Self {
        CheckReport {
            kind,
            label,
            text,
            tone: Some(tone),
            source: SourceState::Read,
            action,
        }
    }

    fn absent(kind: CheckKind, label: &'static str, (source, text): (SourceState, String)) -> Self {
        CheckReport {
            kind,
            label,
            text,
            tone: None,
            source,
            action: None,
        }
    }
}

/// The checks of a path in the order the window draws them, those that
/// could not be read among them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadinessReport {
    pub checks: Vec<CheckReport>,
}

impl ReadinessReport {
    fn count(&self, tone: CheckTone) -> usize {
        self.checks
            .iter()
            .filter(|check| check.tone == Some(tone))
            .count()
    }

    pub fn blockers(&self) -> usize {
        self.count(CheckTone::Blocker)
    }

    pub fn warnings(&self) -> usize {
        self.count(CheckTone::Warning)
    }

    /// The checks still running or waiting for a verdict: not ready, but
    /// nothing for the user to do.
    pub fn pending(&self) -> usize {
        self.count(CheckTone::Pending)
    }

    /// The tone and words of what the read checks come to; none when none
    /// was read.
    pub fn summary(&self) -> Option<(CheckTone, String)> {
        let read = self.checks.iter().any(|check| check.tone.is_some());
        summarize(read, self.blockers(), self.warnings(), self.pending())
    }
}

/// What a count of blockers, warnings and pending checks comes to. Only
/// pending checks left is pending, not a warning: they need no action.
pub(super) fn summarize(
    read: bool,
    blockers: usize,
    warnings: usize,
    pending: usize,
) -> Option<(CheckTone, String)> {
    if !read {
        return None;
    }
    let tone = if blockers > 0 {
        CheckTone::Blocker
    } else if warnings > 0 {
        CheckTone::Warning
    } else if pending > 0 {
        CheckTone::Pending
    } else {
        return Some((CheckTone::Okay, "Ready to merge".into()));
    };
    let words = [
        (blockers > 0).then(|| quantity(blockers, "blocker")),
        (warnings > 0).then(|| quantity(warnings, "warning")),
        (pending > 0).then(|| format!("{pending} pending")),
    ];
    Some((
        tone,
        words.into_iter().flatten().collect::<Vec<_>>().join(", "),
    ))
}

fn quantity(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn attention(n: usize) -> CheckTone {
    if n == 0 {
        CheckTone::Okay
    } else {
        CheckTone::Warning
    }
}

/// What a level of task overlap is called.
pub fn overlap_label(level: TaskOverlapLevel) -> &'static str {
    match level {
        TaskOverlapLevel::File => "Shared file",
        TaskOverlapLevel::Lines => "Shared lines",
    }
}

/// What a reason for a task overlap says.
pub fn overlap_reason(reason: TaskOverlapReason) -> &'static str {
    match reason {
        TaskOverlapReason::Path => "The changes include a file operation or a conflict",
        TaskOverlapReason::NoCommonBase => "A common starting point could not be verified",
        TaskOverlapReason::NoTextPatch => "A complete text comparison was unavailable",
        TaskOverlapReason::SeparateLines => "The changed lines are separate",
        TaskOverlapReason::TouchingLines => "The changed lines overlap or touch",
        TaskOverlapReason::Unread => "Previously shared. The current changes could not be read.",
    }
}

/// The gate's verdict if it is for `head`, the commit the other facts were
/// read at: a verdict recorded for another commit, or any while the head is
/// unknown, is never shown as the current one.
pub fn gate_reading<'a>(
    gate: Reading<&'a GateRead>,
    head: Option<&str>,
) -> Reading<&'a GateStatus> {
    match (gate, head) {
        (Reading::Read(gate), Some(head)) if gate.commit == head => Reading::Read(&gate.status),
        (Reading::Read(_), Some(_)) => {
            Reading::Unavailable("The gate's verdict is for another commit".into())
        }
        (Reading::Read(_), None) => {
            Reading::Unavailable("The gate's verdict cannot be matched to HEAD".into())
        }
        (Reading::NotConfigured(text), _) => Reading::NotConfigured(text),
        (Reading::NotApplicable(text), _) => Reading::NotApplicable(text),
        (Reading::Unavailable(reason), _) => Reading::Unavailable(reason),
    }
}

/// Judge what was read. The window draws the checks that were read; the
/// phone is told every check with what could be read of it.
pub fn readiness_report(input: ReadinessInput<'_>) -> ReadinessReport {
    use CheckKind::{
        Base, Conflicts, Gate, GithubChecks, GithubReview, LocalReview, Overlap, TaskWorktrees,
        WorkingCopy,
    };
    use CheckTone::{Blocker, Okay, Pending, Warning};
    use ReadinessAction as Action;

    let mut checks = Vec::new();
    for overlap in input.overlaps {
        checks.push(CheckReport::read(
            Overlap,
            overlap_label(overlap.level),
            format!("{}: {}", overlap.path, overlap_reason(overlap.reason)),
            Warning,
            None,
        ));
    }

    let conflicts = input
        .files
        .value()
        .map(|files| files.iter().filter(|file| file.is_conflicted()).count());
    match input.files.value() {
        Some(files) => {
            let untracked = files.iter().filter(|file| file.status == "??").count();
            let changed = files.len() - untracked - conflicts.unwrap_or_default();
            let (text, tone) = match (changed + untracked, conflicts) {
                (0, Some(0)) => ("Clean".into(), Okay),
                (0, _) => ("No other changes".into(), Okay),
                _ => (format!("{changed} changed, {untracked} untracked"), Warning),
            };
            checks.push(CheckReport::read(
                WorkingCopy,
                "Working copy",
                text,
                tone,
                Some(Action::Changes),
            ));
        }
        None => checks.push(CheckReport::absent(
            WorkingCopy,
            "Working copy",
            input.files.absent().expect("unread"),
        )),
    }

    let branch = input.branch.value().copied();
    let operation = branch.and_then(|branch| branch.operation);
    let conflict_row = match (operation, conflicts) {
        (Some(op), Some(n)) if n > 0 => Some((
            format!(
                "{} in progress, {}",
                op.name(),
                quantity(n, "conflicting file")
            ),
            Blocker,
        )),
        (Some(op), _) => Some((format!("{} in progress", op.name()), Blocker)),
        (_, Some(n)) if n > 0 => Some((quantity(n, "conflicting file"), Blocker)),
        (None, Some(0)) if branch.is_some() => Some(("None".into(), Okay)),
        _ => None,
    };
    checks.push(match conflict_row {
        Some((text, tone)) => {
            CheckReport::read(Conflicts, "Conflicts", text, tone, Some(Action::Changes))
        }
        // Without a row, the working copy or the branch was not read.
        None => CheckReport::absent(
            Conflicts,
            "Conflicts",
            input
                .files
                .absent()
                .or_else(|| input.branch.absent())
                .expect("a conflict row is missing only when a fact is"),
        ),
    });

    checks.push(match &input.branch {
        Reading::Read(branch) => match &branch.comparison.status {
            Compared::Ready => {
                let behind = branch.comparison.behind;
                CheckReport::read(
                    Base,
                    "Base",
                    format!("{} behind", quantity(behind, "commit")),
                    attention(behind),
                    Some(Action::Changes),
                )
            }
            Compared::NoBase(_) => CheckReport::absent(
                Base,
                "Base",
                (SourceState::NotApplicable, "No base branch".into()),
            ),
            Compared::Unborn => CheckReport::absent(
                Base,
                "Base",
                (
                    SourceState::NotApplicable,
                    "No commit on the branch yet".into(),
                ),
            ),
            Compared::Unrelated(reason) | Compared::Failed(reason) => CheckReport::absent(
                Base,
                "Base",
                (SourceState::Unavailable(reason.clone()), reason.clone()),
            ),
        },
        other => CheckReport::absent(Base, "Base", other.absent().expect("unread")),
    });

    checks.push(match &input.gate {
        Reading::Read(gate) => {
            let (text, tone, action) = match gate {
                GateStatus::NeverRun => ("Never run on HEAD", Warning, None),
                GateStatus::Queued => ("Queued", Pending, None),
                GateStatus::Running => ("Running", Pending, None),
                GateStatus::Passed => ("Passed", Okay, None),
                GateStatus::Failed { terminal } => ("Failed", Blocker, terminal.map(Action::Gate)),
            };
            CheckReport::read(Gate, "Gate", text.into(), tone, action)
        }
        other => CheckReport::absent(Gate, "Gate", other.absent().expect("unread")),
    });

    checks.push(match &input.github_checks {
        Reading::Read(checks) => match checks.standing() {
            Some(standing) => {
                use tsumugi_model::github::Standing;
                let (text, tone) = match standing {
                    Standing::Failed => (format!("{} failed", checks.failed), Blocker),
                    Standing::Pending => (format!("{} pending", checks.pending), Pending),
                    Standing::Passed => (format!("{} passed", checks.passed), Okay),
                };
                CheckReport::read(
                    GithubChecks,
                    "GitHub checks",
                    text,
                    tone,
                    Some(Action::GithubChecks(checks.failing.clone())),
                )
            }
            None => CheckReport::absent(
                GithubChecks,
                "GitHub checks",
                (SourceState::NotApplicable, "No checks reported".into()),
            ),
        },
        other => CheckReport::absent(
            GithubChecks,
            "GitHub checks",
            other.absent().expect("unread"),
        ),
    });

    checks.push(match &input.local_comments {
        Reading::Read(n) => CheckReport::read(
            LocalReview,
            "Local review",
            format!("{} open", quantity(*n, "comment")),
            attention(*n),
            Some(Action::LocalReview),
        ),
        other => CheckReport::absent(LocalReview, "Local review", other.absent().expect("unread")),
    });

    checks.push(match &input.github_threads {
        Reading::Read(n) => CheckReport::read(
            GithubReview,
            "GitHub review",
            format!("{} unresolved", quantity(*n, "thread")),
            attention(*n),
            Some(Action::GithubReview),
        ),
        other => CheckReport::absent(
            GithubReview,
            "GitHub review",
            other.absent().expect("unread"),
        ),
    });

    checks.push(match &input.task {
        Reading::Read([]) => CheckReport::read(
            TaskWorktrees,
            "Task worktrees",
            "None unmerged".into(),
            Okay,
            None,
        ),
        Reading::Read(worktrees) => CheckReport::read(
            TaskWorktrees,
            "Task worktrees",
            format!("{} unmerged", quantity(worktrees.len(), "worktree")),
            Warning,
            worktrees
                .iter()
                .min_by_key(|worktree| &worktree.path)
                .map(|worktree| Action::Cleanup(worktree.repository.clone())),
        ),
        other => CheckReport::absent(
            TaskWorktrees,
            "Task worktrees",
            other.absent().expect("unread"),
        ),
    });
    ReadinessReport { checks }
}
