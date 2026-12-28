//! The small picture shared by bot rows, tabs and sheets.
use crate::bridge::AppCtx;
use dioxus::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use tsumugi_core::{content::Tab, host::Link, tree};
use tsumugi_model::{
    EnvironmentId,
    bot::{Bot, automatic_picture},
};
use tsumugi_protocol::{Answer, Ask, BOT_PICTURES, WorkSnapshot};

type Key = (EnvironmentId, String);

#[derive(Default)]
pub(crate) struct Cache(HashMap<Key, Option<Arc<str>>>);

impl Cache {
    fn begin(&mut self, key: &Key) -> bool {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.0.entry(key.clone()) {
            slot.insert(None);
            return true;
        }
        false
    }

    fn finish(&mut self, key: &Key, url: Option<Arc<str>>) {
        if let Some(slot) = self.0.get_mut(key) {
            *slot = url;
        }
    }

    /// Leaves `key` to be asked for again, as once the link is back.
    fn give_up(&mut self, key: &Key) {
        self.0.remove(key);
    }

    fn url(&self, key: &Key) -> Option<Arc<str>> {
        self.0.get(key).cloned().flatten()
    }

    pub(crate) fn prune(mut cache: Signal<Self>, hosts: &tsumugi_core::host::Hosts) {
        if cache.peek().0.is_empty() {
            return;
        }
        let keep = |(environment, hash): &Key| {
            hosts.work(environment).is_some_and(|work| {
                work.tree
                    .projects
                    .iter()
                    .flat_map(|project| &project.bots)
                    .any(|bot| bot.picture.as_ref() == Some(hash))
            })
        };
        if !cache.peek().0.keys().all(keep) {
            cache.write().0.retain(|key, _| keep(key));
        }
    }
}

pub(crate) fn supported(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_PICTURES)
}

pub(crate) fn of_session<'a>(
    work: Option<&'a WorkSnapshot>,
    session: &tsumugi_model::Session,
) -> Option<&'a Bot> {
    let projects = tree::listed_projects(work);
    if let Some(id) = &session.home_chat {
        return projects.iter().flat_map(|p| &p.bots).find(|b| b.id == *id);
    }
    tsumugi_model::bot::running_as(projects, tree::listed_issues(work), session)
}

pub(crate) fn of_tab<'a>(work: Option<&'a WorkSnapshot>, tab: &Tab) -> Option<&'a Bot> {
    match tab {
        Tab::BotHome { project, bot, .. } => tree::listed_bot(work, project, bot),
        Tab::Session(_, id) => {
            let (_, session) = crate::nav::find(tree::listed(work), id)?;
            of_session(work, session)
        }
        _ => None,
    }
}

pub(crate) fn picture(environment: &EnvironmentId, bot: &Bot, size: u16) -> Element {
    Picture::of(bot).render(environment, size)
}

/// The type size of a picture's symbol: a small picture gives it more of the
/// room, as the strokes of a kanji run together at 10px.
fn symbol_size(picture: u16) -> u16 {
    if picture <= 20 {
        picture * 3 / 4
    } else {
        picture * 2 / 3
    }
}

/// Only changes visible in the picture should invalidate the tab strip.
#[derive(Clone, PartialEq)]
pub(crate) struct Picture {
    slot: &'static str,
    symbol: String,
    hash: Option<String>,
}

impl Picture {
    pub(crate) fn of(bot: &Bot) -> Self {
        let auto = automatic_picture(&bot.id, bot.role.as_deref(), &bot.name);
        Self {
            slot: auto.colour.slot,
            symbol: auto.symbol.to_owned(),
            hash: bot.picture.clone(),
        }
    }

    pub(crate) fn render(&self, environment: &EnvironmentId, size: u16) -> Element {
        let slot = self.slot;
        let style = format!(
            "width:{size}px;height:{size}px;font-size:{}px;color:var(--hue-{slot});background:var(--hue-{slot}-tint)",
            symbol_size(size)
        );
        rsx! {
            span { class: "bot-picture", style, aria_hidden: "true",
                if let Some(hash) = &self.hash {
                    Chosen { key: "{environment}:{hash}", environment: environment.clone(), hash: hash.clone(), symbol: self.symbol.clone() }
                } else { "{self.symbol}" }
            }
        }
    }
}

#[component]
fn Chosen(environment: EnvironmentId, hash: String, symbol: String) -> Element {
    let app = use_context::<AppCtx>();
    let mut cache = app.bot_pictures;
    let key = (environment, hash);
    let ready = use_memo(use_reactive((&key.0,), move |(environment,)| {
        supported(app.hosts.read().get(&environment).map(|host| &host.link))
    }));
    use_effect(use_reactive((&key,), move |(key,)| {
        if !ready() || !cache.write().begin(&key) {
            return;
        }
        let read = app.ask_in(
            &key.0,
            Ask::ReadBotPicture {
                hash: key.1.clone(),
            },
        );
        app.keep(async move {
            match read.await {
                Answer::Picture { url } => cache.write().finish(&key, url.map(Arc::from)),
                _ => cache.write().give_up(&key),
            }
        });
    }));
    let url = cache.read().url(&key);
    rsx! {
        if let Some(url) = url {
            img { src: "{url}", alt: "", onerror: move |_| cache.write().finish(&key, None) }
        } else { "{symbol}" }
    }
}

pub(crate) async fn choose() -> Result<Option<String>, String> {
    use base64::Engine;
    use std::io::Read;
    use tsumugi_term::picture::{BOT_PICTURE_LIMIT, bot_picture};
    let Some(handle) = rfd::AsyncFileDialog::new()
        .set_title("Choose a bot picture")
        .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let path = handle.path().to_owned();
    tokio::task::spawn_blocking(move || {
        let invalid = |error| format!("Cannot read image: {error}");
        if !std::fs::metadata(&path).map_err(invalid)?.is_file() {
            return Err("Choose an image file".to_owned());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(invalid)?
            .take(BOT_PICTURE_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(invalid)?;
        let png = bot_picture(&bytes).map_err(str::to_owned)?;
        Ok(Some(base64::engine::general_purpose::STANDARD.encode(png)))
    })
    .await
    .map_err(|error| format!("Cannot prepare picture: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_drawing_requires_a_connected_version_99_host() {
        assert!(!can_draw(None));
        for (version, expected) in [(98, false), (99, true)] {
            assert_eq!(can_draw(Some(&Link::Ready { version: tsumugi_protocol::Version(version) })), expected);
        }
    }

    #[test]
    fn bot_picture_gives_a_small_symbol_more_of_the_room() {
        assert_eq!([16, 20, 24, 36].map(symbol_size), [12, 15, 16, 24]);
    }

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
