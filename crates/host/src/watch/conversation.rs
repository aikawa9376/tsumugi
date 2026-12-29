//! What the conversation of each session shown says: its stats, read on every
//! sheet for the usage at the panel's foot, and, while the overview is shown,
//! its links, the small copies of its images, and what it told other
//! sessions through Tsumugi; the human transcript for conversation views.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tsumugi_agents::ConversationReader;
use tsumugi_model::links::Links;
use tsumugi_model::{ConversationStats, Session, SessionCode, SessionId, State};
use tsumugi_protocol::{ConversationRead, DetailsChange, TranscriptRead};

use super::{Watched, shown_sessions};
use crate::pictures::{self, Thumbs};
use crate::work::Seen;

type ImageStamps = HashMap<PathBuf, Option<pictures::Stamp>>;

fn images_changed(images: &ImageStamps) -> bool {
    images
        .iter()
        .any(|(path, was)| pictures::stamp(path) != *was)
}

fn stamp_pictures(pictures: &mut [tsumugi_protocol::MessagePictures], images: &mut ImageStamps) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    for picture in pictures {
        picture.stamps.clear();
        for path in &picture.paths {
            if let Some(stamp) = images
                .entry(path.clone())
                .or_insert_with(|| pictures::stamp(path))
            {
                let mut hash = DefaultHasher::new();
                stamp.hash(&mut hash);
                picture.stamps.insert(path.clone(), hash.finish());
            }
        }
    }
}

type Reader = Box<dyn ConversationReader>;

struct Held {
    session: Session,
    sampled_tokens: bool,
    key: Key,
    reader: Reader,
    last: Option<Sample>,
    images: ImageStamps,
    cached: Vec<PathBuf>,
    headers: Headers,
    had_permission: bool,
    /// The codes the messages last read quote.
    quoted: BTreeSet<SessionCode>,
}

#[derive(Clone, Default, PartialEq)]
struct Sample {
    stamp: Option<u64>,
    sights: Vec<u64>,
    full: bool,
    again: u64,
    question: Option<(String, serde_json::Value)>,
    notes: Option<(SessionId, [Option<pictures::Stamp>; 2])>,
    budget: Option<(SessionId, State)>,
    /// What waits in the host's queue, which no transcript tells of.
    queued: (Vec<String>, Vec<u64>),
}

fn usage_sample(s: &Session, stats: ConversationStats) -> (ConversationStats, Option<String>) {
    let effort = stats
        .effort
        .as_deref()
        .or_else(|| s.launch_effort(Some(&stats)))
        .map(str::to_owned);
    (stats, effort)
}

fn needs_read(last: Option<&Sample>, now: &Sample) -> bool {
    now.stamp.is_none() || last != Some(now)
}

