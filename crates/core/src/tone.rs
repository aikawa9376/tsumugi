//! The tone each state is drawn in, for everything but a session, which
//! [`crate::standing`] judges: a local issue, a pull request, a check, a task,
//! a schedule, a connector. One rule for every window, the phone's to follow:
//! see "State tones" in `docs/spec/sessions.md`. A state's word is lowercase
//! wherever it is said, and its class is [`Tone::class`].

use tsumugi_model::github::{Outcome, PullStage, Review, Standing as ChecksStanding};
use tsumugi_model::timeline::Status;
use tsumugi_model::timeline::rollup::Standing as Node;
use tsumugi_model::{
    LocalIssue, LocalIssueState, NoticeKind, Priority, RunOutcome, WorktreeStatus,
};

use crate::details::CheckTone;
use crate::standing::Tone;

/// A local issue's state, or an attempt's.
pub fn local_issue_state(state: LocalIssueState) -> Tone {
    match state {
        LocalIssueState::Queued | LocalIssueState::Starting | LocalIssueState::Running => {
            Tone::Working
        }
        LocalIssueState::Waiting => Tone::Attention,
        LocalIssueState::Done => Tone::Done,
        LocalIssueState::Failed => Tone::Error,
        LocalIssueState::Closed | LocalIssueState::Cancelled => Tone::Dropped,
        LocalIssueState::Open => Tone::Idle,
    }
}

/// Whether a task in `state` is work to keep an eye on, as
/// [`crate::standing::Standing::needs_watching`] says of a session.
pub fn issue_needs_watching(state: LocalIssueState) -> bool {
    use LocalIssueState::{Failed, Running, Starting, Waiting};
    matches!(state, Starting | Running | Waiting | Failed)
}

/// How a local issue stands as [`LocalIssue::standing`] words it: its state's
/// tone, except that work left unmerged, or a worktree left behind, calls for
/// a look where the issue ended well or was given up. A failure stays red.
pub fn local_issue(issue: &LocalIssue) -> Tone {
    match local_issue_state(issue.state) {
        tone @ (Tone::Error | Tone::Working) => tone,
        _ if issue.is_orphan() => Tone::Attention,
        tone => tone,
    }
}

/// How a session or a task is worded once its turn ended and work it started
/// goes on behind it, where one at work is said to be running.
pub const IN_BACKGROUND: &str = "in background";

/// The live mark leaves the issue's stored state intact for actions and filters.
pub struct IssueStatus {
    pub state: LocalIssueState,
    pub label: &'static str,
    pub tone: Tone,
    pub pulse: bool,
    /// Its session's turn ended and work it started goes on behind it.
    pub behind: bool,
    pub since: Option<u64>,
    pub reset: Option<String>,
}

impl IssueStatus {
    pub fn count_word(&self) -> &'static str {
        if self.idle() {
            "idle"
        } else {
            self.state.word()
        }
    }

    pub fn idle(&self) -> bool {
        self.tone == Tone::Idle
            && matches!(
                self.state,
                LocalIssueState::Running | LocalIssueState::Starting
            )
    }

    pub fn display(&self) -> String {
        self.reset.as_ref().map_or_else(
            || self.label.to_owned(),
            |at| format!("{} {at}", self.label),
        )
    }
}

fn usage_reset(
    work: &tsumugi_protocol::WorkSnapshot,
    session: &tsumugi_model::Session,
) -> Option<String> {
    use tsumugi_model::usage::Window;
    let account = tsumugi_protocol::Account {
        agent: session.agent,
        home: session.home.clone(),
    };
    if work.details.unavailable.contains(&account) {
        return None;
    }
    let now = tsumugi_model::time::now_ms();
    let at = work
        .details
        .usage
        .get(&account)?
        .iter()
        .filter(|limit| {
            matches!(limit.window, Window::Session | Window::Week) && limit.percent >= 100.0
        })
        .filter_map(|limit| limit.resets_ms)
        .filter(|at| *at > now)
        .max()?;
    let local = jiff::Timestamp::from_millisecond(at.try_into().ok()?)
        .ok()?
        .to_zoned_datetime(jiff::tz::TimeZone::system());
    Some(
        local
            .strftime(if at - now >= 86_400_000 {
                "%m-%d %H:%M"
            } else {
                "%H:%M"
            })
            .to_string(),
    )
}

