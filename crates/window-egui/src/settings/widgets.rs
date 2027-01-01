//! The rows the pages are made of, and what they change.
use crate::{forms::parts, sidebar::Draw, theme::Theme};
use eframe::egui::{self, Ui};
use std::{collections::HashMap, rc::Rc};
use tsumugi_core::{icons::Icon, settings::Settings};
use tsumugi_model::{EnvironmentId, ProviderModel};
use tsumugi_window_shared::model_pick::{self, PickRow};

pub type Change = Box<dyn FnOnce(&mut Settings)>;
type Set = Rc<dyn Fn(&mut Settings, &str)>;

/// What is being written in a field, kept until it is left.
struct Draft {
    text: String,
    set: Set,
    seen: bool,
}

#[derive(Default)]
pub struct Drafts(HashMap<egui::Id, Draft>);

impl Drafts {
    /// The changes of the fields that are no longer drawn, as when another
    /// page was chosen while one was written in.
    pub fn settle(&mut self) -> Vec<Change> {
        let mut changes: Vec<Change> = Vec::new();
        self.0.retain(|_, draft| {
            if std::mem::take(&mut draft.seen) {
                return true;
            }
            let (set, text) = (draft.set.clone(), std::mem::take(&mut draft.text));
            changes.push(Box::new(move |s| set(s, &text)));
            false
        });
        changes
    }
}

/// A page being drawn: the window's parts and what was changed on it.
pub struct Cx<'c, 'd> {
    pub draw: &'c mut Draw<'d>,
    /// The environment whose work settings are edited.
    pub env: &'c EnvironmentId,
    pub drafts: &'c mut Drafts,
    pub changes: Vec<Change>,
    /// Whether a model picker takes text its provider does not list.
    pub anything: bool,
}

impl<'d> Cx<'_, 'd> {
    pub fn theme(&self) -> &'d Theme {
        self.draw.theme
    }

    pub fn toggle(
        &mut self,
        ui: &mut Ui,
        label: &str,
        says: &str,
        on: bool,
        set: impl FnOnce(&mut Settings, bool) + 'static,
    ) {
        let theme = self.theme();
        let mut value = on;
        parts::row(ui, theme, label, says, |ui| {
            if parts::switch(ui, theme, label, &mut value) {
                self.changes.push(Box::new(move |s| set(s, value)));
            }
        });
    }

    /// One of `options`, each with what it is shown as.
    pub fn choice<T: PartialEq + Clone + 'static>(
        &mut self,
        ui: &mut Ui,
        label: &str,
        says: &str,
        current: T,
        options: impl IntoIterator<Item = (T, String)>,
        set: impl FnOnce(&mut Settings, T) + 'static,
    ) {
        let theme = self.theme();
        let mut value = current;
        parts::row(ui, theme, label, says, |ui| {
            if parts::select(ui, theme, &mut false, label, &mut value, options) {
                self.changes.push(Box::new(move |s| set(s, value)));
            }
        });
    }

    /// A field with no row around it. `set` takes what it holds once it is
    /// left.
    #[allow(clippy::too_many_arguments)]
    pub fn input(
        &mut self,
        ui: &mut Ui,
        name: &str,
        current: &str,
        lines: usize,
        hint: &str,
        width: f32,
        set: impl Fn(&mut Settings, &str) + 'static,
    ) {
        let id = ui.make_persistent_id(name);
        let draft = self.drafts.0.get(&id);
        let mut text = draft.map_or_else(|| current.to_owned(), |d| d.text.clone());
        let edit = if lines > 1 {
            egui::TextEdit::multiline(&mut text).desired_rows(lines)
        } else {
            egui::TextEdit::singleline(&mut text)
        };
        let response = ui.add(
            edit.id(id)
                .hint_text(hint)
                .desired_width(width)
                .margin(egui::Margin::ZERO)
                .min_size(egui::vec2(0., if lines > 1 { 64. } else { 32. }))
                .frame(parts::boxed(self.theme()).fill(self.theme().var("--ground"))),
        );
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect,
                6.,
                (1., self.theme().accent),
                egui::StrokeKind::Inside,
            );
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
        let set: Set = Rc::new(set);
        if response.changed() {
            let draft = Draft {
                text,
                set: set.clone(),
                seen: true,
            };
            self.drafts.0.insert(id, draft);
        }
        if let Some(draft) = self.drafts.0.get_mut(&id) {
            draft.seen = true;
        }
        if !response.has_focus()
            && let Some(draft) = self.drafts.0.remove(&id)
        {
            let text = draft.text;
            self.changes.push(Box::new(move |s| set(s, &text)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        ui: &mut Ui,
        label: &str,
        says: &str,
        current: &str,
        lines: usize,
        hint: &str,
        set: impl Fn(&mut Settings, &str) + 'static,
    ) {
        let theme = self.theme();
        parts::row(ui, theme, label, says, |ui| {
            self.input(ui, label, current, lines, hint, 260., set)
        });
    }

    /// A number; what does not read as one changes nothing.
    pub fn number<T: std::str::FromStr + std::fmt::Display + 'static>(
        &mut self,
        ui: &mut Ui,
        label: &str,
        says: &str,
        current: T,
        set: impl Fn(&mut Settings, T) + 'static,
    ) {
        let theme = self.theme();
        let current = current.to_string();
        parts::row(ui, theme, label, says, |ui| {
            self.input(ui, label, &current, 1, "", 72., move |s, text| {
                if let Ok(n) = text.trim().parse() {
                    set(s, n);
                }
            })
        });
    }
}