pub(super) async fn watch(mut watched: Watched) {
    let mut readers = HashMap::<String, Held>::new();
    let mut pending = HashMap::new();
    let mut flush = std::time::Instant::now();
    let mut thumbs = Thumbs::new();
    let mut next_cleanup = std::time::Instant::now();
    loop {
        if std::time::Instant::now() >= next_cleanup {
            let active = readers
                .values()
                .flat_map(|r| r.cached.iter().cloned())
                .collect();
            let dir = crate::transcript_pictures::dir();
            let _ = crate::environment::spawn_blocking(move || {
                crate::transcript_pictures::prune(&dir, &active, 100 << 20);
            })
            .await;
            next_cleanup = std::time::Instant::now() + Duration::from_secs(3600);
        }
        let seen = watched.seen();
        let again = watched.read_request();
        let guarded = watched.budgets();
        let shown = conversation_sessions(&seen, watched.host().work().tree().sessions(), &guarded);
        let finished: Vec<_> = readers
            .extract_if(|id, held| {
                !shown
                    .iter()
                    .any(|(s, ..)| id == &s.id && held.key == Key::of(s))
            })
            .map(|(_, held)| held)
            .collect();
        if !finished.is_empty() {
            // Drain the incremental reader once before dropping it. The last
            // transcript write may have raced the terminal's disappearance.
            if let Ok(last) = crate::environment::spawn_blocking(move || {
                finished
                    .into_iter()
                    .map(|mut held| {
                        let stats = held.reader.refresh_stats();
                        (held.session, stats)
                    })
                    .collect::<Vec<_>>()
            })
            .await
            {
                for (s, stats) in last {
                    if let Some(id) = s.delegation {
                        pending.insert(id, usage_sample(&s, stats));
                    }
                }
                flush = std::time::Instant::now();
            }
        }
        let mut notes = None;
        for (s, overview, transcript, asks) in shown {
            // A console reads the questions without the transcript.
            let asks = transcript || asks;
            let reads_question = asks && crate::questions::reads(s.agent);
            let mut held = match readers.remove(&s.id) {
                Some(held) => held,
                None => {
                    let Some(reader) = reader_of(&s).await else {
                        // A local picker can appear before any conversation exists.
                        if reads_question {
                            watched.record([question_change(&s, Vec::new()).await]);
                        }
                        continue;
                    };
                    Held {
                        session: s.clone(),
                        sampled_tokens: false,
                        key: Key::of(&s),
                        reader,
                        last: None,
                        images: ImageStamps::new(),
                        cached: Vec::new(),
                        headers: Headers::new(),
                        had_permission: false,
                        quoted: BTreeSet::new(),
                    }
                }
            };

            if asks {
                let request = crate::permissions::shown(&s).await;
                let had = std::mem::replace(&mut held.had_permission, request.is_some());
                if request.is_some() || had {
                    watched.record([DetailsChange::Permission {
                        session: s.id.clone(),
                        request,
                    }]);
                }
            }

            let subagents = seen
                .iter()
                .any(|w| w.sight.subagents && w.sight.session.as_ref() == Some(&s.id));
            let budget = s.delegation.filter(|id| guarded.contains_key(id));
            let copy_for_question = reads_question && !transcript && waiting_for_input(&s);
            let full = transcript || copy_for_question || overview || subagents;
            let sample = Sample {
                full,
                stamp: if full {
                    held.reader.stamp()
                } else {
                    held.reader.stats_stamp()
                },
                sights: seen
                    .iter()
                    .filter(|w| {
                        w.sight.session.as_ref() == Some(&s.id)
                            || w.sight.conversations.contains(&s.id)
                            || w.sight.questions.contains(&s.id)
                    })
                    .map(|w| w.conversation_sight)
                    .collect(),
                again,
                question: asks.then(|| crate::asked::for_transcript(&s)).flatten(),
                notes: if overview {
                    s.delegation
                        .map(|record| (record, *notes.get_or_insert_with(notes_stamp)))
                } else {
                    None
                },
                budget: budget.map(|id| (id, s.state.clone())),
                queued: crate::queue::listed(&s.id),
            };
            if !needs_read(held.last.as_ref(), &sample) && !images_changed(&held.images) {
                // The terminal can change without a write to the transcript.
                if reads_question {
                    let messages = question_messages(&s, || held.reader.messages());
                    watched.record([question_change(&s, messages).await]);
                }
                // Sessions end without a write to the transcript too.
                if transcript {
                    watched.record(ended_codes(&s, &held.quoted).await);
                }
                readers.insert(s.id, held);
                continue;
            }

            // Keep the input stamp from before the read, so an append during
            // the read still calls for the next one.
            let host_queued = sample.queued.clone();
            held.last = Some(sample);
            let mut kept = std::mem::take(&mut thumbs);
            if !transcript {
                held.headers.clear();
                held.cached.clear();
                held.quoted.clear();
            }
            let read = crate::environment::spawn_blocking(move || {
                let reader = &mut held.reader;
                let (links, stats) =
                    sample_conversation(&mut **reader, overview || subagents, full);
                let mut queued = reader.queued();
                let mut queued_ids = vec![None; queued.len()];
                queued.extend(host_queued.0);
                queued_ids.extend(host_queued.1.into_iter().map(Some));
                held.images.clear();
                let messages = transcript.then(|| {
                    let mut messages = reader.messages();
                    let mut pictures = crate::transcript_pictures::kept(
                        &crate::transcript_pictures::dir(),
                        reader.pictures(),
                    );
                    references(
                        &mut messages,
                        &mut pictures,
                        &[
                            crate::pasted::dir(),
                            crate::attachments::dir(),
                            crate::transcript_pictures::dir(),
                        ],
                        &held.session.cwd,
                        &mut held.headers,
                    );
                    stamp_pictures(&mut pictures, &mut held.images);
                    held.cached = pictures
                        .iter()
                        .flat_map(|p| p.paths.iter().cloned())
                        .collect();
                    (messages, pictures)
                });
                let links = links.map(|mut links| {
                    if !overview {
                        return Links {
                            agents: links.agents,
                            ..Links::default()
                        };
                    }
                    for file in &links.images {
                        held.images
                            .entry(PathBuf::from(&file.path))
                            .or_insert_with(|| pictures::stamp(Path::new(&file.path)));
                    }
                    pictures::refresh_thumbs(&mut links.images, &mut kept);
                    links
                });
                let asked = copy_for_question.then(|| reader.messages());
                (
                    held, links, stats, kept, messages, asked, queued, queued_ids,
                )
            })
            .await;
            if let Ok((mut held, links, stats, kept, messages, asked, queued, queued_ids)) = read {
                if budget.is_some()
                    && let Err(error) = super::budget::observe(
                        &watched,
                        &crate::delegation::app::root(),
                        &s,
                        stats.clone(),
                        false,
                    )
                    .await
                {
                    held.last = None;
                    tracing::warn!(%error, "cannot check a session's usage limit");
                }
                if let Some(id) = s.delegation {
                    // Keep the first token sample as the baseline even if
                    // another write arrives before the next periodic flush.
                    if !held.sampled_tokens && stats.tokens.is_some() {
                        held.sampled_tokens = true;
                        flush = std::time::Instant::now();
                    }
                    pending.insert(id, usage_sample(&s, stats.clone()));
                }
                super::models::note(&s.id, stats.model.as_deref());
                thumbs = kept;
                if let Some((messages, ..)) = &messages {
                    held.quoted = messages.iter().flat_map(|m| m.quoted_codes()).collect();
                }
                let quoted = held.quoted.clone();
                readers.insert(s.id.clone(), held);
                let mut changes = vec![DetailsChange::Conversation {
                    session: s.id.clone(),
                    conversation: ConversationRead {
                        id: s.session_id.clone(),
                        stats,
                        queued: queued.clone(),
                        queued_ids: queued_ids.clone(),
                    },
                }];
                if reads_question && !transcript {
                    changes.push(question_change(&s, asked.unwrap_or_default()).await);
                }
                if let Some((mut messages, pictures)) = messages {
                    if reads_question {
                        let copy = question_messages(&s, || messages.clone());
                        changes.push(question_change(&s, copy).await);
                    }
                    crate::asked::complete(&s, &mut messages);
                    changes.push(DetailsChange::Transcript {
                        session: s.id.clone(),
                        transcript: TranscriptRead {
                            before: 0,
                            id: s.session_id.clone(),
                            messages,
                            pictures,
                            queued,
                            queued_ids,
                        },
                    });
                    changes.extend(ended_codes(&s, &quoted).await);
                }
                match links {
                    Some(links) if overview => {
                        changes.extend(overview_changes(&s, links, &thumbs).await);
                    }
                    Some(links) => changes.push(DetailsChange::Links {
                        session: s.id.clone(),
                        links,
                    }),
                    None => {}
                }
                watched.record(changes);
            }
        }
        if !pending.is_empty() && std::time::Instant::now() >= flush {
            let batch = std::mem::take(&mut pending);
            use crate::delegation::app;
            if let Err(error) = app::with_store(&app::root(), move |db| {
                for (id, (stats, effort)) in batch {
                    db.save_usage(id, &stats, effort.as_deref())?;
                }
                Ok(())
            })
            .await
            {
                tracing::warn!(%error,"cannot save session usage");
            }
            flush = std::time::Instant::now() + Duration::from_secs(10);
        }
        watched
            .wait_since(Duration::from_secs(2), &seen, |seen| {
                seen.iter()
                    .map(|s| (s.conversation_sight, s.session.as_ref().map(Key::of)))
                    .collect::<Vec<_>>()
            })
            .await;
    }
}