pub fn issue_status(
    issue: &LocalIssue,
    work: Option<&tsumugi_protocol::WorkSnapshot>,
) -> IssueStatus {
    use LocalIssueState::{Running, Starting, Waiting};
    let mut status = IssueStatus {
        state: issue.state,
        label: issue.standing(),
        tone: local_issue(issue),
        pulse: false,
        behind: false,
        since: None,
        reset: None,
    };
    if matches!(issue.state, Starting | Running)
        && let Some(id) = &issue.session
        && let Some((_, session)) = crate::tree::nav::find(crate::tree::listed(work), id)
    {
        let standing = crate::standing::of(session, crate::tree::replies(work));
        if standing.asks.is_some() {
            status.state = Waiting;
            status.label = Waiting.word();
            status.tone = Tone::Attention;
        } else if standing.tone == Tone::Idle {
            status.tone = Tone::Idle;
            status.reset = work.and_then(|w| usage_reset(w, session));
            status.label = if status.reset.is_some() {
                "idle · usage resets"
            } else {
                "idle"
            };
        } else if standing.tone == Tone::Working {
            if matches!(session.state, tsumugi_model::State::Starting) {
                status.state = Starting;
                status.label = Starting.word();
            } else {
                status.state = Running;
                status.behind = matches!(session.state, tsumugi_model::State::Background);
                status.label = if status.behind {
                    IN_BACKGROUND
                } else {
                    Running.word()
                };
                status.pulse = true;
                status.since = session.working_since_ms;
            }
        }
    }
    if issue.state == LocalIssueState::Queued
        && let Some(held) = crate::held::of_issue(work, &issue.id)
    {
        if held.paused {
            status.label = "queued · until usage resets";
        } else {
            status.label = "queued · low on usage";
            status.tone = Tone::Attention;
        }
    }
    status
}

/// A local issue's priority: high calls for a look, as in the tree, and the
/// rest rests.
pub fn priority(priority: Priority) -> Tone {
    match priority {
        Priority::High => Tone::Attention,
        Priority::Normal | Priority::Low => Tone::Idle,
    }
}

/// What a session needed the user for, as the list of what needed them tells
/// it.
pub fn notice_kind(kind: NoticeKind) -> Tone {
    match kind {
        NoticeKind::Waiting => Tone::Attention,
        NoticeKind::Failed => Tone::Error,
        NoticeKind::Done => Tone::Done,
    }
}

/// A pull request's stage.
pub fn pull_stage(stage: PullStage) -> Tone {
    match stage {
        PullStage::Open => Tone::Working,
        PullStage::ReviewRequested => Tone::Attention,
        PullStage::ChangesRequested => Tone::Error,
        PullStage::Approved | PullStage::Merged => Tone::Done,
        PullStage::Closed => Tone::Dropped,
        PullStage::Draft => Tone::Idle,
    }
}

/// A pull request's review decision, with the word it is said in.
pub fn review(review: Option<Review>) -> (&'static str, Tone) {
    match review {
        Some(Review::Approved) => ("approved", Tone::Done),
        Some(Review::ChangesRequested) => ("changes requested", Tone::Error),
        Some(Review::Required) => ("review required", Tone::Attention),
        None => ("awaiting review", Tone::Idle),
    }
}

/// How one check ended, or that it has not.
pub fn check(outcome: Outcome) -> Tone {
    match outcome {
        Outcome::Pending => Tone::Working,
        Outcome::Passed => Tone::Done,
        Outcome::Failed => Tone::Error,
        Outcome::Skipped => Tone::Idle,
    }
}

/// How a pull request's checks stand as a whole.
pub fn checks(standing: ChecksStanding) -> Tone {
    match standing {
        ChecksStanding::Pending => Tone::Working,
        ChecksStanding::Passed => Tone::Done,
        ChecksStanding::Failed => Tone::Error,
    }
}