/// The window has egui make no clipboard events of the keys, which the
/// fields here need.
pub fn clipboard(ctx: &egui::Context) {
    let mut paste = false;
    ctx.input_mut(|input| {
        let mut made = Vec::new();
        for event in &input.events {
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
                && modifiers.command
                && !modifiers.shift
                && !modifiers.alt
            {
                match key {
                    egui::Key::C => made.push(egui::Event::Copy),
                    egui::Key::X => made.push(egui::Event::Cut),
                    egui::Key::V => paste = true,
                    _ => {}
                }
            }
        }
        input.events.extend(made);
    });
    if paste {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
}

/// Shows the folder `path` in the system's file manager.
pub fn open_path(path: &std::path::Path) -> Result<(), String> {
    let args = [path.as_os_str().to_owned()];
    let Some(mut command) = crate::open_command(&args) else {
        return Err("This system cannot open it from here.".into());
    };
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

impl Cx<'_, '_> {
    /// A model, found by typing part of what it is called; text the provider
    /// does not list may be chosen too. Empty is `own`.
    #[allow(clippy::too_many_arguments)]
    pub fn model(
        &mut self,
        ui: &mut Ui,
        label: &str,
        says: &str,
        own: &str,
        value: &str,
        models: &[ProviderModel],
        set: impl FnOnce(&mut Settings, String) + 'static,
    ) {
        let theme = self.theme();
        let listed = models.iter().find(|m| m.id == value);
        let shown = match listed {
            Some(model) => model.name.as_str(),
            None if value.is_empty() => own,
            None => value,
        };
        parts::row(ui, theme, label, says, |ui| {
            let id = ui.make_persistent_id(label);
            let state = id.with("find");
            let response =
                parts::choice(ui, theme, id, shown, eframe::egui::vec2(240., 32.), |ui| {
                    let (mut query, mut at): (String, Option<usize>) =
                        ui.data_mut(|d| d.get_temp(state)).unwrap_or_default();
                    let (up, down, enter) = ui.input_mut(|i| {
                        let none = egui::Modifiers::NONE;
                        (
                            i.consume_key(none, egui::Key::ArrowUp),
                            i.consume_key(none, egui::Key::ArrowDown),
                            i.consume_key(none, egui::Key::Enter),
                        )
                    });
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .hint_text("Find")
                            .margin(egui::Margin::ZERO)
                            .frame(parts::boxed(theme)),
                    );
                    field.request_focus();
                    if field.changed() {
                        at = None;
                    }
                    let rows = model_pick::rows(models, &query, value, self.anything);
                    let mut marked =
                        at.unwrap_or_else(|| model_pick::first_at(&rows, &query, value));
                    if up || down {
                        marked = model_pick::step(marked, rows.len(), down);
                        at = Some(marked);
                    }
                    let mut chosen = None;
                    for (n, row) in rows.iter().enumerate() {
                        let (name, more) = match row {
                            PickRow::Default => (own.to_string(), ""),
                            PickRow::Listed {
                                name, description, ..
                            } => (name.clone(), description.as_str()),
                            PickRow::Typed(text) => (format!("Use {text}"), ""),
                        };
                        let mut r = crate::forms::parts::option(ui, theme, n == marked, name);
                        if !more.is_empty() {
                            r = r.on_hover_text(more);
                        }
                        if (up || down) && n == marked {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() || enter && n == marked {
                            chosen = Some(row.value().to_owned());
                        }
                    }
                    if let Some(chosen) = chosen {
                        ui.data_mut(|d| d.remove::<(String, Option<usize>)>(state));
                        ui.close();
                        return Some(chosen);
                    }
                    ui.data_mut(|d| d.insert_temp(state, (query, at)));
                    None
                });
            if let Some(Some(chosen)) = response
                && chosen != value
            {
                self.changes.push(Box::new(move |s| set(s, chosen)));
            }
        });
    }
}

impl Cx<'_, '_> {
    pub fn icon_button(&mut self, ui: &mut Ui, icon: Icon, name: &str, enabled: bool) -> bool {
        let theme = self.theme();
        let sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, r) = ui.allocate_exact_size(egui::vec2(24., 24.), sense);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
        if enabled && r.hovered() {
            ui.painter().rect_filled(rect, 4., theme.var("--select"));
        }
        let at = egui::Rect::from_center_size(rect.center().round(), egui::vec2(14., 14.));
        let ink = theme.var(if enabled { "--text-2" } else { "--line-strong" });
        self.draw.pictures.icon(ui, icon, at, ink);
        r.on_hover_text(name).clicked()
    }

    /// A row for the `index`th of `count` things kept in order: where the
    /// pressed button moves it, none for one that removes it.
    pub fn order(
        &mut self,
        ui: &mut Ui,
        label: &str,
        says: &str,
        index: usize,
        count: usize,
    ) -> Option<Option<usize>> {
        let theme = self.theme();
        let mut to = None;
        parts::row(ui, theme, label, says, |ui| {
            if self.icon_button(ui, Icon::X, &format!("Remove {label}"), true) {
                to = Some(None);
            }
            let down = index + 1 < count;
            if self.icon_button(ui, Icon::ChevronDown, &format!("Move {label} down"), down) {
                to = Some(Some(index + 1));
            }
            let up = index > 0;
            if self.icon_button(ui, Icon::ChevronUp, &format!("Move {label} up"), up) {
                to = Some(index.checked_sub(1));
            }
        });
        to
    }
}

impl Cx<'_, '_> {
    /// Runs `work` off the window's thread, sends what it comes to and wakes
    /// the window.
    pub fn spawn<T: Send + 'static>(
        &self,
        ui: &Ui,
        send: &std::sync::mpsc::Sender<T>,
        work: impl Future<Output = T> + Send + 'static,
    ) {
        let Some(runtime) = &self.draw.state.runtime else {
            return;
        };
        let (send, ctx) = (send.clone(), ui.ctx().clone());
        runtime.spawn(async move {
            let _ = send.send(work.await);
            ctx.request_repaint();
        });
    }
}

impl Cx<'_, '_> {
    /// Asks the work host, and has the answer told as `told` makes it.
    pub fn ask<T: Send + 'static>(
        &self,
        send: &std::sync::mpsc::Sender<T>,
        ask: tsumugi_protocol::Ask,
        told: impl FnOnce(tsumugi_protocol::Answer) -> T + Send + 'static,
    ) {
        let send = send.clone();
        self.draw.state.ask_in(self.env, ask, move |answer| {
            let _ = send.send(told(answer));
            Vec::new()
        });
    }
}
