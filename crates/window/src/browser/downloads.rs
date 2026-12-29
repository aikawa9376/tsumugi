//! The downloads of a page, which a shelf under its toolbar lists while they
//! run and after they have finished.

use dioxus::prelude::*;

use crate::icons::{Icon, IconView};

pub(super) use tsumugi_window_shared::browser::downloads::{Row, Shelf, State};

/// The shelf under a page's toolbar: one line to a download, with what can
/// be done with it.
#[component]
pub(super) fn Rows(
    rows: Vec<Row>,
    on_open: EventHandler<u64>,
    on_show: EventHandler<u64>,
    on_dismiss: EventHandler<u64>,
) -> Element {
    rsx! {
        div { class: "browser-downloads", role: "list", aria_label: "Downloads",
            for row in rows {
                div { key: "{row.id}", class: "browser-download", role: "listitem",
                    match row.state {
                        State::Running => rsx! { IconView { icon: Icon::FolderDown, size: 14 } },
                        State::Done => rsx! { IconView { icon: Icon::Check, size: 14 } },
                        State::Failed => rsx! { IconView { icon: Icon::AlertTriangle, size: 14 } },
                    }
                    div { class: "download-text",
                        span { class: "download-name", title: "{row.path.display()}", "{row.name}" }
                        span { class: "download-status",
                            match row.state {
                                State::Running => format!("Downloading from {}", tsumugi_window_shared::browser::address::name_of(&row.url)),
                                State::Done => "Downloaded".to_string(),
                                State::Failed => "Download failed".to_string(),
                            }
                        }
                    }
                    if row.state == State::Done {
                        button { class: "download-action", r#type: "button",
                            onmousedown: move |e| e.prevent_default(),
                            onclick: move |_| on_open.call(row.id),
                            "Open"
                        }
                        button { class: "download-action", r#type: "button",
                            onmousedown: move |e| e.prevent_default(),
                            onclick: move |_| on_show.call(row.id),
                            "Show"
                        }
                    }
                    if row.state != State::Running {
                        button { class: "download-action", r#type: "button", aria_label: "Dismiss",
                            onmousedown: move |e| e.prevent_default(),
                            onclick: move |_| on_dismiss.call(row.id),
                            IconView { icon: Icon::X, size: 12 }
                        }
                    }
                }
            }
        }
    }
}
