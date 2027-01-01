//! Labels over what the console shows, to choose a link, a file or a commit
//! with one or two keys.

use super::{
    links::{Hit, Target},
    *,
};
use crate::tokens::radius;
use egui::{Event, ImeEvent};
use felis_grid::ScreenBuffer;
use std::path::Path;
use tsumugi_core::effect::HintAction;

#[cfg(test)]
mod tests;

/// The home row first: the nearest keys go to what is nearest the prompt.
const KEYS: &[u8; 26] = b"asdfghjklqwertyuiopzxcvbnm";

#[derive(Debug)]
struct Item {
    hit: Hit,
    target: Target,
    label: String,
}

#[derive(Debug)]
pub(super) struct Mode {
    pub tab: Tab,
    action: HintAction,
    items: Vec<Item>,
    typed: String,
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    End,
    Choose(usize),
}

/// `n` labels of one or two keys, none the beginning of another, the short
/// ones first. No more than two keys can name.
fn labels(n: usize) -> Vec<String> {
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

fn offered(target: &Target, text: &str, action: HintAction) -> bool {
    match action {
        // A hash has nothing to open: it is copied.
        HintAction::Open => *target != Target::Text || links::hash(text),
        HintAction::Copy | HintAction::Insert => true,
    }
}

/// What can be chosen on `screen`. The same text gets the same label
/// wherever it stands.
fn items(
    screen: &ScreenBuffer,
    action: HintAction,
    mut resolve: impl FnMut(&str) -> Option<Target>,
) -> Vec<Item> {
    let mut found: Vec<(String, Option<Target>)> = Vec::new();
    let mut hits = links::scan(screen);
    hits.reverse();
    hits.retain(|hit| {
        if !found.iter().any(|(text, _)| *text == hit.text) {
            let target = resolve(&hit.text).filter(|t| offered(t, &hit.text, action));
            found.push((hit.text.clone(), target));
        }
        found
            .iter()
            .any(|(text, target)| *text == hit.text && target.is_some())
    });
    found.retain(|(_, target)| target.is_some());
    let labels = labels(found.len());
    hits.into_iter()
        .filter_map(|hit| {
            let at = found.iter().position(|(text, _)| *text == hit.text)?;
            Some(Item {
                target: found[at].1.clone()?,
                label: labels.get(at)?.clone(),
                hit,
            })
        })
        .collect()
}

impl Mode {
    fn press(&mut self, key: &tsumugi_model::Key) -> Step {
        let mut chars = key.key.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return Step::End;
        };
        if key.ctrl || key.alt || key.meta || !c.is_ascii_lowercase() {
            return Step::End;
        }
        self.typed.push(c);
        if let Some(at) = self.items.iter().position(|i| i.label == self.typed) {
            return Step::Choose(at);
        }
        if self.items.iter().any(|i| i.label.starts_with(&self.typed)) {
            Step::Wait
        } else {
            Step::End
        }
    }

    /// A label goes with its text: a spinner elsewhere does not end the
    /// choice, a scrolled screen does.
    fn keep(&mut self, screen: &ScreenBuffer) -> bool {
        let now = links::scan(screen);
        self.items.retain(|item| now.contains(&item.hit));
        self.items.iter().any(|i| i.label.starts_with(&self.typed))
    }

    /// Whether anything is left to choose.
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        size: Size,
        theme: &crate::theme::Theme,
        screen: &ScreenBuffer,
    ) -> bool {
        if !self.keep(screen) {
            return false;
        }
        let cell = vec2(size.cell_width as f32, size.cell_height as f32);
        let painter = ui.painter().with_clip_rect(rect.expand(radius::SM));
        let (ground, ink) = (theme.var("--accent"), theme.var("--on-accent"));
        let font = egui::FontId::monospace((cell.y * 0.72).round().max(9.));
        let at = |row: u16, col: u16| rect.min + vec2(col as f32 * cell.x, row as f32 * cell.y);
        for item in &self.items {
            let Some(rest) = item.label.strip_prefix(&self.typed) else {
                continue;
            };
            let (first, last) = (item.hit.first, item.hit.last);
            for row in first.0..=last.0 {
                let from = if row == first.0 { first.1 } else { 0 };
                let to = if row == last.0 { last.1 + 1 } else { size.cols };
                let under = at(row + 1, from) - vec2(0., 1.);
                painter.rect_filled(
                    Rect::from_min_size(under, vec2((to - from) as f32 * cell.x, 1.)),
                    0.,
                    ground,
                );
            }
            let galley = painter.layout_no_wrap(rest.to_ascii_uppercase(), font.clone(), ink);
            let wide = (galley.size().x + 6.).max(cell.x);
            let chip = Rect::from_min_size(at(first.0, first.1), vec2(wide, cell.y));
            painter.rect_filled(chip, radius::SM, ground);
            painter.galley(chip.center() - galley.size() / 2., galley, ink);
        }
        true
    }
}

