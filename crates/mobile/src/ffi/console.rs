//! What the pause button and the console view call. Each method sends at most
//! one ask on the live route, only to a work machine that advertised the asks
//! and for a session the route lists, and leaves every verdict to the core
//! module, which the screens only draw.

use super::*;
use crate::console::{
    ConsoleKey, ConsoleReadOutcome, ConsoleSendOutcome, can_interrupt_session, finish_read,
    finish_send,
};
use crate::manage::{self, Reached, reached_change, reached_read};
use tsumugi_protocol::MAX_SESSION_KEYS;

fn input_unsupported() -> ConsoleSendOutcome {
    ConsoleSendOutcome::Unsupported {
        why: "Update the work machine for text and extra keys".into(),
    }
}

const TERMINALS_TOO_OLD: &str = "The work machine is too old to show terminals; update it.";

impl WorkWatch {
    fn terminal_route(
        &self,
        generation: &str,
        id: &str,
        input: bool,
    ) -> Result<(Arc<SelectedRoute>, u128), Box<Reached>> {
        let state = self.state.lock().unwrap();
        let live = state
            .live
            .as_ref()
            .filter(|live| live.route.generation == generation)
            .ok_or_else(|| Box::new(Reached::Failed(manage::DISCONNECTED.into())))?;
        if !live.terminal_console_supported {
            return Err(Box::new(Reached::Unsupported));
        }
        let entry = live
            .terminals
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| Box::new(Reached::Failed("The terminal is no longer listed".into())))?;
        if input && !entry.running {
            return Err(Box::new(Reached::Failed(
                "The terminal program has exited".into(),
            )));
        }
        let id = tsumugi_model::daemon::id_of(id)
            .ok_or_else(|| Box::new(Reached::Failed("Invalid terminal ID".into())))?;
        Ok((live.route.clone(), id))
    }

    /// The live route of `generation` and the entry of `session` on it, or
    /// what stops the ask before anything is sent.
    fn console_route(
        &self,
        generation: &str,
        session: &str,
    ) -> Result<(Arc<SelectedRoute>, SessionEntry, bool), Box<Reached>> {
        let state = self.state.lock().unwrap();
        let live = state
            .live
            .as_ref()
            .filter(|live| live.route.generation == generation)
            .ok_or_else(|| Box::new(Reached::Failed(manage::DISCONNECTED.into())))?;
        if !live.console_supported {
            return Err(Box::new(Reached::Unsupported));
        }
        let entry = live
            .sessions
            .iter()
            .find(|entry| entry.session == session)
            .ok_or_else(|| {
                Box::new(Reached::Failed(
                    "The session is not on the work machine any more".into(),
                ))
            })?;
        Ok((
            live.route.clone(),
            entry.clone(),
            live.console_input_supported,
        ))
    }
}

impl Phone {
    fn terminal_ask(
        &self,
        watch: &WorkWatch,
        generation: &str,
        id: &str,
        input: bool,
        make: impl FnOnce(u128) -> Ask,
    ) -> Reached {
        let (route, id) = match watch.terminal_route(generation, id, input) {
            Ok(found) => found,
            Err(reached) => return *reached,
        };
        let (sent, current) = self.console_ask(watch, generation, &route, make(id));
        if input {
            reached_change(sent)
        } else {
            reached_read(sent, current)
        }
    }

    fn console_ask(
        &self,
        watch: &WorkWatch,
        generation: &str,
        route: &Arc<SelectedRoute>,
        ask: Ask,
    ) -> (link::manage::Sent, bool) {
        let current = || {
            watch
                .live_route(generation)
                .is_some_and(|live| Arc::ptr_eq(&live, route))
        };
        let sent = self.runtime.block_on(link::console::send(
            &route.remote,
            &route.identity,
            ask,
            current,
        ));
        (sent, current())
    }
}

fn terminal_send(reached: Reached) -> ConsoleSendOutcome {
    match reached {
        Reached::Unsupported => ConsoleSendOutcome::Unsupported {
            why: TERMINALS_TOO_OLD.into(),
        },
        other => finish_send(other),
    }
}

fn check_keys(keys: &[ConsoleKey]) -> Option<ConsoleSendOutcome> {
    (keys.is_empty() || keys.len() > MAX_SESSION_KEYS).then(|| {
        finish_send(Reached::Failed(format!(
            "One to {MAX_SESSION_KEYS} keys are sent at once"
        )))
    })
}

