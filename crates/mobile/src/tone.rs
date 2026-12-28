//! The tone and the words every state of the phone is drawn in. The rule is
//! the desktop's, from [`tsumugi_core::tone`] and [`tsumugi_core::standing`]
//! (see "State tones" in `docs/spec/sessions.md`); the app only maps a tone to
//! a colour and shows the words as they are given, so a verdict is made once,
//! here, and never in Kotlin.

use tsumugi_core::standing::{self, Tone};
use tsumugi_core::tone;
use tsumugi_model::State;
use tsumugi_model::github::PullStage;
use tsumugi_model::timeline::rollup::Standing;

use crate::issues::{IssueCounts, SessionCounts};
use crate::rollup::RollupSummary;

/// What the colour of a mark says: the six tones of the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MobileStatusTone {
    /// Starts, works, is queued or in the background; a pull request open.
    Working,
    /// Asks something of the user, or work is left unmerged.
    Attention,
    /// An issue or a task done, a check passed, a pull request approved or
    /// merged. A session whose turn ended with a report is never done.
    Done,
    /// Nothing to say, asleep or not started.
    Idle,
    /// Failed, exited, blocked or changes requested.
    Error,
    /// Given up: an issue closed or cancelled, a pull request closed.
    Dropped,
}

impl From<Tone> for MobileStatusTone {
    fn from(tone: Tone) -> Self {
        match tone {
            Tone::Working => Self::Working,
            Tone::Attention => Self::Attention,
            Tone::Done => Self::Done,
            Tone::Idle => Self::Idle,
            Tone::Error => Self::Error,
            Tone::Dropped => Self::Dropped,
        }
    }
}

/// One row of a tally: how many stand in a state, with the word and tone of
/// that state. The row reads as `<label> <count>`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusCount {
    pub label: String,
    pub count: u32,
    pub tone: MobileStatusTone,
}

/// `word` with its first letter in upper case: how a state is worded in a
/// badge or a row.
pub(crate) fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// A pull request's stage as every row and event words it.
pub(crate) fn pull_stage_word(stage: PullStage) -> &'static str {
    match stage {
        PullStage::Open => "Open",
        PullStage::Draft => "Draft",
        PullStage::ReviewRequested => "Review requested",
        PullStage::ChangesRequested => "Changes requested",
        PullStage::Approved => "Approved",
        PullStage::Merged => "Merged",
        PullStage::Closed => "Closed",
    }
}

/// How a session's state stands, in the word and tone of its row. A turn that
/// ended with a report is idle, not done, and a leader waiting for its workers
/// is idle.
pub(crate) fn session_state(state: &State) -> (&'static str, MobileStatusTone) {
    match state {
        State::Done => ("idle", MobileStatusTone::Idle),
        State::Background => (tone::IN_BACKGROUND, MobileStatusTone::Working),
        other => {
            let standing = standing::of_state(other);
            (standing.word, standing.tone.into())
        }
    }
}

/// How a rollup's standing is worded in a card or a tally.
pub(crate) fn rollup_word(standing: Standing) -> String {
    capitalized(standing.word())
}

