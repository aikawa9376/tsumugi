use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, TextEdit, Ui};
use std::{path::PathBuf, sync::mpsc};
use tsumugi_core::{
    complete,
    content::{Area, Tab, WindowId},
    msg::Msg,
    prompt, question, tree,
};
use tsumugi_protocol::{Answer, Ask, QuestionRead};
use tsumugi_window_shared::link::failure;

#[derive(Default)]
pub struct History {
    lines: Vec<String>,
    index: usize,
    saved: String,
}
impl History {
    pub fn sent(&mut self, text: String) {
        if !text.is_empty() {
            self.lines.push(text)
        }
        self.index = self.lines.len();
    }
    pub fn move_by(&mut self, text: &mut String, back: bool) {
        if self.index == self.lines.len() {
            self.saved = text.clone()
        }
        self.index = if back {
            self.index.saturating_sub(1)
        } else {
            (self.index + 1).min(self.lines.len())
        };
        text.clone_from(self.lines.get(self.index).unwrap_or(&self.saved));
    }
}

enum Action {
    Submit,
    Now,
    Keep,
    Reply(String, u64),
}
#[derive(Default)]
pub struct Editor {
    pub text: String,
    pub images: Vec<PathBuf>,
    history: History,
    waiting: Option<(Action, mpsc::Receiver<Answer>)>,
    error: Option<String>,
    card: Option<Card>,
}

struct Card {
    session: String,
    read: QuestionRead,
    draft: question::Draft,
    secrets: Vec<String>,
    sent: bool,
}

pub fn track(ui: &Ui, r: &egui::Response) {
    if r.has_focus() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(super::focus_key(), r.id));
    }
}

