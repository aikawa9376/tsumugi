use super::*;
use egui::{Event, ImeEvent};
use tsumugi_model::Key;
use tsumugi_nvim::notation;

fn target(view: &ViewState) -> Option<&Tab> {
    let tab = view.content.active()?;
    (!view.content.conversation(tab)
        && number(tab).is_some()
        && tab.environment() == &view.hosts.environment)
        .then_some(tab)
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
        probe.scrolls_itself = p.takes_mouse();
        probe.reader = e.reader.as_ref().map(reader::Reader::at);
    }
    pub fn effect(&self, view: &ViewState, effect: &Effect) -> bool {
        if let Effect::StartTerminal(ask) = effect {
            return self.start(view, ask);
        }
        let Some(tab) = target(view) else {
            return false;
        };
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
            Effect::PaneKey(k) | Effect::PaneScrollKey(k) => {
                e.selection = None;
                p.key(k);
            }
            Effect::PaneWheel(lines) => p.wheel(*lines, 0, 0),
            Effect::PaneText { text, pasted } => {
                e.selection = None;
                if *pasted {
                    p.paste(text)
                } else {
                    p.type_text(text)
                }
            }
            Effect::ReadConsole(keys) => {
                let initial = keys.iter().filter_map(notation).collect::<String>();
                e.reader = Some(reader::Reader::start(s, p.clone(), initial));
            }
            Effect::ReaderKey(k) => {
                if let (Some(r), Some(keys)) = (&e.reader, notation(k)) {
                    r.input(keys);
                }
            }
            Effect::ConsoleLive => e.reader = None,
            _ => return false,
        }
        true
    }
}

pub fn input(ctx: &egui::Context, state: &mut State, events: &mut Vec<Event>) -> bool {
    let view = &state.view;
    if view.content.focus != Area::Console
        || target(view).is_none()
        || view.tree.filtering
        || view.sidebar.filtering
        || view.overlays.rename.is_some()
        || view.floating.focused
    {
        return false;
    }
    if egui::Popup::is_any_open(ctx) {
        return true;
    }
    let mut incoming = std::mem::take(events).into_iter().peekable();
    while let Some(event) = incoming.next() {
        if state.view.content.focus != Area::Console || state.view.overlays.confirm.is_some() {
            events.push(event);
            continue;
        }
        let Some(tab) = target(&state.view) else {
            events.push(event);
            continue;
        };
        let key = match event {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let mut k = crate::input::key(key, modifiers);
                if let Some(Event::Text(t)) = incoming.peek()
                    && !modifiers.ctrl
                    && !modifiers.mac_cmd
                {
                    k.key = t.clone();
                    incoming.next();
                }
                k
            }
            Event::Copy | Event::Cut => {
                if matches!(event, Event::Copy)
                    && let Some(e) = state.terminals.0.borrow().entries.get(tab)
                    && let (Some(p), Some(range)) = (&e.pane, e.selection)
                {
                    ctx.copy_text(selected(&p.screen(), range));
                    continue;
                }
                Key::new(if matches!(event, Event::Copy) {
                    "c"
                } else {
                    "x"
                })
                .ctrl()
            }
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                if let Some(e) = state.terminals.0.borrow_mut().entries.get_mut(tab) {
                    e.compose(text);
                }
                continue;
            }
            Event::Paste(_) | Event::Text(_) | Event::Ime(ImeEvent::Commit(_)) => {
                let pasted = matches!(event, Event::Paste(_));
                let (Event::Paste(text) | Event::Text(text) | Event::Ime(ImeEvent::Commit(text))) =
                    event
                else {
                    unreachable!()
                };
                if let Some(e) = state.terminals.0.borrow_mut().entries.get_mut(tab) {
                    e.compose(String::new());
                    if state.view.console.reading
                        && let Some(r) = &e.reader
                    {
                        r.input(text.replace('<', "<LT>"));
                        continue;
                    }
                }
                if !text.is_empty() {
                    state.dispatch(Msg::Text { text, pasted });
                }
                continue;
            }
            _ => {
                events.push(event);
                continue;
            }
        };
        state.dispatch(Msg::Key {
            key,
            probe: Box::default(),
        });
    }
    true
}
