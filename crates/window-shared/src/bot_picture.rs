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

pub fn supported(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_PICTURES)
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