pub fn rows(lines: usize, min: usize, max: usize) -> usize {
    lines.clamp(min, max)
}
impl Editor {
    pub fn extra(&self) -> f32 {
        self.images.len() as f32 * 24. + if self.error.is_some() { 26. } else { 0. }
    }
    pub fn recall(&mut self, back: bool, sent: Vec<String>) {
        if self.waiting.is_some() {
            return;
        }
        if !sent.is_empty() && sent != self.history.lines {
            self.history.index = sent.len();
            self.history.lines = sent;
        }
        self.history.move_by(&mut self.text, back);
    }
    pub fn finish(&mut self, answer: Answer) {
        self.error = failure(answer);
        if self.error.is_none() {
            self.history.sent(std::mem::take(&mut self.text));
            self.images.clear();
        }
    }
    fn receive(&mut self) {
        let Some((_, rx)) = &self.waiting else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Answer::Unconfirmed {
                text: "Connection lost".into(),
            },
        };
        let Some((action, _)) = self.waiting.take() else {
            return;
        };
        match action {
            Action::Submit => self.finish(answer),
            Action::Keep => match answer {
                Answer::Kept { path } => self.images.push(path),
                other => self.error = failure(other),
            },
            Action::Now => self.error = failure(answer),
            Action::Reply(session, wait) => {
                self.error = failure(answer);
                if self.error.is_none()
                    && let Some(card) = &mut self.card
                    && card.session == session
                    && card.read.wait == wait
                {
                    card.sent = true;
                    card.secrets.clear();
                }
            }
        }
    }
    fn ask(&mut self, ui: &Ui, state: &State, action: Action, ask: Ask) {
        if self.waiting.is_some() {
            return;
        }
        let (Some(link), Some(runtime)) = (&state.link, &state.runtime) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.waiting = Some((action, rx));
        self.error = None;
        let answer = link.ask(ask);
        let ctx = ui.ctx().clone();
        runtime.spawn(async move {
            let _ = tx.send(answer.await);
            ctx.request_repaint();
        });
    }
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, id: WindowId, tab: &Tab, rows: usize) {
        let Tab::Session(env, session) = tab else {
            return;
        };
        let state = draw.state;
        let hosts = &state.view.hosts;
        let Some((place, s)) = hosts.session(env, session) else {
            return;
        };
        self.receive();
        if let Some(error) = &self.error {
            ui.label(error);
        }
        let ready = self.waiting.is_none() && state.connected() && env == &hosts.environment;
        let pending = question::pending(hosts.whole(env), session)
            .map(|q| (session, s.agent, q))
            .or_else(|| {
                tsumugi_core::held::asked_by(hosts.work(env), session)
                    .min_by_key(|h| h.paused)
                    .map(|h| (&h.id, h.agent, &h.question))
            });
        if let Some((target, agent, read)) = pending {
            if !self
                .card
                .as_ref()
                .is_some_and(|c| c.session == *target && c.read == *read)
            {
                self.card = Some(Card {
                    session: target.clone(),
                    read: read.clone(),
                    draft: question::Draft::new(read),
                    secrets: vec![String::new(); read.secrets.len()],
                    sent: false,
                });
            }
            if let Some(card) = &mut self.card
                && let Some(ask) = card.show(ui, agent, ready)
            {
                self.ask(ui, state, Action::Reply(target.clone(), read.wait), ask);
            }
        } else {
            self.card = None
        }
        if let Some(queue) =
            prompt::queue::card(&state.hosts, &state.readings, &state.view.prompt, tab)
        {
            for line in queue.queued {
                ui.label(line);
            }
            if queue.send_now
                && ui
                    .add_enabled(ready, egui::Button::new("Send now"))
                    .clicked()
            {
                self.ask(
                    ui,
                    state,
                    Action::Now,
                    Ask::SendQueuedNow {
                        session: session.clone(),
                        agent: s.agent,
                    },
                );
            }
        }
        let busy = self.waiting.is_some();
        if ui.rect_contains_pointer(ui.max_rect())
            && !busy
            && ready
            && let Some(path) =
                ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
        {
            self.ask(ui, state, Action::Keep, Ask::KeepImageFile { path });
        }
        self.images.retain(|path| {
            !ui.add_enabled(
                !busy,
                egui::Button::new(format!("Remove {}", path.display())),
            )
            .clicked()
        });
        let field = egui::Id::unique(("prompt", id, tab));
        if state.view.content.focus == Area::Prompt
            && state.view.content.windows.focused_window() == Some(id)
            && !busy
            && !ui.ctx().egui_wants_keyboard_input()
        {
            ui.ctx().memory_mut(|m| m.request_focus(field));
        }
        let focused = ui.ctx().memory(|m| m.has_focus(field));
        let mut send = false;
        if focused && !busy {
            ui.ctx().input_mut(|i| {
                send = i.modifiers == Modifiers::NONE && i.consume_key(Modifiers::NONE, Key::Enter);
                if i.consume_key(Modifiers::CTRL, Key::P)
                    || i.consume_key(Modifiers::ALT, Key::ArrowUp)
                {
                    draw.out.push(Msg::Recall {
                        back: true,
                        agent: s.agent,
                    })
                }
                if i.consume_key(Modifiers::CTRL, Key::N)
                    || i.consume_key(Modifiers::ALT, Key::ArrowDown)
                {
                    draw.out.push(Msg::Recall {
                        back: false,
                        agent: s.agent,
                    })
                }
                let tab_pressed = i.consume_key(Modifiers::NONE, Key::Tab);
                if tab_pressed
                    && self.text.starts_with(['/', '$'])
                    && let Some(read) = hosts.work(env).and_then(|w| w.prompt.commands.as_ref())
                    && read.agent == s.agent
                    && read.dir == place.worktree
                    && let Some(word) = read
                        .commands
                        .iter()
                        .map(|c| {
                            if c.name.starts_with('$') {
                                c.name.clone()
                            } else {
                                format!("/{}", c.name)
                            }
                        })
                        .find(|w| w.starts_with(&self.text))
                {
                    self.text = format!("{word} ");
                }
                if tab_pressed
                    && let Some((at, word)) = self.text.rsplit_once('@')
                    && !word.contains(char::is_whitespace)
                {
                    let work = hosts.work(env);
                    if let Some(offer) = complete::candidates(
                        tree::listed(work),
                        tree::listed_projects(work),
                        Some(&place),
                        work.and_then(|w| w.place.of(&place.worktree))
                            .map(|p| p.files.as_slice())
                            .unwrap_or_default(),
                    )
                    .into_iter()
                    .find(|o| o.word.starts_with(word))
                    {
                        self.text = format!("{at}@{} ", offer.word);
                    }
                }
            });
        }
        let response = ui.add_enabled(
            !busy,
            TextEdit::multiline(&mut self.text)
                .id(field)
                .desired_rows(rows)
                .font(egui::FontId::monospace(13.))
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .hint_text("Message")
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
        );
        track(ui, &response);
        if response.changed() && matches!(self.text.as_str(), "/" | "$") {
            draw.out.push(Msg::CommandsWanted);
        }
        if response.gained_focus() {
            draw.out.push(Msg::WindowFocus(id));
            draw.out.push(Msg::Focus(Area::Prompt));
        }
        let can = ready
            && self.waiting.is_none()
            && !prompt::send::waits(hosts, Some(tab))
            && (!self.text.trim().is_empty() || !self.images.is_empty());
        ui.horizontal(|ui| {
            ui.menu_button("＋", |ui| {
                ui.label("Drop an image into the prompt to attach it.");
            });
            ui.colored_label(draw.theme.var("--text-2"), format!("→ {}", s.name));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                send |= ui
                    .add_enabled(can, egui::Button::new("Send").frame(false))
                    .clicked();
            });
        });
        if can && send {
            self.ask(
                ui,
                state,
                Action::Submit,
                Ask::SubmitPrompt {
                    session: session.clone(),
                    agent: s.agent,
                    text: self.text.clone(),
                    images: self.images.clone(),
                    wait: None,
                },
            );
        }
    }
}

