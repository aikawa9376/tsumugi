//! The rows the pages are made of, and what they change.
use crate::{forms::parts, sidebar::Draw, theme::Theme};
use eframe::egui::{self, Ui};
use std::{collections::HashMap, rc::Rc};
use tsumugi_core::settings::Settings;
use tsumugi_model::EnvironmentId;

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
                .frame(parts::boxed(self.theme())),
        );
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
            self.input(ui, label, current, lines, hint, 240., set)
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
    let Some(mut command) = tsumugi_sys::desktop::open_command(&args) else {
        return Err("This system cannot open it from here.".into());
    };
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
