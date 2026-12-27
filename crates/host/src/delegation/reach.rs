//! Which sessions reached Tsumugi's MCP server during this work-host run, kept
//! in memory only: a record in the state database would raise its schema
//! version, which is what stops sessions of a work host that is replaced.
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use tsumugi_model::{Agent, SessionId};

/// Why a session cannot use Tsumugi's MCP tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoMcp {
    /// It runs as a command agent, which is given no server.
    Command,
    /// Its bridge spoke another protocol version than this work host.
    OtherVersion,
    /// It started during this work-host run and never asked for anything
    /// through a bridge.
    NeverConnected,
}

impl NoMcp {
    /// What a supervisor is told of it.
    pub fn told(self) -> &'static str {
        match self {
            Self::Command => {
                "mcp: unavailable\nIt runs as a command agent, which loads no Tsumugi MCP server, \
                 so it cannot call `report_done`, `ask_opener` or `send`: read its console."
            }
            Self::OtherVersion => {
                "mcp: unavailable\nIts MCP bridge speaks another protocol version than this work host, \
                 so it cannot call `report_done`, `ask_opener` or `send`: start it again from the installed Tsumugi."
            }
            Self::NeverConnected => {
                "mcp: unavailable\nIt never connected to Tsumugi's MCP server since this work host started, \
                 so it cannot call `report_done`, `ask_opener` or `send`: read its console."
            }
        }
    }

    /// Whether a worker held at a dialog may lack it only for now: its agent
    /// connects once it is past its startup dialogs.
    pub fn may_be_early(self) -> bool {
        self == Self::NeverConnected
    }
}

#[derive(Debug, Default)]
pub struct Reach {
    started: HashSet<SessionId>,
    reached: HashSet<SessionId>,
    other_version: HashSet<SessionId>,
}

impl Reach {
    fn discard_ended(&mut self, ended: impl IntoIterator<Item = SessionId>) {
        for id in ended {
            self.started.remove(&id);
            self.reached.remove(&id);
            self.other_version.remove(&id);
        }
    }

    /// `id` started during this run.
    pub fn started(&mut self, id: SessionId) {
        self.started.insert(id);
    }

    /// `id` asked for something through its bridge.
    pub fn reached(&mut self, id: SessionId) {
        self.reached.insert(id);
    }

    /// `id` spoke another protocol version.
    pub fn other_version(&mut self, id: SessionId) {
        self.other_version.insert(id);
    }

    /// Why the session `id` of `agent` cannot use Tsumugi's MCP tools, none
    /// while it can or is not known to be unable.
    pub fn lacking(&self, id: SessionId, agent: Agent) -> Option<NoMcp> {
        if agent == Agent::Generic {
            return Some(NoMcp::Command);
        }
        if self.reached.contains(&id) {
            return None;
        }
        if self.other_version.contains(&id) {
            return Some(NoMcp::OtherVersion);
        }
        self.started.contains(&id).then_some(NoMcp::NeverConnected)
    }
}

static REACH: LazyLock<Mutex<Reach>> = LazyLock::new(Default::default);

fn with<T>(f: impl FnOnce(&mut Reach) -> T) -> T {
    f(&mut REACH.lock().unwrap_or_else(|e| e.into_inner()))
}

// REACH spans environments. Absence from one listing says nothing about
// a session in another environment.
pub(super) fn discard_ended(records: &[super::Session]) {
    with(|reach| reach.discard_ended(records.iter().filter(|s| s.ended).map(|s| s.id)));
}

pub fn started(id: SessionId) {
    with(|reach| reach.started(id));
}

pub fn reached(id: SessionId) {
    with(|reach| reach.reached(id));
}

pub fn other_version(id: SessionId) {
    with(|reach| reach.other_version(id));
}

pub fn lacking(id: SessionId, agent: Agent) -> Option<NoMcp> {
    with(|reach| reach.lacking(id, agent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweeping_one_environment_keeps_the_reach_of_another() {
        let mut reach = Reach::default();
        let ended = SessionId::new();
        let elsewhere = SessionId::new();
        for id in [ended, elsewhere] {
            reach.started(id);
            reach.other_version(id);
            reach.reached(id);
        }
        reach.discard_ended([ended]);
        for ids in [reach.started, reach.other_version, reach.reached] {
            assert_eq!(ids, HashSet::from([elsewhere]));
        }
    }

    #[test]
    fn a_command_agent_never_has_mcp() {
        let mut reach = Reach::default();
        let id = SessionId::new();
        reach.started(id);
        reach.reached(id);

        assert_eq!(reach.lacking(id, Agent::Generic), Some(NoMcp::Command));
        assert_eq!(reach.lacking(id, Agent::Claude), None);
    }

    #[test]
    fn a_session_started_in_this_run_that_never_asked_has_not_connected() {
        let mut reach = Reach::default();
        let (silent, asked, older) = (SessionId::new(), SessionId::new(), SessionId::new());
        reach.started(silent);
        reach.started(asked);
        reach.reached(asked);

        assert_eq!(
            reach.lacking(silent, Agent::Claude),
            Some(NoMcp::NeverConnected)
        );
        assert_eq!(reach.lacking(asked, Agent::Claude), None);
        // One that started before this work host did is not known to lack it.
        assert_eq!(reach.lacking(older, Agent::Claude), None);
    }

    #[test]
    fn a_session_whose_bridge_spoke_another_version_is_told_apart_until_it_reaches() {
        let mut reach = Reach::default();
        let id = SessionId::new();
        reach.other_version(id);
        assert_eq!(reach.lacking(id, Agent::Codex), Some(NoMcp::OtherVersion));

        reach.reached(id);

        assert_eq!(reach.lacking(id, Agent::Codex), None);
    }
}
