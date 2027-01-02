//! This computer's key bindings, listed action by action, each with the keys
//! that run it wherever it works, or area by area as the file writes them;
//! either way changed, taken away or put back in place, and written into the
//! file as it is changed, for every environment.
use super::{about::open_file, widgets::Cx};
use crate::{
    forms::parts::{self, Weight, button, failed, note, section},
    theme::Theme,
};
use eframe::egui::{self, RichText, Ui};
use std::time::{Duration, Instant};
use tsumugi_core::{
    actions::Action,
    keymap::{
        Chord, Context, Keymap,
        by_action::{self, ActionKeys, Bound},
        edit,
    },
};
use tsumugi_protocol::FileText;
use tsumugi_window_shared::client_keys;

/// What an edit of the file came to, its refusal in words.
fn told<E: std::fmt::Display>(edited: Result<String, E>) -> Result<String, String> {
    edited.map_err(|why| why.to_string())
}

/// How long recording keys waits for another before it ends.
const RECORD_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum View {
    /// Action by action, for changing what a key does without knowing the
    /// areas of the window.
    #[default]
    ByAction,
    /// Area by area, as the file writes them, for setting an area apart.
    ByArea,
}

/// Keys typed as the file writes them, or recorded as they are pressed.
#[derive(Default)]
struct Field {
    typed: String,
    recording: bool,
    recorded: Vec<String>,
    /// What was there before recording, put back on Cancel.
    before: String,
    pressed: Option<Instant>,
}

impl Field {
    fn holding(typed: String) -> Self {
        let recording = typed.is_empty();
        Self {
            typed,
            recording,
            ..Self::default()
        }
    }

    fn record(&mut self) {
        self.before = std::mem::take(&mut self.typed);
        self.recorded.clear();
        (self.recording, self.pressed) = (true, None);
    }

    /// Takes the keys pressed while recording.
    fn take(&mut self, ui: &mut Ui) {
        let mut keys = Vec::new();
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    if *pressed {
                        keys.push(crate::input::key(*key, *modifiers));
                    }
                    false
                }
                egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut => false,
                _ => true,
            });
        });
        for k in keys {
            if k.key == "Backspace" && !k.ctrl && !k.alt {
                self.recorded.pop();
            } else if let Some(chord) = Chord::pressed(&k.key, k.ctrl, k.alt, k.shift, k.meta) {
                self.recorded.push(chord);
            } else {
                continue;
            }
            self.typed = self.recorded.join(" ");
            self.pressed = Some(Instant::now());
        }
        if let Some(at) = self.pressed {
            let waited = at.elapsed();
            if waited >= RECORD_WAIT {
                self.recording = false;
            } else {
                ui.ctx().request_repaint_after(RECORD_WAIT - waited);
            }
        }
    }

    /// The field and its buttons; whether Enter was pressed in it.
    fn show(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        let mut entered = false;
        ui.horizontal(|ui| {
            let hint = if self.recording {
                "Press the keys…"
            } else {
                "Ctrl+q h, g g"
            };
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.typed)
                    .id_salt("binding keys")
                    .interactive(!self.recording)
                    .hint_text(hint)
                    .desired_width(240.)
                    .margin(egui::Margin::ZERO)
                    .frame(parts::boxed(theme)),
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Keys"));
            entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if self.recording {
                if button(ui, theme, Weight::Plain, "Done", true) {
                    self.recording = false;
                }
                if button(ui, theme, Weight::Plain, "Cancel recording", true) {
                    self.typed = std::mem::take(&mut self.before);
                    self.recording = false;
                }
            } else if button(ui, theme, Weight::Plain, "Record", true) {
                self.record();
            }
        });
        if self.recording {
            note(
                ui,
                theme,
                "Press each key of the sequence; Backspace takes the last one back. It ends by itself after a pause.",
            );
        }
        entered
    }
}

/// What is open for editing.
enum Form {
    /// Keys added to an action, or put in place of `old`.
    Action {
        action: String,
        old: Option<Bound>,
        areas: Vec<Context>,
        keys: Field,
    },
    /// A binding of an area, changed or added.
    Area {
        ctx: Context,
        was: Option<String>,
        was_action: String,
        action: String,
        keys: Field,
    },
}

