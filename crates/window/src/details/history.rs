//! How a conversation of History ended: what its agent last said, read from
//! the file the agent keeps it in once its row is drawn.

use dioxus::prelude::*;
use tsumugi_model::Past;
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;

/// The line under a conversation's row saying how it ended.
#[component]
pub(super) fn Outcome(past: Past) -> Element {
    let app = use_context::<AppCtx>();
    let environment = app.shown_environment();
    let outcome = use_resource(use_reactive!(|(past, environment)| async move {
        match app
            .ask_in(
                &environment,
                Ask::PastPreview {
                    past: Box::new(past),
                },
            )
            .await
        {
            Answer::PastPreview { preview } => preview.and_then(|p| p.outcome()),
            _ => None,
        }
    }));
    match &*outcome.read() {
        Some(Some(line)) => rsx! { div { class: "details-outcome", "{line}" } },
        _ => rsx! {},
    }
}

#[component]
pub(super) fn Previous(
    environment: tsumugi_model::EnvironmentId,
    project: String,
    bot: String,
    turn: Option<(String, tsumugi_model::State)>,
) -> Element {
    use tsumugi_core::host::Link;
    let app = use_context::<AppCtx>();
    let mut expanded = use_signal(|| None::<tsumugi_model::SessionCode>);
    let ready = matches!(
        app.hosts.read().get(&environment).map(|h| &h.link),
        Some(Link::Ready {version}) if *version >= tsumugi_protocol::BOT_WIDGET
    );
    let (shown, at) = (bot.clone(), environment.clone());
    let previous = use_resource(use_reactive!(
        |(environment, project, bot, turn, ready)| async move {
            let _ = turn;
            if !ready {
                return None;
            }
            match app
                .ask_in(
                    &environment,
                    Ask::ReadBotLatestReply {
                        project,
                        bot: bot.clone(),
                    },
                )
                .await
            {
                Answer::BotLatestReply(read) => read.previous.map(|reply| (bot, reply)),
                _ => None,
            }
        }
    ));
    // What was read of the bot shown before stays until this one's is told.
    let Some((_, reply)) = previous
        .read()
        .clone()
        .flatten()
        .filter(|(of, _)| *of == shown)
    else {
        return rsx! {};
    };
    let open = expanded.read().as_ref() == Some(&reply.code);
    rsx! {
        div {class: "details-block",
            PreviousRow {
                reply: reply.clone(), expanded: open, selected: false, named: false,
                onclick: move |_| {
                    if open {
                        app.dispatch(tsumugi_core::msg::Msg::EndedShow(at.clone(), reply.code.clone()));
                    } else {
                        expanded.set(Some(reply.code.clone()));
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn PreviousRow(
    reply: tsumugi_model::catch_up::PreviousReply,
    expanded: bool,
    selected: bool,
    named: bool,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    use tsumugi_model::time::{ago, now_ms};
    let heading = reply.heading();
    let at = reply.at_ms;
    let relative = ago(now_ms().saturating_sub(at));
    use_effect(use_reactive!(|at| {
        document::eval(&format!(
            "document.querySelectorAll('.previous-reply time[data-ms=\"{at}\"]').forEach(t => t.textContent = new Date(Number(t.dataset.ms)).toLocaleString());"
        ));
    }));
    rsx! {
        crate::components::ListRow {
            kind: "previous-reply", selected, onclick,
            title: if expanded {"Open the conversation's summary"} else {"Read full reply"},
            span {class: "list-row-name",
                if named { "{reply.bot} · " }
                "{heading} · " time { "data-ms": "{at}", "{relative}" }
                span {class: if expanded { "resume-turn full" } else { "resume-turn" }, "{reply.text}" }
                if expanded {span {class: "catch-up-detail", "Open the conversation's summary"}}
            }
        }
    }
}
