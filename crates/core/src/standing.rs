//! How a session is marked, and what it asks of the user: one judgement for
//! every row, tab, strip, card and count of a window, made from what the work
//! host says of the session as the phone makes it.

use std::collections::BTreeSet;

use tsumugi_model::{Rest, Session, State, Wait};

use crate::icons::Icon;

/// The sessions whose turn that ended waits for the user's reply, as the work
/// host judged them; none from a host that does not judge, which leaves every
/// such turn waiting.
pub type Replies<'a> = Option<&'a BTreeSet<String>>;

/// What the colour of a mark says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Works, is in the background behind a turn that ended, or starts.
    Working,
    /// Asks something of the user.
    Attention,
    /// Failed, or its program exited.
    Error,
    /// Nothing to say, or asleep.
    Idle,
    /// A program that finished, which only a terminal's reports.
    Done,
    /// Given up: an issue closed or a pull request closed without a merge. No
    /// session stands so.
    Dropped,
}

/// What a session that needs the user waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asks {
    /// An answer to a dialog: a question, a permission, a login.
    Dialog(Wait),
    /// A reply to the turn that ended.
    Reply,
}

/// How a session stands, as every part of a window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub tone: Tone,
    /// The class that colours its mark.
    pub class: &'static str,
    /// Its mark; none while it stands as idle.
    pub icon: Option<Icon>,
    /// How it stands in one word, as the filters and the counts name it.
    pub word: &'static str,
    /// Why it stands so, for the tip of its mark.
    pub tip: String,
    /// What it waits on the user for, when it does.
    pub asks: Option<Asks>,
}

impl Standing {
    fn new(tone: Tone, class: &'static str, icon: Option<Icon>, word: &'static str) -> Self {
        Self {
            tone,
            class,
            icon,
            word,
            tip: word.to_owned(),
            asks: None,
        }
    }

    fn says(mut self, tip: impl Into<String>) -> Self {
        self.tip = tip.into();
        self
    }

    /// Whether it needs the user: waits for an answer or for a reply.
    pub fn needs_you(&self) -> bool {
        self.asks.is_some()
    }

    /// Whether it is work to keep an eye on: it runs, waits for the user or
    /// failed. What the tree lists as active and draws on two lines.
    pub fn needs_watching(&self) -> bool {
        matches!(self.tone, Tone::Working | Tone::Attention | Tone::Error)
    }

    /// Its mark, the class that colours it, the icon and the tip; none while
    /// it stands as idle.
    pub fn mark(&self) -> Option<(&'static str, Icon, String)> {
        self.icon.map(|icon| (self.class, icon, self.tip.clone()))
    }
}

impl Tone {
    /// The class that colours it, in the stylesheet: `run`, `wait`, `done`,
    /// `fail`, `dropped` or `idle`.
    pub fn class(self) -> &'static str {
        match self {
            Tone::Working => "run",
            Tone::Attention => "wait",
            Tone::Done => "done",
            Tone::Error => "fail",
            Tone::Dropped => "dropped",
            Tone::Idle => "idle",
        }
    }
}

/// What a dialog's wait is worded as in a tip.
fn waiting_for(wait: &Wait) -> String {
    match wait {
        Wait::Permission => "Waiting for permission".into(),
        Wait::Input => "Waiting for input".into(),
        Wait::Other(what) => format!("Waiting for {what}"),
    }
}

pub(crate) fn dismissible(session: &Session, replies: Replies) -> bool {
    replies.is_some() && of(session, replies).asks == Some(Asks::Reply)
}

/// How `session` stands, `replies` saying which of the sessions whose
/// turn ended wait for the user's reply.
pub fn of(session: &Session, replies: Replies) -> Standing {
    match session.rest {
        Some(Rest::Exited) => {
            return Standing::new(
                Tone::Error,
                "state-glyph fail",
                Some(Icon::PlayerStop),
                "exited",
            )
            .says("Its program exited");
        }
        Some(Rest::Hibernated) => {
            return Standing::new(
                Tone::Idle,
                "state-glyph idle",
                Some(Icon::SunMoon),
                "hibernated",
            )
            .says("Asleep until it is shown or sent to");
        }
        None => {}
    }
    let attention = |asks: Asks, tip: String| {
        let mut standing = Standing::new(
            Tone::Attention,
            "state-glyph wait",
            Some(Icon::Bell),
            "waiting",
        )
        .says(tip);
        standing.asks = Some(asks);
        standing
    };
    match &session.state {
        State::Waiting(wait) => attention(Asks::Dialog(wait.clone()), waiting_for(wait)),
        State::Done if replies.is_none_or(|r| r.contains(&session.id)) => {
            if session.is_worker() {
                Standing::new(Tone::Idle, "state-glyph idle", None, "idle")
                    .says("Reporting to the session that opened it")
            } else {
                attention(Asks::Reply, "Waiting for your reply".into())
            }
        }
        State::Done => Standing::new(Tone::Idle, "state-glyph idle", None, "idle")
            .says("Its turn ended with a report"),
        other => of_state(other),
    }
}

