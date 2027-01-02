//! The prompt's Neovim, one for each tab written in lately, drawn as the
//! console is. The core decides where a key goes; what is for the prompt
//! arrives here as its effects.
use crate::{client::State, sidebar::Draw, terminal::gpu};
use eframe::egui::{self, Rect, Ui, vec2};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tokio::{
    sync::mpsc::{UnboundedSender, unbounded_channel},
    task::JoinHandle,
};
use tsumugi_core::{effect::Effect, msg::Msg};
use tsumugi_nvim::{Candidate, Embedded, Event, Popup, Theme, notation};
use tsumugi_protocol::{Answer, Ask, HostPath};
use tsumugi_term::{Palette, Rgb, Screen, Size};
use tsumugi_window_shared::{
    link::Link,
    prompt::{commands as offered_commands, mode_of, offered},
};

/// How long a key or an action waits for Neovim to answer something else.
const ANSWER: Duration = Duration::from_millis(200);

enum Command {
    Key(String),
    CheckMode(usize),
    Press(String),
    Text(String, bool),
    Insert(String),
    Resize(u16, u16),
    /// Another text in place of what is written, as a recalled prompt.
    Replace(String),
    /// What was sent goes, unless more was written since.
    Consume(String),
    /// Lines added after what is written.
    Append(Vec<String>),
    Candidates(Vec<Candidate>),
    Issues(Vec<Candidate>),
    Commands(Vec<Candidate>),
    Root(Option<std::path::PathBuf>),
    Write,
    StopWriting,
    Click(usize, usize),
    /// Whether the theme is a light one now.
    Light(bool),
}

enum Update {
    Frame(Box<Frame>),
    NormalReady(usize, bool),
    Written(String),
    Height(usize),
    Tell(Box<Msg>),
    Notice(String),
    Ended(String),
}

struct Frame {
    screen: Arc<Screen>,
    mode: (&'static str, &'static str),
    popup: Option<Popup>,
    /// The command line being typed, or what Neovim last said.
    line: Option<String>,
}

pub struct Field {
    send: UnboundedSender<Command>,
    updates: mpsc::Receiver<Update>,
    frame: Option<Frame>,
    pub check_mode: bool,
    checking: std::cell::Cell<usize>,
    checked: usize,
    ready: bool,
    display: Option<gpu::Display>,
    pub preedit: String,
    /// The clause of it being converted, in bytes.
    pub preedit_cursor: Option<(usize, usize)>,
    height: usize,
    size: (u16, u16),
    pub cell: f32,
    pub used: Instant,
    /// The colours last written for its Neovim.
    palette: Palette,
}

/// The colours the prompt is drawn in, for its Neovim's colorscheme to read:
/// not the work host's file, as the prompt's ground is its own.
fn theme_file() -> PathBuf {
    tsumugi_model::paths::instance_state()
        .join("theme")
        .join("prompt")
}

/// A Neovim that cannot be told keeps drawing the colours it has.
fn write_theme(file: &Path, palette: &Palette) {
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
        let _ = tsumugi_sys::fs::replace(file, palette.to_ghostty(), 0o600);
    }
}

