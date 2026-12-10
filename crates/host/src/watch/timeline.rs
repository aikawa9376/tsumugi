//! What the agent of each session shown recorded of its work, and what the
//! work below it comes to, while the details are open.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::time::Duration;

use tsumugi_model::SessionId;
use tsumugi_model::timeline::Entry;
use tsumugi_model::timeline::rollup::Rollup;
use tsumugi_protocol::DetailsChange;

use super::{Watched, shown_sessions};
use crate::delegation::store::Stamp;
use crate::rollup::Live;

/// What was read for one session shown, kept so that a beat that finds
/// nothing changed reads nothing and builds nothing.
#[derive(Default)]
struct Held {
    /// The newest journal call the session's own timeline was read at.
    journal: Option<i64>,
    entries: Vec<Entry>,
    /// What its rollup was built from.
    built: Option<Built>,
    rollup: Option<Rollup>,
    /// Whether a rollup was told that none has replaced.
    told_some: bool,
}

struct Built {
    stamp: Stamp,
    /// How the sessions it names stood, as a hash.
    standing: u64,
    /// The record of the session and of every node of its rollup.
    members: Vec<SessionId>,
}

pub(super) async fn watch(mut watched: Watched) {
    let mut held: HashMap<String, Held> = HashMap::new();
    loop {
        let root = crate::delegation::app::root();
        let shown = shown_sessions(&watched.seen(), |s| s.details);
        let shown_ids: HashSet<&str> = shown.iter().map(|(s, _)| s.id.as_str()).collect();
        held.retain(|session, _| shown_ids.contains(session.as_str()));
        if !shown.is_empty()
            && let Ok(stamp) = crate::delegation::app::stamp_at(&root).await
        {
            let live = live(&watched);
            let mut stale = Vec::new();
            for (session, _) in &shown {
                let Some(code) = session.code.clone() else {
                    continue;
                };
                let kept = held.entry(session.id.clone()).or_default();
                if kept.journal != Some(stamp.journal)
                    && let Ok(entries) = crate::delegation::app::timeline_at(&root, code).await
                {
                    kept.journal = Some(stamp.journal);
                    kept.entries = entries;
                }
                if let Some(record) = session.delegation
                    && kept.built.as_ref().is_none_or(|built| {
                        built.stamp != stamp
                            || built.standing != standing_hash(&built.members, &live)
                    })
                {
                    stale.push((session.id.clone(), record));
                }
            }
            if !stale.is_empty()
                && let Ok(rollups) = crate::delegation::app::rollups_at(
                    &root,
                    stale.iter().map(|(_, record)| *record).collect(),
                    live.clone(),
                )
                .await
            {
                for ((session, record), rollup) in stale.into_iter().zip(rollups) {
                    let kept = held.entry(session).or_default();
                    let members = members(record, rollup.as_ref());
                    kept.built = Some(Built {
                        stamp,
                        standing: standing_hash(&members, &live),
                        members,
                    });
                    kept.rollup = rollup;
                }
            }
            // Told on every beat, as a window that shows the session anew
            // is sent nothing but what the host tells it then. What did not
            // change is no change to a window that holds it.
            for (session, kept) in &mut held {
                if kept.journal.is_some() {
                    watched.record([DetailsChange::Timeline {
                        session: session.clone(),
                        entries: kept.entries.clone(),
                    }]);
                }
                // None is told only to clear a rollup that was told.
                if kept.rollup.is_some() || kept.told_some {
                    kept.told_some = kept.rollup.is_some();
                    watched.record([DetailsChange::TimelineRollup {
                        session: session.clone(),
                        rollup: kept.rollup.clone(),
                    }]);
                }
            }
        }
        watched
            .wait(Duration::from_secs(1), |seen| {
                seen.iter()
                    .map(|s| (s.session.as_ref().map(|s| s.id.clone()), s.sight.details))
                    .collect::<Vec<_>>()
            })
            .await;
    }
}

/// How each session that runs stands, as the host lists it now.
fn live(watched: &Watched) -> HashMap<SessionId, Live> {
    let host = watched.host();
    let tree = host.work().tree();
    let Some(listed) = &tree.listed else {
        return HashMap::new();
    };
    listed
        .sessions
        .iter()
        .filter_map(|s| {
            Some((
                s.delegation?,
                Live {
                    state: s.state.clone(),
                    awaiting_reply: tree.replies.as_ref().is_some_and(|r| r.contains(&s.id)),
                    listed: s.id.clone(),
                },
            ))
        })
        .collect()
}

/// `record` and the record of every node of `rollup`.
fn members(record: SessionId, rollup: Option<&Rollup>) -> Vec<SessionId> {
    let mut members = vec![record];
    members.extend(
        rollup
            .into_iter()
            .flat_map(Rollup::flatten)
            .filter_map(|node| node.record),
    );
    members
}

/// How `members` stand, as a hash, so that a flip of any of them is told
/// apart from a flip of a session below none of them.
fn standing_hash(members: &[SessionId], live: &HashMap<SessionId, Live>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for member in members {
        match live.get(member) {
            Some(live) => {
                1u8.hash(&mut hasher);
                live.state.word().hash(&mut hasher);
                live.awaiting_reply.hash(&mut hasher);
                live.listed.hash(&mut hasher);
            }
            None => 0u8.hash(&mut hasher),
        }
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::State;

    fn stands(state: State) -> Live {
        Live {
            state,
            awaiting_reply: false,
            listed: "a".into(),
        }
    }

    #[test]
    fn a_rollup_is_built_again_when_a_session_it_names_stands_otherwise_and_not_for_another() {
        let (named, other) = (SessionId::new(), SessionId::new());
        let mut live = HashMap::from([
            (named, stands(State::Working)),
            (other, stands(State::Working)),
        ]);
        let before = standing_hash(&[named], &live);
        live.insert(other, stands(State::Idle));
        assert_eq!(standing_hash(&[named], &live), before);
        live.insert(named, stands(State::Idle));
        assert_ne!(standing_hash(&[named], &live), before);
        live.get_mut(&named).unwrap().awaiting_reply = true;
        let waiting = standing_hash(&[named], &live);
        live.remove(&named);
        assert_ne!(standing_hash(&[named], &live), waiting);
    }

    #[test]
    fn a_rollup_names_its_session_and_every_record_in_it() {
        let record = SessionId::new();
        assert_eq!(members(record, None), [record]);
    }
}
