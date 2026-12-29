//! The prompt's Neovim, one for each tab written in lately, drawn as the
//! console is. The core decides where a key goes; what is for the prompt
//! arrives here as its effects.
use crate::{client::State, sidebar::Draw, terminal::gpu};
use eframe::egui::{self, Rect, Ui, vec2};
use std::{
    sync::{Arc, mpsc},
    time::Instant,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tsumugi_core::{effect::Effect, msg::Msg};
use tsumugi_nvim::{Candidate, Embedded, Event, Popup, notation};
use tsumugi_protocol::{Answer, Ask, HostPath};
use tsumugi_term::{Palette, Rgb, Screen, Size};
use tsumugi_window_shared::{
    link::Link,
    prompt::{commands as offered_commands, mode_of, offered},
};

enum Command {
    Key(String),
    Text(String, bool),
    Resize(u16, u16),
    /// Another text in place of what is written, as a recalled prompt.
    Replace(String),
    /// What was sent goes, unless more was written since.
    Consume(String),
    Candidates(Vec<Candidate>),
    Commands(Vec<Candidate>),
    Root(Option<std::path::PathBuf>),
    Write,
}

enum Update {
    Frame(Box<Frame>),
    Height(usize),
    Tell(Box<Msg>),
    Notice(String),
    Ended(String),
}

struct Frame {
    screen: Arc<Screen>,
    mode: (&'static str, &'static str),
    text: String,
    popup: Option<Popup>,
    /// The command line being typed, or what Neovim last said.
    line: Option<String>,
}

pub struct Field {
    send: UnboundedSender<Command>,
    updates: mpsc::Receiver<Update>,
    frame: Option<Frame>,
    display: Option<gpu::Display>,
    pub preedit: String,
    height: usize,
    size: (u16, u16),
    pub cell: f32,
    pub used: Instant,
}

impl Field {
    pub fn start(
        ctx: &egui::Context,
        state: &State,
        text: String,
        palette: Palette,
    ) -> Option<Self> {
        let (link, runtime) = (state.link.clone()?, state.runtime.clone()?);
        let (send, commands) = unbounded_channel();
        let (tx, updates) = mpsc::channel();
        let ctx = ctx.clone();
        runtime.spawn(async move {
            let tell = |update| {
                let _ = tx.send(update);
                ctx.request_repaint();
            };
            let ended = run(link, text, palette, commands, &tell).await;
            tell(Update::Ended(ended.err().unwrap_or_default()));
        });
        Some(Self {
            send,
            updates,
            frame: None,
            display: None,
            preedit: String::new(),
            height: 1,
            size: (0, 0),
            cell: 17.,
            used: Instant::now(),
        })
    }

    /// Takes in what Neovim did; the reason once it is gone.
    pub fn receive(
        &mut self,
        active: bool,
        mode: (&str, &str),
        text: &mut String,
        out: &mut Vec<Msg>,
    ) -> Option<String> {
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Frame(frame) => {
                    text.clone_from(&frame.text);
                    self.frame = Some(*frame);
                }
                Update::Height(rows) => self.height = rows,
                Update::Tell(msg) => out.push(*msg),
                Update::Notice(line) => out.push(Msg::Notice(line)),
                Update::Ended(why) => return Some(why),
            }
        }
        if active && let Some(frame) = &self.frame {
            // Told when it changes only: each message has the window look again.
            if frame.mode != mode {
                out.push(Msg::PromptMode(frame.mode.0, frame.mode.1));
            }
        }
        None
    }

    fn tell(&self, command: Command) {
        let _ = self.send.send(command);
    }
    pub fn replace(&self, text: &str) {
        self.tell(Command::Replace(text.to_owned()));
    }
    pub fn consume(&self, text: String) {
        self.tell(Command::Consume(text));
    }
    pub fn rows(&self) -> usize {
        self.height
    }
    pub fn line(&self) -> Option<&str> {
        self.frame.as_ref()?.line.as_deref()
    }

    pub fn effect(&self, effect: &Effect) -> bool {
        self.tell(match effect {
            Effect::PromptKey(key) => match notation(key) {
                Some(keys) => Command::Key(keys),
                None => return true,
            },
            Effect::PromptText { text, pasted } => Command::Text(text.clone(), *pasted),
            Effect::PromptOffer(offers) => Command::Candidates(offered(offers)),
            Effect::PromptCommands(list) => Command::Commands(offered_commands(list)),
            Effect::PromptRoot(root) => Command::Root(root.clone()),
            Effect::StartWriting => Command::Write,
            _ => return false,
        });
        true
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &Draw<'_>,
        rows: usize,
        focused: bool,
        palette: &Palette,
    ) -> egui::Response {
        let settings = &draw.state.view.config.settings;
        let scale = ui.ctx().pixels_per_point();
        let snap = |v: f32| (v * scale).round() / scale;
        let at = ui.cursor().min;
        let at = egui::pos2(snap(at.x), snap(at.y));
        let rect = Rect::from_min_size(
            at,
            vec2(ui.available_width(), snap(self.cell * rows as f32)),
        );
        let response = ui.allocate_rect(rect, egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Prompt"));
        let Some(gpu) = draw.gpu else { return response };
        let font = settings.font_size as f32 * scale;
        if self
            .display
            .as_ref()
            .is_none_or(|d| d.family != settings.font_family)
        {
            self.display = gpu::Display::new(gpu, font, &settings.font_family).ok();
        }
        let (Some(display), Some(frame)) = (&mut self.display, &self.frame) else {
            return response;
        };
        let size: Size = display.resize(rect, scale, font);
        if self.cell != size.cell_height as f32 {
            self.cell = size.cell_height as f32;
            ui.ctx().request_repaint();
        }
        let wanted = (size.cols, rows as u16);
        if self.size != wanted {
            self.size = wanted;
            let _ = self.send.send(Command::Resize(wanted.0, wanted.1));
        }
        let source = gpu::Source::Editor(frame.screen.clone(), palette, &self.preedit);
        if let Err(err) = display.paint(ui, rect, source, focused, settings.console.cursor_blink) {
            ui.label(err);
        }
        let cell = vec2(size.cell_width as f32, size.cell_height as f32);
        let cell_at =
            |row: usize, col: usize| rect.min + vec2(col as f32 * cell.x, row as f32 * cell.y);
        if focused && let Some((row, col)) = frame.screen.caret {
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect,
                    cursor_rect: Rect::from_min_size(cell_at(row, col), vec2(1., cell.y)),
                    should_interrupt_composition: false,
                });
            });
        }
        if focused && let Some(popup) = &frame.popup {
            let first = popup.selected.unwrap_or(0).saturating_sub(7);
            egui::Area::new(ui.scope_id().with("completions"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(cell_at(popup.row, popup.col) - vec2(0., 4.))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        for (i, item) in popup.items.iter().enumerate().skip(first).take(8) {
                            ui.horizontal(|ui| {
                                let _ = ui.selectable_label(popup.selected == Some(i), &item.word);
                                ui.weak(&item.menu);
                            });
                        }
                    });
                });
        }
        response
    }
}

