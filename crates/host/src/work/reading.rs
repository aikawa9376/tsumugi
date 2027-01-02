//! The terminals opened and closed while the list of them is being read. A
//! reading takes long after it asked the terminal host what runs, so what
//! happened since wins over what it found.

use std::collections::BTreeSet;

use tsumugi_model::TerminalSession;
use tsumugi_protocol::{Listed, Sight, TreeChange};

use super::{Host, Sent};

/// Kept only while a reading runs, so it never grows past one.
#[derive(Debug, Default)]
pub(super) struct Since {
    opened: Vec<TerminalSession>,
    closed: BTreeSet<u128>,
}

impl Since {
    pub(super) fn opened(&mut self, terminal: &TerminalSession) {
        if !self.opened.iter().any(|t| t.id == terminal.id) {
            self.opened.push(terminal.clone());
        }
    }

    pub(super) fn closed(&mut self, id: u128) {
        self.closed.insert(id);
    }

    /// Bring `listed` up to now. A terminal both opened and closed is closed,
    /// in whichever order the host was told: no id is used twice.
    fn correct(&self, listed: &mut Listed) {
        if self.opened.is_empty() && self.closed.is_empty() {
            return;
        }
        let terminals = &mut listed.terminals;
        for terminal in &self.opened {
            if !terminals.iter().any(|t| t.id == terminal.id) {
                terminals.push(terminal.clone());
            }
        }
        terminals.retain(|t| !self.closed.contains(&t.id));
        listed.tree = listed.tree.with_terminals(&listed.terminals);
    }
}

impl Host {
    /// The sessions and terminals are about to be read, by the one watcher
    /// that lists them. Called before the terminal host is asked.
    pub(crate) fn begin_reading(&mut self) {
        self.since = Some(Since::default());
    }

    /// That reading is recorded, or failed.
    pub(crate) fn end_reading(&mut self) {
        self.since = None;
    }

    /// Record what the reading found, for the windows whose sight `to` takes.
    pub(crate) fn record_listed(
        &mut self,
        mut listed: Listed,
        to: impl Fn(&Sight) -> bool,
    ) -> Vec<Sent> {
        if let Some(since) = &self.since {
            since.correct(&mut listed);
        }
        let listed = Box::new(listed);
        self.record_to([TreeChange::Listed { listed }], to)
    }
}
