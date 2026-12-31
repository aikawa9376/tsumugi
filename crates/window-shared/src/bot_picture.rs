//! A picture version is fetched once per environment, including while pending.
use std::collections::HashMap;
use std::sync::Arc;
use tsumugi_core::host::{Hosts, Link};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::BOT_PICTURES;

/// The side of a picture, in logical pixels, by where it stands.
pub const TAB: u16 = 18;
pub const ROW: u16 = 20;
pub const DETAIL: u16 = 28;
pub const HERO: u16 = 48;

pub type Key = (EnvironmentId, String);

#[derive(Default)]
pub struct Cache(HashMap<Key, Option<Arc<str>>>);

impl Cache {
    pub fn begin(&mut self, key: &Key) -> bool {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.0.entry(key.clone()) {
            slot.insert(None);
            return true;
        }
        false
    }

    pub fn finish(&mut self, key: &Key, url: Option<Arc<str>>) {
        if let Some(slot) = self.0.get_mut(key) {
            *slot = url;
        }
    }

    /// Leaves `key` to be asked for again, as once the link is back.
    pub fn give_up(&mut self, key: &Key) {
        self.0.remove(key);
    }

    pub fn url(&self, key: &Key) -> Option<Arc<str>> {
        self.0.get(key).cloned().flatten()
    }

    pub fn needs_pruning(&self, hosts: &Hosts) -> bool {
        self.0.keys().any(|key| !kept(key, hosts))
    }

    pub fn prune(&mut self, hosts: &Hosts) {
        self.0.retain(|key, _| kept(key, hosts));
    }
}

fn kept((environment, hash): &Key, hosts: &Hosts) -> bool {
    hosts.work(environment).is_some_and(|work| {
        work.tree
            .projects
            .iter()
            .flat_map(|project| &project.bots)
            .any(|bot| bot.picture.as_ref() == Some(hash))
    })
}

/// The PNG a bot keeps of the image file at `path`.
pub fn read_picture(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use tsumugi_term::picture::{BOT_PICTURE_LIMIT, bot_picture};
    let invalid = |error| format!("Cannot read image: {error}");
    if !std::fs::metadata(path).map_err(invalid)?.is_file() {
        return Err("Choose an image file".to_owned());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(invalid)?
        .take(BOT_PICTURE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(invalid)?;
    bot_picture(&bytes).map_err(str::to_owned)
}

pub fn supported(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_PICTURES)
}

use tsumugi_core::{content::Tab, tree};
use tsumugi_model::bot::Bot;
use tsumugi_protocol::WorkSnapshot;
pub fn of_session<'a>(
    work: Option<&'a WorkSnapshot>,
    session: &tsumugi_model::Session,
) -> Option<&'a Bot> {
    let projects = tree::listed_projects(work);
    if let Some(id) = &session.home_chat {
        return projects.iter().flat_map(|p| &p.bots).find(|b| b.id == *id);
    }
    tsumugi_model::bot::running_as(projects, tree::listed_issues(work), session)
}

pub fn of_tab<'a>(work: Option<&'a WorkSnapshot>, tab: &Tab) -> Option<&'a Bot> {
    match tab {
        Tab::BotHome { project, bot, .. } => tree::listed_bot(work, project, bot),
        Tab::Session(_, id) => {
            let (_, session) = tree::nav::find(tree::listed(work), id)?;
            of_session(work, session)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_picture_fetches_once_per_version_even_while_pending() {
        let mut cache = Cache::default();
        let env = EnvironmentId::new("work");
        let old = (env.clone(), "old".to_owned());
        assert!(cache.begin(&old));
        assert!(!cache.begin(&old));
        cache.finish(&old, Some("first".into()));
        assert!(!cache.begin(&old));
        let next = (env, "next".to_owned());
        assert!(cache.begin(&next));
        assert!(cache.url(&next).is_none());
        cache.finish(&next, None);
        assert!(cache.url(&next).is_none());
        assert_eq!(cache.url(&old).as_deref(), Some("first"));
        cache.give_up(&next);
        assert!(cache.begin(&next));
    }

    #[test]
    fn bot_picture_asks_only_a_host_that_understands_the_request() {
        assert!(!supported(None));
        assert!(!supported(Some(&Link::Ready {
            version: tsumugi_protocol::ONCE_SCHEDULE
        })));
        assert!(supported(Some(&Link::Ready {
            version: BOT_PICTURES
        })));
    }
}

#[cfg(test)]
mod home_chat_tests {
    use super::*;

    #[test]
    fn bot_picture_follows_the_home_chat_tab_through_selection_reset_and_deletion() {
        use tsumugi_model::testing::{project, session};
        use tsumugi_protocol::testing::{listed, snapshot};
        let mut chat = session("s").cwd("/other").build();
        chat.home_chat = Some("b".into());
        let environment = EnvironmentId::default();
        let tab = Tab::Session(environment.clone(), "s".into());
        let idle = Tab::BotHome {
            environment,
            project: "p".into(),
            bot: "b".into(),
        };
        let mut work = snapshot().listed(listed().session(chat)).build();
        work.tree
            .projects
            .push(project("p", "P").bot("b", "桜", "/bot").build());
        for hash in [None, Some("first"), Some("replacement"), None] {
            work.tree.projects[0].bots[0].picture = hash.map(str::to_owned);
            let live = of_tab(Some(&work), &tab).unwrap();
            assert_eq!(live.picture.as_deref(), hash);
            assert_eq!(of_tab(Some(&work), &idle), Some(live));
        }
        work.tree.projects[0].bots.clear();
        assert!(of_tab(Some(&work), &tab).is_none());
    }
}
