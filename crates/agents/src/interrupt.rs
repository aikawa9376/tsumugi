//! The key that stops the turn an agent is working on.

use tsumugi_model::{Agent, Key};

/// The key that stops the turn `agent` is working on and leaves the agent
/// running; none when no key is known to do that and nothing else.
///
/// `Ctrl+C` is never one: where an agent takes it for stopping a turn, it also
/// ends the agent once pressed again or at an empty prompt, so a key pressed
/// twice by mistake would take the session away. Cursor stops a turn on it
/// alone, and a program of another kind has no key Tsumugi knows of.
pub fn interrupt_key(agent: Agent) -> Option<Key> {
    match agent {
        Agent::Claude | Agent::Codex | Agent::Antigravity | Agent::OpenCode | Agent::Pi => {
            Some(Key::new("Escape"))
        }
        Agent::Cursor | Agent::Generic => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_that_stop_a_turn_on_escape_are_sent_escape() {
        for agent in [
            Agent::Claude,
            Agent::Codex,
            Agent::Antigravity,
            Agent::OpenCode,
            Agent::Pi,
        ] {
            let key = interrupt_key(agent).unwrap_or_else(|| panic!("{agent:?} has no key"));
            assert_eq!(key, Key::new("Escape"), "{agent:?}");
        }
    }

    #[test]
    fn cursor_and_other_programs_have_no_interrupt_key_and_none_is_ctrl_c() {
        assert_eq!(interrupt_key(Agent::Cursor), None);
        assert_eq!(interrupt_key(Agent::Generic), None);
    }
}
