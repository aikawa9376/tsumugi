use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, Key, Modifiers, TextEdit, Ui};
use std::{path::PathBuf, sync::mpsc};
use tsumugi_core::{
    content::{Area, Tab, WindowId},
    msg::Msg,
    prompt, question,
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
    Reply(String, u64),
}
#[derive(Default)]
pub struct Editor {
    menu: super::complete::Menu,
    pub text: String,
    pub images: Vec<PathBuf>,
    history: History,
    waiting: Option<(Action, mpsc::Receiver<Answer>)>,
    error: Option<String>,
    card: Option<Card>,
    pub field: Option<super::nvim::Field>,
    /// The core asked for what is written, to send it.
    pub sending: bool,
    pub start_writing: bool,
    pub side: Option<mpsc::Receiver<prompt::send::Taken>>,
    /// Why no Neovim runs: the plain field is used instead.
    plain: bool,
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
/// Ctrl+Enter and Ctrl+s send, as in the other window; Enter is a new line.
pub fn sends(input: &mut egui::InputState) -> bool {
    input.consume_key(Modifiers::CTRL, Key::Enter) | input.consume_key(Modifiers::CTRL, Key::S)
}
pub fn digit(key: Key, m: Modifiers) -> Option<u8> {
    if !m.is_none() {
        return None;
    }
    key.name()
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=9).contains(n))
}
impl Editor {
    pub fn empty(&self) -> bool {
        self.images.is_empty() && self.text.trim().is_empty()
    }
    pub fn pick(&mut self, n: u8, read: &QuestionRead) -> bool {
        let Some(card) = &mut self.card else {
            return false;
        };
        if card.read != *read || card.sent || self.waiting.is_some() || !read.secrets.is_empty() {
            return false;
        }
        let at = card.draft.current(read);
        card.draft.pick(read, at, n);
        true
    }

