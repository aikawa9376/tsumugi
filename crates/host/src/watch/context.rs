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

pub(super) async fn watch(mut watched: Watched) {
    let mut asked = Fresh::<(String, String)>::default();
    let mut told: HashMap<String, ContextRead> = HashMap::new();
    loop {
        let shown = targets(&watched.seen());
        told.retain(|id, _| shown.iter().any(|s| &s.id == id));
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
            let key = (s.id.clone(), s.session_id.clone());
            let mark = stats.tokens.map_or(0, |t| t.total());
            if asked.want(&key, mark, Instant::now()) {
                let Ok(started) = crate::programs::of_session(s).await else {
                    continue;
                };
                let got = tsumugi_agents::adapter(s.agent)
                    .context(started, s, stats.model)
                    .await;
                asked.settle(&key, Instant::now(), got);
            }
            if let Some(context) = asked.get(&key) {
                let read = ContextRead {
                    conversation: s.session_id.clone(),
                    context,
                };
                if is_news(&mut told, &s.id, &read) {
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

/// Whether `read` differs from what was last told for `session`, which it
/// then becomes.
fn is_news(told: &mut HashMap<String, ContextRead>, session: &str, read: &ContextRead) -> bool {
    if told.get(session) == Some(read) {
        return false;
    }
    told.insert(session.to_string(), read.clone());
    true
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

    #[test]
    fn a_context_that_has_not_changed_is_not_told_again() {
        let mut told = HashMap::new();
        let same = read("c", 10);
        assert!(is_news(&mut told, "s", &same));
        for _ in 0..3 {
            assert!(!is_news(&mut told, "s", &same));
        }
    }

    #[test]
    fn a_context_whose_value_or_conversation_changed_is_told() {
        let mut told = HashMap::new();
        assert!(is_news(&mut told, "s", &read("c", 10)));
        assert!(is_news(&mut told, "s", &read("c", 20)));
        assert!(is_news(&mut told, "s", &read("d", 20)));
        assert!(!is_news(&mut told, "s", &read("d", 20)));
        assert!(is_news(&mut told, "t", &read("d", 20)));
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