/// A row of a readiness checklist: a blocker is red, a warning amber, a check
/// still pending blue and what is clear green.
pub fn readiness(tone: CheckTone) -> Tone {
    match tone {
        CheckTone::Blocker => Tone::Error,
        CheckTone::Warning => Tone::Attention,
        CheckTone::Pending => Tone::Working,
        CheckTone::Okay => Tone::Done,
    }
}

/// A task of an agent's own, as its timeline shows it.
pub fn task_status(status: Status) -> Tone {
    match status {
        Status::Pending => Tone::Idle,
        Status::InProgress => Tone::Working,
        Status::Completed => Tone::Done,
        Status::Blocked => Tone::Error,
    }
}

/// Where the work of a worktree stands, as its row's chip says.
pub fn worktree_status(status: WorktreeStatus) -> Tone {
    match status {
        WorktreeStatus::Todo => Tone::Idle,
        WorktreeStatus::InProgress => Tone::Working,
        WorktreeStatus::InReview => Tone::Attention,
        WorktreeStatus::Completed => Tone::Done,
    }
}

/// What a worktree's status is called in a chip or a badge.
pub fn worktree_status_word(status: WorktreeStatus) -> &'static str {
    match status {
        WorktreeStatus::Todo => "to do",
        WorktreeStatus::InProgress => "in progress",
        WorktreeStatus::InReview => "in review",
        WorktreeStatus::Completed => "completed",
    }
}

/// A node of a session's rollup. One not started rests, so it is not the
/// amber of a session waiting on the user.
pub fn rollup(standing: Node) -> Tone {
    match standing {
        Node::Running => Tone::Working,
        Node::AwaitingUser => Tone::Attention,
        Node::Blocked | Node::Failed => Tone::Error,
        Node::Waiting => Tone::Idle,
        Node::Done => Tone::Done,
    }
}

/// How an ended session ended.
pub fn end(end: tsumugi_model::ended::End) -> Tone {
    use tsumugi_model::ended::End;
    match end {
        End::Completed => Tone::Done,
        End::Failed | End::Exited => Tone::Error,
        End::Interrupted | End::Ended => Tone::Idle,
    }
}

/// Whether a schedule is allowed, in a word with its tone.
pub fn schedule(enabled: bool) -> (&'static str, Tone) {
    if enabled {
        ("enabled", Tone::Working)
    } else {
        ("paused", Tone::Idle)
    }
}

/// How a time at which a schedule was due ended. Skipping a time that went
/// by unrun is a warning; skipping one for a request still going is not.
pub fn run_outcome(outcome: RunOutcome) -> Tone {
    match outcome {
        RunOutcome::Queued => Tone::Working,
        RunOutcome::Delivered => Tone::Done,
        RunOutcome::SkippedBusy => Tone::Idle,
        RunOutcome::SkippedMissed => Tone::Attention,
        RunOutcome::Failed => Tone::Error,
    }
}

/// How a bot's connector is signed in, in a word with its tone: signed in is
/// done, a client kept that has no sign-in yet is for the user to finish, and
/// no client rests.
pub fn connector(client: bool, signed_in: bool) -> (&'static str, Tone) {
    match (signed_in, client) {
        (true, _) => ("signed in", Tone::Done),
        (false, true) => ("not signed in", Tone::Attention),
        (false, false) => ("no client", Tone::Idle),
    }
}

#[cfg(test)]
mod tests {
    use tsumugi_model::project::TaskMember;

    use super::*;

    /// Every row of `table` drawn in the class it names.
    fn drawn<T: Copy + std::fmt::Debug>(table: &[(T, &str)], tone: impl Fn(T) -> Tone) {
        for (what, class) in table {
            assert_eq!(tone(*what).class(), *class, "{what:?}");
        }
    }

    #[test]
    fn the_tones_are_named_for_the_classes_the_stylesheet_colours() {
        drawn(
            &[
                (Tone::Working, "run"),
                (Tone::Attention, "wait"),
                (Tone::Done, "done"),
                (Tone::Error, "fail"),
                (Tone::Dropped, "dropped"),
                (Tone::Idle, "idle"),
            ],
            |tone| tone,
        );
    }

