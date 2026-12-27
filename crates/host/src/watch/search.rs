//! The words the picker searches the conversations the agents kept for,
//! while a window shows it: each searched once, through every conversation
//! of every login, as they are typed. The conversations are listed once
//! while the picker searches them, and their files are read anew for every
//! search.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use tsumugi_agents::{AgentContext, Words};
use tsumugi_model::{Found, Past, newest_first};
use tsumugi_protocol::{PickChange, Sight};

use super::Watched;

/// The most conversations one search finds.
const FOUND: usize = 50;
/// How long one search goes on before it answers with what it found.
const LONGEST: Duration = Duration::from_secs(20);

pub(super) async fn watch(mut watched: Watched) {
    let mut failed: BTreeSet<String> = BTreeSet::new();
    let mut listed: Option<Vec<Past>> = None;
    loop {
        let seen = watched.seen();
        let mut now = asked(seen.iter().map(|s| &s.sight));
        if now.is_empty() {
            listed = None;
        }
        failed.retain(|words| now.contains(words));
        now.retain(|words| {
            !watched
                .host()
                .work()
                .pick()
                .conversations
                .contains_key(words)
        });
        // What is typed while a search runs is searched once it ends; what
        // was typed and replaced meanwhile is not searched at all.
        if let Some(words) = now.difference(&failed).next().cloned() {
            let was = listed.take();
            let asked = words.clone();
            let done = crate::environment::spawn_blocking(move || {
                // Too little is typed to search for, and to list for.
                let Some(searched) = Words::new(&asked) else {
                    return (was, Vec::new());
                };
                let pasts = was.unwrap_or_else(|| {
                    let (settings, home) = (crate::settings::current(), crate::paths::home());
                    list(&crate::programs::logins(&settings), &home)
                });
                let found = search(&pasts, &searched, Instant::now() + LONGEST);
                (Some(pasts), found)
            })
            .await;
            if let Ok((pasts, found)) = done {
                listed = pasts;
                watched.record([PickChange::Conversations { words, found }]);
            } else {
                failed.insert(words);
            }
            continue;
        }
        watched.wait_picker(&seen).await;
    }
}

/// What any window's picker searches the conversations for.
fn asked<'a>(sights: impl Iterator<Item = &'a Sight>) -> BTreeSet<String> {
    sights
        .filter_map(|s| s.pick.as_ref()?.conversations.clone())
        .collect()
}

/// Every conversation `logins` keep, the newest first.
fn list(logins: &[AgentContext], home: &Path) -> Vec<Past> {
    newest_first(
        logins
            .iter()
            .flat_map(|c| tsumugi_agents::adapter(c.agent()).past(c, home, None))
            .collect(),
    )
}

/// The conversations of `pasts` that hold `words`, in their order, at most
/// [`FOUND`] of them, and those found by `until` once it passes.
fn search(pasts: &[Past], words: &Words, until: Instant) -> Vec<Found> {
    let mut found = Vec::new();
    for past in pasts {
        if found.len() == FOUND || Instant::now() > until {
            break;
        }
        let adapter = tsumugi_agents::adapter(past.agent);
        if let Some((turn, turns)) = adapter.search(past, words) {
            found.push(Found {
                past: past.clone(),
                turn,
                turns,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use tsumugi_model::{Agent, Speaker};
    use tsumugi_protocol::PickSight;

    use super::*;

    #[test]
    fn what_every_picker_searches_for_is_asked_once() {
        let searching = |words: Option<&str>| Sight {
            pick: Some(PickSight {
                conversations: words.map(String::from),
                ..PickSight::default()
            }),
            ..Sight::default()
        };
        let sights = [
            searching(Some("login")),
            searching(Some("login")),
            searching(None),
            Sight::default(),
        ];
        assert_eq!(asked(sights.iter()), BTreeSet::from(["login".to_string()]));
        assert!(asked([searching(None)].iter()).is_empty());
    }

    fn kept(dir: &Path, id: &str, said: &str) -> Past {
        let path = dir.join(format!("{id}.jsonl"));
        let line =
            serde_json::json!({"type": "user", "message": {"role": "user", "content": said}});
        std::fs::write(&path, format!("{line}\n")).unwrap();
        Past {
            agent: Agent::Claude,
            id: id.into(),
            log: Some(path),
            ..Default::default()
        }
    }

    #[test]
    fn the_conversations_holding_the_words_are_found_in_the_order_listed() {
        let dir = tempfile::tempdir().unwrap();
        let pasts = [
            kept(dir.path(), "new", "the login again"),
            kept(dir.path(), "other", "the logout"),
            kept(dir.path(), "old", "fix the login"),
            Past {
                agent: Agent::Claude,
                id: "no-file".into(),
                ..Default::default()
            },
        ];
        let words = Words::new("login").unwrap();
        let later = Instant::now() + LONGEST;
        let found = search(&pasts, &words, later);
        let ids: Vec<&str> = found.iter().map(|f| f.past.id.as_str()).collect();
        assert_eq!(ids, ["new", "old"]);
        assert_eq!(found[0].turn.speaker, Speaker::User);
        assert_eq!(found[0].turns, 1);
        assert!(search(&pasts, &words, Instant::now() - Duration::from_secs(1)).is_empty());
    }

    #[test]
    fn a_search_stops_at_the_most_it_finds() {
        let dir = tempfile::tempdir().unwrap();
        let pasts: Vec<Past> = (0..FOUND + 5)
            .map(|i| kept(dir.path(), &format!("c{i}"), "login"))
            .collect();
        let words = Words::new("login").unwrap();
        assert_eq!(
            search(&pasts, &words, Instant::now() + LONGEST).len(),
            FOUND
        );
    }
}
