//! The prompts suggested for the sessions a window asks them for, which the
//! Android app offers: the one the agent shows in its own input, read off its
//! screen once its turn has ended, and the few a model makes of its last
//! words. Nothing is read for a session no window asks for, nor while the
//! suggestions are off, and a model is run once for a turn that ended.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Semaphore;
use tsumugi_model::Session;
use tsumugi_model::daemon::id_of;
use tsumugi_protocol::{DetailsChange, SuggestionsRead};

use super::Watched;
use crate::settings::SuggestionsSettings;

/// How long the daemon is given to show a screen.
const VISIBLE_WAIT: Duration = Duration::from_millis(300);

/// How long the agent is given to draw its suggestion after a turn ends.
const OWN_WITHIN: Duration = Duration::from_secs(60);

/// How long a model is given to answer.
const MODEL_WITHIN: Duration = Duration::from_secs(90);

/// Models run one at a time, so that many turns ending at once cost no burst.
static MODELS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(1));

/// What is known of the turn of a conversation that last ended.
struct Memo {
    conversation: String,
    turn: usize,
    since: Instant,
    own: Option<String>,
    generated: Arc<Mutex<Option<Vec<String>>>>,
    started: bool,
}

pub(super) async fn watch(mut watched: Watched) {
    let daemon = crate::daemon::daemon();
    let mut memos: HashMap<String, Memo> = HashMap::new();
    let mut told: HashMap<String, SuggestionsRead> = HashMap::new();
    loop {
        let asked = asked(&watched.seen());
        let settings = crate::settings::current();
        let mut changes = Vec::new();
        for gone in told
            .keys()
            .filter(|id| !asked.contains(*id))
            .cloned()
            .collect::<Vec<_>>()
        {
            told.remove(&gone);
            changes.push(DetailsChange::Suggestions {
                session: gone,
                suggestions: None,
            });
        }
        // Returning to the same turn should reuse its answer.
        {
            let host = watched.host();
            let work = host.work();
            memos.retain(|id, _| work.tree().sessions().iter().any(|s| &s.id == id));
        }
        for id in &asked {
            let ended = ended(&watched, id);
            let read = match (settings.suggestions.enabled, ended) {
                (true, Some((session, conversation, turn, said))) => {
                    let memo = memos
                        .entry(id.clone())
                        .or_insert_with(|| fresh(&conversation, turn));
                    memo.follow_turn(&conversation, turn);
                    follow(&daemon, &session, memo).await;
                    start(&settings, &settings.suggestions, memo, said);
                    Some(read_of(memo))
                }
                _ => None,
            };
            if told.get(id) != read.as_ref() {
                match &read {
                    Some(read) => told.insert(id.clone(), read.clone()),
                    None => told.remove(id),
                };
                changes.push(DetailsChange::Suggestions {
                    session: id.clone(),
                    suggestions: read,
                });
            }
        }
        if !changes.is_empty() {
            watched.record(changes);
        }
        watched
            .wait(Duration::from_secs(2), |seen| {
                seen.iter()
                    .map(|s| s.sight.suggestions.clone())
                    .collect::<Vec<_>>()
            })
            .await;
    }
}

/// The sessions some window asks suggestions for.
fn asked(seen: &[crate::work::Seen]) -> BTreeSet<String> {
    seen.iter()
        .flat_map(|s| s.sight.suggestions.iter().cloned())
        .collect()
}

/// `id`'s session, its conversation, the number of messages and the last
/// words of the turn that ended, while a turn has ended on words.
fn ended(watched: &Watched, id: &str) -> Option<(Session, String, usize, String)> {
    let host = watched.host();
    let work = host.work();
    let session = work.tree().sessions().iter().find(|s| s.id == id)?;
    if !crate::suggestions::at_end_of_turn(session) {
        return None;
    }
    let read = work.details().sessions.get(id)?.transcript.as_ref()?;
    // A transcript of another conversation is not of this turn.
    if read.id != session.session_id {
        return None;
    }
    let (turn, said) = crate::suggestions::said(read)?;
    Some((session.clone(), read.id.clone(), turn, said.to_string()))
}

impl Memo {
    fn follow_turn(&mut self, conversation: &str, turn: usize) {
        if self.conversation != conversation || self.turn != turn {
            *self = fresh(conversation, turn);
        }
    }
}