    #[test]
    fn a_queued_issue_says_that_its_start_is_held_and_calls_while_it_asks() {
        let issue = LocalIssue {
            state: LocalIssueState::Queued,
            ..crate::local_issues::tests::issue("i")
        };
        let mut work = tsumugi_protocol::WorkSnapshot::default();
        assert_eq!(issue_status(&issue, Some(&work)).label, "queued");
        work.tree.held_starts = vec![crate::held::tests::held(1, Some("i"), None)];
        let asks = issue_status(&issue, Some(&work));
        assert_eq!(
            (asks.label, asks.tone),
            ("queued · low on usage", Tone::Attention)
        );
        assert_eq!(asks.state, LocalIssueState::Queued);
        work.tree.held_starts[0].paused = true;
        let waits = issue_status(&issue, Some(&work));
        assert_eq!(waits.label, "queued · until usage resets");
        assert_eq!(waits.tone, Tone::Working);
    }

    #[test]
    fn a_local_issue_state_is_drawn_in_the_tone_of_what_it_comes_to() {
        use LocalIssueState::*;
        drawn(
            &[
                (Open, "idle"),
                (Queued, "run"),
                (Starting, "run"),
                (Running, "run"),
                (Waiting, "wait"),
                (Done, "done"),
                (Closed, "dropped"),
                (Failed, "fail"),
                (Cancelled, "dropped"),
            ],
            local_issue_state,
        );
        assert_eq!(LocalIssueState::ALL.len(), 9);
    }

