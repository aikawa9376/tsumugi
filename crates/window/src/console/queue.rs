//! The band on the prompt's card that lists what waits for its session.

use dioxus::prelude::*;
use tsumugi_core::content::Tab;
use tsumugi_core::msg::Msg;
use tsumugi_core::prompt::queue::{QueueCard, card, offers_side_chat, side_chat_busy};

use crate::bridge::AppCtx;
use crate::components::Button;

/// The band for the session `tab` shows, while something waits for it.
#[component]
pub(crate) fn SessionQueue(tab: Tab) -> Element {
    let app = use_context::<AppCtx>();
    // Drawn anew only when the queue changes, not with all that is read.
    let of = tab.clone();
    let shown = use_memo(move || {
        card(
            &app.hosts.read(),
            &app.readings.read(),
            &app.prompt.read(),
            &of,
        )
    });
    let busy = use_memo(move || app.prompt.read().is_sending());
    let target = tab.clone();
    rsx! {
        if let Some(queue) = shown() {
            QueueBand {
                queue,
                busy: busy(),
                onside: move |item| app.dispatch(Msg::SideChat(target.clone(), Some(item))),
                onsend: move |()| app.dispatch(Msg::SendQueuedNow(tab.clone())),
            }
        }
    }
}

#[component]
pub(super) fn PromptSideChat(tab: Tab) -> Element {
    let app = use_context::<AppCtx>();
    let busy = use_memo(use_reactive((&tab,), move |(tab,)| {
        side_chat_busy(&app.prompt.read(), &tab)
    }));
    let offered = use_memo({
        let tab = tab.clone();
        move || offers_side_chat(&app.hosts.read(), &tab)
    });
    rsx! {
        if offered() {
            SideButton {
                label: "Side chat from prompt",
                busy: busy(),
                onstart: move |_| app.dispatch(Msg::SideChat(tab.clone(), None)),
            }
        }
    }
}

#[component]
fn SideButton(label: String, busy: bool, onstart: EventHandler<()>) -> Element {
    rsx! {
        // The prompt card takes focus on mouse down.
        span {
            onmousedown: move |e: MouseEvent| {
                e.stop_propagation();
                e.prevent_default();
            },
            Button {
                kind: "compact",
                aria_label: "{label}",
                disabled: busy,
                onclick: move |_| onstart.call(()),
                "Side chat"
            }
        }
    }
}

#[component]
fn QueueBand(
    queue: QueueCard,
    busy: bool,
    onside: EventHandler<u64>,
    onsend: EventHandler<()>,
) -> Element {
    let busy = busy || queue.sending;
    let count = queue.queued.len();
    let send = if queue.sending {
        "Sending…"
    } else {
        "Send now"
    };
    rsx! {
        div { class: "prompt-queue", onmousedown:move |e:MouseEvent| e.stop_propagation(),
            div { class: "prompt-queue-bar",
                details { class: "prompt-queue-list",
                    summary { "Queued · {count}" }
                    div { class: "prompt-queue-items",
                        for (i , text) in queue.queued.iter().enumerate() {
                            div { key: "{i}", class: "prompt-queue-bar",
                                span { class: "prompt-queue-item", "{text}" }
                                if let Some(item) = queue.side_chats.get(i).copied().flatten() {
                                    SideButton {
                                        label: format!("Side chat for queued message {}", i + 1),
                                        busy,
                                        onstart: move |_| onside.call(item),
                                    }
                                }
                            }
                        }
                    }
                    div { class: "prompt-queue-note", "{queue.note}" }
                }
                if queue.send_now {
                    span { onmousedown:move |e:MouseEvent| {e.stop_propagation(); e.prevent_default();},
                    Button {
                        kind: "compact",
                        disabled: busy,
                        onclick: move |_| onsend.call(()),
                        "{send}"
                    }
                    }
                }
            }
            if let Some(why) = queue.failed {
                div { class: "prompt-queue-failed", role: "alert", "{why}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(send_now: bool, sending: bool, failed: Option<&str>) -> String {
        format!("{:?}", mutations(send_now, sending, false, failed).edits)
    }

    fn mutations(
        send_now: bool,
        sending: bool,
        busy: bool,
        failed: Option<&str>,
    ) -> dioxus::core::Mutations {
        #[derive(Clone, PartialEq, Props)]
        struct Shown {
            queue: QueueCard,
            busy: bool,
        }
        fn frame(shown: Shown) -> Element {
            rsx! {
                QueueBand { queue: shown.queue, busy: shown.busy, onside: |_| {}, onsend: |_| {} }
            }
        }
        let queue = QueueCard {
            take_ids: vec![],
            side_chats: vec![Some(12)],
            queued: vec!["first one".into(), "second one".into()],
            send_now,
            note: "Taken in later.".into(),
            sending,
            failed: failed.map(String::from),
        };
        let mut dom = VirtualDom::new_with_props(frame, Shown { queue, busy });
        let mut edits = dioxus::core::Mutations::default();
        dom.rebuild(&mut edits);
        edits
    }

    #[test]
    fn the_queue_handles_mouse_down_and_disables_both_actions_while_busy() {
        use dioxus::core::Mutation;
        for (sending, busy) in [(true, false), (false, true), (false, false)] {
            let edits = mutations(true, sending, busy, None).edits;
            assert_eq!(edits.iter().filter(|edit| matches!(edit,Mutation::NewEventListener{name,..} if name=="mousedown")).count(),3);
            assert_eq!(
                edits
                    .iter()
                    .filter(|edit| matches!(
                        edit,
                        Mutation::SetAttribute {
                            name: "disabled",
                            value: dioxus::core::AttributeValue::Bool(true),
                            ..
                        }
                    ))
                    .count(),
                if sending || busy { 2 } else { 0 }
            );
        }
    }

    #[test]
    fn side_chat_is_only_offered_on_the_identified_row() {
        let drawn = drawn(true, false, None);
        assert!(drawn.contains("Side chat for queued message 1"), "{drawn}");
        assert!(!drawn.contains("Side chat for queued message 2"));
    }

    #[test]
    fn the_band_counts_and_lists_what_waits_and_offers_send_now() {
        let drawn = drawn(true, false, None);
        for text in [
            "Queued · 2",
            "first one",
            "second one",
            "Taken in later.",
            "Send now",
        ] {
            assert!(drawn.contains(text), "{text}: {drawn}");
        }
    }

    #[test]
    fn an_agent_without_it_has_no_send_now() {
        assert!(!drawn(false, false, None).contains("Send now"));
    }

    #[test]
    fn a_send_under_way_says_so_and_a_failed_one_says_why() {
        assert!(drawn(true, true, None).contains("Sending…"));
        assert!(drawn(true, false, Some("it did not stop")).contains("it did not stop"));
    }
}
