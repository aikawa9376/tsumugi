use super::*;
use egui::{Event, ImeEvent};

use tsumugi_core::content::broadcast;
use tsumugi_nvim::notation;

fn shared_input(effect: &Effect) -> bool {
    matches!(effect, Effect::PaneKey(_))
        || matches!(effect, Effect::PaneText { text, .. } if !text.is_empty())
}

fn available(entry: &Entry) -> bool {
    #[cfg(unix)]
    if entry.editor.is_some() {
        return false;
    }
    entry.reader.is_none() && entry.pane.as_ref().is_some_and(|p| !p.exited())
}

fn deliver(entry: &mut Entry, effect: &Effect) {
    let Some(p) = &entry.pane else { return };
    entry.selection = None;
    match effect {
        Effect::PaneKey(key) | Effect::PaneScrollKey(key) => {
            p.key(key);
        }
        Effect::PaneText { text, pasted: true } => p.paste(text),
        Effect::PaneText {
            text,
            pasted: false,
        } => p.type_text(text),
        _ => unreachable!(),
    }
}

pub(super) fn target(view: &ViewState) -> Option<&Tab> {
    let tab = view.content.active()?;
    (!view.content.conversation(tab) && number(tab).is_some()).then_some(tab)
}
impl Hub {
    pub fn probe_message(&self, view: &ViewState, msg: &mut Msg) {
        let (Msg::Key { probe, .. } | Msg::Perform { probe, .. }) = msg else {
            return;
        };
        let Some(tab) = target(view) else { return };
        let store = self.0.borrow();
        let Some(e) = store.entries.get(tab) else {
            return;
        };
        let Some(p) = e.pane.as_ref().filter(|p| !p.exited()) else {
            return;
        };
        probe.pane = true;
        probe.rows = p.dims().1;
        probe.scrolls_itself = p.takes_mouse() && !e.reader.as_ref().is_some_and(|r| r.snapshot);
        probe.reader = e.reader.as_ref().map(reader::Reader::at);
    }
    pub fn effect(&self, view: &ViewState, effect: &Effect) -> bool {
        if !self.focused_effect(view, effect) {
            return false;
        }
        if shared_input(effect) && broadcast::accepts_input(view) {
            let targets = self.broadcast_targets(view);
            let mut store = self.0.borrow_mut();
            if store.search.is_none()
                && store.hints.is_none()
                && let Some(source) = target(view)
                && targets.contains(&source)
            {
                for tab in targets {
                    if tab != source
                        && let Some(entry) = store.entries.get_mut(tab).filter(|e| available(e))
                    {
                        deliver(entry, effect);
                    }
                }
            }
        }
        true
    }