    fn task(state: LocalIssueState, kept: Option<&str>) -> LocalIssue {
        LocalIssue {
            times: Default::default(),
            hidden: false,
            id: "t".into(),
            number: 0,
            dir: "/tasks/t".into(),
            title: "t".into(),
            body: String::new(),
            state,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p".into()),
            priority: Priority::Normal,
            after: Vec::new(),
            members: vec![TaskMember {
                alias: "r".into(),
                path: "/tasks/t/r".into(),
                branch: "tsumugi/r".into(),
                base: String::new(),
                ready: true,
                error: None,
                kept: kept.map(Into::into),
            }],
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn a_task_that_ended_with_work_left_calls_for_a_look_unless_it_failed() {
        use LocalIssueState::*;
        let tone = |state, kept| local_issue(&task(state, kept)).class();
        let unmerged = Some("2 commits not in the main checkout");
        for state in [Done, Closed, Cancelled] {
            assert_eq!(tone(state, unmerged), "wait", "{state:?}");
            assert_eq!(tone(state, Some("2 changed files")), "wait", "{state:?}");
        }
        assert_eq!(tone(Failed, unmerged), "fail");
        assert_eq!(tone(Done, None), "done");
        assert_eq!(tone(Closed, None), "dropped");
        assert_eq!(tone(Running, Some("2 changed files")), "run");
        assert_eq!(tone(Waiting, Some("2 changed files")), "wait");
    }

    #[test]
    fn a_notice_is_drawn_in_the_tone_of_what_it_needed_you_for() {
        drawn(
            &[
                (NoticeKind::Waiting, "wait"),
                (NoticeKind::Failed, "fail"),
                (NoticeKind::Done, "done"),
            ],
            notice_kind,
        );
    }

    #[test]
    fn a_priority_that_is_high_is_amber_as_in_the_tree_and_never_red() {
        assert_eq!(priority(Priority::High).class(), "wait");
        assert_eq!(priority(Priority::Normal).class(), "idle");
        assert_eq!(priority(Priority::Low).class(), "idle");
    }

    #[test]
    fn a_pull_request_stage_is_drawn_in_the_tone_of_how_far_it_got() {
        use PullStage::*;
        drawn(
            &[
                (Open, "run"),
                (Draft, "idle"),
                (ReviewRequested, "wait"),
                (ChangesRequested, "fail"),
                (Approved, "done"),
                (Merged, "done"),
                (Closed, "dropped"),
            ],
            pull_stage,
        );
    }

    #[test]
    fn a_review_decision_is_said_in_lowercase_with_the_tone_of_a_stage() {
        assert_eq!(review(Some(Review::Approved)), ("approved", Tone::Done));
        assert_eq!(
            review(Some(Review::ChangesRequested)),
            ("changes requested", Tone::Error)
        );
        assert_eq!(
            review(Some(Review::Required)),
            ("review required", Tone::Attention)
        );
        assert_eq!(review(None), ("awaiting review", Tone::Idle));
    }

    #[test]
    fn a_check_is_blue_while_pending_green_passed_red_failed_and_idle_skipped() {
        drawn(
            &[
                (Outcome::Pending, "run"),
                (Outcome::Passed, "done"),
                (Outcome::Failed, "fail"),
                (Outcome::Skipped, "idle"),
            ],
            check,
        );
        drawn(
            &[
                (ChecksStanding::Pending, "run"),
                (ChecksStanding::Passed, "done"),
                (ChecksStanding::Failed, "fail"),
            ],
            checks,
        );
    }

    #[test]
    fn a_readiness_row_is_red_amber_blue_or_green_by_what_it_asks_of_the_user() {
        drawn(
            &[
                (CheckTone::Blocker, "fail"),
                (CheckTone::Warning, "wait"),
                (CheckTone::Pending, "run"),
                (CheckTone::Okay, "done"),
            ],
            readiness,
        );
    }

    #[test]
    fn a_task_status_is_drawn_in_the_tone_of_how_far_the_work_got() {
        drawn(
            &[
                (Status::Pending, "idle"),
                (Status::InProgress, "run"),
                (Status::Completed, "done"),
                (Status::Blocked, "fail"),
            ],
            task_status,
        );
    }

    #[test]
    fn a_worktree_status_is_drawn_and_said_in_lowercase_as_the_task_status_is() {
        drawn(
            &[
                (WorktreeStatus::Todo, "idle"),
                (WorktreeStatus::InProgress, "run"),
                (WorktreeStatus::InReview, "wait"),
                (WorktreeStatus::Completed, "done"),
            ],
            worktree_status,
        );
        let words: Vec<_> = WorktreeStatus::ALL
            .into_iter()
            .map(worktree_status_word)
            .collect();
        assert_eq!(words, ["to do", "in progress", "in review", "completed"]);
    }

    #[test]
    fn a_node_not_started_rests_and_is_not_the_wait_of_a_session_waiting_on_you() {
        drawn(
            &[
                (Node::Running, "run"),
                (Node::AwaitingUser, "wait"),
                (Node::Blocked, "fail"),
                (Node::Waiting, "idle"),
                (Node::Done, "done"),
                (Node::Failed, "fail"),
            ],
            rollup,
        );
        assert_eq!(Node::Waiting.word(), "not started");
        for node in Node::ALL {
            assert_eq!(node.word(), node.word().to_lowercase());
        }
    }

    #[test]
    fn a_schedule_enabled_is_blue_and_one_paused_rests() {
        assert_eq!(schedule(true), ("enabled", Tone::Working));
        assert_eq!(schedule(false), ("paused", Tone::Idle));
    }

    #[test]
    fn a_time_that_was_due_is_toned_by_how_it_ended() {
        drawn(
            &[
                (RunOutcome::Queued, "run"),
                (RunOutcome::Delivered, "done"),
                (RunOutcome::SkippedBusy, "idle"),
                (RunOutcome::SkippedMissed, "wait"),
                (RunOutcome::Failed, "fail"),
            ],
            run_outcome,
        );
        assert_eq!(RunOutcome::ALL.len(), 5);
    }

    #[test]
    fn a_connector_is_done_signed_in_amber_while_it_awaits_the_sign_in_and_idle_without_a_client() {
        assert_eq!(connector(true, true), ("signed in", Tone::Done));
        assert_eq!(connector(true, false), ("not signed in", Tone::Attention));
        assert_eq!(connector(false, false), ("no client", Tone::Idle));
    }
}