/// How a program that reports `state` stands, without its session: what a
/// shell or a command says of itself, and what a session says short of its
/// turn ending.
pub fn of_state(state: &State) -> Standing {
    match state {
        State::Waiting(wait) => {
            let mut standing = Standing::new(
                Tone::Attention,
                "state-glyph wait",
                Some(Icon::Bell),
                "waiting",
            )
            .says(waiting_for(wait));
            standing.asks = Some(Asks::Dialog(wait.clone()));
            standing
        }
        State::Starting => Standing::new(
            Tone::Working,
            "state-glyph run",
            Some(Icon::Loader),
            "starting",
        ),
        State::Working => Standing::new(
            Tone::Working,
            "state-glyph run",
            Some(Icon::Loader),
            "working",
        ),
        State::Background => Standing::new(
            Tone::Working,
            "state-glyph behind",
            Some(Icon::Dots),
            "background",
        )
        .says("Work it started goes on behind its turn"),
        State::Awaiting => {
            Standing::new(Tone::Idle, "state-glyph idle", None, "idle").says("Waiting for workers")
        }
        State::Idle => Standing::new(Tone::Idle, "state-glyph idle", None, "idle"),
        State::Done => Standing::new(Tone::Done, "state-glyph done", Some(Icon::Check), "done"),
        State::Failed => Standing::new(
            Tone::Error,
            "state-glyph fail",
            Some(Icon::AlertTriangle),
            "failed",
        ),
    }
}

#[cfg(test)]
mod tests {
    use tsumugi_model::SessionId;
    use tsumugi_model::testing::{self, session};

    use super::*;

    fn lone(state: State) -> Session {
        session("s").cwd("/r").state(state).build()
    }

    fn marks(state: State, replies: Replies) -> (Tone, Option<Icon>, &'static str) {
        let s = lone(state);
        let standing = of(&s, replies);
        (standing.tone, standing.icon, standing.word)
    }

    fn asking() -> BTreeSet<String> {
        ["s".to_owned()].into()
    }

    #[test]
    fn a_session_waiting_on_a_dialog_needs_you_with_a_bell_whatever_the_host_judged() {
        for wait in [Wait::Permission, Wait::Input, Wait::Other("a login".into())] {
            for replies in [None, Some(&BTreeSet::new())] {
                let s = lone(State::Waiting(wait.clone()));
                let standing = of(&s, replies);
                assert_eq!(standing.tone, Tone::Attention);
                assert_eq!(standing.icon, Some(Icon::Bell));
                assert_eq!(standing.asks, Some(Asks::Dialog(wait.clone())));
                assert_eq!(standing.class, "state-glyph wait");
            }
        }
        let s = lone(State::Waiting(Wait::Permission));
        assert_eq!(of(&s, None).tip, "Waiting for permission");
    }

    #[test]
    fn a_turn_that_ended_waiting_for_a_reply_needs_you_with_the_same_bell_and_says_so() {
        let replies = asking();
        let s = lone(State::Done);
        let standing = of(&s, Some(&replies));
        assert_eq!(standing.tone, Tone::Attention);
        assert_eq!(standing.icon, Some(Icon::Bell));
        assert_eq!(standing.asks, Some(Asks::Reply));
        assert_eq!(standing.tip, "Waiting for your reply");
        assert!(standing.needs_you());
    }

    #[test]
    fn what_runs_waits_or_failed_is_to_watch_and_what_rests_is_not() {
        let waits = asking();
        for (state, watched) in [
            (State::Starting, true),
            (State::Working, true),
            (State::Background, true),
            (State::Waiting(Wait::Input), true),
            (State::Done, true),
            (State::Failed, true),
            (State::Idle, false),
            (State::Awaiting, false),
        ] {
            assert_eq!(
                of(&lone(state.clone()), Some(&waits)).needs_watching(),
                watched,
                "{state:?}"
            );
        }
        let exited = session("s").rest(Rest::Exited).build();
        assert!(of(&exited, None).needs_watching());
        let asleep = session("s").rest(Rest::Hibernated).build();
        assert!(!of(&asleep, None).needs_watching());
    }

    #[test]
    fn a_host_that_does_not_judge_leaves_every_turn_that_ended_waiting() {
        assert_eq!(
            marks(State::Done, None),
            (Tone::Attention, Some(Icon::Bell), "waiting")
        );
    }

    #[test]
    fn a_turn_that_ended_with_a_report_is_idle_with_no_mark() {
        let none = BTreeSet::new();
        assert_eq!(marks(State::Done, Some(&none)), (Tone::Idle, None, "idle"));
        let s = lone(State::Done);
        assert!(!of(&s, Some(&none)).needs_you());
        assert_eq!(of(&s, Some(&none)).mark(), None);
    }