    pub(crate) fn broadcast_targets<'a>(&self, view: &'a ViewState) -> Vec<&'a Tab> {
        if !broadcast::enabled(view) {
            return vec![];
        }
        let store = self.0.borrow();
        let Some(context) = &store.context else {
            return vec![];
        };
        let mut targets = broadcast::targets(view);
        targets.retain(|tab| {
            context
                .link(tab.environment())
                .and_then(|link| link.writable_epoch())
                .is_some()
                && store.entries.get(*tab).is_some_and(available)
        });
        if targets.len() < 2 {
            targets.clear();
        }
        targets
    }

    pub(crate) fn focused_effect(&self, view: &ViewState, effect: &Effect) -> bool {
        if matches!(effect, Effect::ConsoleLive) {
            // The tab may already show the conversation over its console.
            if let Some(tab) = view.content.active()
                && let Some(entry) = self.0.borrow_mut().entries.get_mut(tab)
            {
                entry.reader = None;
            }
            return true;
        }
        if let Effect::StartTerminal(ask) = effect {
            return self.start(view, ask);
        }
        let Some(tab) = target(view) else {
            return false;
        };
        if let Effect::Viewer {
            action: tsumugi_core::viewers::ViewerAction::Location(line, col),
            ..
        } = effect
            && matches!(tab, Tab::Terminal(..))
        {
            self.0
                .borrow_mut()
                .positions
                .insert(tab.clone(), (*line, col.unwrap_or(1)));
            return true;
        }
        let mut store = self.0.borrow_mut();
        let Store {
            context, entries, ..
        } = &mut *store;
        let (Some(s), Some(e)) = (context, entries.get_mut(tab)) else {
            return false;
        };
        let Some(p) = e.pane.as_ref().filter(|p| !p.exited()) else {
            return false;
        };
        #[cfg(unix)]
        if e.editor.as_ref().is_some_and(|g| g.effect(effect)) {
            return true;
        }
        match effect {
            Effect::PaneKey(_) | Effect::PaneScrollKey(_) | Effect::PaneText { .. } => {
                if shared_input(effect) || matches!(effect, Effect::PaneScrollKey(_)) {
                    e.display.trail.record_input();
                }
                deliver(e, effect)
            }
            Effect::PaneWheel(lines) => {
                e.display.trail.record_input();
                p.wheel(*lines, 0, 0)
            }
            Effect::ReadConsole(keys) => {
                let Some(daemon) = s.daemon(tab.environment()) else {
                    return false;
                };
                let initial = keys.iter().filter_map(notation).collect::<String>();
                e.reader = Some(reader::Reader::start(s, daemon, p.clone(), initial, None));
            }
            Effect::ReaderKey(k) => {
                if let (Some(r), Some(keys)) = (&e.reader, notation(k)) {
                    r.input(keys);
                }
            }
            _ => return false,
        }
        true
    }
}

/// Takes a pressed key to the core, and the text the keyboard layout made of
/// it, which winit reports by itself right after.
pub fn key(event: &Event, out: &mut Vec<Msg>, pairs: &mut bool, paired: bool) -> bool {
    match event {
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            *pairs = !modifiers.ctrl && !modifiers.mac_cmd;
            out.push(Msg::Key {
                key: crate::input::key(*key, *modifiers),
                probe: Box::default(),
            });
        }
        Event::Text(text) if paired && matches!(out.last(), Some(Msg::Key { .. })) => {
            if let Some(Msg::Key { key, .. }) = out.last_mut() {
                key.key.clone_from(text);
            }
        }
        _ => return false,
    }
    true
}

pub(crate) fn input(
    state: &State,
    tab: &Tab,
    event: &Event,
    out: &mut Vec<Msg>,
    paired_text: &mut bool,
) -> bool {
    let view = &state.view;
    let paired = std::mem::take(paired_text);
    if !view.floating.focused
        && (view.content.focus != Area::Console
            || target(view) != Some(tab)
            || view.tree.filtering
            || view.sidebar.filtering
            || view.overlays.rename.is_some())
    {
        return false;
    }
    match event {
        event if key(event, out, paired_text, paired) => {}
        Event::Copy | Event::Cut => {
            let store = state.terminals.0.borrow();
            if let Some(e) = store.entries.get(tab) {
                if let Some(r) = &e.reader {
                    r.copy();
                } else if let (Some(text), Some(s)) = (e.copied(), &store.context) {
                    s.ctx.copy_text(text);
                }
            }
        }
        Event::Ime(ImeEvent::Preedit {
            text,
            active_range_chars,
        }) => {
            if let Some(e) = state.terminals.0.borrow_mut().entries.get_mut(tab) {
                e.compose(text.clone(), active_range_chars.clone());
            }
        }
        Event::Paste(text) | Event::Text(text) | Event::Ime(ImeEvent::Commit(text)) => {
            if let Some(e) = state.terminals.0.borrow_mut().entries.get_mut(tab) {
                e.compose(String::new(), None);
                if view.console.reading
                    && let Some(r) = &e.reader
                {
                    r.input(text.replace('<', "<LT>"));
                    return true;
                }
            }
            if !text.is_empty() {
                out.push(Msg::Text {
                    text: text.clone(),
                    pasted: matches!(event, Event::Paste(_)),
                });
            }
        }
        _ => return false,
    }
    true
}