    pub fn extra(&self) -> f32 {
        let images = if self.images.is_empty() { 0. } else { 100. };
        images + if self.error.is_some() { 26. } else { 0. }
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
        if let Some(field) = &self.field {
            field.replace(&self.text);
        }
    }
    pub fn finish(&mut self, answer: Answer) {
        self.error = failure(answer);
        if self.error.is_none() {
            let sent = std::mem::take(&mut self.text);
            if let Some(field) = &self.field {
                field.consume(sent.clone());
            }
            self.history.sent(sent);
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
    fn ask(
        &mut self,
        ui: &Ui,
        state: &State,
        environment: &tsumugi_model::EnvironmentId,
        action: Action,
        ask: Ask,
    ) {
        if self.waiting.is_some() {
            return;
        }
        let (Some(link), Some(runtime)) = (state.link_in(environment), &state.runtime) else {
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
    /// The field used where no Neovim can run; whether a key sent it.
    fn plain(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
        rows: usize,
        busy: bool,
    ) -> bool {
        let mut send = false;
        let state = draw.state;
        let hosts = &state.view.hosts;
        let env = tab.environment();
        let place = match tab {
            Tab::Session(env, session) => hosts.session(env, session).map(|(place, _)| place),
            Tab::Draft { worktree, .. } => {
                Some(tsumugi_core::tree::Place::at(env, worktree.clone()))
            }
            _ => None,
        };
        let Some(place) = place else {
            return false;
        };
        let agent = tsumugi_core::content::agent_of(&state.view, Some(tab));
        let field = egui::Id::unique(("prompt", id, tab));
        if state.view.content.focus == Area::Prompt
            && state.view.content.windows.focused_window() == Some(id)
            && !busy
            && !ui.ctx().egui_wants_keyboard_input()
        {
            ui.ctx().memory_mut(|m| m.request_focus(field));
        }
        let focused = ui.ctx().memory(|m| m.has_focus(field));
        if focused && !busy {
            ui.ctx().input_mut(|i| {
                send = sends(i);
                if i.consume_key(Modifiers::CTRL, Key::P)
                    || i.consume_key(Modifiers::ALT, Key::ArrowUp)
                {
                    draw.out.push(Msg::Recall { back: true, agent })
                }
                if i.consume_key(Modifiers::CTRL, Key::N)
                    || i.consume_key(Modifiers::ALT, Key::ArrowDown)
                {
                    draw.out.push(Msg::Recall { back: false, agent })
                }
            });
            self.menu
                .refresh(&self.text, hosts.work(env), &place, agent, state.revision);
            self.menu.show(ui, &mut self.text, field);
        }
        let response = ui.add_enabled(
            !busy,
            TextEdit::multiline(&mut self.text)
                .id(field)
                .desired_rows(rows)
                .font(egui::FontId::monospace(13.))
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .hint_text("Message"),
        );
        crate::a11y::prompt(&response, !busy, None);
        track(ui, &response);
        if response.changed() && matches!(self.text.as_str(), "/" | "$") {
            draw.out.push(Msg::CommandsWanted);
        }
        if response.gained_focus() {
            draw.out.push(Msg::WindowFocus(id));
            draw.out.push(Msg::Focus(Area::Prompt));
        }
        send
    }
    /// The field written in, a Neovim where one runs; whether it is to be sent.
    fn write(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
        rows: usize,
        busy: bool,
    ) -> bool {
        let state = draw.state;
        let active = state.view.content.focus == Area::Prompt
            && state.view.content.windows.focused_window() == Some(id);
        let palette = {
            let raised = draw.theme.var("--raised");
            tsumugi_term::Palette {
                background: tsumugi_term::Rgb::new(raised.r(), raised.g(), raised.b()),
                ..draw.theme.palette.clone()
            }
        };
        if self.field.is_none() && !self.plain && draw.gpu.is_some() {
            self.field = super::nvim::Field::start(
                ui.ctx(),
                state,
                tab.environment(),
                self.text.clone(),
                palette.clone(),
            );
        }
        if self.start_writing
            && let Some(field) = &self.field
        {
            field.effect(&tsumugi_core::effect::Effect::StartWriting);
            self.start_writing = false;
        }
        let mut send = std::mem::take(&mut self.sending);
        if send {
            draw.out.push(Msg::PromptEmpty);
        }
        if let Some(field) = &mut self.field
            && let Some(why) =
                field.receive(active, state.view.prompt.mode, &mut self.text, draw.out)
        {
            self.field = None;
            if !why.is_empty() {
                self.plain = true;
                self.error = Some(why);
            }
            ui.ctx().request_repaint();
        }
        if let Some(field) = &mut self.field {
            field.used = std::time::Instant::now();
            if field.show(ui, draw, rows, active, &palette).clicked() {
                draw.out.push(Msg::WindowFocus(id));
                draw.out.push(Msg::Focus(Area::Prompt));
            }
        } else {
            send |= self.plain(ui, draw, id, tab, rows, busy);
        }
        send
    }
    /// What a session is to start with. The core names it and starts it.
    fn draft(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, id: WindowId, tab: &Tab, rows: usize) {
        let state = draw.state;
        // The key that sends has the core wait for what is written here.
        let busy = state.view.prompt.is_sending() && !self.sending;
        self.attachments(ui, draw, tab, busy);
        let mut send = self.write(ui, draw, id, tab, rows, busy);
        let can = state.connected_in(tab.environment()) && !busy && !self.empty();
        ui.horizontal(|ui| {
            self.plus(ui, draw.out);
            let text = if busy {
                "Starting…"
            } else {
                "→ new session"
            };
            ui.colored_label(draw.theme.var("--text-2"), text);
            if let Some(line) = self.field.as_ref().and_then(super::nvim::Field::line) {
                ui.add(egui::Label::new(line).truncate());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                send |= ui
                    .add_enabled(can, egui::Button::new("Start").frame(false))
                    .clicked();
            });
        });
        if can && send {
            draw.out
                .push(Msg::PromptTaken(Box::new(prompt::send::Taken {
                    tab: Some(tab.clone()),
                    text: self.text.clone(),
                    images: self.images.clone(),
                    agent: tsumugi_core::content::agent_of(&state.view, Some(tab)),
                    shell: false,
                    image_missing: false,
                    typing: vec![],
                })));
        }
    }
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, id: WindowId, tab: &Tab, rows: usize) {
        if matches!(tab, Tab::Draft { .. }) {
            return self.draft(ui, draw, id, tab, rows);
        }
        let Tab::Session(env, session) = tab else {
            return;
        };
        let state = draw.state;
        let hosts = &state.view.hosts;
        let Some((_, s)) = hosts.session(env, session) else {
            return;
        };
        if let Some(rx) = &self.side
            && let Ok(taken) = rx.try_recv()
        {
            self.consume_side(taken);
            self.side = None;
        }
        self.receive();
        if let Some(error) = &self.error {
            ui.label(error);
        }
        let ready = self.waiting.is_none() && state.connected_in(env);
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
                self.ask(
                    ui,
                    state,
                    env,
                    Action::Reply(target.clone(), read.wait),
                    ask,
                );
            }
        } else {
            self.card = None
        }
        if let Some(queue) =
            prompt::queue::card(&state.hosts, &state.readings, &state.view.prompt, tab)
        {
            egui::ScrollArea::vertical().max_height(90.).show(ui, |ui| {
                for (i, line) in queue.queued.into_iter().enumerate() {
                    ui.horizontal(|ui| {
                        if let Some(Some(item)) = queue.side_chats.get(i)
                            && ui
                                .add_enabled(ready, egui::Button::new("Side chat"))
                                .clicked()
                        {
                            draw.out.push(Msg::SideChat(tab.clone(), Some(*item)));
                        }
                        ui.add(egui::Label::new(line).truncate());
                    });
                }
            });
            ui.horizontal(|ui| {
                if queue.send_now
                    && ui
                        .add_enabled(ready && !queue.sending, egui::Button::new("Send now"))
                        .clicked()
                {
                    draw.out.push(Msg::SendQueuedNow(tab.clone()));
                }
                ui.label(queue.failed.unwrap_or(queue.note));
            });
        }
        let busy = self.waiting.is_some();
        self.attachments(ui, draw, tab, busy);
        let mut send = self.write(ui, draw, id, tab, rows, busy);
        if send
            && ready
            && self.images.is_empty()
            && state.view.content.active() == Some(tab)
            && tsumugi_core::console::route::passes_enter(Some(tab), &self.text).is_some()
            && !prompt::send::waits(hosts, Some(tab))
            && !tsumugi_core::content::runs_nothing(hosts, tab)
        {
            state
                .terminals
                .prompt_key(tab, &tsumugi_model::Key::new("Enter").ctrl());
        }
        let can = ready
            && self.waiting.is_none()
            && !prompt::send::waits(hosts, Some(tab))
            && (!self.text.trim().is_empty() || !self.images.is_empty());
        ui.horizontal(|ui| {
            self.plus(ui, draw.out);
            if prompt::queue::offers_side_chat(hosts, tab)
                && ui
                    .add_enabled(
                        can && !prompt::queue::side_chat_busy(&state.view.prompt, tab),
                        egui::Button::new("Side chat"),
                    )
                    .clicked()
            {
                draw.out.push(Msg::SideChat(tab.clone(), None));
            }
            ui.colored_label(draw.theme.var("--text-2"), format!("→ {}", s.name));
            if let Some(line) = self.field.as_ref().and_then(super::nvim::Field::line) {
                ui.add(egui::Label::new(line).truncate());
            }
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
                env,
                Action::Submit,
                Ask::SubmitPrompt {
                    session: session.clone(),
                    agent: s.agent,
                    text: self.taken().sent_text(),
                    images: self.taken().pictures(),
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
