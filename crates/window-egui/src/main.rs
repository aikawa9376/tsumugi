//! A read-only desktop preview. The default window owns host startup.
use std::io::Write;
use std::time::{Duration, Instant};

use eframe::egui;
use tsumugi_core::msg::Msg;
use tsumugi_model::paths;
use tsumugi_term::Palette;
use tsumugi_window_shared::themes::palette_of;

mod client;
mod input;
mod terminal;
#[cfg(test)]
mod tests;
pub mod theme;

#[derive(Default)]
struct Options {
    terminal_demo: bool,
    rate: Option<u32>,
    log: Option<std::fs::File>,
    seconds: Option<Duration>,
}

impl Options {
    fn read() -> Result<Self, Box<dyn std::error::Error>> {
        let mut options = Self::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--terminal-demo" => options.terminal_demo = true,
                "--rate" => {
                    let rate = args.next().ok_or("Expected --rate N")?.parse()?;
                    if !(1..=240).contains(&rate) {
                        return Err("Rate must be between 1 and 240".into());
                    }
                    options.rate = Some(rate);
                }
                "--log" => {
                    options.log = Some(std::fs::File::create(
                        args.next().ok_or("Expected --log FILE")?,
                    )?)
                }
                "--seconds" => {
                    options.seconds = Some(Duration::try_from_secs_f64(
                        args.next().ok_or("Expected --seconds N")?.parse()?,
                    )?)
                }
                _ => return Err(format!("Unknown option {arg}").into()),
            }
        }
        Ok(options)
    }
}

struct App {
    demo: Option<Box<terminal::Demo>>,
    state: client::State,
    input: input::Input,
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

impl App {
    fn shell(&mut self, ui: &mut egui::Ui) {
        let hosts = &self.state.hosts;
        let work = hosts.joined(&hosts.environment, &self.state.readings);
        let configured = work.as_ref().and_then(|w| w.config.configured.as_ref());
        let palette = configured.map_or_else(Palette::default, |c| palette_of(&c.theme.colours));
        if self.palette != palette {
            self.theme = theme::Theme::apply(ui.ctx(), &palette);
            self.palette = palette;
            ui.ctx().request_repaint();
        }
        ui.heading("Tsumugi");
        let status = if self.state.connected() {
            "Connected"
        } else {
            "Disconnected"
        };
        ui.colored_label(self.theme.accent, status);
        if let Some(text) = &self.state.problem {
            ui.label(text);
        }
        let sessions: usize = hosts
            .each()
            .filter_map(|(_, h)| h.work.as_ref())
            .map(|w| w.tree.sessions().len())
            .sum();
        ui.monospace(format!(
            "Environments {}    Sessions {sessions}",
            hosts.each().count()
        ));
        if let Some(c) = configured {
            ui.colored_label(self.theme.quiet, format!("Theme · {}", c.theme.name));
        }
        ui.separator();
        ui.label("Local input · 日本語入力");
        ui.add(egui::TextEdit::singleline(&mut self.scratch).id(editor()));
    }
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
                        self.state.dispatch(Msg::Key {
                            key: input::key(*key, *modifiers),
                            probe: Box::default(),
                        });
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
