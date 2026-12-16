//! The cards inserted between file blocks of the shared review stream.

use std::rc::Rc;

use dioxus::prelude::*;
use tsumugi_core::diff_view::GuideHeading;
use tsumugi_model::repository::DiffLine;
use tsumugi_model::review::GuideKind;

#[derive(Clone, PartialEq)]
pub(crate) struct GuideRows {
    pub summary: String,
    pub sections: Vec<GuideHeading>,
    /// The unchanged file order is used to judge imported threads and find
    /// the nearest line in Neovim, even where the guide skips a hunk.
    pub original: Rc<Vec<DiffLine>>,
    pub indices: Vec<usize>,
    pub jump: Signal<Option<usize>>,
    /// The file to bring the cursor to within the section jumped to.
    pub jump_path: Signal<Option<String>>,
    pub active: Signal<Option<usize>>,
    pub onfold: EventHandler<usize>,
}

pub(crate) fn group(kind: Option<GuideKind>) -> &'static str {
    match kind {
        Some(GuideKind::Core) => "Core",
        Some(GuideKind::Supporting) => "Supporting",
        Some(GuideKind::Glue | GuideKind::Test) => "Glue and tests",
        None => "",
    }
}

#[component]
pub(super) fn SectionCard(
    heading: GuideHeading,
    window: tsumugi_core::content::WindowId,
    onfold: EventHandler<usize>,
) -> Element {
    let id = heading.id;
    rsx! {
        section { class: "guide-card", id: "guide-{window}-{id}",
            button { class: "guide-section-title",
                aria_expanded: !heading.folded,
                onclick: move |_| onfold.call(id),
                span { aria_hidden: "true", if heading.folded { "▸" } else { "▾" } }
                "{heading.title}"
            }
            if !heading.folded && !heading.explanation.is_empty() {
                p { "{heading.explanation}" }
            }
        }
    }
}
