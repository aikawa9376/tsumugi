//! The band on the prompt's card that lists what waits for its session.

use dioxus::prelude::*;
use tsumugi_core::content::Tab;
use tsumugi_core::msg::Msg;
use tsumugi_core::prompt::queue::{QueueCard, card};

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
    rsx! {
        if let Some(queue) = shown() {
            QueueBand {
                queue,
                onsend: move |()| app.dispatch(Msg::SendQueuedNow(tab.clone())),
            }
        }
    }
}

#[component]
fn QueueBand(queue: QueueCard, onsend: EventHandler<()>) -> Element {
    let count = queue.queued.len();
    let send = if queue.sending {
        "Sending…"
    } else {
        "Send now"
    };
    rsx! {
        div { class: "prompt-queue",
            div { class: "prompt-queue-bar",
                details { class: "prompt-queue-list",
                    summary { "Queued · {count}" }
                    div { class: "prompt-queue-items",
                        for (i , text) in queue.queued.iter().enumerate() {
                            div { key: "{i}", class: "prompt-queue-item", "{text}" }
                        }
                    }
                    div { class: "prompt-queue-note", "{queue.note}" }
                }
                if queue.send_now {
                    Button {
                        kind: "compact",
                        disabled: queue.sending,
                        onclick: move |_| onsend.call(()),
                        "{send}"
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
        #[derive(Clone, PartialEq, Props)]
        struct Shown {
            queue: QueueCard,
        }
        fn frame(shown: Shown) -> Element {
            rsx! {
                QueueBand { queue: shown.queue, onsend: |_| {} }
            }
        }
        let queue = QueueCard {
            queued: vec!["first one".into(), "second one".into()],
            send_now,
            note: "Taken in later.".into(),
            sending,
            failed: failed.map(String::from),
        };
        let mut dom = VirtualDom::new_with_props(frame, Shown { queue });
        let mut edits = dioxus::core::Mutations::default();
        dom.rebuild(&mut edits);
        format!("{:?}", edits.edits)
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