/// Which of the codes `quoted` in the conversation of `session` lead to an
/// ended one; nothing told when the store cannot be read.
async fn ended_codes(session: &Session, quoted: &BTreeSet<SessionCode>) -> Option<DetailsChange> {
    let codes = if quoted.is_empty() {
        BTreeSet::new()
    } else {
        let (reader, quoted) = (session.delegation, quoted.clone());
        crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
            store.ended_codes(reader, &quoted, tsumugi_model::time::now_ms())
        })
        .await
        .ok()?
    };
    Some(DetailsChange::EndedCodes {
        session: session.id.clone(),
        codes,
    })
}

pub(crate) async fn reader_of(session: &Session) -> Option<Reader> {
    if !has_transcript(session) {
        return None;
    }
    let started = crate::programs::of_session(session).await.ok()?;
    tsumugi_agents::adapter(session.agent).transcript(&started, &crate::paths::home(), session)
}

/// Read the same queue that the phone lists, afresh for a request to send it.
pub(crate) async fn still_has_queued(session: &Session) -> Option<bool> {
    let mut reader = reader_of(session).await?;
    crate::environment::spawn_blocking(move || {
        reader.stamp()?;
        reader.read();
        Some(!reader.queued().is_empty())
    })
    .await
    .ok()
    .flatten()
}

