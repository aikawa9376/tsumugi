//! Whether the session a window's console shows has a dialog of its
//! agent's own open, such as the picker `/model` opens, which takes every key:
//! judged by the agent's adapter from the session's screen, read again each
//! time that window draws it anew, and told that window. An agent reports
//! no status for a dialog it opens itself, so only its screen tells.

use std::collections::VecDeque;
use std::time::Duration;

use tsumugi_model::Agent;
use tsumugi_model::daemon::id_of;
use tsumugi_protocol::{ConsoleChange, Dialog};

use tokio::sync::mpsc::UnboundedReceiver;

use super::Watched;
use crate::work::Redrawn;

/// How long the daemon is given to show a screen.
const VISIBLE_WAIT: Duration = Duration::from_millis(300);

async fn next_redraw(
    redraws: &mut UnboundedReceiver<Redrawn>,
    pending: &mut VecDeque<Redrawn>,
) -> Option<Redrawn> {
    if pending.is_empty() {
        pending.push_back(redraws.recv().await?);
    }
    // Include arrivals during the last read without letting a busy session
    // postpone another window's turn indefinitely.
    for _ in 0..redraws.len() {
        let Ok(latest) = redraws.try_recv() else {
            break;
        };
        if let Some(old) = pending
            .iter_mut()
            .find(|r| r.window == latest.window && r.session == latest.session)
        {
            *old = latest;
        } else {
            pending.push_back(latest);
        }
    }
    pending.pop_front()
}

pub(super) async fn watch(watched: Watched, mut redraws: UnboundedReceiver<Redrawn>) {
    let daemon = crate::daemon::daemon();
    let mut pending = VecDeque::new();
    while let Some(Redrawn {
        window,
        session,
        agent,
    }) = next_redraw(&mut redraws, &mut pending).await
    {
        let Some(id) = id_of(&session) else {
            continue;
        };
        let Ok(Ok(lines)) = tokio::time::timeout(VISIBLE_WAIT, daemon.visible(id)).await else {
            continue;
        };
        let open = dialog_open(agent, &lines);
        watched.record_for(
            window,
            [ConsoleChange::Dialog {
                dialog: Dialog { session, open },
            }],
        );
    }
}

/// Whether `lines`, a screen of a session of `agent`, show a dialog of the
/// agent's own.
fn dialog_open(agent: Agent, lines: &[String]) -> bool {
    tsumugi_agents::adapter(agent).dialog_open(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude_screen(name: &str) -> Vec<String> {
        let path = format!(
            "{}/../agents/tests/screens/{name}.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .lines()
            .map(String::from)
            .collect()
    }

    #[tokio::test]
    async fn only_the_latest_redraw_per_window_and_session_is_read_even_after_a_slow_read() {
        use crate::work::WindowId;
        let redraw = |window, session: &str, agent| Redrawn {
            window: WindowId(window),
            session: session.into(),
            agent,
        };
        let (send, mut redraws) = tokio::sync::mpsc::unbounded_channel();
        let mut pending = VecDeque::new();
        let first = redraw(1, "a", Agent::Claude);
        let other_window = redraw(2, "a", Agent::Claude);
        send.send(first.clone()).unwrap();
        send.send(redraw(1, "b", Agent::Codex)).unwrap();
        send.send(other_window.clone()).unwrap();
        assert_eq!(
            next_redraw(&mut redraws, &mut pending).await,
            Some(first.clone())
        );

        // While the first read waits, B opens Claude's model picker.
        let picker = redraw(1, "b", Agent::Claude);
        send.send(picker.clone()).unwrap();
        send.send(first.clone()).unwrap();
        send.send(first.clone()).unwrap();
        drop(send);
        let latest = next_redraw(&mut redraws, &mut pending).await.unwrap();
        assert_eq!(latest, picker);
        assert!(dialog_open(latest.agent, &claude_screen("model")));
        assert_eq!(
            next_redraw(&mut redraws, &mut pending).await,
            Some(other_window)
        );
        assert_eq!(next_redraw(&mut redraws, &mut pending).await, Some(first));
        assert!(next_redraw(&mut redraws, &mut pending).await.is_none());
    }

    #[test]
    fn a_screen_is_judged_by_the_adapter_of_the_agent_the_session_runs() {
        assert!(dialog_open(Agent::Claude, &claude_screen("model")));
        assert!(!dialog_open(Agent::Claude, &claude_screen("input")));
        assert!(!dialog_open(Agent::Codex, &claude_screen("input")));
    }

    #[test]
    fn a_clipped_permission_keeps_the_hook_waiting_until_the_input_returns() {
        use crate::hooked::{Tells, Told};
        use std::time::Instant;
        use tsumugi_model::{State, Wait};

        let lines = claude_screen("claude-clipped-permission");
        let adapter = tsumugi_agents::adapter(Agent::Claude);
        let seen = adapter.screen_state(&lines);
        let waiting = State::Waiting(Wait::Permission);
        assert!(dialog_open(Agent::Claude, &lines));
        assert_eq!(seen.as_ref(), Some(&waiting));
        let mut tells = Tells::default();
        let start = Instant::now();
        tells.tell("s", Told::Permission, start);
        let later = start + Duration::from_secs(30);
        assert_eq!(
            tells
                .adjust("s", &State::Working, seen.as_ref(), later)
                .unwrap()
                .state,
            waiting
        );

        let quoted = [lines, vec!["❯ ready".into(), "─".repeat(40)]].concat();
        assert!(!dialog_open(Agent::Claude, &quoted));
        let idle = adapter.screen_state(&quoted);
        assert_eq!(idle, Some(State::Idle));
        assert!(
            tells
                .adjust("s", &State::Working, idle.as_ref(), later)
                .is_none()
        );
    }
}
