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