/// The latest usage at a stop hook, where the agent may have written new
/// records since the watcher's last read.
pub(crate) async fn stats_at_stop(session: &Session) -> Option<ConversationStats> {
    let mut reader = reader_of(session).await?;
    crate::environment::spawn_blocking(move || reader.refresh_stats())
        .await
        .ok()
}

fn waiting_for_input(session: &Session) -> bool {
    session.rest.is_none() && session.state == State::Waiting(tsumugi_model::Wait::Input)
}

// A poll must still clear an old question after the wait ends.
fn question_messages(
    session: &Session,
    read: impl FnOnce() -> Vec<tsumugi_model::conversation::Message>,
) -> Vec<tsumugi_model::conversation::Message> {
    waiting_for_input(session).then(read).unwrap_or_default()
}

/// The question the host can answer for `session`, read from its
/// conversation `messages` and terminal.
async fn question_change(
    session: &Session,
    mut messages: Vec<tsumugi_model::conversation::Message>,
) -> DetailsChange {
    crate::asked::complete(session, &mut messages);
    DetailsChange::Question {
        session: session.id.clone(),
        question: crate::questions::shown(session, &messages).await,
    }
}

/// Delegation messages can change without an agent writing to its transcript.
fn notes_stamp() -> [Option<pictures::Stamp>; 2] {
    use crate::delegation::app;
    let db = app::database(&app::root());
    [
        pictures::stamp(&db),
        pictures::stamp(&db.with_extension("sqlite3-wal")),
    ]
}