async fn run(
    link: Link,
    text: String,
    palette: Palette,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<Command>,
    tell: &(impl Fn(Update) + Sync),
) -> Result<(), String> {
    let (events, mut rx) = unbounded_channel();
    let program = tsumugi_nvim::program();
    let nvim = Embedded::spawn(&program, &[], 80, 1, move |event| {
        let _ = events.send(event);
    })
    .await
    .map_err(|err| format!("cannot start Neovim: {err}"))?;
    let nvim = Arc::new(nvim);
    let _ = nvim.set_light(light(palette.background)).await;
    if !text.is_empty() {
        let _ = nvim.put_back(&text).await;
    }
    tell(Update::Tell(Box::new(Msg::PromptRuns(true))));
    loop {
        tokio::select! {
            command = commands.recv() => {
                // Refused while Neovim quits, which its events tell.
                let _ = match command {
                    None => {
                        let _ = nvim.quit().await;
                        return Ok(());
                    }
                    Some(Command::Key(keys)) => nvim.input(&keys).await,
                    Some(Command::Text(text, true)) => nvim.paste(&text).await,
                    Some(Command::Text(text, false)) => nvim.type_text(&text).await,
                    Some(Command::Resize(cols, rows)) => nvim.resize(cols, rows).await,
                    Some(Command::Replace(text)) => match nvim.take_text().await {
                        Ok(_) => nvim.put_back(&text).await,
                        Err(err) => Err(err),
                    },
                    Some(Command::Consume(text)) => nvim.consume_text(&text).await.map(|_| ()),
                    Some(Command::Candidates(list)) => nvim.set_candidates(&list).await,
                    Some(Command::Commands(list)) => nvim.set_commands(&list).await,
                    Some(Command::Root(root)) => nvim.set_root(root.as_deref()).await,
                    Some(Command::Write) => nvim.start_writing().await,
                };
            }
            event = rx.recv() => match event {
                None => return Ok(()),
                Some(Event::Redraw) => {
                    let text = nvim.text().await.unwrap_or_default();
                    let state = nvim.state();
                    let mut screen = state.screen();
                    screen.background = palette.background;
                    let line = state
                        .cmdline()
                        .map(|c| format!("{}{}", c.firstc, c.text))
                        .or_else(|| state.message().map(str::to_owned));
                    tell(Update::Frame(Box::new(Frame {
                        screen: Arc::new(screen),
                        mode: mode_of(&state),
                        text,
                        popup: state.popup().cloned(),
                        line,
                    })));
                }
                Some(Event::Height(rows)) => tell(Update::Height(rows)),
                Some(Event::Shell(on)) => tell(Update::Tell(Box::new(Msg::PromptShell(on)))),
                Some(Event::CommandsWanted) => tell(Update::Tell(Box::new(Msg::CommandsWanted))),
                Some(Event::Action(name)) => tell(match name.parse() {
                    Ok(action) => Update::Tell(Box::new(Msg::Perform {
                        action,
                        key: None,
                        probe: Box::default(),
                    })),
                    Err(err) => Update::Notice(format!("cannot run {name}: {err}")),
                }),
                Some(Event::PathsWanted { id, root, typed }) => {
                    let root = (!root.is_empty()).then(|| HostPath::local(root));
                    let answer = link.ask(Ask::PathEntries { root, typed });
                    let nvim = nvim.clone();
                    tokio::spawn(async move {
                        let entries = match answer.await {
                            Answer::PathEntries { entries } => entries
                                .into_iter()
                                .map(|e| Candidate::new(e.path, if e.directory { "dir" } else { "file" }))
                                .collect(),
                            _ => Vec::new(),
                        };
                        let _ = nvim.set_paths(id, &entries).await;
                    });
                }
                Some(Event::ConfigurationSaved) => {
                    let _ = nvim.quit().await;
                }
                Some(_) => {}
            },
        }
    }
}

fn light(c: Rgb) -> bool {
    u32::from(c.r) * 3 + u32::from(c.g) * 6 + u32::from(c.b) > 1280
}