#[uniffi::export]
impl Phone {
    pub fn read_terminal_screen(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
    ) -> ConsoleReadOutcome {
        match self.terminal_ask(&watch, &generation, &id, false, |id| {
            Ask::ReadTerminalScreen { id }
        }) {
            Reached::Unsupported => ConsoleReadOutcome::Unsupported {
                why: TERMINALS_TOO_OLD.into(),
            },
            other => finish_read(other),
        }
    }

    pub fn send_terminal_text(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        text: String,
        submit: bool,
    ) -> ConsoleSendOutcome {
        if let Err(why) = tsumugi_protocol::validate_session_text(&text) {
            return finish_send(Reached::Failed(why.into()));
        }
        terminal_send(self.terminal_ask(&watch, &generation, &id, true, |id| {
            Ask::SendTerminalText {
                id,
                text: tsumugi_protocol::Secret::new(text),
                submit,
            }
        }))
    }

    pub fn send_terminal_keys(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        keys: Vec<ConsoleKey>,
    ) -> ConsoleSendOutcome {
        if let Some(error) = check_keys(&keys) {
            return error;
        }
        terminal_send(self.terminal_ask(&watch, &generation, &id, true, |id| {
            Ask::SendTerminalKeys {
                id,
                keys: keys.into_iter().map(Into::into).collect(),
            }
        }))
    }

    /// Pause the session, which stops the turn it works on with its agent's
    /// own key. Called off the main thread, and only while
    /// `can_interrupt_session` holds of the session and
    /// `WorkWatch::console_supported` does.
    pub fn interrupt_session(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> ConsoleSendOutcome {
        let (route, entry, _) = match watch.console_route(&generation, &session) {
            Ok(found) => found,
            Err(reached) => return finish_send(*reached),
        };
        if !can_interrupt_session(entry.agent_key, entry.state) {
            return finish_send(Reached::Failed("The session is not working".into()));
        }
        let ask = Ask::InterruptSession { session };
        let (sent, _) = self.console_ask(&watch, &generation, &route, ask);
        finish_send(reached_change(sent))
    }

    /// The rows of the session's console as drawn now, in the console's own
    /// size. Called off the main thread, only while the view is shown.
    pub fn read_session_screen(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
    ) -> ConsoleReadOutcome {
        let route = match watch.console_route(&generation, &session) {
            Ok((route, _, _)) => route,
            Err(reached) => return finish_read(*reached),
        };
        let ask = Ask::ReadSessionScreen { session };
        let (sent, current) = self.console_ask(&watch, &generation, &route, ask);
        finish_read(reached_read(sent, current))
    }

    pub fn send_session_text(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        text: String,
        submit: bool,
    ) -> ConsoleSendOutcome {
        let (route, _, extended) = match watch.console_route(&generation, &session) {
            Ok(found) => found,
            Err(reached) => return finish_send(*reached),
        };
        if !extended {
            return input_unsupported();
        }
        if let Err(why) = tsumugi_protocol::validate_session_text(&text) {
            return finish_send(Reached::Failed(why.into()));
        }
        let ask = Ask::SendSessionText {
            session,
            text: tsumugi_protocol::Secret::new(text),
            submit,
        };
        let (sent, _) = self.console_ask(&watch, &generation, &route, ask);
        finish_send(reached_change(sent))
    }

    /// Send `keys` in order to the session's console. Called off the main
    /// thread; the screen reads the console again once they are sent.
    pub fn send_session_keys(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        keys: Vec<ConsoleKey>,
    ) -> ConsoleSendOutcome {
        if let Some(error) = check_keys(&keys) {
            return error;
        }
        let (route, _, extended) = match watch.console_route(&generation, &session) {
            Ok(found) => found,
            Err(reached) => return finish_send(*reached),
        };
        if !keys
            .iter()
            .all(|key| crate::console::console_key_allowed(*key, extended))
        {
            return input_unsupported();
        }
        let ask = Ask::SendSessionKeys {
            session,
            keys: keys.into_iter().map(Into::into).collect(),
        };
        let (sent, _) = self.console_ask(&watch, &generation, &route, ask);
        finish_send(reached_change(sent))
    }
}
