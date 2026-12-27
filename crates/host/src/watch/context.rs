//! How full each shown conversation's context is, for an agent whose
//! transcript does not say: asked again as the conversation moves on.

use std::time::{Duration, Instant};

use tsumugi_agents::claude::context::Fresh;
use tsumugi_protocol::{ContextRead, DetailsChange};

use std::collections::HashMap;

use tsumugi_model::Session;

use super::{Seen, Watched, shown_sessions};

/// How often the shown conversations are looked at again.
const BEAT: Duration = Duration::from_secs(3);

/// How long to sleep while no conversation is shown to ask for: a window
/// that shows one wakes it, so this is only the last resort.
const IDLE: Duration = Duration::from_secs(300);

/// A session and the conversation it holds.
type Key = (String, String);

/// What was heard for each shown conversation: each keeps a pace of its own,
/// as one shared by several would start over at every other one.
type Asked = HashMap<Key, Fresh<Key>>;

fn key_of(session: &Session) -> Key {
    (session.id.clone(), session.session_id.clone())
}

pub(super) async fn watch(mut watched: Watched) {
    let mut asked = Asked::new();
    loop {
        let shown = targets(&watched.seen());
        asked.retain(|key, _| shown.iter().any(|s| key_of(s) == *key));
        for s in &shown {
            let stats = watched
                .host()
                .work()
                .details()
                .sessions
                .get(&s.id)
                .and_then(|read| read.conversation.as_ref())
                .filter(|c| c.id == s.session_id)
                .map(|c| c.stats.clone());
            let Some(stats) = stats.filter(|stats| stats.context.is_none()) else {
                continue;
            };
            let key = key_of(s);
            let fresh = asked.entry(key.clone()).or_default();
            let mark = stats.tokens.map_or(0, |t| t.total());
            if fresh.want(&key, mark, Instant::now()) {
                let Ok(started) = crate::programs::of_session(s).await else {
                    continue;
                };
                let got = tsumugi_agents::adapter(s.agent)
                    .context(started, s, stats.model)
                    .await;
                fresh.settle(&key, Instant::now(), got);
            }
            if let Some(context) = fresh.get(&key) {
                let read = ContextRead {
                    conversation: s.session_id.clone(),
                    context,
                };
                if is_news(watched.host().work().details(), &s.id, &read) {
                    watched.record([DetailsChange::Context {
                        session: s.id.clone(),
                        context: read,
                    }]);
                }
            }
        }
        let every = if shown.is_empty() { IDLE } else { BEAT };
        watched.wait(every, |seen| waited_on(&targets(seen))).await;
    }
}

/// The sessions some window has the details open on whose agent can be
/// asked how full its context is, each once.
fn targets(seen: &[Seen]) -> Vec<Session> {
    shown_sessions(seen, |s| s.details)
        .into_iter()
        .map(|(s, _)| s)
        .filter(|s| tsumugi_agents::adapter(s.agent).capabilities().usage_limits)
        .collect()
}

/// What a change of the sessions to ask for is told by.
fn waited_on(targets: &[Session]) -> Vec<(String, String)> {
    targets
        .iter()
        .map(|s| (s.id.clone(), s.session_id.clone()))
        .collect()
}

fn is_news(held: &tsumugi_protocol::DetailsWork, session: &str, read: &ContextRead) -> bool {
    held.sessions.get(session).and_then(|s| s.context.as_ref()) != Some(read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::session;

    fn read(conversation: &str, used: u64) -> ContextRead {
        ContextRead {
            conversation: conversation.into(),
            context: (used, 200_000),
        }
    }

    fn tell(held: &mut tsumugi_protocol::DetailsWork, session: &str, read: &ContextRead) -> bool {
        let news = is_news(held, session, read);
        assert_eq!(
            news,
            held.apply(DetailsChange::Context {
                session: session.into(),
                context: read.clone()
            })
        );
        news
    }

    #[test]
    fn a_context_that_has_not_changed_is_not_told_again() {
        let mut told = tsumugi_protocol::DetailsWork::default();
        let same = read("c", 10);
        assert!(tell(&mut told, "s", &same));
        for _ in 0..3 {
            assert!(!tell(&mut told, "s", &same));
        }
    }

    #[test]
    fn a_context_whose_value_or_conversation_changed_is_told() {
        let mut told = tsumugi_protocol::DetailsWork::default();
        assert!(tell(&mut told, "s", &read("c", 10)));
        assert!(tell(&mut told, "s", &read("c", 20)));
        assert!(tell(&mut told, "s", &read("d", 20)));
        assert!(!tell(&mut told, "s", &read("d", 20)));
        assert!(tell(&mut told, "t", &read("d", 20)));
    }

    #[test]
    fn conversations_shown_together_do_not_reset_each_other_s_pace() {
        let mut asked = Asked::new();
        let keys = ["a", "b"].map(|id| key_of(&session(id).build()));
        let now = Instant::now();
        let mut due = |mark, at| {
            keys.clone().map(|key| {
                let fresh = asked.entry(key.clone()).or_default();
                let due = fresh.want(&key, mark, at);
                fresh.settle(&key, at, None);
                due
            })
        };

        assert_eq!(due(10, now), [true, true]);
        assert_eq!(due(20, now + BEAT), [false, false]);
    }

    fn window(session: &Session, details: bool) -> Seen {
        Seen {
            session: Some(session.clone()),
            sight: tsumugi_protocol::Sight {
                details,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn no_session_is_asked_for_while_no_window_has_the_details_open() {
        let claude = session("a").agent(tsumugi_model::Agent::Claude).build();
        assert!(targets(&[]).is_empty());
        assert!(targets(&[window(&claude, false)]).is_empty());
        assert_eq!(targets(&[window(&claude, true)]), [claude]);
    }

    #[test]
    fn a_session_whose_agent_cannot_be_asked_is_not_a_target() {
        let opencode = session("a").agent(tsumugi_model::Agent::OpenCode).build();
        assert!(targets(&[window(&opencode, true)]).is_empty());
    }
}
