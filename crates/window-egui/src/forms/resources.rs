//! The sheet that keeps a path or an address among the project's resources,
//! makes a memo, or changes the label and note of a resource kept; and what
//! the tree and the panel ask to keep or drop without it.
use super::parts::{self, Pending, Weight};
use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, Ui};
use tsumugi_core::{effect::Effect, msg::Msg, overlay::ResourceSheet};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::resources::resource_ask;

struct Sheet {
    of: ResourceSheet,
    /// Whether its first field still has to be given the keys.
    fresh: bool,
    target: String,
    label: String,
    note: String,
    change: Pending,
}

impl Sheet {
    fn new(of: ResourceSheet) -> Self {
        let kept = of.editing.as_ref();
        Self {
            target: kept.map(|r| r.target.clone()).unwrap_or_default(),
            label: kept.and_then(|r| r.label.clone()).unwrap_or_default(),
            note: kept.and_then(|r| r.note.clone()).unwrap_or_default(),
            fresh: true,
            change: Pending::default(),
            of,
        }
    }

    /// Whether what has to be written is.
    fn complete(&self) -> bool {
        let needed = if self.of.memo && self.of.editing.is_none() {
            &self.label
        } else {
            &self.target
        };
        !needed.trim().is_empty()
    }

    fn save(&mut self, state: &State) {
        if self.change.busy() || !self.complete() {
            return;
        }
        let ask = resource_ask(
            self.of.editing.as_ref().map(|r| r.id.as_str()),
            self.of.memo,
            &self.of.place.worktree,
            &self.target,
            &self.label,
            &self.note,
        );
        self.change.send(state, &self.of.place.environment, ask);
    }

    fn receive(&mut self, out: &mut Vec<Msg>) {
        match self.change.receive() {
            Some(Answer::Done) => out.push(Msg::ResourcesClose),
            // A new memo is opened at once, to write in.
            Some(Answer::Kept { path }) => out.extend([
                Msg::ResourcesClose,
                Msg::OpenFile(self.of.place.environment.clone(), path),
            ]),
            Some(_) => out.push(Msg::Notice(
                "The work host did not confirm the resource".into(),
            )),
            None => {}
        }
    }

    /// The fields; whether Enter in a one-line one keeps what is written.
    fn fields(&mut self, ui: &mut Ui, draw: &Draw<'_>, editing: &mut bool) -> bool {
        let theme = draw.theme;
        let kept = self.of.editing.is_some();
        let memo = self.of.memo && !kept;
        let mut about = if memo {
            "A memo is a Markdown file of this project, kept among its resources. It opens in \
             Neovim to write in."
                .to_owned()
        } else {
            "Keep a path or an address of this project, such as a design document, a \
             configuration file or a site. Only the reference is kept; open it from the panel's \
             Resources."
                .to_owned()
        };
        let dir = &self.of.place.worktree;
        if !memo && !dir.as_os_str().is_empty() {
            about += &format!(" A relative path is taken from {}.", dir.display());
        }
        parts::note(ui, theme, &about);
        let enter = |ui: &Ui, field: &egui::Response| {
            field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        };
        let mut keep = false;
        let mut first = None;
        ui.add_enabled_ui(!self.change.busy(), |ui| {
            if !memo {
                ui.add_enabled_ui(!kept, |ui| {
                    let label = "Path or address";
                    let field = parts::field(ui, theme, editing, label, &mut self.target, 1);
                    keep |= enter(ui, &field);
                    if !kept {
                        first = Some(field);
                    }
                });
            }
            let label = if memo { "Title" } else { "Label (optional)" };
            let field = parts::field(ui, theme, editing, label, &mut self.label, 1);
            keep |= enter(ui, &field);
            first.get_or_insert(field);
            let label = "Note (optional)";
            parts::field(ui, theme, editing, label, &mut self.note, 4);
        });
        if std::mem::take(&mut self.fresh)
            && let Some(first) = first
        {
            first.request_focus();
        }
        self.change.status(ui, theme);
        keep
    }
}

#[derive(Default)]
pub struct Form(Option<Sheet>);

impl Form {
    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        let asked = draw.state.view.overlays.resources.as_ref();
        if self.0.as_ref().map(|sheet| &sheet.of) != asked {
            self.0 = asked.cloned().map(Sheet::new);
        }
        let Some(sheet) = &mut self.0 else {
            return;
        };
        sheet.receive(draw.out);
        let (title, action) = match (sheet.of.editing.is_some(), sheet.of.memo) {
            (true, _) => ("Edit resource", "Save"),
            (false, true) => ("New memo", "Make"),
            (false, false) => ("Add resource", "Keep"),
        };
        let title = format!("{title} · {}", draw.state.name(&sheet.of.place.environment));
        let busy = sheet.change.busy();
        let ready = !busy && sheet.complete();
        let does = if busy { "Saving…" } else { action };
        let mut entered = false;
        let mut save = false;
        let mut cancel = false;
        let closed = parts::Sheet::new("resource-sheet", &title)
            .width(560.)
            .show(
                ctx,
                draw,
                |ui, draw| entered = sheet.fields(ui, draw, editing),
                |ui, draw| {
                    let theme = draw.theme;
                    save = parts::button(ui, theme, Weight::Primary, does, ready);
                    cancel = parts::button(ui, theme, Weight::Plain, "Cancel", true);
                },
            );
        if entered || save {
            sheet.save(draw.state);
        }
        if cancel || closed {
            draw.out.push(Msg::ResourcesClose);
        }
    }
}

/// Carries out what is kept or dropped from a menu.
pub fn effect(state: &State, effect: Effect) -> Option<Effect> {
    let told = |done: String| {
        move |answer: Answer| {
            vec![Msg::Notice(match answer {
                Answer::Done => done,
                Answer::Failed { text } | Answer::Unconfirmed { text } => text,
                answer => format!("the work host answered {answer:?}"),
            })]
        }
    };
    match effect {
        Effect::KeepResource {
            environment,
            dir,
            target,
            label,
        } if state.reaches(&environment) => {
            let done = format!("Kept {target} in resources");
            let ask = Ask::KeepResource {
                dir,
                target,
                label,
                note: None,
            };
            state.ask_in(&environment, ask, told(done));
            None
        }
        Effect::DropResource { environment, id } if state.reaches(&environment) => {
            let done = "Removed from resources".to_owned();
            state.ask_in(&environment, Ask::DropResource { id }, told(done));
            None
        }
        other => Some(other),
    }
}