impl Field {
    pub fn start(
        ctx: &egui::Context,
        state: &State,
        environment: &tsumugi_model::EnvironmentId,
        text: String,
        palette: Palette,
    ) -> Option<Self> {
        let (link, runtime) = (state.link_in(environment).cloned()?, state.runtime.clone()?);
        let (send, commands) = unbounded_channel();
        let (tx, updates) = mpsc::channel();
        let ctx = ctx.clone();
        let theme = Theme {
            site: tsumugi_model::paths::nvim_site(),
            file: Some(theme_file()),
            follow: state.view.config.settings.neovim.follow_theme,
        };
        write_theme(&theme_file(), &palette);
        let shown = palette.clone();
        runtime.spawn(async move {
            let tell = |update| {
                let _ = tx.send(update);
                ctx.request_repaint();
            };
            let ended = run(link, text, palette, theme, commands, &tell).await;
            tell(Update::Ended(ended.err().unwrap_or_default()));
        });
        Some(Self {
            send,
            updates,
            check_mode: state
                .view
                .chrome
                .keymap
                .has_bindings(tsumugi_core::keymap::Context::PromptNormal),
            checking: Default::default(),
            checked: 0,
            ready: true,
            frame: None,
            display: None,
            preedit: String::new(),
            preedit_cursor: None,
            height: 1,
            size: (0, 0),
            cell: 17.,
            used: Instant::now(),
            palette: shown,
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
                Update::NormalReady(ticket, ready) => {
                    self.checked = ticket;
                    self.ready = ready;
                }
                Update::Frame(frame) => self.frame = Some(*frame),
                Update::Written(now) => *text = now,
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
        let check = self.check_mode
            && matches!(
                command,
                Command::Key(_) | Command::StopWriting | Command::Write | Command::Press(_)
            );
        let _ = self.send.send(command);
        if check {
            self.checking.set(self.checking.get() + 1);
            let _ = self.send.send(Command::CheckMode(self.checking.get()));
        }
    }
    pub fn busy(&self) -> bool {
        self.checking.get() != self.checked || !self.ready || !self.preedit.is_empty()
    }

    pub fn stop_writing(&self) {
        self.tell(Command::StopWriting);
    }
    pub fn replace(&self, text: &str) {
        self.tell(Command::Replace(text.to_owned()));
    }
    pub fn append(&self, lines: Vec<String>) {
        self.tell(Command::Append(lines));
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
            Effect::TakeSuggestion { key, .. } => match notation(key) {
                Some(keys) => Command::Press(keys),
                None => return true,
            },
            Effect::PromptKey(key) => match notation(key) {
                Some(keys) => Command::Key(keys),
                None => return true,
            },
            Effect::InsertIssue(tsumugi_core::attach::Input::Prompt, word) => {
                Command::Insert(word.clone())
            }
            Effect::PromptText { text, pasted } => Command::Text(text.clone(), *pasted),
            Effect::PromptOffer(offers) => Command::Candidates(offered(offers)),
            Effect::PromptIssues(rows) => Command::Issues(
                rows.iter()
                    .map(|(number, title)| Candidate::new(number.clone(), title.clone()))
                    .collect(),
            ),
            Effect::PromptCommands(list) => Command::Commands(offered_commands(list)),
            Effect::PromptRoot(root) => Command::Root(root.clone()),
            Effect::StartWriting => Command::Write,
            _ => return false,
        });
        true
    }

    /// Draws in the colours the window has now: a window starts in a theme of
    /// its own before the chosen one is read, and another can be chosen later.
    fn take_colours(&mut self, palette: &Palette) {
        if self.palette != *palette {
            write_theme(&theme_file(), palette);
            self.recolour(palette);
        }
        self.ground(palette);
    }

    /// Neovim's own default is no part of the prompt's ground.
    fn ground(&mut self, palette: &Palette) {
        if let Some(frame) = &mut self.frame
            && frame.screen.background != palette.background
        {
            Arc::make_mut(&mut frame.screen).background = palette.background;
        }
    }

