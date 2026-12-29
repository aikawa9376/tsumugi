//! A window on a bot whose Home Chat is not running: who the bot is, and a
//! button that starts the Home Chat the way choosing the bot's row does.

use dioxus::prelude::*;
use tsumugi_core::content::{Area, WindowId};
use tsumugi_core::msg::Msg;
use tsumugi_core::tree as tree_view;
use tsumugi_core::tree::nav::Item;
use tsumugi_model::EnvironmentId;

use crate::bridge::AppCtx;
use crate::icons::{Icon, IconView};

#[component]
pub(crate) fn BotHomeWindow(
    window: WindowId,
    environment: EnvironmentId,
    project: String,
    bot: String,
) -> Element {
    let app = use_context::<AppCtx>();
    let (name, description, picture) = {
        let hosts = app.hosts.read();
        tree_view::listed_bot(hosts.work(&environment), &project, &bot)
            .map(|b| {
                (
                    b.name.clone(),
                    b.description.clone(),
                    crate::bot_picture::picture(&environment, b, crate::bot_picture::HERO),
                )
            })
            .unwrap_or_else(|| (bot.clone(), String::new(), rsx! {}))
    };
    let item = Item::Bot(environment, project, bot);
    rsx! {
        div {
            class: "bot-home",
            onmousedown: move |_| {
                app.dispatch(Msg::WindowFocus(window));
                app.dispatch(Msg::Focus(Area::Console));
            },
            {picture}
            div { class: "bot-home-name", "{name}" }
            if !description.is_empty() {
                div { class: "bot-home-description", "{description}" }
            }
            button {
                class: "bot-home-start",
                onclick: move |_| {
                    app.dispatch(Msg::OpenRow {
                        item: item.clone(),
                        how: None,
                        take_keys: true,
                    })
                },
                IconView { icon: Icon::MessagePlus, size: 14 }
                span { "Start Home Chat" }
            }
        }
    }
}