impl Hub {
    pub(crate) fn hints(&self, view: &ViewState, action: HintAction) -> Option<Msg> {
        let tab = keys::target(view)?;
        let mut store = self.0.borrow_mut();
        store.hints = None;
        store.end_search();
        let e = store.entries.get(tab)?;
        e.pane.as_ref().filter(|p| !p.exited())?;
        #[cfg(unix)]
        if e.editor.is_some() {
            return Some(Msg::Notice("Hints work in a live console only.".into()));
        }
        let screen = &e.display.previous.as_ref()?.screen;
        let base = start::link_directory(view, tab);
        // A folder cannot be opened here, but its path can be used.
        let there: fn(&Path) -> bool = match action {
            HintAction::Open => Path::is_file,
            HintAction::Copy | HintAction::Insert => Path::exists,
        };
        let items = items(screen, action, |text| {
            links::resolve(text, base.as_deref(), there)
        });
        if items.is_empty() {
            return Some(Msg::Notice("No links, files or commits on screen.".into()));
        }
        store.hints = Some(Mode {
            tab: tab.clone(),
            action,
            items,
            typed: String::new(),
        });
        None
    }

    /// Takes the keys while labels are shown: what to do for this one, or
    /// none when it is not for them.
    pub(crate) fn hint_key(&self, msg: &Msg) -> Option<Vec<Msg>> {
        let mut store = self.0.borrow_mut();
        let mode = store.hints.as_mut()?;
        let step = match msg {
            Msg::Key { key, .. } => mode.press(key),
            Msg::Text { .. } => Step::Wait,
            _ => return None,
        };
        if let Some(s) = &store.context {
            s.ctx.request_repaint();
        }
        if step == Step::Wait {
            return Some(Vec::new());
        }
        let mut mode = store.hints.take()?;
        let Step::Choose(at) = step else {
            return Some(Vec::new());
        };
        let item = mode.items.swap_remove(at);
        let text = item.hit.text;
        if mode.action == HintAction::Insert {
            return Some(vec![Msg::Text { text, pasted: true }]);
        }
        if mode.action == HintAction::Open
            && let Some(msg) = item.target.open(&mode.tab, &text, false)
        {
            return Some(vec![msg]);
        }
        let told = Msg::Notice(format!("Copied {text}"));
        if let Some(s) = &store.context {
            s.ctx.copy_text(text);
        }
        Some(vec![told])
    }

    /// What is no key ends the choice. A click or the wheel then does what it
    /// always does; text from elsewhere is dropped.
    pub(crate) fn hint_events(&self, events: &mut Vec<Event>) {
        let mut store = self.0.borrow_mut();
        if store.hints.is_none() {
            return;
        }
        let mut end = false;
        events.retain(|event| match event {
            Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(ImeEvent::Commit(_)) => {
                end = true;
                false
            }
            Event::PointerButton { pressed: true, .. }
            | Event::MouseWheel { .. }
            | Event::WindowFocused(false) => {
                end = true;
                true
            }
            _ => true,
        });
        if end {
            store.hints = None;
        }
    }
}
