use crate::components::standing_glyph;
use crate::icons::{Icon, IconView};
use dioxus::prelude::*;
pub(super) use tsumugi_window_shared::summary::{Summary, summarize};
#[component]
pub(super) fn WorkSummary(summary: Summary) -> Element {
    let label = summary.label();
    rsx! {
        if !summary.is_empty() {
            span { class: "tree-summary", role: "img", "aria-label": label.clone(), title: label,
                if summary.sessions > 0 {
                    span { class: "tree-count tree-total", title: "{summary.sessions} sessions",
                        IconView { icon: Icon::Message, size: 12 }
                        "{summary.sessions}"
                    }
                }
                if summary.terminals > 0 {
                    span { class: "tree-count tree-total", title: "{summary.terminals} terminals",
                        IconView { icon: Icon::Terminal2, size: 12 }
                        "{summary.terminals}"
                    }
                }
                if summary.neovims > 0 {
                    span { class: "tree-count tree-total", title: "{summary.neovims} Neovims",
                        IconView { icon: Icon::FilePencil, size: 12 }
                        "{summary.neovims}"
                    }
                }
                for (standing, count) in &summary.states {
                    if let Some((class, icon, _)) = standing_glyph(standing) {
                        span { class: "tree-count {class}", title: "{count} {standing.word}",
                            IconView { icon, size: 12 }
                            "{count}"
                        }
                    }
                }
            }
        }
    }
}
