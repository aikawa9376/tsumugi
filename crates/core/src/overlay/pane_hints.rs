//! Keyboard selection among the current tab's panes.

use crate::{
    content::{self, WindowId},
    effect::Effect,
    state::ViewState,
};
use tsumugi_model::Key;

/// Home row first, shared by pane and terminal hints.
const KEYS: &[u8; 26] = b"asdfghjklqwertyuiopzxcvbnm";

/// `n` labels of one or two keys, none the beginning of another, the short
/// ones first. No more than two keys can name.
pub fn labels(n: usize) -> Vec<String> {
    let keys = KEYS.len();
    let n = n.min(keys * keys);
    // The keys that begin a label of two come off the far end.
    let pairs = n.saturating_sub(keys).div_ceil(keys - 1);
    let (single, first) = KEYS.split_at(keys - pairs);
    let of = |bytes: &[u8]| bytes.iter().map(|b| char::from(*b)).collect::<String>();
    single
        .iter()
        .map(|a| of(&[*a]))
        .chain(
            first
                .iter()
                .flat_map(|a| KEYS.iter().map(move |b| [*a, *b]))
                .map(|pair| of(&pair)),
        )
        .take(n)
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaneHints {
    tab: u64,
    zoomed: bool,
    choices: Vec<(WindowId, String)>,
    typed: String,
}

impl PaneHints {
    pub fn remaining(&self) -> impl Iterator<Item = (WindowId, &str)> {
        self.choices
            .iter()
            .filter_map(|(id, label)| label.strip_prefix(&self.typed).map(|suffix| (*id, suffix)))
    }
}

pub(crate) fn open(state: &mut ViewState) -> Vec<Effect> {
    let view = &mut state.content;
    let Some(tab) = view.windows.current() else {
        return Vec::new();
    };
    let panes = tab.windows();
    if panes.len() < 2 || state.overlays.pane_hints.is_some() {
        return Vec::new();
    }
    let zoomed = tab.zoomed();
    let names = labels(panes.len());
    state.overlays.pane_hints = Some(PaneHints {
        tab: tab.key(),
        zoomed,
        choices: panes.into_iter().map(|w| w.id).zip(names).collect(),
        typed: String::new(),
    });
    if zoomed {
        view.windows.toggle_zoom();
    }
    Vec::new()
}

pub(crate) fn cancel(state: &mut ViewState) {
    if let Some(open) = state.overlays.pane_hints.take()
        && open.zoomed
        && state
            .content
            .windows
            .current()
            .is_some_and(|t| t.key() == open.tab && !t.zoomed())
    {
        state.content.windows.toggle_zoom();
    }
}

pub(crate) fn settle(state: &mut ViewState, _: &mut Vec<Effect>) {
    if let Some(open) = &state.overlays.pane_hints
        && (super::holder(state) != Some(super::Holder::PaneHints)
            || state.content.windows.current().is_none_or(|tab| {
                tab.key() != open.tab
                    || tab.zoomed()
                    || tab
                        .windows()
                        .into_iter()
                        .map(|w| w.id)
                        .take(KEYS.len() * KEYS.len())
                        .ne(open.choices.iter().map(|(id, _)| *id))
            }))
    {
        cancel(state);
    }
}

pub(super) fn press(state: &mut ViewState, key: Key) -> Vec<Effect> {
    let Some(open) = state.overlays.pane_hints.as_mut() else {
        return Vec::new();
    };
    if !key.ctrl && !key.alt && !key.meta && !key.shift && key.key.len() == 1 {
        open.typed.push_str(&key.key);
        let choice = open
            .remaining()
            .next()
            .map(|(id, rest)| (id, rest.is_empty()));
        match choice {
            Some((id, true)) => {
                state.overlays.pane_hints = None;
                return content::focus_window(state, id);
            }
            Some((_, false)) => return Vec::new(),
            None => {}
        }
    }
    cancel(state);
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actions::Action,
        content::{Axis, Opening, Tab},
        msg::Msg,
        overlay::{Holder, holder},
        scenario::Scenario,
        testing::{here, show},
    };

    fn jump() -> Msg {
        Msg::Window(Action::WindowJump)
    }
    fn one() -> Scenario {
        Scenario::new().send(show(Tab::browser(here(), "/a")))
    }
    fn two() -> Scenario {
        one()
            .send(Msg::Show {
                thing: Tab::Terminal(here(), 2),
                place: None,
                how: Some(Opening::Split(Axis::Row)),
            })
            .send(Msg::Window(Action::WindowZoomToggle))
    }

    #[test]
    fn pane_hints_need_a_split_and_use_short_home_row_labels_first() {
        assert_eq!(holder(one().send(jump()).state()), None);
        assert_eq!(labels(4), ["a", "s", "d", "f"]);
        assert_eq!(labels(27)[24..], ["n", "ma", "ms"]);
        let names = labels(100);
        for (i, name) in names.iter().enumerate() {
            assert!(
                names
                    .iter()
                    .enumerate()
                    .all(|(j, other)| i == j || !other.starts_with(name))
            );
        }
    }

    #[test]
    fn one_letter_jumps_across_pane_kinds_and_keeps_the_tab_expanded() {
        let run = two().send(jump());
        assert_eq!(holder(run.state()), Some(Holder::PaneHints));
        let tab = run.state().content.windows.current().unwrap();
        assert!(!tab.zoomed());
        let first = tab.windows()[0].id;
        let run = run.send(Msg::HeldKey(Key::new("a")));
        assert_eq!(holder(run.state()), None);
        let tab = run.state().content.windows.current().unwrap();
        assert_eq!(tab.focused().id, first);
        assert!(!tab.zoomed());
    }

    #[test]
    fn a_two_letter_jump_waits_for_the_unique_suffix() {
        let run = one()
            .with_state(|state| {
                for id in 2..=27 {
                    state
                        .content
                        .windows
                        .split(Axis::Row, Tab::Terminal(here(), id));
                }
            })
            .send(jump())
            .send(Msg::HeldKey(Key::new("m")));
        let hints = run.state().overlays.pane_hints.as_ref().unwrap();
        assert_eq!(
            hints.remaining().map(|(_, name)| name).collect::<Vec<_>>(),
            ["a", "s"]
        );
        let run = run.send(Msg::HeldKey(Key::new("a")));
        assert_eq!(
            run.state().content.windows.focused(),
            Some(&Tab::Terminal(here(), 26))
        );
        assert_eq!(holder(run.state()), None);
    }

    #[test]
    fn cancelling_pane_hints_restores_focus_and_zoom() {
        for cancel in [
            Msg::HeldKey(Key::new("Escape")),
            Msg::HeldKey(Key::new("x")),
            Msg::WindowFocused(false),
        ] {
            let run = two();
            let before = run.state().content.windows.focused_window();
            let run = run.send(jump()).send(cancel);
            assert_eq!(holder(run.state()), None);
            assert_eq!(run.state().content.windows.focused_window(), before);
            assert!(run.state().content.windows.current().unwrap().zoomed());
        }
    }
}