fn fresh(conversation: &str, turn: usize) -> Memo {
    Memo {
        conversation: conversation.into(),
        turn,
        since: Instant::now(),
        own: None,
        generated: Arc::default(),
        started: false,
    }
}

fn read_of(memo: &Memo) -> SuggestionsRead {
    let mut generated = memo
        .generated
        .lock()
        .expect("the generated prompts' lock")
        .clone()
        .unwrap_or_default();
    // What the agent suggests is not offered twice.
    generated.retain(|g| memo.own.as_deref() != Some(g.as_str()));
    SuggestionsRead {
        conversation: memo.conversation.clone(),
        turn: memo.turn,
        own: memo.own.clone(),
        generated,
    }
}

/// Read the agent's own suggestion off the screen of `session` while it may
/// still be drawn: only an idle session shows one, and it comes a moment after
/// the turn ends.
async fn follow(daemon: &tsumugi_term::Daemon, session: &Session, memo: &mut Memo) {
    if memo.own.is_some()
        || memo.since.elapsed() > OWN_WITHIN
        || session.state != tsumugi_model::State::Idle
    {
        return;
    }
    let Some(id) = id_of(&session.id) else {
        return;
    };
    let Ok(Ok(rows)) = tokio::time::timeout(VISIBLE_WAIT, daemon.visible_styled(id)).await else {
        return;
    };
    memo.own = tsumugi_agents::adapter(session.agent).suggested_prompt(&rows);
}

/// Run the model chosen once for the turn `memo` is of, if one is chosen.
fn start(
    all: &crate::settings::Settings,
    settings: &SuggestionsSettings,
    memo: &mut Memo,
    said: String,
) {
    let Some(generator) = settings.generator.clone() else {
        return;
    };
    if std::mem::replace(&mut memo.started, true) {
        return;
    }
    let slot = memo.generated.clone();
    let all = all.clone();
    crate::environment::spawn(async move {
        let _turn = MODELS.acquire().await;
        let prompts = crate::suggestions::made(
            |prompt| async move {
                let id = generator.profile.unwrap_or_else(|| all.profile.clone());
                let context = crate::programs::for_profile(&all, &id)?;
                let dir = crate::paths::scratch_dir();
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let model = tsumugi_agents::oneshot::model_args(context.agent(), &generator.model);
                tsumugi_agents::oneshot::generate_within(
                    &context,
                    &dir,
                    &model,
                    &prompt,
                    MODEL_WITHIN,
                )
                .await
            },
            &said,
        )
        .await;
        *slot.lock().expect("the generated prompts' lock") = Some(prompts);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::Seen;
    use tsumugi_protocol::Sight;

    #[test]
    fn what_the_agent_suggests_is_not_offered_twice() {
        let mut memo = fresh("c", 4);
        memo.own = Some("Run the tests".into());
        *memo.generated.lock().unwrap() = Some(vec!["Run the tests".into(), "Commit it".into()]);
        let read = read_of(&memo);
        assert_eq!(read.own.as_deref(), Some("Run the tests"));
        assert_eq!(read.generated, ["Commit it"]);
        assert_eq!((read.conversation.as_str(), read.turn), ("c", 4));
    }

    #[test]
    fn only_the_sessions_a_window_asks_for_are_read() {
        let window = |asks: &[&str]| Seen {
            sight: Sight {
                suggestions: asks.iter().map(|s| s.to_string()).collect(),
                conversations: ["viewed".into()].into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let seen = [window(&["a"]), window(&["b", "a"]), window(&[])];
        assert_eq!(
            asked(&seen),
            BTreeSet::from(["a".to_string(), "b".to_string()])
        );
    }

    #[test]
    fn returning_to_the_same_turn_reuses_the_started_model() {
        let mut memo = fresh("c", 2);
        memo.started = true;
        memo.follow_turn("c", 2);
        assert!(memo.started);
        memo.follow_turn("c", 3);
        assert!(!memo.started);
    }

    #[test]
    fn no_model_is_run_until_one_is_chosen() {
        let all = crate::settings::Settings::default();
        let mut memo = fresh("c", 2);
        start(
            &all,
            &SuggestionsSettings::default(),
            &mut memo,
            "done".into(),
        );
        assert!(!memo.started, "no model is chosen, so none is run");
    }
}