    fn recolour(&mut self, palette: &Palette) {
        let now = light(palette.background);
        if now != light(self.palette.background) {
            self.tell(Command::Light(now));
        }
        self.palette = palette.clone();
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &Draw<'_>,
        rows: usize,
        focused: bool,
        palette: &Palette,
    ) -> egui::Response {
        self.take_colours(palette);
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
        crate::a11y::prompt(&response, true, self.frame.as_ref().map(|f| f.mode.0));
        if focused {
            crate::a11y::logical_focus(&response);
        }
        let Some(gpu) = draw.gpu else { return response };
        let font = settings.font_size as f32 * scale;
        if self
            .display
            .as_ref()
            .is_none_or(|d| !d.matches_font(settings))
        {
            self.display = gpu::Display::new(gpu, font, settings).ok();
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
        if let Err(err) = display.paint(
            ui,
            rect,
            source,
            focused.then_some(&draw.state.focus_frame),
            &settings.console,
            self.preedit_cursor,
        ) {
            ui.label(err);
        }
        let cell = vec2(size.cell_width as f32, size.cell_height as f32);
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let offset = pos - rect.min;
            let col = (offset.x / cell.x) as usize;
            let row = (offset.y / cell.y) as usize;
            self.stop_writing();
            self.tell(Command::Click(
                col.min(size.cols.saturating_sub(1) as usize),
                row.min(rows.saturating_sub(1)),
            ));
        }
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
                    super::complete::popup(draw.theme).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        let mut selection = crate::motion::Selection::new(
                            ui,
                            "nvim-completion",
                            ui.scope_id(),
                            draw.state.view.config.settings.smooth_selection,
                        );
                        selection.offset(first as f32 * 30.);
                        let items = popup.items.iter().enumerate().skip(first).take(8);
                        let rows: Vec<_> = items
                            .map(|(i, item)| {
                                let on = popup.selected == Some(i);
                                (item.word.as_str(), item.menu.as_str(), on)
                            })
                            .collect();
                        super::complete::suggestions(ui, draw.theme, &rows);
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
    theme: Theme,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<Command>,
    tell: &(impl Fn(Update) + Sync),
) -> Result<(), String> {
    let (events, mut rx) = unbounded_channel();
    let program = tsumugi_nvim::program();
    let nvim = Embedded::spawn_themed(&program, &[], 80, 1, Some(theme), move |event| {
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
    // Neovim answers nothing while it waits for the rest of a command, as
    // after the first `]` of `]]`, but takes keys: nothing here may wait for
    // an answer before it passes on the key that ends the wait.
    let mut asked: Option<JoinHandle<()>> = None;
    let mut reading: Option<JoinHandle<Option<String>>> = None;
    let mut checking: Option<JoinHandle<(usize, bool)>> = None;
    let mut stale = false;
    loop {
        if stale && reading.is_none() {
            stale = false;
            let nvim = nvim.clone();
            reading = Some(tokio::spawn(async move { nvim.text().await.ok() }));
        }
        tokio::select! {
            text = async { reading.as_mut().expect("read").await }, if reading.is_some() => {
                reading = None;
                if let Ok(Some(text)) = text {
                    tell(Update::Written(text));
                }
            }
            result = async { checking.as_mut().expect("mode check").await }, if checking.is_some() => {
                checking = None;
                if let Ok((ticket, ready)) = result {
                    tell(Update::NormalReady(ticket, ready));
                }
            }
            command = commands.recv() => {
                let Some(command) = command else {
                    let _ = tokio::time::timeout(ANSWER, nvim.quit()).await;
                    return Ok(());
                };
                let typed = match command {
                    Command::CheckMode(ticket) => {
                        if let Some(old) = checking.take() {
                            old.abort();
                        }
                        let nvim = nvim.clone();
                        if let Some(before) = &mut asked
                            && tokio::time::timeout(ANSWER, before).await.is_ok()
                        {
                            asked = None;
                        }
                        checking = Some(tokio::spawn(async move {
                            (ticket, nvim.normal_ready().await)
                        }));
                        continue;
                    }
                    Command::Key(keys) => Ok(keys),
                    Command::Text(text, false) => Ok(text.replace('<', "<lt>")),
                    command => Err(command),
                };
                match typed {
                    Ok(keys) => {
                        // After what was asked before it, as a paste, unless
                        // that itself waits for a key.
                        if let Some(before) = &mut asked
                            && tokio::time::timeout(ANSWER, before).await.is_ok()
                        {
                            asked = None;
                        }
                        // Refused while Neovim quits, which its events tell.
                        let _ = nvim.input(&keys).await;
                    }
                    Err(command) => {
                        let (nvim, before) = (nvim.clone(), asked.take());
                        asked = Some(tokio::spawn(async move {
                            if let Some(before) = before {
                                let _ = before.await;
                            }
                            ask(&nvim, command).await;
                        }));
                    }
                }
            }
            event = rx.recv() => match event {
                None => return Ok(()),
                Some(Event::Redraw) => {
                    stale = true;
                    let state = nvim.state();
                    let line = state
                        .cmdline()
                        .map(|c| format!("{}{}", c.firstc, c.text))
                        .or_else(|| state.message().map(str::to_owned));
                    tell(Update::Frame(Box::new(Frame {
                        screen: Arc::new(state.screen()),
                        mode: mode_of(&state),
                        popup: state.popup().cloned(),
                        line,
                    })));
                }
                Some(Event::Height(rows)) => tell(Update::Height(rows)),
                Some(Event::Shell(on)) => tell(Update::Tell(Box::new(Msg::PromptShell(on)))),
                Some(Event::CommandsWanted) => tell(Update::Tell(Box::new(Msg::CommandsWanted))),
                Some(Event::Action(name)) => {
                    // The action may send what is written, to its last letter.
                    if let Some(older) = reading.take() {
                        older.abort();
                    }
                    if let Ok(Ok(text)) = tokio::time::timeout(ANSWER, nvim.text()).await {
                        tell(Update::Written(text));
                    } else {
                        stale = true;
                    }
                    tell(match name.parse() {
                        Ok(action) => Update::Tell(Box::new(Msg::Perform {
                            action,
                            key: None,
                            probe: Box::default(),
                        })),
                        Err(err) => Update::Notice(format!("cannot run {name}: {err}")),
                    });
                }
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

/// Asks Neovim for what is no key; refused while it quits.
async fn ask(nvim: &Embedded, command: Command) {
    let _ = match command {
        Command::CheckMode(_) => unreachable!(),
        Command::Press(keys) => nvim.press(&keys).await,
        Command::Key(keys) => nvim.input(&keys).await,
        Command::Insert(word) => match nvim.before_paste().await {
            Ok(before) => {
                nvim.paste(&tsumugi_core::attach::issue_text(before, &word))
                    .await
            }
            Err(error) => Err(error),
        },
        Command::Text(text, true) => nvim.paste(&text).await,
        Command::Text(text, false) => nvim.type_text(&text).await,
        Command::Resize(cols, rows) => nvim.resize(cols, rows).await,
        Command::Replace(text) => nvim.replace_text(&text).await,
        Command::StopWriting => nvim.stop_writing().await,
        Command::Click(col, row) => nvim.click(col, row).await,
        Command::Consume(text) => match nvim.consume_text(&text).await {
            Ok(true) => nvim.stop_writing().await,
            Ok(false) => Ok(()),
            Err(err) => Err(err),
        },
        Command::Append(lines) => nvim.append(&lines).await,
        Command::Candidates(list) => nvim.set_candidates(&list).await,
        Command::Issues(list) => nvim.set_issues(&list).await,
        Command::Commands(list) => nvim.set_commands(&list).await,
        Command::Root(root) => nvim.set_root(root.as_deref()).await,
        Command::Write => nvim.start_writing().await,
        Command::Light(light) => nvim.set_light(light).await,
    };
}

fn light(c: Rgb) -> bool {
    u32::from(c.r) * 3 + u32::from(c.g) * 6 + u32::from(c.b) > 1280
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_begun_in_another_theme_is_drawn_on_the_ground_of_the_one_now() {
        let themed = |background, foreground| Palette {
            background,
            foreground,
            ..Palette::default()
        };
        let (dark, light) = (
            themed(Rgb::new(0x22, 0x23, 0x23), Rgb::new(0xf2, 0xf4, 0xf8)),
            themed(Rgb::new(0xee, 0xe9, 0xd9), Rgb::new(0x58, 0x6e, 0x75)),
        );
        let (send, mut commands) = unbounded_channel();
        let (_tx, updates) = mpsc::channel();
        let screen = |background| {
            Arc::new(Screen {
                cols: 1,
                rows: 0,
                lines: vec![],
                cursor: None,
                caret: None,
                background,
            })
        };
        let mut field = Field {
            send,
            updates,
            check_mode: false,
            checking: Default::default(),
            checked: 0,
            ready: true,
            frame: Some(Frame {
                screen: screen(dark.background),
                mode: ("", ""),
                popup: None,
                line: None,
            }),
            display: None,
            preedit: String::new(),
            preedit_cursor: None,
            height: 1,
            size: (0, 0),
            cell: 17.,
            used: Instant::now(),
            palette: dark,
        };
        let ground = |field: &Field| field.frame.as_ref().unwrap().screen.background;
        field.recolour(&light);
        field.ground(&light);
        assert_eq!(ground(&field), light.background);
        assert!(matches!(commands.try_recv(), Ok(Command::Light(true))));
        // What Neovim draws next comes on a ground of its own.
        field.frame.as_mut().unwrap().screen = screen(Rgb::new(0, 0, 0));
        field.ground(&light);
        assert_eq!(ground(&field), light.background);
        assert!(commands.try_recv().is_err());
    }
}