fn conversation_sessions(
    seen: &[Seen],
    sessions: &[Session],
    guarded: &crate::delegation::budget::Statuses,
) -> Vec<(Session, bool, bool, bool)> {
    let mut shown: Vec<_> = shown_sessions(seen, |_| true)
        .into_iter()
        .map(|(s, overview)| (s, overview, false, false))
        .collect();
    for id in seen.iter().flat_map(|s| &s.sight.conversations) {
        if let Some((_, _, transcript, _)) = shown.iter_mut().find(|(s, ..)| &s.id == id) {
            *transcript = true;
        } else if let Some(s) = sessions.iter().find(|s| &s.id == id) {
            shown.push((s.clone(), false, true, false));
        }
    }
    for id in seen.iter().flat_map(|s| &s.sight.questions) {
        if let Some((_, _, _, asks)) = shown.iter_mut().find(|(s, ..)| &s.id == id) {
            *asks = true;
        } else if let Some(s) = sessions.iter().find(|s| &s.id == id) {
            shown.push((s.clone(), false, false, true));
        }
    }
    shown.retain(|(s, _, transcript, asks)| {
        has_transcript(s) || ((*transcript || *asks) && crate::questions::reads(s.agent))
    });
    for session in sessions {
        if session.rest.is_none()
            && session.delegation.is_some_and(|id| {
                guarded.contains_key(&id)
                    || tsumugi_agents::adapter(session.agent)
                        .capabilities()
                        .usage_limits
            })
            && has_transcript(session)
            && !shown.iter().any(|(shown, ..)| shown.id == session.id)
        {
            shown.push((session.clone(), false, false, false));
        }
    }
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
    cwd: PathBuf,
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

/// What `reader` says of its conversation: its links only while the overview
/// or the subagents, which alone list them, are shown.
fn sample_conversation(
    reader: &mut dyn ConversationReader,
    listed: bool,
    transcript: bool,
) -> (Option<Links>, ConversationStats) {
    if listed || transcript {
        let links = reader.read();
        (listed.then_some(links), reader.stats())
    } else {
        (None, reader.refresh_stats())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::session;

    #[test]
    fn checking_for_questions_only_copies_messages_while_waiting_for_input() {
        let mut s = session("shown").state(State::Working).build();
        assert!(question_messages(&s, || panic!("copied a working session")).is_empty());
        s.state = State::Waiting(tsumugi_model::Wait::Input);
        let mut read = false;
        let _ = question_messages(&s, || {
            read = true;
            Vec::new()
        });
        assert!(read);
        s.rest = Some(tsumugi_model::Rest::Exited);
        assert!(question_messages(&s, || panic!("copied an exited session")).is_empty());
    }

    #[test]
    fn a_conversation_is_read_for_a_changed_stamp_or_sight_and_without_a_stamp() {
        let now = Sample {
            stamp: Some(12),
            sights: vec![1],
            ..Sample::default()
        };
        assert!(needs_read(None, &now));
        assert!(!needs_read(Some(&now), &now));
        let full = Sample {
            full: true,
            ..now.clone()
        };
        assert!(needs_read(Some(&now), &full));
        assert!(needs_read(Some(&full), &now));
        let changed = Sample {
            stamp: Some(13),
            ..now.clone()
        };
        assert!(needs_read(Some(&now), &changed));
        let opened = Sample {
            sights: vec![1, 2],
            ..now.clone()
        };
        assert!(needs_read(Some(&now), &opened));
        let reopened = Sample {
            sights: vec![3],
            ..now.clone()
        };
        assert!(needs_read(Some(&now), &reopened));
        let requested = Sample {
            again: 1,
            ..now.clone()
        };
        assert!(needs_read(Some(&now), &requested));
        let unknown = Sample { stamp: None, ..now };
        assert!(needs_read(Some(&unknown), &unknown));
    }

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
            let (links, stats) = sample_conversation(&mut reader, false, false);
            assert!(links.is_none(), "only Overview needs conversation links");
            assert_eq!(stats.context, Some((expected, 100)));
        }
        assert!(sample_conversation(&mut reader, true, false).0.is_some());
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
            ..Default::default()
        }];
        assert_eq!(
            conversation_sessions(&seen, &[a.clone(), b.clone()], &Default::default()),
            vec![(a, false, true, false), (b, false, true, false)]
        );
    }

    #[test]
    fn a_session_in_a_console_has_its_questions_read_without_its_transcript() {
        let a = session("a").session_id("a-conversation").build();
        let b = session("b").session_id("b-conversation").build();
        let seen = [crate::work::Seen {
            session: Some(a.clone()),
            sight: tsumugi_protocol::Sight {
                questions: ["a".into(), "b".into()].into(),
                ..Default::default()
            },
            ..Default::default()
        }];
        assert_eq!(
            conversation_sessions(&seen, &[a.clone(), b.clone()], &Default::default()),
            vec![(a, false, false, true), (b, false, false, true)]
        );
    }
}

