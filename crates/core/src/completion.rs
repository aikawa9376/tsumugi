//! What needs the user and the window has not shown yet, separate from
//! reported state.

use std::collections::{BTreeMap, HashSet};
use tsumugi_model::EnvironmentId;

use tsumugi_model::{Session, State, TerminalSession, Tree};

use crate::standing::Replies;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineCompletions(BTreeMap<EnvironmentId, Completions>);

impl MachineCompletions {
    pub fn on(&self, environment: &EnvironmentId) -> &Completions {
        static EMPTY: std::sync::LazyLock<Completions> =
            std::sync::LazyLock::new(Completions::default);
        self.0.get(environment).unwrap_or(&EMPTY)
    }

    pub(crate) fn set(&mut self, environment: &EnvironmentId, marks: Completions) {
        if self.on(environment) != &marks {
            self.0.insert(environment.clone(), marks);
        }
    }

    pub(crate) fn retain_hosts(&mut self, hosts: &crate::host::Hosts) {
        self.0.retain(|e, _| hosts.get(e).is_some());
    }

    pub fn unread_count(&self) -> usize {
        self.0.values().map(Completions::unread_count).sum()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completions {
    /// Sessions that needed the user and were shown since.
    seen: HashSet<String>,
    seen_terminals: HashSet<u128>,
    /// Sessions the user marked unread, which stay so until shown anew.
    unread: HashSet<String>,
    /// Sessions that need the user and were not shown since: they stand in
    /// bold, as the ones marked unread do.
    news: HashSet<String>,
    /// What the last look found shown, to tell a view that begins from one
    /// that goes on.
    last: Option<Looked>,
    /// How many sessions and terminals are unread as of the last look.
    count: usize,
}

/// What the focused window shows while the user is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewed<'a> {
    Session(&'a str),
    Terminal(u128),
}

/// [`Viewed`], kept.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Looked {
    Session(String),
    Terminal(u128),
}

impl Looked {
    fn of(shown: Viewed) -> Self {
        match shown {
            Viewed::Session(id) => Self::Session(id.to_owned()),
            Viewed::Terminal(id) => Self::Terminal(id),
        }
    }
}

/// Whether `session` needs the user: it waits on a dialog, or its turn ended
/// waiting for the user's reply, as `replies` judge, and it is no worker. What
/// only reported, and a worker's turn that ended, is no news.
fn needs_you(session: &Session, replies: Replies) -> bool {
    session.rest.is_none()
        && match session.state {
            State::Waiting(_) => true,
            State::Done => replies.is_none_or(|r| r.contains(&session.id)) && !session.is_worker(),
            _ => false,
        }
}

impl Completions {
    /// These marks with `id` marked unread: any session stays unread until it
    /// is shown anew.
    #[must_use]
    pub fn marked_unread(&self, id: &str) -> Self {
        let mut next = self.clone();
        next.seen.remove(id);
        next.news.remove(id);
        next.unread.insert(id.to_owned());
        next
    }

    /// Whether `session` is unread: it needs the user and has not been shown
    /// since, or the user marked it unread.
    pub fn unread(&self, session: &Session) -> bool {
        self.unread.contains(&session.id) || self.news.contains(&session.id)
    }

    /// How many sessions and terminals were unread at the last look.
    pub fn unread_count(&self) -> usize {
        self.count
    }

    /// [`Self::updated_judging`], with a host that does not judge the turns
    /// that ended, which leaves every one waiting for the user's reply.
    pub fn updated(&self, tree: &Tree, shown: Option<Viewed>) -> Self {
        self.updated_judging(tree, None, shown)
    }

