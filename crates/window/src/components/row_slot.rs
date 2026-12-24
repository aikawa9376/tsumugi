use dioxus::prelude::*;

use super::{Hue, PlaceMark, StateGlyph};
use crate::icons::Icon;

/// What stands in the slot at the start of a row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SlotMark {
    /// How the row's work stands.
    State {
        class: String,
        icon: Icon,
        title: String,
    },
    /// Nothing to say: a small dot, fainter for what was never started.
    Dot { unstarted: bool },
    /// An arrow that folds, or the icon of a kind.
    Place { icon: Icon, hue: Option<Hue> },
    /// Only the room, or what the caller puts in it.
    Empty,
}

fn dot_class(unstarted: bool) -> &'static str {
    if unstarted {
        "row-dot unstarted"
    } else {
        "row-dot"
    }
}

/// The fixed-width slot every row starts with, so names of rows at the same
/// depth start at the same place whatever they are marked with.
#[component]
pub(crate) fn RowSlot(mark: SlotMark, children: Element) -> Element {
    rsx! {
        span { class: "row-slot",
            match mark {
                SlotMark::State { class, icon, title } => rsx! { StateGlyph { class, icon, size: 13, title } },
                SlotMark::Dot { unstarted } => rsx! { span { class: dot_class(unstarted) } },
                SlotMark::Place { icon, hue } => rsx! { PlaceMark { icon, hue } },
                SlotMark::Empty => rsx! {},
            }
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_never_started_has_the_fainter_dot() {
        assert_eq!(dot_class(false), "row-dot");
        assert_eq!(dot_class(true), "row-dot unstarted");
        let css = include_str!("../../assets/css/tree.css");
        assert!(css.contains(".row-slot { flex: none; display: inline-flex; align-items: center; justify-content: center; width: 16px;"));
        assert!(css.contains(
            ".row-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--text-3); }"
        ));
        assert!(css.contains(".row-dot.unstarted { background: var(--text-4); }"));
    }
}