impl Card {
    fn show(&mut self, ui: &mut Ui, agent: tsumugi_model::Agent, ready: bool) -> Option<Ask> {
        if self.sent {
            ui.label("Sent.");
            return None;
        }
        let read = &self.read;
        for (at, q) in read.questions.iter().enumerate() {
            ui.strong(q.header.as_str());
            ui.label(&q.text);
            for (i, opt) in q.options.iter().enumerate() {
                let Ok(n) = u8::try_from(i + 1) else { continue };
                let picked = self.draft.choices[at].picked.contains(&n);
                if ui
                    .selectable_label(picked, format!("{n}. {}  {}", opt.label, opt.about))
                    .clicked()
                {
                    self.draft.pick(read, at, n);
                }
            }
            if q.allows_own {
                let mut own = self.draft.choices[at].own.clone();
                let r = ui.add(TextEdit::singleline(&mut own).hint_text("Your own answer"));
                track(ui, &r);
                if r.changed() {
                    self.draft.write(read, at, &own);
                }
            }
        }
        for (name, value) in read.secrets.iter().zip(&mut self.secrets) {
            let r = ui.add(
                TextEdit::singleline(value)
                    .password(true)
                    .hint_text(name.clone()),
            );
            track(ui, &r);
        }
        if !read.secrets.is_empty()
            && ui
                .add_enabled(
                    ready && self.secrets.iter().all(|v| !v.is_empty()),
                    egui::Button::new("Save and continue"),
                )
                .clicked()
        {
            return tsumugi_core::project_secrets::answer(
                &self.session,
                read.wait,
                &read.secrets,
                &self.secrets,
            )
            .ok();
        }
        if ui
            .add_enabled(
                ready && self.draft.ready(read),
                egui::Button::new("Submit answer"),
            )
            .clicked()
        {
            return Some(Ask::AnswerQuestions {
                session: self.session.clone(),
                agent,
                wait: read.wait,
                replies: self.draft.replies(read).ok()?,
            });
        }
        None
    }
}