    pub fn updated_judging(&self, tree: &Tree, replies: Replies, shown: Option<Viewed>) -> Self {
        // A view that goes on does not read what the user marked unread
        // while looking at it.
        let anew = self.last != shown.map(Looked::of);
        let reading =
            |id: &str| shown == Some(Viewed::Session(id)) && (anew || !self.unread.contains(id));
        let unread: HashSet<String> = tree
            .sessions()
            .filter(|(_, s)| self.unread.contains(&s.id) && !reading(&s.id))
            .map(|(_, s)| s.id.clone())
            .collect();
        let seen: HashSet<String> = tree
            .sessions()
            .filter(|(_, s)| needs_you(s, replies))
            .filter(|(_, s)| {
                (self.seen.contains(&s.id) && !unread.contains(&s.id)) || reading(&s.id)
            })
            .map(|(_, s)| s.id.clone())
            .collect();
        let news: HashSet<String> = tree
            .sessions()
            .filter(|(_, s)| needs_you(s, replies) && !seen.contains(&s.id))
            .map(|(_, s)| s.id.clone())
            .collect();
        let seen_terminals: HashSet<u128> = tree
            .worktrees()
            .flat_map(|w| w.terminals.iter())
            .filter(|t| t.state == Some(State::Done))
            .filter(|t| {
                self.seen_terminals.contains(&t.id) || shown == Some(Viewed::Terminal(t.id))
            })
            .map(|t| t.id)
            .collect();
        let count = tree
            .sessions()
            .filter(|(_, s)| unread.contains(&s.id) || news.contains(&s.id))
            .count()
            + tree
                .worktrees()
                .flat_map(|w| w.terminals.iter())
                .filter(|t| t.state == Some(State::Done) && !seen_terminals.contains(&t.id))
                .count();
        Self {
            seen,
            seen_terminals,
            unread,
            news,
            last: shown.map(Looked::of),
            count,
        }
    }