    #[test]
    fn a_worker_whose_turn_ended_is_idle_whether_it_reported_or_asked_in_words() {
        let opener = SessionId::new();
        let tree = testing::tree()
            .session(session("lead").cwd("/r").delegation(opener))
            .session(
                session("worker")
                    .cwd("/r")
                    .parent(opener)
                    .state(State::Done),
            )
            .build();
        let worker = tree.sessions().find(|(_, s)| s.id == "worker").unwrap().1;
        assert!(worker.is_worker());
        let asking: BTreeSet<String> = ["worker".to_owned()].into();
        for replies in [None, Some(&asking), Some(&BTreeSet::new())] {
            let standing = of(worker, replies);
            assert_eq!((standing.tone, standing.icon), (Tone::Idle, None));
        }
    }

    #[test]
    fn a_worker_waiting_on_a_dialog_still_needs_you() {
        let opener = SessionId::new();
        let tree = testing::tree()
            .session(session("lead").cwd("/r").delegation(opener))
            .session(
                session("worker")
                    .cwd("/r")
                    .parent(opener)
                    .waiting(Wait::Input),
            )
            .build();
        let worker = tree.sessions().find(|(_, s)| s.id == "worker").unwrap().1;
        assert!(of(worker, None).needs_you());
    }

    #[test]
    fn a_task_s_leader_is_no_worker_and_its_turn_waiting_for_a_reply_needs_you() {
        let opener = SessionId::new();
        let tree = testing::tree()
            .session(session("bot").cwd("/r").delegation(opener))
            .session(
                session("s")
                    .cwd("/r")
                    .parent(opener)
                    .requested_by("Bot", Some(opener))
                    .state(State::Done),
            )
            .build();
        let leader = tree.sessions().find(|(_, s)| s.id == "s").unwrap().1;
        assert!(!leader.is_worker());
        let replies = asking();
        assert!(of(leader, Some(&replies)).needs_you());
    }

    #[test]
    fn a_worker_whose_opener_is_no_longer_listed_is_still_a_worker_and_idle() {
        let tree = testing::tree()
            .session(
                session("s")
                    .cwd("/r")
                    .parent(SessionId::new())
                    .state(State::Done),
            )
            .build();
        let s = tree.sessions().next().unwrap().1;
        assert!(s.is_worker());
        assert!(!of(s, None).needs_you());
    }

    #[test]
    fn working_the_background_and_starting_are_blue_and_alike_in_every_view() {
        assert_eq!(
            marks(State::Working, None),
            (Tone::Working, Some(Icon::Loader), "working")
        );
        assert_eq!(
            marks(State::Starting, None),
            (Tone::Working, Some(Icon::Loader), "starting")
        );
        assert_eq!(
            marks(State::Background, None),
            (Tone::Working, Some(Icon::Dots), "background")
        );
    }

    #[test]
    fn awaiting_and_idle_have_no_mark() {
        assert_eq!(marks(State::Awaiting, None), (Tone::Idle, None, "idle"));
        assert_eq!(marks(State::Idle, None), (Tone::Idle, None, "idle"));
    }

    #[test]
    fn a_failed_session_and_one_whose_program_exited_are_red() {
        assert_eq!(
            marks(State::Failed, None),
            (Tone::Error, Some(Icon::AlertTriangle), "failed")
        );
        let s = session("s")
            .cwd("/r")
            .state(State::Done)
            .rest(Rest::Exited)
            .build();
        let standing = of(&s, None);
        assert_eq!(
            (standing.tone, standing.icon, standing.word),
            (Tone::Error, Some(Icon::PlayerStop), "exited")
        );
        assert_eq!(standing.class, "state-glyph fail");
    }

    #[test]
    fn a_hibernated_session_is_muted_with_a_moon_whatever_its_state_was() {
        let s = session("s")
            .cwd("/r")
            .state(State::Done)
            .rest(Rest::Hibernated)
            .build();
        let replies = asking();
        let standing = of(&s, Some(&replies));
        assert_eq!(
            (standing.tone, standing.icon, standing.word),
            (Tone::Idle, Some(Icon::SunMoon), "hibernated")
        );
        assert!(!standing.needs_you(), "nothing runs to answer");
    }

    #[test]
    fn a_program_that_finished_is_marked_done_as_only_a_terminal_reports_it() {
        let standing = of_state(&State::Done);
        assert_eq!(
            (standing.tone, standing.icon, standing.word),
            (Tone::Done, Some(Icon::Check), "done")
        );
        assert_eq!(
            of_state(&State::Waiting(Wait::Input)).icon,
            Some(Icon::Bell)
        );
    }
}

#[test]
fn dismiss_requires_a_finished_turn_named_by_the_host() {
    let replies = BTreeSet::from(["a".to_owned()]);
    let session = |state| tsumugi_model::testing::session("a").state(state).build();
    assert!(dismissible(&session(State::Done), Some(&replies)));
    assert!(!dismissible(&session(State::Done), None));
    for wait in [Wait::Permission, Wait::Input] {
        assert!(!dismissible(&session(State::Waiting(wait)), Some(&replies)));
    }
}
