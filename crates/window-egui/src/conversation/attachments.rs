use super::{Editors, prompt::Editor};
use crate::client::State;
use eframe::egui;
use std::path::PathBuf;
use tsumugi_core::{content::Tab, msg::Msg, prompt::send::Taken};
use tsumugi_protocol::{Answer, Ask};

impl Editors {
    pub fn attach(&self, tab: Option<Tab>, paths: Vec<PathBuf>) {
        if let Some(tab) = tab {
            self.0.borrow_mut().entry(tab).or_default().attach(paths);
        }
    }
    pub fn remove(&self, tab: &Tab, path: &PathBuf) {
        if let Some(editor) = self.0.borrow_mut().get_mut(tab) {
            editor.images.retain(|p| p != path);
        }
    }
    pub fn images(&self, tab: Option<&Tab>) -> Vec<PathBuf> {
        let Some(tab) = tab else {
            return Vec::new();
        };
        self.0
            .borrow()
            .get(tab)
            .map(|e| e.images.clone())
            .unwrap_or_default()
    }
    pub fn replace_image(
        &self,
        tab: Option<&Tab>,
        slot: &tsumugi_core::annotation::Slot,
        replacement: PathBuf,
    ) -> bool {
        let Some(tab) = tab else {
            return false;
        };
        let mut editors = self.0.borrow_mut();
        let Some(editor) = editors.get_mut(tab) else {
            return false;
        };
        slot.replace(&mut editor.images, replacement)
    }
}
impl Editor {
    pub fn attach(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if !self.images.contains(&path) {
                self.images.push(path);
            }
        }
    }
    pub fn taken(&self) -> Taken {
        Taken {
            text: self.text.clone(),
            images: self.images.clone(),
            ..Default::default()
        }
    }
    pub fn plus(&self, ui: &mut egui::Ui, draw: &mut crate::sidebar::Draw<'_>) {
        let size = egui::vec2(22., 22.);
        let (rect, button) = ui.allocate_exact_size(size, egui::Sense::click());
        let lit = button.hovered() || button.has_focus();
        if lit {
            let ground = draw.theme.var("--select");
            ui.painter().circle_filled(rect.center(), 11., ground);
        }
        let ink = if lit {
            draw.theme.accent
        } else {
            draw.theme.var("--text-2")
        };
        let mark = egui::Rect::from_center_size(rect.center(), egui::vec2(14., 14.));
        draw.pictures
            .icon(ui, tsumugi_core::icons::Icon::Plus, mark, ink);
        crate::a11y::button(&button, "Attach file or image");
        if button.clicked() {
            ui.data_mut(|d| d.insert_temp(anchor(), button.rect.left_top()));
            draw.out.push(Msg::Perform {
                action: tsumugi_core::actions::Action::AttachMenu,
                key: None,
                probe: Box::default(),
            });
        }
    }
    pub fn attachments(
        &mut self,
        ui: &mut egui::Ui,
        draw: &mut crate::sidebar::Draw<'_>,
        tab: &Tab,
        busy: bool,
    ) {
        let state = draw.state;
        if state.view.content.active() == Some(tab) {
            if ui.rect_contains_pointer(ui.max_rect()) && !busy {
                let paths: Vec<_> = ui.input(|i| {
                    i.raw
                        .dropped_files
                        .iter()
                        .map(|f| f.path().to_owned())
                        .collect()
                });
                if !paths.is_empty() {
                    draw.out.push(Msg::FilesDropped(paths));
                }
            }
            if self.images != state.view.prompt.images {
                draw.out.push(Msg::PromptImages(self.images.clone()));
            }
        }
        if self.images.is_empty() {
            return;
        }
        let row = egui::ScrollArea::horizontal().id_salt("attached");
        let removed = row
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    super::tiles::show(ui, draw, &self.images, egui::vec2(96., 80.), !busy)
                })
                .inner
            })
            .inner;
        self.images.retain(|path| removed.as_ref() != Some(path));
    }
}
pub fn anchor() -> egui::Id {
    egui::Id::unique("attachment menu")
}
pub fn keep(state: &State, asks: impl IntoIterator<Item = Ask>) {
    let Some(tab) = state.view.content.active().cloned() else {
        return;
    };
    if !state.reaches(tab.environment()) {
        return;
    }
    for ask in asks {
        let tab = tab.clone();
        let env = tab.environment().clone();
        state.ask_in(&env, ask, move |answer| match answer {
            Answer::Kept { path } => vec![Msg::PromptAttach {
                tab: Some(tab),
                paths: vec![path],
            }],
            other => tsumugi_window_shared::link::failure(other)
                .map(Msg::Notice)
                .into_iter()
                .collect(),
        });
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod clipboard {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::platform::{Clip, read_clipboard};
    use base64::{Engine, engine::general_purpose::STANDARD};
    #[cfg(target_os = "linux")]
    use tsumugi_sys::desktop::{Clip, read_clipboard};
    #[derive(Clone)]
    struct Paste(Tab, Option<Result<String, (String, String)>>);
    fn id() -> egui::Id {
        egui::Id::unique("desktop paste")
    }
    pub fn paste(ctx: &egui::Context, state: &State) -> bool {
        let (Some(rt), Some(tab)) = (&state.runtime, state.view.content.active().cloned()) else {
            return false;
        };
        let ctx = ctx.clone();
        rt.spawn_blocking(move || {
            let result = read_clipboard().ok().flatten().map(|c| match c {
                Clip::Text(t) => Ok(t),
                Clip::Image { mime, bytes } => Err((mime, STANDARD.encode(bytes))),
            });
            ctx.data_mut(|d| d.insert_temp(id(), Paste(tab, result)));
            ctx.request_repaint();
        });
        true
    }
    pub fn receive(ctx: &egui::Context, draw: &mut crate::sidebar::Draw<'_>) {
        let Some(Paste(tab, result)) = ctx.data_mut(|d| {
            let p = d.get_temp::<Paste>(id());
            if p.is_some() {
                d.remove::<Paste>(id());
            }
            p
        }) else {
            return;
        };
        if Some(&tab) != draw.state.view.content.active() || !super::super::types(draw.state) {
            return;
        }
        match result {
            Some(Ok(text)) => draw.out.push(Msg::Text { text, pasted: true }),
            Some(Err((mime, data))) => draw.out.push(Msg::ImagePasted { mime, data }),
            _ => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
        }
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use clipboard::{paste, receive};

impl Editor {
    pub fn consume_side(&mut self, taken: Taken) {
        if self.text == taken.text && self.images == taken.images {
            if let Some(field) = &self.field {
                field.consume(taken.text);
            }
            self.text.clear();
            self.images.clear();
        }
    }
}
impl Editors {
    pub fn side(&self, state: &State, tab: Tab, item: Option<u64>, out: &mut Vec<Msg>) {
        let Tab::Session(env, session) = tab.clone() else {
            return;
        };
        if !state.connected_in(&env) {
            out.push(Msg::SideChatAnswered(Err("Host unavailable".into())));
            return;
        }
        let mut editors = self.0.borrow_mut();
        let editor = editors.entry(tab).or_default();
        let (tx, rx) = std::sync::mpsc::channel();
        let taken = editor.taken();
        let ask = if let Some(item) = item {
            Ask::StartBotSideChatFromQueued { session, item }
        } else {
            if editor.empty() {
                out.push(Msg::SideChatAnswered(Err(
                    "Write a prompt or attach an image first".into(),
                )));
                return;
            }
            editor.side = Some(rx);
            Ask::StartBotSideChat {
                session,
                text: taken.sent_text(),
                images: taken.pictures(),
            }
        };
        let target = env.clone();
        state.ask_in(&target, ask, move |answer| {
            let result = match answer {
                Answer::BotChat { session } => {
                    let _ = tx.send(taken);
                    Ok(Tab::Session(env, session))
                }
                other => Err(tsumugi_window_shared::link::failure(other)
                    .unwrap_or_else(|| "The host returned no side chat".into())),
            };
            vec![Msg::SideChatAnswered(result)]
        });
    }
}
