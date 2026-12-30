//! The bot's picture: chosen from a file, drawn by Codex, or the automatic one.
use super::Cx;
use crate::{
    forms::{
        parts::{self, Pending, Weight},
        read::Read,
    },
    pictures::{Portrait, decode},
    sidebar::Draw,
};
#[cfg(not(target_os = "macos"))]
use base64::Engine;
use eframe::egui::{self, TextureHandle, Ui, vec2};
use std::{sync::mpsc, time::Duration};
use tsumugi_protocol::{Answer, Ask, BOT_DRAWING};
use tsumugi_window_shared::bot_picture::{self, HERO};

#[derive(Default)]
pub struct Picture {
    choosing: Option<mpsc::Receiver<Result<Option<String>, String>>>,
    failed: Option<String>,
    drawing: Read<Answer>,
    /// A drawing asked for or settled, after which the drawing is read again.
    change: Pending,
    profile: String,
    hint: String,
    candidate: Option<(String, TextureHandle)>,
}

impl Picture {
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        let link = state.view.hosts.get(cx.env).map(|host| &host.link);
        self.chosen(cx);
        ui.horizontal(|ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(HERO.into(), HERO.into()), egui::Sense::hover());
            let portrait = Portrait::new(cx.env, cx.bot);
            draw.pictures.portrait(ui, state, &portrait, theme, rect);
            if !bot_picture::supported(link) {
                return;
            }
            let idle = !cx.busy && self.choosing.is_none();
            if parts::button(ui, theme, Weight::Plain, "Choose image…", idle) {
                self.choose(ui.ctx());
            }
            let chosen = idle && cx.bot.picture.is_some();
            if parts::button(ui, theme, Weight::Plain, "Use automatic", chosen) {
                cx.send(Ask::SetBotPicture {
                    id: cx.bot.id.clone(),
                    data: None,
                });
            }
        });
        if let Some(why) = &self.failed {
            parts::failed(ui, theme, why);
        }
        if state
            .view
            .hosts
            .get(cx.env)
            .is_some_and(|host| super::at_least(&host.link, BOT_DRAWING))
        {
            self.drawing(ui, draw, cx);
        }
    }

    #[cfg(target_os = "macos")]
    fn choose(&mut self, _: &egui::Context) {
        self.failed = Some(crate::platform::DIALOG.into());
    }
    #[cfg(not(target_os = "macos"))]
    fn choose(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Choose a bot picture")
                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                .pick_file();
            let read = picked.map(|path| {
                bot_picture::read_picture(&path)
                    .map(|png| base64::engine::general_purpose::STANDARD.encode(png))
            });
            let _ = tx.send(read.transpose());
            ctx.request_repaint();
        });
        self.failed = None;
        self.choosing = Some(rx);
    }

    fn chosen(&mut self, cx: &mut Cx<'_>) {
        let Some(Ok(picked)) = self.choosing.as_ref().map(mpsc::Receiver::try_recv) else {
            return;
        };
        self.choosing = None;
        match picked {
            Ok(Some(data)) => cx.send(Ask::SetBotPicture {
                id: cx.bot.id.clone(),
                data: Some(data),
            }),
            Ok(None) => {}
            Err(why) => self.failed = Some(why),
        }
    }

    fn drawing(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        if self.change.done() {
            self.drawing.reload();
        }
        let id = cx.bot.id.clone();
        let arrived =
            self.drawing
                .poll(ui.ctx(), state, cx.env, || Ask::ReadBotDrawing { id }, Some);
        let Some(Answer::BotDrawing {
            profiles,
            run,
            png,
            error,
        }) = self.drawing.value.clone()
        else {
            parts::note(ui, theme, "Checking picture…");
            self.drawing.pending.status(ui, theme);
            return;
        };
        let working = run.is_some() && png.is_none() && error.is_none();
        if working {
            self.drawing.again(ui.ctx(), Duration::from_secs(2));
        }
        match &png {
            Some(data) if arrived || self.candidate.is_none() => {
                if self.candidate.as_ref().is_none_or(|(kept, _)| kept != data) {
                    let image = decode(&format!("data:image/png;base64,{data}"));
                    self.candidate = image.map(|image| {
                        let ctx = ui.ctx();
                        let texture = ctx.load_texture("bot-candidate", image, Default::default());
                        (data.clone(), texture)
                    });
                }
            }
            Some(_) => {}
            None => self.candidate = None,
        }
        if let Some(why) = &error {
            parts::failed(ui, theme, why);
        }
        self.change.status(ui, theme);
        let enabled = !cx.busy && !self.change.busy();
        let mut ask = None;
        if working {
            ui.horizontal(|ui| {
                ui.spinner();
                parts::note(ui, theme, "Codex is drawing…");
            });
        } else {
            if let Some((_, texture)) = &self.candidate {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new(texture).fit_to_exact_size(vec2(112., 112.)))
                        .widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Image, true, "Candidate picture")
                        });
                    if parts::button(ui, theme, Weight::Primary, "Use this", enabled) {
                        ask = Some(Ask::FinishBotDrawing {
                            id: cx.bot.id.clone(),
                            run: run.clone().unwrap_or_default(),
                            adopt: true,
                        });
                    }
                });
            }
            if profiles.is_empty() {
                parts::failed(ui, theme, "No Codex profile on the work host.");
            } else {
                if !profiles.iter().any(|(key, _)| *key == self.profile) {
                    self.profile = profiles[0].0.clone();
                }
                if profiles.len() > 1 {
                    let options = profiles.iter().cloned();
                    parts::select(
                        ui,
                        theme,
                        cx.editing,
                        "drawing-profile",
                        &mut self.profile,
                        options,
                    );
                }
                parts::field(
                    ui,
                    theme,
                    cx.editing,
                    "Picture hint (optional)",
                    &mut self.hint,
                    1,
                );
                let label = if run.is_some() {
                    "Try again"
                } else {
                    "Create with AI"
                };
                if parts::button(ui, theme, Weight::Plain, label, enabled) {
                    ask = Some(Ask::DrawBotPicture {
                        id: cx.bot.id.clone(),
                        profile: self.profile.clone(),
                        hint: self.hint.clone(),
                        previous: run.clone(),
                    });
                }
            }
        }
        if let Some(run) = &run
            && parts::button(ui, theme, Weight::Plain, "Cancel drawing", enabled)
        {
            ask = Some(Ask::FinishBotDrawing {
                id: cx.bot.id.clone(),
                run: run.clone(),
                adopt: false,
            });
        }
        if let Some(ask) = ask {
            self.change.send(state, cx.env, ask);
        }
    }
}