    /// How the program in `terminal` stands, as this window marks it; `None`
    /// while it has reported nothing.
    pub fn terminal_state<'a>(&self, terminal: &'a TerminalSession) -> Option<&'a State> {
        match &terminal.state {
            Some(State::Done) if self.seen_terminals.contains(&terminal.id) => Some(&State::Idle),
            state => state.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing;
    use tsumugi_model::{Agent, State, Wait};

    fn session(agent: Agent, state: State) -> tsumugi_model::Session {
        testing::session("review")
            .cwd("/project")
            .agent(agent)
            .state(state)
            .build()
    }

    fn tree(session: &tsumugi_model::Session) -> tsumugi_model::Tree {
        testing::tree().session(session.clone()).build()
    }

    #[test]
    fn an_unviewed_completion_is_unread_for_either_agent() {
        for agent in Agent::ALL {
            let s = session(agent, State::Done);
            let marks = Completions::default().updated(&tree(&s), None);
            assert!(marks.unread(&s));
        }
    }

    #[test]
    fn viewing_a_completion_reads_it_across_refreshes_and_tab_switches() {
        for agent in Agent::ALL {
            let s = session(agent, State::Done);
            let marks = Completions::default().updated(&tree(&s), Some(Viewed::Session(&s.id)));
            assert!(!marks.unread(&s));
            let marks = marks.updated(&tree(&s), Some(Viewed::Session("another-session")));
            assert!(!marks.unread(&s));
            assert_eq!(s.state, State::Done);
        }
    }

    #[test]
    fn a_new_turn_completed_out_of_view_is_unread_anew() {
        let mut s = session(Agent::Claude, State::Done);
        let marks = Completions::default().updated(&tree(&s), Some(Viewed::Session(&s.id)));
        s.state = State::Working;
        let marks = marks.updated(&tree(&s), None);
        assert!(!marks.unread(&s));
        s.state = State::Done;
        let marks = marks.updated(&tree(&s), None);
        assert!(marks.unread(&s));
    }

    #[test]
    fn a_completion_already_on_screen_is_seen() {
        let mut s = session(Agent::Codex, State::Working);
        let marks = Completions::default().updated(&tree(&s), Some(Viewed::Session(&s.id)));
        s.state = State::Done;
        let marks = marks.updated(&tree(&s), Some(Viewed::Session(&s.id)));
        assert!(!marks.unread(&s));
    }

    #[test]
    fn only_what_needs_the_user_is_news() {
        for state in [State::Idle, State::Working, State::Failed, State::Awaiting] {
            let s = session(Agent::Claude, state);
            let marks = Completions::default().updated(&tree(&s), None);
            assert!(!marks.unread(&s));
            assert_eq!(marks.unread_count(), 0);
        }
        for state in [State::Done, State::Waiting(Wait::Permission)] {
            let s = session(Agent::Claude, state);
            let marks = Completions::default().updated(&tree(&s), None);
            assert!(marks.unread(&s));
            assert_eq!(marks.unread_count(), 1);
        }
    }

    #[test]
    fn a_turn_that_only_reported_is_no_news_and_one_waiting_for_a_reply_is() {
        let tree = testing::tree()
            .session(testing::session("asks").cwd("/project").state(State::Done))
            .session(
                testing::session("reports")
                    .cwd("/project")
                    .state(State::Done),
            )
            .build();
        let replies: std::collections::BTreeSet<String> = ["asks".to_owned()].into();
        let marks = Completions::default().updated_judging(&tree, Some(&replies), None);
        let find = |id: &str| tree.sessions().find(|(_, s)| s.id == id).unwrap().1;
        assert!(marks.unread(find("asks")));
        assert!(!marks.unread(find("reports")));
        assert_eq!(marks.unread_count(), 1);
        // Shown, what waits for a reply is read, and stays so while it waits.
        let marks = marks.updated_judging(&tree, Some(&replies), Some(Viewed::Session("asks")));
        assert!(!marks.unread(find("asks")));
        let marks = marks.updated_judging(&tree, Some(&replies), None);
        assert!(!marks.unread(find("asks")));
    }

    #[test]
    fn a_session_that_rests_is_no_news() {
        let s = testing::session("s")
            .cwd("/project")
            .state(State::Done)
            .rest(tsumugi_model::Rest::Hibernated)
            .build();
        let marks = Completions::default().updated(&tree(&s), None);
        assert!(!marks.unread(&s));
    }

    #[test]
    fn a_worker_s_turn_that_ended_is_not_unread_though_it_was_marked_so_by_hand() {
        use tsumugi_model::SessionId;
        let opener = SessionId::new();
        let lead = testing::session("lead").cwd("/project").delegation(opener);
        let worker = testing::session("worker")
            .cwd("/project")
            .parent(opener)
            .state(State::Done)
            .build();
        let tree = testing::tree()
            .session(lead)
            .session(worker.clone())
            .build();
        let marks = Completions::default().updated(&tree, None);
        assert!(!marks.unread(&worker));
        assert_eq!(marks.unread_count(), 0);
        let marks = marks.marked_unread("worker").updated(&tree, None);
        assert!(marks.unread(&worker));
    }

    fn terminal(state: Option<State>) -> (tsumugi_model::TerminalSession, tsumugi_model::Tree) {
        let t = tsumugi_model::TerminalSession {
            state,
            ..testing::shell(7, "/project")
        };
        let anchor = session(Agent::Claude, State::Idle);
        let tree = testing::tree().session(anchor).terminal(t.clone()).build();
        assert!(tree.terminal(7).is_some());
        (t, tree)
    }

    #[test]
    fn a_terminal_s_finished_program_keeps_its_check_until_the_terminal_is_viewed() {
        let (t, tree) = terminal(Some(State::Done));
        let marks = Completions::default().updated(&tree, None);
        assert_eq!(marks.terminal_state(&t), Some(&State::Done));
        let marks = marks.updated(&tree, Some(Viewed::Terminal(7)));
        assert_eq!(marks.terminal_state(&t), Some(&State::Idle));
        let marks = marks.updated(&tree, None);
        assert_eq!(marks.terminal_state(&t), Some(&State::Idle));
    }

    #[test]
    fn a_terminal_whose_program_reports_nothing_has_no_state() {
        let (t, tree) = terminal(None);
        let marks = Completions::default().updated(&tree, Some(Viewed::Terminal(7)));
        assert_eq!(marks.terminal_state(&t), None);
    }

    #[test]
    fn viewing_a_terminal_does_not_clear_its_work_or_failure() {
        for state in [State::Working, State::Waiting(Wait::Input), State::Failed] {
            let (t, tree) = terminal(Some(state.clone()));
            let marks = Completions::default().updated(&tree, Some(Viewed::Terminal(7)));
            assert_eq!(marks.terminal_state(&t), Some(&state));
        }
    }

    #[test]
    fn a_removed_session_does_not_leave_a_seen_completion_behind() {
        let s = session(Agent::Claude, State::Done);
        let marks = Completions::default().updated(&tree(&s), Some(Viewed::Session(&s.id)));
        let marks = marks.updated(&tsumugi_model::Tree::default(), None);
        assert_eq!(marks, Completions::default());
    }

    #[test]
    fn a_completion_not_yet_seen_is_unread_and_viewing_reads_it() {
        let s = session(Agent::Claude, State::Done);
        let marks = Completions::default().updated(&tree(&s), None);
        assert!(marks.unread(&s));
        let marks = marks.updated(&tree(&s), Some(Viewed::Session(&s.id)));
        assert!(!marks.unread(&s));
        // Work that did not finish is not news.
        let idle = session(Agent::Claude, State::Idle);
        assert!(
            !Completions::default()
                .updated(&tree(&idle), None)
                .unread(&idle)
        );
    }

    #[test]
    fn a_session_marked_unread_stays_so_until_it_is_viewed_anew() {
        let s = session(Agent::Claude, State::Idle);
        let on_screen = Some(Viewed::Session(&s.id));
        let marks = Completions::default().updated(&tree(&s), on_screen);
        let marks = marks.marked_unread(&s.id).updated(&tree(&s), on_screen);
        // Still on screen, not shown anew: the mark the user made stands.
        assert!(marks.unread(&s));
        let marks = marks.updated(&tree(&s), None);
        assert!(marks.unread(&s));
        // Shown again, as when the window comes to the front, reads it.
        let marks = marks.updated(&tree(&s), on_screen);
        assert!(!marks.unread(&s));
    }

    #[test]
    fn marking_a_seen_completion_unread_makes_it_unread_again() {
        let s = session(Agent::Claude, State::Done);
        let marks = Completions::default().updated(&tree(&s), Some(Viewed::Session(&s.id)));
        let marks = marks.marked_unread(&s.id).updated(&tree(&s), None);
        assert!(marks.unread(&s));
    }

    #[test]
    fn a_removed_session_does_not_leave_an_unread_mark_behind() {
        let s = session(Agent::Claude, State::Idle);
        let marks = Completions::default()
            .marked_unread(&s.id)
            .updated(&tree(&s), None);
        let marks = marks.updated(&tsumugi_model::Tree::default(), None);
        assert_eq!(marks, Completions::default());
    }

    #[test]
    fn the_unread_are_counted_across_sessions_and_terminals() {
        let (t, tree) = terminal(Some(State::Done));
        let marks = Completions::default().updated(&tree, None);
        // The anchor session of the tree is idle.
        assert_eq!(marks.unread_count(), 1);
        let marks = marks.updated(&tree, Some(Viewed::Terminal(7)));
        assert_eq!(marks.unread_count(), 0);
        let anchor = tree.sessions().next().unwrap().1.id.clone();
        let marks = marks.marked_unread(&anchor).updated(&tree, None);
        assert_eq!(marks.unread_count(), 1);
        assert_eq!(marks.terminal_state(&t), Some(&State::Idle));
    }
}