fn rows(rows: impl IntoIterator<Item = (&'static str, u32, Tone)>) -> Vec<StatusCount> {
    rows.into_iter()
        .filter(|(_, count, _)| *count > 0)
        .map(|(label, count, tone)| StatusCount {
            label: label.into(),
            count,
            tone: tone.into(),
        })
        .collect()
}

/// The rows of the Overview's session counts, in the order they read, with
/// what is zero left out. A session that exited counts as failed, and a
/// hibernated one as asleep.
#[uniffi::export]
pub fn session_count_rows(counts: SessionCounts) -> Vec<StatusCount> {
    rows([
        ("Waiting on you", counts.waiting, Tone::Attention),
        ("Working", counts.working + counts.starting, Tone::Working),
        ("In background", counts.background, Tone::Working),
        ("Failed", counts.failed, Tone::Error),
        ("Idle", counts.idle, Tone::Idle),
        ("Asleep", counts.resting, Tone::Idle),
    ])
}

/// The rows of the counts of issues or tasks, in the order they read, with
/// what is zero left out.
#[uniffi::export]
pub fn issue_count_rows(counts: IssueCounts) -> Vec<StatusCount> {
    use tsumugi_model::LocalIssueState::*;
    rows([
        ("Running", counts.running, tone::local_issue_state(Running)),
        ("Waiting", counts.waiting, tone::local_issue_state(Waiting)),
        ("Idle", counts.idle, Tone::Idle),
        ("Queued", counts.queued, tone::local_issue_state(Queued)),
        ("Failed", counts.failed, tone::local_issue_state(Failed)),
        ("Open", counts.open, tone::local_issue_state(Open)),
        ("Done", counts.done, tone::local_issue_state(Done)),
        ("Closed", counts.closed, tone::local_issue_state(Closed)),
    ])
}

#[derive(Default, uniffi::Record)]
pub struct CatchUpCounts {
    pub questions: u32,
    pub failed_tasks: u32,
    pub failed_sessions: u32,
    pub failed_checks: u32,
    pub completed: u32,
    pub pulls_ready: u32,
    pub reports: u32,
    pub previous_replies: u32,
    pub new_tasks: u32,
    pub lessons: u32,
    pub new_issues: u32,
}

#[uniffi::export]
pub fn catch_up_count_rows(counts: CatchUpCounts) -> Vec<StatusCount> {
    rows([
        ("Questions", counts.questions, Tone::Attention),
        ("Failed tasks", counts.failed_tasks, Tone::Error),
        ("Failed sessions", counts.failed_sessions, Tone::Error),
        ("Failed checks", counts.failed_checks, Tone::Error),
        ("Completed", counts.completed, Tone::Done),
        ("Pulls ready", counts.pulls_ready, Tone::Done),
        ("Reports", counts.reports, Tone::Working),
        ("Previous replies", counts.previous_replies, Tone::Idle),
        ("New tasks", counts.new_tasks, Tone::Working),
        ("Lessons", counts.lessons, Tone::Idle),
        ("New issues", counts.new_issues, Tone::Idle),
    ])
}

/// The rows of a rollup's summary, in the order the standings read, with
/// what is zero left out.
#[uniffi::export]
pub fn rollup_count_rows(summary: RollupSummary) -> Vec<StatusCount> {
    let counts = [
        (Standing::Running, summary.running),
        (Standing::AwaitingUser, summary.awaiting_user),
        (Standing::Blocked, summary.blocked),
        (Standing::Waiting, summary.waiting),
        (Standing::Done, summary.done),
        (Standing::Failed, summary.failed),
    ];
    counts
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(standing, count)| StatusCount {
            label: rollup_word(standing),
            count,
            tone: tone::rollup(standing).into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use tsumugi_model::Wait;

    use super::*;

    fn row(label: &str, count: u32, tone: MobileStatusTone) -> StatusCount {
        StatusCount {
            label: label.into(),
            count,
            tone,
        }
    }

    #[test]
    fn the_six_tones_are_the_desktops() {
        let tones = [
            (Tone::Working, MobileStatusTone::Working),
            (Tone::Attention, MobileStatusTone::Attention),
            (Tone::Done, MobileStatusTone::Done),
            (Tone::Idle, MobileStatusTone::Idle),
            (Tone::Error, MobileStatusTone::Error),
            (Tone::Dropped, MobileStatusTone::Dropped),
        ];
        for (core, mobile) in tones {
            assert_eq!(MobileStatusTone::from(core), mobile);
        }
    }

    #[test]
    fn a_word_is_capitalized_in_its_first_letter_only() {
        assert_eq!(capitalized("review requested"), "Review requested");
        assert_eq!(
            capitalized("done · unmerged worktree"),
            "Done · unmerged worktree"
        );
        assert_eq!(capitalized(""), "");
    }

    #[test]
    fn a_pull_request_stage_is_worded_in_title_case_in_every_row() {
        let words: Vec<_> = [
            PullStage::Open,
            PullStage::Draft,
            PullStage::ReviewRequested,
            PullStage::ChangesRequested,
            PullStage::Approved,
            PullStage::Merged,
            PullStage::Closed,
        ]
        .into_iter()
        .map(pull_stage_word)
        .collect();
        assert_eq!(
            words,
            [
                "Open",
                "Draft",
                "Review requested",
                "Changes requested",
                "Approved",
                "Merged",
                "Closed"
            ]
        );
    }

    #[test]
    fn a_turn_that_ended_with_a_report_is_idle_and_never_done() {
        assert_eq!(
            session_state(&State::Done),
            ("idle", MobileStatusTone::Idle)
        );
        assert_eq!(
            session_state(&State::Awaiting),
            ("idle", MobileStatusTone::Idle)
        );
        assert_eq!(
            session_state(&State::Background),
            ("in background", MobileStatusTone::Working)
        );
        assert_eq!(
            session_state(&State::Waiting(Wait::Input)),
            ("waiting", MobileStatusTone::Attention)
        );
        assert_eq!(
            session_state(&State::Failed),
            ("failed", MobileStatusTone::Error)
        );
    }

    #[test]
    fn the_session_rows_read_waiting_working_background_failed_idle_then_asleep_and_leave_out_zero()
    {
        let rows = session_count_rows(SessionCounts {
            starting: 1,
            working: 2,
            background: 1,
            waiting: 3,
            idle: 4,
            failed: 5,
            resting: 6,
        });
        assert_eq!(
            rows,
            [
                row("Waiting on you", 3, MobileStatusTone::Attention),
                row("Working", 3, MobileStatusTone::Working),
                row("In background", 1, MobileStatusTone::Working),
                row("Failed", 5, MobileStatusTone::Error),
                row("Idle", 4, MobileStatusTone::Idle),
                row("Asleep", 6, MobileStatusTone::Idle),
            ]
        );
        assert!(session_count_rows(SessionCounts::default()).is_empty());
    }

    #[test]
    fn the_issue_rows_are_toned_as_the_states_are_and_queued_is_working() {
        let rows = issue_count_rows(IssueCounts {
            open: 1,
            queued: 2,
            running: 3,
            waiting: 4,
            done: 5,
            failed: 6,
            closed: 7,
            idle: 8,
        });
        assert_eq!(
            rows,
            [
                row("Running", 3, MobileStatusTone::Working),
                row("Waiting", 4, MobileStatusTone::Attention),
                row("Idle", 8, MobileStatusTone::Idle),
                row("Queued", 2, MobileStatusTone::Working),
                row("Failed", 6, MobileStatusTone::Error),
                row("Open", 1, MobileStatusTone::Idle),
                row("Done", 5, MobileStatusTone::Done),
                row("Closed", 7, MobileStatusTone::Dropped),
            ]
        );
        let only_open = IssueCounts {
            open: 1,
            ..IssueCounts::default()
        };
        assert_eq!(issue_count_rows(only_open).len(), 1);
    }

    #[test]
    fn catch_up_rows_skip_zeros_and_keep_the_review_order_and_tones() {
        assert!(catch_up_count_rows(CatchUpCounts::default()).is_empty());
        let counts = CatchUpCounts {
            questions: 1,
            failed_tasks: 2,
            failed_sessions: 3,
            failed_checks: 4,
            completed: 5,
            pulls_ready: 6,
            reports: 7,
            previous_replies: 11,
            new_tasks: 8,
            lessons: 9,
            new_issues: 10,
        };
        assert_eq!(
            catch_up_count_rows(counts),
            [
                row("Questions", 1, MobileStatusTone::Attention),
                row("Failed tasks", 2, MobileStatusTone::Error),
                row("Failed sessions", 3, MobileStatusTone::Error),
                row("Failed checks", 4, MobileStatusTone::Error),
                row("Completed", 5, MobileStatusTone::Done),
                row("Pulls ready", 6, MobileStatusTone::Done),
                row("Reports", 7, MobileStatusTone::Working),
                row("Previous replies", 11, MobileStatusTone::Idle),
                row("New tasks", 8, MobileStatusTone::Working),
                row("Lessons", 9, MobileStatusTone::Idle),
                row("New issues", 10, MobileStatusTone::Idle),
            ]
        );
    }

    #[test]
    fn the_rollup_rows_say_not_started_as_the_desktop_does_and_tone_as_it_does() {
        let rows = rollup_count_rows(RollupSummary {
            running: 1,
            awaiting_user: 2,
            blocked: 3,
            waiting: 4,
            done: 5,
            failed: 6,
        });
        assert_eq!(
            rows,
            [
                row("Running", 1, MobileStatusTone::Working),
                row("Awaiting you", 2, MobileStatusTone::Attention),
                row("Blocked", 3, MobileStatusTone::Error),
                row("Not started", 4, MobileStatusTone::Idle),
                row("Done", 5, MobileStatusTone::Done),
                row("Failed", 6, MobileStatusTone::Error),
            ]
        );
    }
}
