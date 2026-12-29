//! A desktop preview. The default window owns host startup.
use std::io::Write;
use std::time::Instant;

use eframe::egui;
use tsumugi_core::msg::Msg;
use tsumugi_model::paths;
use tsumugi_term::Palette;
use tsumugi_window_shared::themes::palette_of;

mod client;
mod options;
mod pane_router;
mod shell;
use options::Options;
mod input;
mod terminal;
#[cfg(test)]
mod tests;
pub mod theme;

struct App {
    demo: Option<Box<terminal::Demo>>,
    state: client::State,
    input: input::Input,
    router: pane_router::Router,
    scratch: String,
    theme: theme::Theme,
    palette: Palette,
    options: Options,
    start: Instant,
    first: bool,
    keys: Vec<Instant>,
}

fn editor() -> egui::Id {
    egui::Id::unique("preview-input")
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let now = Instant::now();
        self.input.guard(&mut raw.events, now);
        let editing = self.demo.is_some() || ctx.memory(|m| m.has_focus(editor()));
        for event in &raw.events {
            match event {
                egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => {
                    self.keys.push(now);
                    if !editing {
                        self.state.dispatch(input::message(*key, *modifiers));
                    }
                }
                egui::Event::Ime(egui::ImeEvent::Commit(text)) if !editing => {
                    self.state.dispatch(Msg::Text {
                        text: text.clone(),
                        pasted: false,
                    });
                }
                _ => {}
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let begin = Instant::now();
        if let Some(seconds) = self.options.seconds {
            let left = seconds.saturating_sub(self.start.elapsed());
            if left.is_zero() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ui.ctx().request_repaint_after(left);
            }
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(demo) = &mut self.demo {
                if let Some(gpu) = frame.wgpu_render_state() {
                    demo.show(ui, gpu, self.start.elapsed());
                } else {
                    ui.label("GPU is unavailable");
                }
            } else {
                self.state.receive();
                self.state.publish();
                self.shell(ui);
            }
        });
        if ui.ctx().will_discard() {
            return;
        }
        let end = Instant::now();
        if let Some(log) = &mut self.options.log {
            if self.first {
                let _ = writeln!(log, "first_frame_us={}", (end - self.start).as_micros());
            }
            let _ = writeln!(
                log,
                "elapsed_us={} frame_us={} terminal_frames={}",
                (end - self.start).as_micros(),
                (end - begin).as_micros(),
                self.demo.as_ref().map_or(0, |d| d.frames)
            );
            for key in &self.keys {
                let _ = writeln!(log, "latency_us={}", (end - *key).as_micros());
            }
        }
        self.keys.clear();
        self.first = false;
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let options = Options::read()?;
    let native = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_app_id("tsumugi-egui")
            .with_inner_size([1200., 800.]),
        persistence_path: Some(paths::instance_state().join("egui-window.ron")),
        ..Default::default()
    };
    eframe::run_native(
        "tsumugi-egui",
        native,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            theme::fonts(ctx);
            let palette = Palette::default();
            let theme = theme::Theme::apply(ctx, &palette);
            let (state, demo) = if options.terminal_demo {
                let gpu = cc.wgpu_render_state.as_ref().ok_or("GPU is unavailable")?;
                let demo = terminal::Demo::new(gpu, options.rate.unwrap_or(60))?;
                (client::State::default(), Some(Box::new(demo)))
            } else {
                (client::State::open(ctx.clone())?, None)
            };
            Ok(Box::new(App {
                state,
                demo,
                input: Default::default(),
                router: Default::default(),
                scratch: String::new(),
                palette,
                theme,
                options,
                start,
                first: true,
                keys: Vec::new(),
            }))
        }),
    )?;
    Ok(())
}