#[test]
fn assistant_markdown_previews_local_images_once() {
    use tsumugi_model::conversation::{Message, Role};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for name in ["a.png", "b b.png", "c.png", "d.png", "code.png", "e.png"] {
        image::RgbImage::new(1, 1).save(root.join(name)).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("code.png"), root.join("link.png")).unwrap();
    std::fs::write(root.join("bad.png"), b"bad").unwrap();
    std::fs::copy(root.join("a.png"), root.join("a.txt")).unwrap();
    let text = format!(
        r#"![a]({0}/a.png) [a](file://{0}/a.png) ![b](<b b.png> "title")
[b](file://{0}/b%20b.png) ![c](file://{0}/c.png) [d](file://{0}/d.png) [e](./e.png)
![x](missing.png) ![x](bad.png) [x](a.txt) ![x](link.png) [x](https://host/code.png)
`![code](code.png)`

```
![code](code.png)
```"#,
        root.display()
    );
    let mut messages = [Message {
        role: Role::Assistant,
        text: text.clone(),
        at_ms: None,
        thinking: false,
        narration: false,
        incoming: None,
        turn_error: false,
        tool: None,
    }];
    let mut pictures = vec![];
    references(&mut messages, &mut pictures, &[], root, &mut HashMap::new());
    assert_eq!(messages[0].text, text);
    assert_eq!(pictures.len(), 1);
    assert_eq!(
        pictures[0].paths,
        ["a.png", "b b.png", "c.png", "d.png", "e.png"]
            .map(|n| root.join(n).canonicalize().unwrap())
    );
}

#[test]
fn an_image_a_call_looked_at_is_shown_once() {
    use tsumugi_model::conversation::{Message, Role, Tool};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    image::RgbImage::new(1, 1).save(root.join("a.png")).unwrap();
    std::fs::write(root.join("a.rs"), b"fn a() {}").unwrap();
    let call = |name: &str, path: &str, failed| Message {
        role: Role::Assistant,
        text: String::new(),
        at_ms: None,
        thinking: false,
        narration: false,
        incoming: None,
        turn_error: false,
        tool: Some(Tool {
            id: path.into(),
            name: name.into(),
            summary: path.into(),
            input: serde_json::json!({"path": path}).to_string(),
            output: None,
            failed,
            lines: None,
        }),
    };
    let mut messages = [
        call("view_image", "a.png", false),
        call("Read", "a.rs", false),
        call("Read", "missing.png", false),
        call("Read", "a.png", true),
        call("Write", "a.png", false),
        call("Read", "a.png", false),
    ];
    // The transcript holds the last one itself.
    let kept = root.join("kept.png");
    let mut pictures = vec![tsumugi_protocol::MessagePictures {
        stamps: Default::default(),
        message: 5,
        paths: vec![kept.clone()],
    }];
    references(
        &mut messages,
        &mut pictures,
        &[],
        &root,
        &mut Headers::new(),
    );
    let shown: Vec<_> = pictures
        .iter()
        .map(|p| (p.message, p.paths.clone()))
        .collect();
    assert_eq!(shown, [(0, vec![root.join("a.png")]), (5, vec![kept])]);
}

#[test]
fn only_managed_user_images_become_previews() {
    use tsumugi_model::conversation::{Message, Role};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = root.join("shot.png");
    image::RgbImage::new(1, 1).save(&path).unwrap();
    std::fs::write(root.join("fake.png"), b"fake").unwrap();
    let text = format!(
        "@{} {} {} /other.png",
        path.display(),
        root.join("fake.png").display(),
        root.join("missing.png").display()
    );
    let message = |role| Message {
        role,
        text: text.clone(),
        at_ms: None,
        thinking: false,
        narration: false,
        incoming: None,
        turn_error: false,
        tool: None,
    };
    let mut messages = [message(Role::Assistant), message(Role::User)];
    let mut pictures = vec![];
    references(
        &mut messages,
        &mut pictures,
        &[root.to_owned()],
        root,
        &mut Headers::new(),
    );
    assert_eq!(messages[0].text, text);
    assert!(messages[1].text.contains("fake.png"));
    assert!(messages[1].text.contains("missing.png"));
    assert!(!messages[1].text.contains("shot.png"));
    assert_eq!(pictures.len(), 1);
    assert_eq!(pictures[0].message, 1);
    assert_eq!(pictures[0].paths, [path]);
}

fn references(
    messages: &mut [tsumugi_model::conversation::Message],
    pictures: &mut Vec<tsumugi_protocol::MessagePictures>,
    roots: &[PathBuf],
    cwd: &Path,
    headers: &mut Headers,
) {
    use tsumugi_model::conversation::Role;
    use tsumugi_protocol::MessagePictures;
    for (message, m) in messages.iter_mut().enumerate() {
        let paths = match m.role {
            // An agent whose record leaves the picture out names the file it
            // looked at.
            _ if let Some(tool) = &m.tool => {
                if tool.failed || pictures.iter().any(|p| p.message == message) {
                    continue;
                }
                tsumugi_model::conversation::tools::read_file(tool)
                    .and_then(|path| local_image(cwd, &path, headers))
                    .into_iter()
                    .collect()
            }
            Role::Assistant
                if !m.thinking && m.tool.is_none() && !m.turn_error && m.text.contains("](") =>
            {
                reply_images(&m.text, cwd, headers)
            }
            Role::User if m.text.contains('/') => managed_images(&mut m.text, roots),
            _ => continue,
        };
        if paths.is_empty() {
            continue;
        }
        if let Some(existing) = pictures.iter_mut().find(|p| p.message == message) {
            for path in paths {
                if m.role == Role::User || !existing.paths.contains(&path) {
                    existing.paths.push(path);
                }
            }
        } else {
            pictures.push(MessagePictures {
                message,
                paths,
                stamps: Default::default(),
            })
        }
    }
    pictures.sort_by_key(|p| p.message);
}

fn managed_images(words: &mut String, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut text = String::new();
    for piece in words.split_inclusive(char::is_whitespace) {
        let token = piece.trim_end();
        let path = Path::new(token.strip_prefix('@').unwrap_or(token));
        if roots
            .iter()
            .any(|root| path.parent() == Some(root.as_path()))
            && image::ImageFormat::from_path(path).is_ok()
            && path.symlink_metadata().is_ok_and(|m| m.is_file())
            && image::image_dimensions(path).is_ok()
        {
            if !paths.iter().any(|p| p == path) {
                paths.push(path.to_owned());
            }
            text.push_str(&piece[token.len()..]);
        } else {
            text.push_str(piece)
        }
    }
    if !paths.is_empty() {
        *words = text.trim().to_owned();
    }
    paths
}

type Headers = HashMap<PathBuf, (pictures::Stamp, bool)>;

fn local_image(cwd: &Path, target: &str, headers: &mut Headers) -> Option<PathBuf> {
    let raw = if let Some(uri) = target.strip_prefix("file://") {
        let local = uri.strip_prefix("localhost").unwrap_or(uri);
        if !local.starts_with('/') {
            return None;
        }
        local
    } else {
        if target.split('/').next()?.contains(':') {
            return None;
        }
        target
    };
    if raw.starts_with("//") {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    let path = cwd.join(decoded.as_ref());
    image::ImageFormat::from_path(&path).ok()?;
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let path = path.canonicalize().ok()?;
    let stamp = (meta.modified().ok(), meta.len());
    if let Some((was, valid)) = headers.get(&path)
        && stamp.0.is_some()
        && *was == stamp
    {
        return valid.then_some(path);
    }
    let valid = image::image_dimensions(&path).is_ok();
    if headers.len() >= 512 {
        headers.clear();
    }
    headers.insert(path.clone(), (stamp, valid));
    valid.then_some(path)
}

fn reply_images(text: &str, cwd: &Path, headers: &mut Headers) -> Vec<PathBuf> {
    use pulldown_cmark::{Event, LinkType, Parser, Tag};
    let mut paths = Vec::new();
    for event in Parser::new(text) {
        if let Event::Start(
            Tag::Image {
                dest_url,
                link_type: LinkType::Inline,
                ..
            }
            | Tag::Link {
                dest_url,
                link_type: LinkType::Inline,
                ..
            },
        ) = event
            && let Some(path) = local_image(cwd, &dest_url, headers)
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    paths
}

#[test]
fn overwriting_a_transcript_picture_without_an_overview_changes_every_reference() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("s.png");
    std::fs::write(&path, b"one").unwrap();
    let mut pictures = [0, 1].map(|message| tsumugi_protocol::MessagePictures {
        message,
        paths: vec![path.clone()],
        stamps: Default::default(),
    });
    let mut watched = HashMap::new();
    stamp_pictures(&mut pictures, &mut watched);
    let first = pictures[0].stamps[&path];
    assert!(!images_changed(&watched));
    std::fs::write(&path, b"longer").unwrap();
    assert!(images_changed(&watched));
    watched.clear();
    stamp_pictures(&mut pictures, &mut watched);
    assert_ne!(first, pictures[0].stamps[&path]);
    assert_eq!(pictures[0].stamps, pictures[1].stamps);
    assert!(!images_changed(&watched));
}