#[derive(Default)]
pub struct Keys {
    view: View,
    filter: String,
    /// The file's text as last read or written.
    text: String,
    /// The frame it was last drawn in: the file is read again when the page
    /// is opened again, so a change made by hand shows.
    drawn: Option<u64>,
    failed: Option<String>,
    confirm_reset: bool,
    form: Option<Form>,
}

/// Whether `filter`, lower-cased, finds something in `haystacks`.
fn finds(filter: &str, haystacks: &[&str]) -> bool {
    filter.is_empty() || haystacks.iter().any(|h| h.to_lowercase().contains(filter))
}

/// The areas `areas` names, as they are titled.
fn titles(map: &Keymap, areas: &[Context]) -> String {
    let titles: Vec<&str> = areas.iter().map(|a| map.title(*a)).collect();
    titles.join(" · ")
}

fn label(action: &str) -> String {
    action
        .parse::<Action>()
        .map(|a| a.label())
        .unwrap_or_default()
}

fn read_file() -> String {
    match client_keys::read().text {
        FileText::Read { text } => text,
        _ => String::new(),
    }
}

impl Keys {
    fn apply(&mut self, next: Result<String, String>) {
        match next {
            Ok(text) => {
                self.failed = client_keys::save(&text).err();
                (self.text, self.form) = (text, None);
            }
            Err(why) => self.failed = Some(why),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let theme = cx.theme();
        let frame = ui.ctx().cumulative_frame_nr();
        let opened = self.drawn.replace(frame).is_none_or(|at| at + 1 < frame);
        let focused = ui.input(|i| {
            let mut events = i.events.iter();
            events.any(|e| matches!(e, egui::Event::WindowFocused(true)))
        });
        if (opened || focused) && self.form.is_none() {
            self.text = read_file();
        }
        // Before any widget of the page can take them.
        if let Some(Form::Action { keys, .. } | Form::Area { keys, .. }) = &mut self.form
            && keys.recording
        {
            keys.take(ui);
        }
        parts::unboxed(ui, theme, |ui| {
            let mut open = false;
            ui.horizontal_wrapped(|ui| {
                if parts::option(ui, theme, self.view == View::ByAction, "By action").clicked() {
                    self.view = View::ByAction;
                }
                if parts::option(ui, theme, self.view == View::ByArea, "By area").clicked() {
                    self.view = View::ByArea;
                }
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .id_salt("keys filter")
                        .hint_text("Filter by key, action or what it does")
                        .desired_width(260.)
                        .margin(egui::Margin::ZERO)
                        .frame(parts::boxed(theme)),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter bindings")
                });
                open = button(ui, theme, Weight::Plain, "Open keys.toml", true);
                if button(ui, theme, Weight::Plain, "Reset all…", !self.confirm_reset) {
                    self.confirm_reset = true;
                }
            });
            if open {
                self.failed = open_file(&client_keys::path(), client_keys::STARTER).err();
            }
            if self.confirm_reset {
                self.reset_all(ui, theme);
            }
            note(
                ui,
                theme,
                match self.view {
                    View::ByAction => {
                        "Each action with the keys that run it, in every area it works in. Click a key to change it, × to take it away, + to add one. A key marked with an area runs the action only there."
                    }
                    View::ByArea => {
                        "Every binding, area by area, as keys.toml writes them. An area's binding wins there over a Global one; click one to change it."
                    }
                },
            );
            if let Some(why) = &self.failed {
                failed(ui, theme, why);
            }
        });
        let map = match Keymap::with_user(&self.text) {
            Ok(map) => map,
            Err(why) => {
                let why = format!(
                    "keys.toml cannot be read, so it cannot be changed here until it is fixed: {why}"
                );
                return parts::unboxed(ui, theme, |ui| failed(ui, theme, &why));
            }
        };
        match self.view {
            View::ByAction => self.by_action(ui, theme, &map),
            View::ByArea => self.by_area(ui, theme, &map),
        }
    }

    fn reset_all(&mut self, ui: &mut Ui, theme: &Theme) {
        let (mut reset, mut keep) = (false, false);
        egui::Frame::new()
            .stroke((1., theme.var("--fail")))
            .corner_radius(8.)
            .inner_margin(12.)
            .show(ui, |ui| {
                ui.label(RichText::new("Reset every binding?").font(crate::theme::bold(13.)));
                note(
                    ui,
                    theme,
                    "keys.toml is left with no binding of its own, so every key does what Tsumugi binds it to. Its comments stay.",
                );
                ui.horizontal(|ui| {
                    reset = button(ui, theme, Weight::Danger, "Reset every binding", true);
                    keep = button(ui, theme, Weight::Plain, "Keep them", true);
                });
            });
        if reset {
            self.apply(told(edit::reset_all(&self.text)));
        }
        self.confirm_reset &= !(reset || keep);
    }

    fn by_action(&mut self, ui: &mut Ui, theme: &Theme, map: &Keymap) {
        let sections = match by_action::sections(&self.text) {
            Ok(sections) => sections,
            Err(why) => return parts::unboxed(ui, theme, |ui| failed(ui, theme, &why.to_string())),
        };
        let filter = self.filter.to_lowercase();
        let mut next = None;
        for group in sections {
            let shown: Vec<ActionKeys> = group
                .actions
                .into_iter()
                .filter(|a| {
                    finds(&filter, &[&a.label, &a.action, &a.does])
                        || a.keys
                            .iter()
                            .any(|b| finds(&filter, &[&b.keys, &titles(map, &b.areas)]))
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            section(ui, theme, group.title);
            for item in shown {
                parts::card_item_compact(ui, theme, |ui| {
                    ui.push_id(&item.action, |ui| {
                        self.action(ui, theme, map, &item, &mut next);
                    });
                });
            }
        }
        if let Some(next) = next {
            self.apply(next);
        }
    }

    /// One action: its keys, each to change or take away, a way to add one,
    /// and the way back to tsumugi's own.
    fn action(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        map: &Keymap,
        item: &ActionKeys,
        next: &mut Option<Result<String, String>>,
    ) {
        let action = &item.action;
        let changed = if item.changed { " · changed" } else { "" };
        ui.label(RichText::new(format!("{}{changed}", item.label)).size(13.));
        ui.add_space(crate::tokens::space::XS);
        note(ui, theme, &item.does);
        ui.add_space(crate::tokens::space::SM);
        let editing = matches!(&self.form, Some(Form::Action { action: of, .. }) if of == action);
        ui.horizontal_wrapped(|ui| {
            for bound in &item.keys {
                let partial = !item.everywhere(bound)
                    || bound.areas.iter().any(|c| matches!(c, Context::Program(_)));
                let text = if partial {
                    format!("{} ({})", bound.keys, titles(map, &bound.areas))
                } else {
                    bound.keys.clone()
                };
                let hover = format!("Change what {} does: {}", bound.keys, item.label);
                let key =
                    parts::option(ui, theme, false, RichText::new(text).monospace().size(12.));
                if key.on_hover_text(hover).clicked() {
                    self.form = Some(Form::Action {
                        action: action.clone(),
                        old: Some(bound.clone()),
                        areas: bound.areas.clone(),
                        keys: Field::holding(bound.keys.clone()),
                    });
                }
                let away = format!("Take {} away from {}", bound.keys, item.label);
                if small(ui, theme, "×", &away) {
                    *next = Some(told(by_action::remove(
                        &self.text,
                        action,
                        &bound.keys,
                        &bound.areas,
                    )));
                }
            }
            if item.keys.is_empty() {
                note(ui, theme, "No keys");
            }
            if !editing && small(ui, theme, "+", &format!("Add keys to {}", item.label)) {
                // Global covers every area already.
                let areas = if item.areas.contains(&Context::Global) {
                    vec![Context::Global]
                } else {
                    item.areas.clone()
                };
                self.form = Some(Form::Action {
                    action: action.clone(),
                    old: None,
                    areas,
                    keys: Field::holding(String::new()),
                });
            }
            let back = format!("Back to tsumugi's keys for {}", item.label);
            if item.changed && small(ui, theme, "Reset", &back) {
                *next = Some(told(by_action::reset(&self.text, action)));
            }
        });
        let Some(Form::Action {
            action: of,
            old,
            areas,
            keys,
        }) = &mut self.form
        else {
            return;
        };
        if of != action {
            return;
        }
        let entered = keys.show(ui, theme);
        if item.areas.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                note(ui, theme, "Runs it in");
                for area in &item.areas {
                    let mut on = areas.contains(area);
                    let checkbox = parts::check(ui, &mut on, map.title(*area));
                    if checkbox.on_hover_text(area.hint()).changed() {
                        areas.retain(|c| c != area);
                        if on {
                            areas.push(*area);
                        }
                    }
                }
            });
        }
        let typed = keys.typed.trim().to_owned();
        let chosen: Vec<Context> = map.contexts().filter(|c| areas.contains(c)).collect();
        let edited = by_action::edited(&self.text, action, old.as_ref(), &typed, &chosen);
        let valid = matches!(edited, Some(Ok(_)));
        let same = old
            .as_ref()
            .is_some_and(|b| b.keys == typed && b.areas == chosen);
        if !typed.is_empty() && chosen.is_empty() {
            failed(ui, theme, "Choose an area for the keys to run it in.");
        }
        if let Some(Err(why)) = &edited {
            failed(ui, theme, &format!("{typed} cannot be bound: {why}"));
        }
        if valid {
            for clash in by_action::clashes(map, action, &typed, &chosen, old.as_ref()) {
                warn(ui, theme, &clash);
            }
            if chosen.contains(&Context::Global) && by_action::types(&typed) {
                warn(
                    ui,
                    theme,
                    &format!(
                        "Bound in Global, {typed} is taken from the tree and the console, where it moves and types. Bind it in the areas it is for instead, or hold Ctrl or Command with it."
                    ),
                );
            }
        }
        let ready = valid && !same && !keys.recording;
        let (mut save, mut cancel) = (entered && ready, false);
        cancel |= !keys.recording && ui.input(|i| i.key_pressed(egui::Key::Escape));
        let name = if old.is_some() { "Save" } else { "Add" };
        ui.horizontal(|ui| {
            save |= button(ui, theme, Weight::Primary, name, ready);
            cancel |= button(ui, theme, Weight::Plain, "Cancel", true);
        });
        if save {
            *next = edited.map(told);
        }
        if cancel {
            self.form = None;
        }
    }

    fn by_area(&mut self, ui: &mut Ui, theme: &Theme, map: &Keymap) {
        let removed = edit::removed(&self.text, map);
        let shipped = Keymap::defaults();
        let defaults = shipped.listed();
        let listed = map.listed();
        let filter = self.filter.to_lowercase();
        let shows = |keys: &str, action: &str| finds(&filter, &[keys, action, &label(action)]);
        let mut next = None;
        for ctx in map.contexts() {
            let area = map.name(ctx);
            let area_matches = finds(&filter, &[area, map.title(ctx)]);
            let rows: Vec<_> = listed
                .iter()
                .filter(|(a, k, act)| *a == area && (area_matches || shows(k, act)))
                .collect();
            let gone: Vec<(&String, String)> = removed
                .iter()
                .filter(|(a, _)| *a == area)
                .map(|(_, k)| (k, edit::default_of(area, k).unwrap_or_default()))
                .filter(|(k, action)| area_matches || shows(k, action))
                .collect();
            let adding = matches!(
                &self.form,
                Some(Form::Area { ctx: of, was: None, .. }) if *of == ctx
            );
            // Filtering, an area with nothing that matches is noise.
            if !area_matches && rows.is_empty() && gone.is_empty() && !adding {
                continue;
            }
            section(ui, theme, map.title(ctx));
            parts::card_note(ui, theme, ctx.hint());
            ui.push_id(area, |ui| {
                for (_, keys, action) in rows {
                    let open = matches!(
                        &self.form,
                        Some(Form::Area { ctx: of, was: Some(was), .. }) if *of == ctx && was == keys
                    );
                    if open {
                        parts::card_item_compact(ui, theme, |ui| {
                            self.binding(ui, theme, map, &mut next);
                        });
                        continue;
                    }
                    let default = defaults.iter().find(|(a, k, _)| *a == area && k == keys);
                    let changed = default.map(|d| &d.2) != Some(action);
                    let mark = match (changed, default) {
                        (false, _) => "",
                        (true, Some(_)) => " · changed",
                        (true, None) => " · added",
                    };
                    parts::card_item_compact(ui, theme, |ui| {
                        ui.horizontal(|ui| {
                            let row = format!("{keys}   {}  ({action}){mark}", label(action));
                            if parts::option(ui, theme, false, row).clicked() {
                                self.form = Some(Form::Area {
                                    ctx,
                                    was: Some(keys.clone()),
                                    was_action: action.clone(),
                                    action: action.clone(),
                                    keys: Field::holding(keys.clone()),
                                });
                            }
                            if changed {
                                let (name, hover) = match default {
                                    Some(d) => ("Reset", format!("Back to {}", d.2)),
                                    None => ("Remove", format!("Take {keys} away")),
                                };
                                if small(ui, theme, name, &hover) {
                                    next = Some(told(edit::reset(&self.text, area, keys)));
                                }
                            }
                        });
                    });
                }
                for (keys, action) in gone {
                    parts::card_item_compact(ui, theme, |ui| {
                        ui.horizontal(|ui| {
                            let row = format!("{keys}   {}  ({action}) · taken away", label(&action));
                            note(ui, theme, &row);
                            if small(ui, theme, "Restore", &format!("Restore {keys}")) {
                                next = Some(told(edit::reset(&self.text, area, keys)));
                            }
                        });
                    });
                }
                parts::card_item_compact(ui, theme, |ui| {
                    if adding {
                        self.binding(ui, theme, map, &mut next);
                    } else if small(
                        ui,
                        theme,
                        "+ Add binding",
                        &format!("Add a binding to {}", map.title(ctx)),
                    ) {
                        let action = "cursor.down".to_owned();
                        self.form = Some(Form::Area {
                            ctx,
                            was: None,
                            was_action: String::new(),
                            action,
                            keys: Field::holding(String::new()),
                        });
                    }
                });
            });
        }
        if let Some(next) = next {
            self.apply(next);
        }
    }

    /// The form a binding of an area is changed or added in.
    fn binding(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        map: &Keymap,
        next: &mut Option<Result<String, String>>,
    ) {
        let Some(Form::Area {
            ctx,
            was,
            was_action,
            action,
            keys,
        }) = &mut self.form
        else {
            return;
        };
        let area = map.name(*ctx);
        let entered = keys.show(ui, theme);
        let mut choices: Vec<(String, String)> = by_action::sections("")
            .unwrap_or_default()
            .into_iter()
            .flat_map(|group| {
                let title = group.title;
                group.actions.into_iter().map(move |a| {
                    let shown = format!("{title} · {} — {}", a.label, a.action);
                    (a.action, shown)
                })
            })
            .collect();
        // An action with an argument no row offers, as `console.send Ctrl+q`,
        // is kept as it was written.
        if !was_action.is_empty() && !choices.iter().any(|(a, _)| a == was_action) {
            choices.insert(0, (was_action.clone(), was_action.clone()));
        }
        parts::select(ui, theme, &mut false, "Action", action, choices);
        let typed = keys.typed.trim().to_owned();
        let valid = edit::bindable(area, &typed, action);
        let same = was.as_deref() == Some(typed.as_str()) && was_action == action;
        if !typed.is_empty() && !valid {
            failed(ui, theme, &format!("{typed} is not a key tsumugi knows."));
        }
        if valid {
            for clash in map.clashes(*ctx, &typed, was.as_deref()) {
                warn(ui, theme, &clash);
            }
        }
        let ready = valid && !same && !keys.recording;
        let (mut save, mut cancel, mut delete) = (entered && ready, false, false);
        cancel |= !keys.recording && ui.input(|i| i.key_pressed(egui::Key::Escape));
        let name = if was.is_some() { "Save" } else { "Add" };
        ui.horizontal(|ui| {
            save |= button(ui, theme, Weight::Primary, name, ready);
            cancel |= button(ui, theme, Weight::Plain, "Cancel", true);
            if was.is_some() {
                delete = button(ui, theme, Weight::Danger, "Delete", true);
            }
        });
        if save {
            *next = Some(told(edit::rebind(
                &self.text,
                area,
                was.as_deref(),
                &typed,
                action,
            )));
        }
        if delete && let Some(old) = was {
            *next = Some(told(edit::unbind(&self.text, area, old)));
        }
        if cancel {
            self.form = None;
        }
    }
}

/// A small button, named for assistive technology by what it does.
fn small(ui: &mut Ui, theme: &Theme, label: &str, name: &str) -> bool {
    let response = parts::compact(ui, theme, label, true);
    let name = name.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    response.on_hover_text(name).clicked()
}

fn warn(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(12.).color(theme.var("--wait")));
}