#[derive(Clone, Copy)]
pub(super) enum Clipboard {
    Copy,
    Cut,
    Paste,
}
pub(super) fn clipboard(k: egui::Key, m: egui::Modifiers, terminal: bool) -> Option<Clipboard> {
    use egui::Key::*;
    if m.alt {
        return None;
    }
    if k == Insert {
        if m.shift {
            return Some(Clipboard::Paste);
        }
        if m.ctrl {
            return Some(Clipboard::Copy);
        }
    }
    // A Mac's clipboard goes by Command alone: Control is the program's.
    let ctrl = m.ctrl && !cfg!(target_os = "macos") && (m.shift || !terminal);
    if m.mac_cmd || ctrl {
        match k {
            C => Some(Clipboard::Copy),
            X => Some(Clipboard::Cut),
            V => Some(Clipboard::Paste),
            _ => None,
        }
    } else {
        None
    }
}

/// Whether something open over the window has the clipboard's keys in place
/// of the prompt or the terminal that had the focus before it.
fn covered(view: &tsumugi_core::state::ViewState) -> bool {
    use tsumugi_core::overlay::{holding, takes_text_away};
    takes_text_away(&holding(&view.overlays, &view.picker, &view.chrome))
}

pub fn shortcuts(ctx: &egui::Context, state: &State, events: &mut Vec<Event>, editing: bool) {
    let picking = state.view.picker.open.is_some();
    let prompt = crate::conversation::types(state) && !covered(&state.view);
    let terminal = prompt
        || state.view.floating.focused && !covered(&state.view)
        || !editing
            && state.view.content.focus == Area::Console
            && target(&state.view).is_some()
            && tsumugi_core::overlay::holder(&state.view).is_none();
    #[cfg(target_os = "macos")]
    crate::platform::option(
        events,
        state.view.config.settings.console.option_as_alt,
        terminal,
    );
    events.retain_mut(|e| {
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = e
        else {
            return true;
        };
        match clipboard(*key, *modifiers, terminal) {
            // Closes the picker, as the keymap has it.
            Some(Clipboard::Copy) if picking && modifiers.ctrl && !modifiers.shift => {}
            Some(Clipboard::Copy) => *e = Event::Copy,
            Some(Clipboard::Cut) => *e = Event::Cut,
            Some(Clipboard::Paste) => {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if prompt && crate::conversation::attachments::paste(ctx, state) {
                    return false;
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                return false;
            }
            None => {}
        }
        true
    });
}

#[test]
fn the_picker_takes_the_clipboard_s_keys_from_the_prompt_behind_it() {
    let mut state = State::default();
    assert!(!covered(&state.view));
    state.view.picker.open = Some(tsumugi_core::picker::Picking::Go(Default::default()));
    assert!(covered(&state.view));
    let pressed = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL,
    };
    let mut events = vec![pressed(egui::Key::V), pressed(egui::Key::C)];
    shortcuts(&egui::Context::default(), &state, &mut events, false);
    // The first pastes; the second still closes the picker.
    assert_eq!(events, [pressed(egui::Key::C)]);
}

#[test]
fn broadcast_shares_keys_and_committed_text_but_never_images_or_scrolling() {
    let key = tsumugi_model::Key::new("Enter");
    assert!(shared_input(&Effect::PaneKey(key.clone())));
    assert!(!shared_input(&Effect::PaneScrollKey(key)));
    assert!(!shared_input(&Effect::PaneWheel(1)));
    for pasted in [false, true] {
        assert!(shared_input(&Effect::PaneText {
            text: "hello".into(),
            pasted
        }));
        assert!(!shared_input(&Effect::PaneText {
            text: String::new(),
            pasted
        }));
    }
}
