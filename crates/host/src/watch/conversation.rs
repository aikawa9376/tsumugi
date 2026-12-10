//! What the conversation of each session shown says: its stats, read on every
//! sheet for the usage at the panel's foot, and, while the overview is shown,
//! its links, the small copies of its images, and what it told other
//! sessions through Tsumugi; the human transcript for conversation views.

use std::collections::BTreeMap;
use std::time::Duration;

use tsumugi_agents::ConversationReader;
use tsumugi_model::links::Links;
use tsumugi_model::{ConversationStats, Session};
use tsumugi_protocol::{ConversationRead, DetailsChange, TranscriptRead};

use super::{Watched, shown_sessions};
use crate::pictures::{self, Thumbs};

type Reader = Box<dyn ConversationReader>;

pub(super) async fn watch(mut watched: Watched) {
    // A reader for each conversation shown, kept while it is.
    let mut held: Vec<(Key, Reader)> = Vec::new();
    let mut thumbs = Thumbs::new();
    loop {
        let seen = watched.seen();
        let sessions = watched.host().work().tree().sessions().to_vec();
        let mut shown = conversation_sessions(&seen, &sessions);
        let guarded = watched.budgets();
        let extra: Vec<_> = sessions
            .iter()
            .filter(|s| {
                s.delegation.is_some_and(|id| guarded.contains_key(&id))
                    && has_transcript(s)
                    && !shown.iter().any(|(other, _, _)| other.id == s.id)
            })
            .map(|s| (s.clone(), false, false))
            .collect();
        shown.extend(extra);
        held.retain(|(key, _)| shown.iter().any(|(s, _, _)| Key::of(s) == *key));
        for (s, overview, transcript) in shown {
            let transcript_shown = transcript;
            let key = Key::of(&s);
            let at = held.iter().position(|(was, _)| *was == key);
            let reader = match at {
                Some(at) => Some(held.remove(at).1),
                None => reader_of(&s).await,
            };
            let Some(reader) = reader else {
                continue;
            };
            let mut kept = std::mem::take(&mut thumbs);
            let read = crate::environment::spawn_blocking(move || {
                let mut reader = reader;
                let (links, stats) = if transcript {
                    let links = reader.read();
                    (overview.then_some(links), reader.stats())
                } else {
                    sample_conversation(&mut *reader, overview)
                };
                let messages = transcript.then(|| {
                    let messages = reader.messages();
                    let pictures = crate::transcript_pictures::kept(
                        &crate::transcript_pictures::dir(),
                        reader.pictures(),
                    );
                    (messages, pictures, reader.queued())
                });
                let links = links.map(|mut links| {
                    pictures::refresh_thumbs(&mut links.images, &mut kept);
                    links
                });
                (reader, links, stats, kept, messages)
            })
            .await;
            if let Ok((reader, links, stats, kept, messages)) = read {
                if s.delegation.is_some_and(|id| guarded.contains_key(&id))
                    && let Err(error) = super::budget::observe(
                        &watched,
                        &crate::delegation::app::root(),
                        &s,
                        stats.clone(),
                        false,
                    )
                    .await
                {
                    tracing::warn!(%error, "cannot check a session's usage limit");
                }
                super::models::note(&s.id, stats.model.as_deref());
                thumbs = kept;
                held.push((key, reader));
                let mut changes = vec![DetailsChange::Conversation {
                    session: s.id.clone(),
                    conversation: ConversationRead {
                        id: s.session_id.clone(),
                        stats,
                    },
                }];
                if transcript_shown {
                    changes.push(DetailsChange::Permission {
                        session: s.id.clone(),
                        request: crate::permissions::shown(&s).await,
                    });
                }
                if let Some((mut messages, pictures, queued)) = messages {
                    crate::asked::complete(&s, &mut messages);
                    changes.push(DetailsChange::Transcript {
                        session: s.id.clone(),
                        transcript: TranscriptRead {
                            id: s.session_id.clone(),
                            messages,
                            pictures,
                            queued,
                        },
                    });
                }
                if let Some(links) = links {
                    changes.extend(overview_changes(&s, links, &thumbs).await);
                }
                watched.record(changes);
            }
        }
        watched
            .wait(Duration::from_secs(2), |seen| {
                seen.iter()
                    .map(|s| {
                        (
                            s.session.as_ref().map(Key::of),
                            s.sight.overview,
                            s.sight.conversations.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .await;
    }
}

async fn reader_of(session: &Session) -> Option<Reader> {
    if !has_transcript(session) {
        return None;
    }
    let started = crate::programs::of_session(session).await.ok()?;
    tsumugi_agents::adapter(session.agent).transcript(&started, &crate::paths::home(), session)
}

/// The latest usage at a stop hook, where the agent may have written new
/// records since the watcher's last read.
pub(crate) async fn stats_at_stop(session: &Session) -> Option<ConversationStats> {
    let mut reader = reader_of(session).await?;
    crate::environment::spawn_blocking(move || reader.refresh_stats())
        .await
        .ok()
}

fn conversation_sessions(
    seen: &[crate::work::Seen],
    sessions: &[Session],
) -> Vec<(Session, bool, bool)> {
    let mut shown: Vec<_> = shown_sessions(seen, |_| true)
        .into_iter()
        .map(|(s, overview)| (s, overview, false))
        .collect();
    for id in seen.iter().flat_map(|s| &s.sight.conversations) {
        if let Some((_, _, transcript)) = shown.iter_mut().find(|(s, _, _)| &s.id == id) {
            *transcript = true;
        } else if let Some(s) = sessions.iter().find(|s| &s.id == id) {
            shown.push((s.clone(), false, true));
        }
    }
    shown.retain(|(s, _, _)| has_transcript(s));
    shown
}

/// What the overview shows of `session` besides its stats: its `links`,
/// with the sessions it messaged through Tsumugi among them, the small copies
/// of its images in `thumbs`, and the messages themselves.
async fn overview_changes(
    session: &Session,
    mut links: Links,
    thumbs: &Thumbs,
) -> Vec<DetailsChange> {
    let mut changes = Vec::new();
    if let Some(record) = session.delegation {
        let root = crate::delegation::app::root();
        links.peers = crate::delegation::app::peers_at(&root, record).await;
        changes.push(DetailsChange::Notes {
            session: session.id.clone(),
            notes: crate::delegation::app::notes_at(&root, record).await,
        });
    }
    let shown: BTreeMap<_, _> = links
        .images
        .iter()
        .filter_map(|f| {
            let (_, thumb) = thumbs.get(&f.path)?;
            Some((f.path.clone(), thumb.clone()))
        })
        .collect();
    changes.push(DetailsChange::Thumbs {
        session: session.id.clone(),
        thumbs: shown,
    });
    changes.push(DetailsChange::Links {
        session: session.id.clone(),
        links,
    });
    changes
}

/// Which conversation a reader reads: it changes when the session goes on
/// in another conversation, or another directory.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    agent: tsumugi_model::Agent,
    cwd: std::path::PathBuf,
    session_id: String,
}

impl Key {
    fn of(session: &Session) -> Key {
        Key {
            agent: session.agent,
            cwd: session.cwd.clone(),
            session_id: session.session_id.clone(),
        }
    }
}

/// Whether `session`'s conversation has told its id yet, which its
/// transcript is found by.
fn has_transcript(session: &Session) -> bool {
    !session.session_id.is_empty()
}

/// What `reader` says of its conversation: its links only while the overview,
/// which alone lists them, is shown.
fn sample_conversation(
    reader: &mut dyn ConversationReader,
    overview: bool,
) -> (Option<Links>, ConversationStats) {
    if overview {
        let links = reader.read();
        (Some(links), reader.stats())
    } else {
        (None, reader.refresh_stats())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::session;

    #[test]
    fn conversation_stats_refresh_on_changes_and_log_without_overview_links() {
        struct Reader(u64);

        impl ConversationReader for Reader {
            fn read(&mut self) -> Links {
                self.0 += 1;
                Links::default()
            }

            fn stats(&self) -> ConversationStats {
                ConversationStats {
                    context: Some((self.0, 100)),
                    ..Default::default()
                }
            }
        }

        let mut reader = Reader(0);
        for expected in [1, 2] {
            let (links, stats) = sample_conversation(&mut reader, false);
            assert!(links.is_none(), "only Overview needs conversation links");
            assert_eq!(stats.context, Some((expected, 100)));
        }
        assert!(sample_conversation(&mut reader, true).0.is_some());
    }

    #[test]
    fn conversation_sampling_follows_the_selected_session_and_its_transcript_id() {
        let mut session = session("shown").session_id("first").cwd("/project").build();
        let shown = session.clone();
        assert!(has_transcript(&shown), "selected session has a transcript");
        assert!(!has_transcript(&Session {
            session_id: String::new(),
            ..shown.clone()
        }));
        assert_eq!(Key::of(&shown), Key::of(&session));

        session.session_id = "resumed".into();
        assert_ne!(Key::of(&shown), Key::of(&session));
        session.cwd = "/other".into();
        assert_ne!(Key::of(&shown), Key::of(&session));
    }

    #[test]
    fn conversations_in_splits_are_read_once_independently_of_the_details_selection() {
        let a = session("a").session_id("a-conversation").build();
        let b = session("b").session_id("b-conversation").build();
        let seen = [crate::work::Seen {
            session: Some(a.clone()),
            sight: tsumugi_protocol::Sight {
                conversations: ["a".into(), "b".into()].into(),
                ..Default::default()
            },
        }];
        assert_eq!(
            conversation_sessions(&seen, &[a.clone(), b.clone()]),
            vec![(a, false, true), (b, false, true)]
        );
    }
}
