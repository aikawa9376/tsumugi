use crate::theme::ScrollExt;
use crate::tokens::{height, radius, space};
use crate::{client::State, forms::parts, sidebar::Draw, theme};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, CornerRadius, Key, Modifiers, RichText, TextEdit, Ui, vec2};
use std::{path::PathBuf, sync::mpsc};
use tsumugi_core::{
    actions::Action as Act,
    content::{Area, Tab, WindowId},
    icons::Icon,
    keymap::Context,
    msg::Msg,
    prompt::{self, queue::QueueCard},
    question,
};
use tsumugi_protocol::{Answer, Ask, QuestionRead};
use tsumugi_window_shared::{link::failure, unsettled};

pub(super) const LEAD: f32 = space::XL;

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

struct QueuedEdit {
    item: u64,
    field: egui::Id,
    text: String,
    changed: bool,
    rect: egui::Rect,
}

pub(super) fn edited(tab: Tab, text: String, answer: Answer) -> Vec<Msg> {
    match failure(answer) {
        Some(why) => vec![Msg::Notice(why), Msg::AppendQueued(tab, text)],
        None => vec![],
    }
}

/// Where in `whole` the character `short` of its one-line form stands, whose
/// runs of white space are single spaces.
pub(super) fn unshortened(whole: &str, short: usize) -> usize {
    let mut seen = 0;
    let mut gap = false;
    for (at, c) in whole.chars().enumerate() {
        if c.is_whitespace() {
            gap = seen > 0;
            if gap && seen == short {
                return at;
            }
            continue;
        }
        seen += usize::from(std::mem::take(&mut gap));
        if seen >= short {
            return at;
        }
        seen += 1;
    }
    whole.trim_end().chars().count()
}

enum Action {
    Submit,
    Reply(String, u64),
}
#[derive(Default)]
pub struct Editor {
    pub issue: Option<String>,
    menu: super::complete::Menu,
    pub text: String,
    pub images: Vec<PathBuf>,
    history: History,
    pub completion: Vec<tsumugi_core::effect::Effect>,
    pub submitted: Option<mpsc::Receiver<prompt::send::Taken>>,
    waiting: Option<(Action, mpsc::Receiver<Answer>)>,
    error: Option<String>,
    card: Option<Card>,
    pub field: Option<super::nvim::Field>,
    /// The core asked for what is written, to send it.
    pub sending: bool,
    pub start_writing: bool,
    pub pending_keys: Vec<tsumugi_core::effect::Effect>,
    pub side: Option<mpsc::Receiver<prompt::send::Taken>>,
    /// Why no Neovim runs: the plain field is used instead.
    plain: bool,
    /// Whether what waits for the session is listed, or only counted.
    queue_open: bool,
    queued_edit: Option<QueuedEdit>,
    /// How tall the band of the queue was drawn.
    band: f32,
}

/// The band of a queue that is only counted: a row, its room and its edge.
const BAND: f32 = 37.;

struct Card {
    session: String,
    read: QuestionRead,
    draft: question::Draft,
    secrets: Vec<String>,
    /// For a start held by the usage guard: its description, whether it waits
    /// for reset and whether it has no configured fallback.
    held: Option<(String, bool, bool)>,
    folded: bool,
    sent: bool,
    /// Why the work host did not take the answer.
    refusal: Option<String>,
    submit_requested: bool,
    /// Pressed last, so that the window's keys are its own.
    pressed: bool,
}

fn secret_field_id(session: &str, wait: u64, index: usize) -> egui::Id {
    egui::Id::unique(("question-secret", session, wait, index))
}

fn deny_ask(session: &str, agent: tsumugi_model::Agent, read: &QuestionRead) -> Option<Ask> {
    let mut draft = question::Draft::new(read);
    draft.pick(read, 0, 1);
    Some(Ask::AnswerQuestions {
        session: session.into(),
        agent,
        wait: read.wait,
        replies: draft.replies(read).ok()?,
    })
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
    pub(super) fn drop_busy(
        &self,
        state: &tsumugi_core::state::ViewState,
        tab: Option<&Tab>,
    ) -> bool {
        match tab {
            Some(Tab::Session(..)) => self.waiting.is_some(),
            None | Some(Tab::Draft { .. }) => state.prompt.is_sending() && !self.sending,
            _ => true,
        }
    }

    pub fn empty(&self) -> bool {
        self.images.is_empty() && self.text.trim().is_empty()
    }
    pub fn card_pressed(&self) -> bool {
        self.card.as_ref().is_some_and(|c| c.pressed && !c.folded)
    }
    pub fn leave_card(&mut self) {
        if let Some(card) = &mut self.card {
            card.pressed = false;
        }
    }
    pub fn pick(&mut self, n: u8, read: &QuestionRead) -> bool {
        let Some(card) = &mut self.card else {
            return false;
        };
        if card.read != *read
            || card.folded
            || card.sent
            || self.waiting.is_some()
            || !read.secrets.is_empty()
        {
            return false;
        }
        let at = card.draft.current(read);
        card.draft.pick(read, at, n);
        true
    }
    pub fn submit_card(&mut self, read: &QuestionRead) -> bool {
        let Some(card) = &mut self.card else {
            return false;
        };
        if card.read != *read
            || card.folded
            || card.sent
            || self.waiting.is_some()
            || !read.secrets.is_empty()
            || !card.draft.ready(read)
        {
            return false;
        }
        card.submit_requested = true;
        true
    }

    pub fn extra(&self) -> f32 {
        let images = if self.images.is_empty() { 0. } else { 100. };
        images + if self.error.is_some() { 26. } else { 0. }
    }
    pub fn reset_recall(&mut self) {
        self.history.index = self.history.lines.len();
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
    fn receive(&mut self, ctx: &egui::Context) {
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
                let card = self
                    .card
                    .as_mut()
                    .filter(|card| card.session == session && card.read.wait == wait);
                let Some(card) = card else {
                    self.error = failure(answer);
                    return;
                };
                card.refusal = failure(answer);
                if card.refusal.is_none() {
                    card.sent = true;
                    for i in 0..card.secrets.len() {
                        parts::forget(ctx, secret_field_id(&card.session, card.read.wait, i));
                    }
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
        let Some(runtime) = state
            .runtime
            .as_ref()
            .filter(|_| state.reaches(environment))
        else {
            return;
        };
        let written = match (&action, &ask) {
            (Action::Submit, Ask::SubmitPrompt { session, .. }) => unsettled::context(
                &Tab::Session(environment.clone(), session.clone()),
                &self.text,
                &self.images,
            ),
            _ => None,
        };
        let (tx, rx) = mpsc::channel();
        self.waiting = Some((action, rx));
        self.error = None;
        let answer = state.ask_prompt(environment, ask, written);
        let ctx = ui.ctx().clone();
        runtime.spawn(async move {
            let _ = tx.send(answer.await);
            ctx.request_repaint();
        });
    }
    pub(super) fn receive_field(
        &mut self,
        active: bool,
        state: &State,
        out: &mut Vec<Msg>,
    ) -> bool {
        if let Some(field) = &mut self.field
            && let Some(why) = field.receive(active, state.view.prompt.mode, &mut self.text, out)
        {
            self.field = None;
            if !why.is_empty() {
                self.plain = true;
                self.error = Some(why);
            }
            return true;
        }
        false
    }
    /// The field used where no Neovim can run; whether a key sent it.
    fn plain(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        pane: Option<(WindowId, &Tab)>,
        rows: usize,
        busy: bool,
    ) -> bool {
        let mut send = false;
        let state = draw.state;
        let hosts = &state.view.hosts;
        let tab = pane.map(|(_, tab)| tab);
        let env = hosts.environment_of(tab);
        let place = match tab {
            Some(Tab::Session(env, session)) => hosts.session(env, session).map(|(place, _)| place),
            Some(
                Tab::Draft { worktree, .. }
                | Tab::GitHub {
                    repository: worktree,
                    ..
                },
            ) => Some(tsumugi_core::tree::Place::at(env, worktree.clone())),
            None => {
                tsumugi_core::content::prompt_place(&state.view).map(std::borrow::Cow::into_owned)
            }
            _ => None,
        };
        let agent = tsumugi_core::content::agent_of(&state.view, tab);
        let field = egui::Id::unique(("prompt", pane));
        if let Some(word) = self.issue.take() {
            super::insert_issue(ui.ctx(), field, &mut self.text, &word);
        }
        if state.view.content.focus == Area::Prompt
            && state.view.content.windows.focused_window() == pane.map(|(id, _)| id)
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
            if let Some(place) = place {
                self.menu
                    .refresh(&self.text, &state.view, &place, agent, state.revision);
                self.menu.show(
                    ui,
                    &mut self.text,
                    field,
                    draw.theme,
                    state.view.config.settings.smooth_selection,
                );
            }
        }
        let response = ui.add_enabled(!busy, |ui: &mut Ui| {
            let output = TextEdit::multiline(&mut self.text)
                .id(field)
                .desired_rows(rows)
                .font(egui::FontId::monospace(13.))
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .hint_text("Message")
                .show(ui);
            if let Some(focus) = state.focus_for(Area::Prompt, pane.map(|(id, _)| id)) {
                let caret = output
                    .cursor_range
                    .map(|c| {
                        output
                            .galley
                            .pos_from_cursor(c.primary)
                            .translate(output.galley_pos.to_vec2())
                    })
                    .filter(|r| output.text_clip_rect.contains(r.center()))
                    .unwrap_or_else(|| {
                        egui::Rect::from_min_size(
                            output.response.rect.min + vec2(12., 10.),
                            vec2(3., 18.),
                        )
                    });
                focus.cursor(ui, caret);
            }
            output.response.response
        });
        crate::a11y::prompt(&response, !busy, None);
        track(ui, &response);
        if response.changed() && matches!(self.text.as_str(), "/" | "$") {
            draw.out.push(Msg::CommandsWanted);
        }
        if response.gained_focus() {
            super::focus_prompt(draw, pane);
        }
        send
    }
    /// The field written in, a Neovim where one runs; whether it is to be sent.
    fn write(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        pane: Option<(WindowId, &Tab)>,
        rows: usize,
        busy: bool,
    ) -> bool {
        let state = draw.state;
        let tab = pane.map(|(_, tab)| tab);
        let active = state.view.content.focus == Area::Prompt
            && state.view.content.windows.focused_window() == pane.map(|(id, _)| id);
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
                state.view.hosts.environment_of(tab),
                self.text.clone(),
                palette.clone(),
            );
            if let Some(field) = &self.field {
                if let Some(word) = self.issue.take() {
                    field.effect(&tsumugi_core::effect::Effect::InsertIssue(
                        tsumugi_core::attach::Input::Prompt,
                        word,
                    ));
                }
                for effect in &self.completion {
                    field.effect(effect);
                }
                for key in self.pending_keys.drain(..) {
                    field.effect(&key);
                }
            }
        }
        if let Some(field) = &mut self.field {
            field.check_mode = state
                .view
                .chrome
                .keymap
                .has_bindings(tsumugi_core::keymap::Context::PromptNormal);
        }
        if self.plain {
            self.pending_keys.clear();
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
        if self.receive_field(active, state, draw.out) {
            ui.ctx().request_repaint();
        }
        let room = ui.available_rect_before_wrap();
        let ink = if active && tab.is_some_and(|tab| super::answering(&state.view, tab)) {
            draw.theme.var("--wait")
        } else if active {
            draw.theme.var("--accent")
        } else {
            draw.theme.var("--text-3")
        };
        ui.painter().text(
            room.min,
            egui::Align2::LEFT_TOP,
            "›",
            egui::FontId::monospace(16.),
            ink,
        );
        let field_rect = room.with_min_x(room.left() + LEAD);
        ui.scope_builder(egui::UiBuilder::new().max_rect(field_rect), |ui| {
            if let Some(field) = &mut self.field {
                field.used = std::time::Instant::now();
                if field.show(ui, draw, rows, active, &palette).clicked() {
                    super::focus_prompt(draw, pane);
                }
            } else {
                send |= self.plain(ui, draw, pane, rows, busy);
            }
        });
        send
    }
    /// The line under the field: what attaches, where it goes and what sends
    /// it; whether it was pressed. `side` is whether a side chat can start,
    /// where one is offered.
    fn foot(
        &self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        tab: Option<&Tab>,
        target: &str,
        side: Option<bool>,
        can: bool,
    ) -> bool {
        let theme = draw.theme;
        let mut send = false;
        let row = vec2(ui.available_width(), 24.);
        let across = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(row, across, |ui| {
            ui.spacing_mut().item_spacing.x = 10.;
            self.plus(ui, draw);
            ui.spacing_mut().item_spacing.x = 4.;
            let (mark, _) = ui.allocate_exact_size(vec2(12., 12.), egui::Sense::hover());
            let ink = theme.var("--text-2");
            draw.pictures.icon(ui, Icon::ArrowRight, mark, ink);
            let small = |text: &str, ink| RichText::new(text).size(12.).color(ink);
            let name = egui::Label::new(small(target, ink)).selectable(false);
            ui.add(name.truncate());
            ui.spacing_mut().item_spacing.x = 10.;
            if let Some(line) = self.field.as_ref().and_then(super::nvim::Field::line) {
                let line = egui::Label::new(small(line, theme.var("--text-3")));
                ui.add(line.selectable(false).truncate());
            }
            let end = egui::Layout::right_to_left(egui::Align::Center);
            ui.with_layout(end, |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if tab.is_some_and(|tab| super::answering(&draw.state.view, tab)) {
                    let note = small("keys answer above", theme.var("--wait"));
                    ui.add(egui::Label::new(note).selectable(false));
                    return;
                }
                let keymap = &draw.state.view.chrome.keymap;
                let keys = keymap.keys_for(Context::Prompt, &Act::PromptSend);
                let hint = ui.scope(|ui| {
                    ui.set_opacity(if can { 1. } else { 0. });
                    ui.add(
                        egui::Label::new(small("send", theme.var("--text-3"))).selectable(false),
                    );
                    if let Some(keys) = keys {
                        theme::keycap(ui, &keys, theme);
                    }
                });
                let id = ui.scope_id().with("send");
                let r = ui.interact(hint.response.rect, id, egui::Sense::click());
                crate::a11y::button(&r, "Send");
                send = can && r.clicked();
                if let (Some(tab), Some(ready)) = (tab, side) {
                    ui.add_space(6.);
                    if parts::compact(ui, theme, "Side chat", ready).clicked() {
                        draw.out.push(Msg::SideChat(tab.clone(), None));
                    }
                }
            });
        });
        send
    }
    pub(super) fn check_queue_focus(&mut self, ctx: &egui::Context, state: &State, tab: &Tab) {
        if let Some(edit) = &self.queued_edit
            && (!ctx.memory(|m| m.has_focus(edit.field))
                || ctx.input(|i| {
                    i.pointer.any_pressed()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|p| !edit.rect.contains(p))
                }))
        {
            self.finish_queue(ctx, state, tab, true);
        }
    }

    pub(super) fn finish_queue(
        &mut self,
        ctx: &egui::Context,
        state: &State,
        tab: &Tab,
        save: bool,
    ) {
        let Some(QueuedEdit {
            item,
            field,
            text,
            changed,
            ..
        }) = self.queued_edit.take()
        else {
            return;
        };
        ctx.memory_mut(|m| m.surrender_focus(field));
        let Tab::Session(env, session) = tab else {
            return;
        };
        if !changed {
            return;
        }
        let session = session.clone();
        let tab = tab.clone();
        if save {
            state.ask_in(
                env,
                Ask::EditQueued {
                    session,
                    item,
                    text: text.clone(),
                },
                move |answer| edited(tab, text, answer),
            );
        } else {
            state.ask_in(env, Ask::ReleaseQueued { session, item }, |_| vec![]);
        }
    }

    fn queued_field(&mut self, ui: &mut Ui, state: &State, tab: &Tab, item: u64) {
        let Some(edit) = self.queued_edit.as_mut() else {
            return;
        };
        let field = edit.field;
        let r = ui.add(
            TextEdit::multiline(&mut edit.text)
                .id(field)
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                .font(egui::FontId::proportional(12.))
                .frame(egui::Frame::NONE),
        );
        edit.rect = r.rect;
        if r.changed()
            && !edit.changed
            && let Tab::Session(env, session) = tab
        {
            edit.changed = true;
            state.ask_in(
                env,
                Ask::HoldQueued {
                    session: session.clone(),
                    item,
                },
                |answer| failure(answer).map(Msg::Notice).into_iter().collect(),
            );
        }
        if let Some(save) = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(field.with("finish")))
        {
            self.finish_queue(ui.ctx(), state, tab, save);
        }
    }

    /// How tall the band of the queue is; as folded until it was drawn.
    pub fn band_height(&self) -> f32 {
        if self.band > 0. { self.band } else { BAND }
    }
    /// What waits for the session, on the card's top edge.
    pub fn queue(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, tab: &Tab, queue: QueueCard) {
        let theme = draw.theme;
        let ready = self.waiting.is_none()
            && self.submitted.is_none()
            && draw.state.connected_in(tab.environment())
            && !draw.state.view.prompt.is_sending()
            && !queue.sending;
        let (top, wide) = (ui.cursor().top(), ui.max_rect().x_range());
        let said = |text: &str, ink: &str| {
            let text = RichText::new(text).size(12.).color(theme.var(ink));
            egui::Label::new(text).selectable(false)
        };
        ui.spacing_mut().item_spacing = vec2(10., 0.);
        ui.add_space(4.);
        let end = egui::Layout::right_to_left(egui::Align::Center);
        let row = vec2(ui.available_width(), 28.);
        ui.allocate_ui_with_layout(row, end, |ui| {
            let send = if queue.sending {
                "Sending…"
            } else {
                "Send now"
            };
            if queue.send_now && parts::compact(ui, theme, send, ready).clicked() {
                draw.out.push(Msg::SendQueuedNow(tab.clone()));
            }
            let (rect, r) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
            let title = format!("Queued · {}", queue.queued.len());
            let open = self.queue_open;
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &title));
            let fold = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            let mark = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 6., rect.center().y),
                vec2(12., 12.),
            );
            draw.pictures.icon(ui, fold, mark, theme.var("--text-3"));
            let ink = theme.var("--text-2");
            let at = egui::pos2(rect.left() + 18., rect.center().y);
            let font = egui::FontId::proportional(12.);
            let left = egui::Align2::LEFT_CENTER;
            ui.painter().text(at, left, title, font, ink);
            if r.clicked() {
                self.queue_open = !open;
            }
        });
        if !self.queue_open
            || self
                .queued_edit
                .as_ref()
                .is_some_and(|e| !queue.take_ids.contains(&Some(e.item)))
        {
            self.finish_queue(ui.ctx(), draw.state, tab, true);
        }
        if self.queue_open {
            egui::ScrollArea::vertical()
                .id_salt("queued")
                .max_height(90.)
                .content_margin(crate::theme::compact_scroll_margin(ui.available_width()))
                .show_scroll(ui, theme, |ui| {
                    ui.spacing_mut().item_spacing.y = space::SM;
                    for (at, line) in queue.queued.iter().enumerate() {
                        let take = queue.take_ids.get(at).copied().flatten();
                        let item = queue.side_chats.get(at).copied().flatten();
                        let row = vec2(
                            ui.available_width(),
                            if item.is_some() || take.is_some() {
                                height::FACT + space::SM
                            } else {
                                height::FACT
                            },
                        );
                        ui.allocate_ui_with_layout(row, end, |ui| {
                            if let Some(id) = take {
                                let (icon, label) = (Icon::X, "Cancel queued message");
                                let (rect, button) =
                                    ui.allocate_exact_size(vec2(22., 22.), egui::Sense::click());
                                if ready && button.hovered() {
                                    ui.painter().rect_filled(rect, 4., theme.var("--select"));
                                }
                                let mark =
                                    egui::Rect::from_center_size(rect.center(), vec2(14., 14.));
                                draw.pictures.icon(
                                    ui,
                                    icon,
                                    mark,
                                    if ready {
                                        theme.var("--text-2")
                                    } else {
                                        theme.quiet
                                    },
                                );
                                crate::a11y::button(&button, label);
                                if ready && button.on_hover_text(label).clicked() {
                                    draw.out.push(Msg::TakeQueued(tab.clone(), id));
                                }
                            }
                            if let Some(item) = item
                                && parts::compact(ui, theme, "Side chat", ready).clicked()
                            {
                                draw.out.push(Msg::SideChat(tab.clone(), Some(item)));
                            }
                            let start = egui::Layout::left_to_right(egui::Align::Center);
                            ui.with_layout(start, |ui| {
                                if let Some(id) = take
                                    && self.queued_edit.as_ref().is_some_and(|e| e.item == id)
                                {
                                    self.queued_field(ui, draw.state, tab, id);
                                    return;
                                }
                                let short = line.split_whitespace().collect::<Vec<_>>().join(" ");
                                let label = said(&short, "--text").truncate();
                                if let Some(id) = take.filter(|_| ready) {
                                    let r = ui
                                        .add(label.sense(egui::Sense::click()))
                                        .on_hover_cursor(egui::CursorIcon::Text);
                                    if r.clicked() {
                                        self.finish_queue(ui.ctx(), draw.state, tab, true);
                                        let field = egui::Id::unique(("queued", tab, id));
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(egui::Id::unique("queue field"), field)
                                        });
                                        let pressed =
                                            r.interact_pointer_pos().unwrap_or(r.rect.min);
                                        let galley = ui.painter().layout_no_wrap(
                                            short.clone(),
                                            egui::FontId::proportional(12.),
                                            theme.var("--text"),
                                        );
                                        let at = galley.cursor_from_pos(pressed - r.rect.min);
                                        let at = CCursor::new(unshortened(line, at.index.0));
                                        let mut caret = egui::text_edit::TextEditState::default();
                                        caret.cursor.set_char_range(Some(CCursorRange::one(at)));
                                        caret.store(ui.ctx(), field);
                                        ui.ctx().memory_mut(|m| m.request_focus(field));
                                        self.queued_edit = Some(QueuedEdit {
                                            field,
                                            item: id,
                                            text: line.clone(),
                                            changed: false,
                                            rect: r.rect,
                                        });
                                        ui.ctx().request_repaint();
                                    }
                                } else {
                                    ui.add(label);
                                }
                            });
                        });
                    }
                });
            ui.add_space(4.);
            ui.add(said(&queue.note, "--text-3").wrap());
            ui.add_space(4.);
        }
        if let Some(why) = &queue.failed {
            ui.add(said(why, "--fail").wrap());
            ui.add_space(4.);
        }
        ui.add_space(4.);
        let bottom = ui.cursor().top();
        let edge = (1., theme.var("--divider"));
        ui.painter().hline(wide.expand(12.), bottom, edge);
        let tall = bottom + 1. - top;
        if (tall - self.band_height()).abs() > 0.5 {
            ui.ctx().request_repaint();
        }
        self.band = tall;
    }
    /// What a session is to start with. The core names it and starts it.
    fn draft(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        pane: Option<(WindowId, &Tab)>,
        rows: usize,
    ) {
        let state = draw.state;
        let tab = pane.map(|(_, tab)| tab);
        let busy = self.drop_busy(&state.view, tab);
        self.attachments(ui, draw, tab, busy);
        let mut send = self.write(ui, draw, pane, rows, busy);
        let can =
            !busy && !self.empty() && tab.is_none_or(|tab| state.connected_in(tab.environment()));
        let target = if busy { "Starting…" } else { "new session" };
        send |= self.foot(ui, draw, tab, target, None, can);
        if can && send {
            if let Some(tab) = tab {
                draw.out
                    .push(Msg::PromptTaken(Box::new(prompt::send::Taken {
                        tab: Some(tab.clone()),
                        agent: tsumugi_core::content::agent_of(&state.view, Some(tab)),
                        ..self.taken()
                    })));
            } else {
                draw.out.push(Msg::PromptSend);
            }
        }
    }
    /// What the session of `tab` waits to be answered, over the bottom of
    /// `above`, and how high it stands there.
    pub fn asks(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
        above: egui::Rect,
    ) -> f32 {
        let Tab::Session(env, session) = tab else {
            return 0.;
        };
        let state = draw.state;
        let hosts = &state.view.hosts;
        let Some((_, s)) = hosts.session(env, session) else {
            return 0.;
        };
        let ready = self.waiting.is_none() && self.submitted.is_none() && state.connected_in(env);
        let pending = question::pending(hosts.whole(env), session)
            .map(|q| (session.clone(), s.agent, q.clone(), None))
            .or_else(|| {
                tsumugi_core::held::asked_by(hosts.work(env), session)
                    .min_by_key(|h| h.paused)
                    .map(|h| {
                        let about = tsumugi_core::held::about(h, tsumugi_model::time::now_ms());
                        (
                            h.id.clone(),
                            h.agent,
                            h.question.clone(),
                            Some((about, h.paused, h.no_configured_fallbacks)),
                        )
                    })
            });
        if let Some((target, agent, read, held)) = pending {
            if !self
                .card
                .as_ref()
                .is_some_and(|c| c.session == target && c.read == read)
            {
                let folded = held.as_ref().is_some_and(|(_, paused, _)| *paused);
                self.card = Some(Card {
                    session: target.clone(),
                    read: read.clone(),
                    draft: question::Draft::new(&read),
                    secrets: vec![String::new(); read.secrets.len()],
                    held,
                    folded,
                    sent: false,
                    refusal: None,
                    submit_requested: false,
                    pressed: false,
                });
            } else if let Some(card) = &mut self.card {
                card.held = held;
            }
            let sending_reply = matches!(self.waiting, Some((Action::Reply(..), _)));
            let Some(card) = &mut self.card else {
                return 0.;
            };
            let keys = state.view.content.focus != Area::Prompt
                && (card.pressed || state.view.content.conversation(tab));
            // Over the console, whose size stays what its program drew for.
            let shown = egui::Area::new(ui.scope_id().with(("asks", id)))
                .order(egui::Order::Middle)
                .constrain(false)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(above.left_bottom() + vec2(14., -4.))
                .show(ui.ctx(), |ui| {
                    ui.set_width((above.width() - 28.).max(1.));
                    let most = (above.height() * 0.6).max(120.);
                    card.show(ui, draw, agent, ready, sending_reply, (most, keys))
                });
            if let Some(at) = ui.input(|i| {
                i.pointer
                    .primary_pressed()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            }) {
                card.pressed = shown.response.rect.contains(at)
                    && ui.ctx().layer_id_at(at) == Some(shown.response.layer_id);
                if card.pressed {
                    draw.out.push(Msg::WindowFocus(id));
                    draw.out.push(Msg::Focus(Area::Console));
                }
            }
            if let Some(ask) = shown.inner {
                self.ask(ui, state, env, Action::Reply(target, read.wait), ask);
            }
            shown.response.rect.height() + 4.
        } else {
            if let Some(card) = self.card.take() {
                for i in 0..card.secrets.len() {
                    parts::forget(ui.ctx(), secret_field_id(&card.session, card.read.wait, i));
                }
            }
            0.
        }
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        pane: Option<(WindowId, &Tab)>,
        rows: usize,
    ) {
        let Some((_, tab)) = pane else {
            return self.draft(ui, draw, pane, rows);
        };
        if let Tab::GitHub { number, .. } = tab {
            let busy = draw.state.view.prompt.is_sending() && !self.sending;
            let mut send = self.write(ui, draw, pane, rows, busy);
            let can = !busy && !self.empty() && draw.state.connected_in(tab.environment());
            send |= self.foot(ui, draw, Some(tab), &format!("GitHub #{number}"), None, can);
            if can && send {
                draw.out
                    .push(Msg::PromptTaken(Box::new(prompt::send::Taken {
                        tab: Some(tab.clone()),
                        text: self.text.clone(),
                        images: Vec::new(),
                        agent: tsumugi_core::content::agent_of(&draw.state.view, Some(tab)),
                        shell: false,
                        image_missing: false,
                        typing: vec![],
                    })));
            }
            return;
        }
        if matches!(tab, Tab::Draft { .. }) {
            return self.draft(ui, draw, pane, rows);
        }
        let Tab::Session(env, session) = tab else {
            return;
        };
        let state = draw.state;
        let hosts = &state.view.hosts;
        let Some((_, s)) = hosts.session(env, session) else {
            return;
        };
        if let Some(rx) = self.submitted.take() {
            match rx.try_recv() {
                Ok(taken) => self.consume_side(taken),
                Err(mpsc::TryRecvError::Empty) => self.submitted = Some(rx),
                Err(_) => {}
            }
        }
        if let Some(rx) = &self.side
            && let Ok(taken) = rx.try_recv()
        {
            self.consume_side(taken);
            self.side = None;
        }
        self.receive(ui.ctx());
        if let Some(error) = &self.error {
            parts::failed(ui, draw.theme, error);
        }
        let ready = self.waiting.is_none() && self.submitted.is_none() && state.connected_in(env);
        let busy = self.drop_busy(&state.view, Some(tab));
        self.attachments(ui, draw, Some(tab), busy);
        let mut send = self.write(ui, draw, pane, rows, busy);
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
        let side = prompt::queue::offers_side_chat(hosts, tab)
            .then(|| can && !prompt::queue::side_chat_busy(&state.view.prompt, tab));
        send |= self.foot(ui, draw, Some(tab), &s.name, side, can);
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
    fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        agent: tsumugi_model::Agent,
        ready: bool,
        sending: bool,
        (most, keys): (f32, bool),
    ) -> Option<Ask> {
        let theme = draw.theme;
        let shadow = egui::Shadow {
            offset: [0, -6],
            blur: 30,
            spread: 0,
            color: theme.var("--shadow"),
        };
        let (bar, head, open_label, sent_label, leave_hint) = match &self.held {
            None => (
                "The session asks a question".to_string(),
                "The session asks".to_string(),
                "Answer here",
                "Sent. Waiting for the session…",
                "Leave it to the session's own screen",
            ),
            Some((about, paused, _)) => (
                if *paused {
                    format!("A start waits for usage: {about}")
                } else {
                    format!("A start waits for your choice: {about}")
                },
                about.clone(),
                if *paused {
                    "Start it now"
                } else {
                    "Choose here"
                },
                "Sent.",
                "Leave it held",
            ),
        };

        if self.folded {
            let frame = egui::Frame::new()
                .fill(theme.var("--raised"))
                .stroke((1., theme.var("--wait")))
                .corner_radius(CornerRadius::same(10))
                .shadow(shadow)
                .inner_margin(egui::Margin::symmetric(12, 6));
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (slot, _) = ui.allocate_exact_size(vec2(15., 15.), egui::Sense::hover());
                    draw.pictures
                        .icon(ui, Icon::MessageQuestion, slot, theme.var("--wait"));
                    ui.add(egui::Label::new(RichText::new(&bar).size(13.)).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if parts::button(ui, theme, parts::Weight::Primary, open_label, true) {
                            self.folded = false;
                        }
                    });
                });
            });
            return None;
        }

        let secrets = !self.read.secrets.is_empty();
        let busy = sending || self.sent;
        let mut ask = None;

        let frame = egui::Frame::new()
            .fill(theme.var("--raised"))
            .stroke((1., theme.var("--wait")))
            .corner_radius(CornerRadius::same(10))
            .shadow(shadow)
            .inner_margin(egui::Margin::symmetric(16, 8));
        frame.show(ui, |ui| {
            // Card header + key hints
            ui.horizontal(|ui| {
                let (slot, _) = ui.allocate_exact_size(vec2(15., 15.), egui::Sense::hover());
                draw.pictures
                    .icon(ui, Icon::MessageQuestion, slot, theme.var("--wait"));
                ui.label(
                    RichText::new(&head)
                        .font(theme::bold(12.))
                        .color(theme.var("--wait")),
                );
                if keys {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        theme::hint(ui, "Enter", "answer", theme);
                        if !secrets {
                            theme::hint(ui, "1-9", "pick", theme);
                        }
                    });
                }
            });
            ui.add_space(4.);

            let read = &self.read;
            let mut enter_submit = std::mem::take(&mut self.submit_requested);
            // The list gives way, so that the buttons under it stay in sight.
            let list = egui::ScrollArea::vertical()
                .id_salt("question-list")
                .max_height((most - 92.).max(40.));
            list.content_margin(crate::theme::compact_scroll_margin(ui.available_width()))
                .show_scroll(ui, theme, |ui| {
                    ui.spacing_mut().item_spacing.y = space::BASE;
                    const PAD: f32 = space::BASE + space::XS;
                    for (at, q) in read.questions.iter().enumerate() {
                        if !q.header.is_empty() {
                            ui.label(
                                RichText::new(q.header.to_uppercase())
                                    .size(11.)
                                    .color(theme.var("--text-3")),
                            );
                        }
                        if !q.text.is_empty() {
                            ui.add(egui::Label::new(RichText::new(&q.text).size(13.)).wrap());
                        }
                        if secrets {
                            if !self.sent {
                                for (i, (name, value)) in
                                    read.secrets.iter().zip(&mut self.secrets).enumerate()
                                {
                                    ui.label(
                                        RichText::new(name).size(11.5).color(theme.var("--text-2")),
                                    );
                                    let id = secret_field_id(&self.session, read.wait, i);
                                    let r = ui.add_enabled(
                                        !busy,
                                        TextEdit::singleline(value)
                                            .id(id)
                                            .frame(parts::boxed(theme).fill(theme.var("--ground")))
                                            .password(true)
                                            .desired_width(f32::INFINITY)
                                            .hint_text(name.clone()),
                                    );
                                    crate::a11y::field(&r, name);
                                    track(ui, &r);
                                    if r.has_focus() && ui.input(|inp| inp.key_pressed(Key::Enter))
                                    {
                                        enter_submit = true;
                                    }
                                }
                            }
                        } else {
                            for (i, opt) in q.options.iter().enumerate() {
                                let Ok(n) = u8::try_from(i + 1) else { continue };
                                let picked = self
                                    .draft
                                    .choices
                                    .get(at)
                                    .is_some_and(|c| c.picked.contains(&n));
                                let r = ui
                                    .add_enabled_ui(!busy, |ui| {
                                        let width = ui.available_width();
                                        let ink = theme.var("--text");
                                        let muted = theme.var("--text-2");
                                        let label = ui.painter().layout(
                                            opt.label.clone(),
                                            egui::FontId::proportional(13.),
                                            ink,
                                            (width - 62.).max(1.),
                                        );
                                        let note = (!opt.about.is_empty()).then(|| {
                                            ui.painter().layout(
                                                opt.about.clone(),
                                                egui::FontId::proportional(12.),
                                                muted,
                                                (width - 62.).max(1.),
                                            )
                                        });
                                        let height = label.size().y
                                            + note.as_ref().map_or(0., |g| g.size().y + space::SM)
                                            + 2. * PAD;
                                        let (rect, r) = ui.allocate_exact_size(
                                            vec2(width, height),
                                            egui::Sense::click(),
                                        );
                                        let painter = ui.painter();
                                        if picked || r.hovered() || r.has_focus() {
                                            painter.rect_filled(
                                                rect,
                                                radius::MD,
                                                theme.var(if picked {
                                                    "--wait-tint"
                                                } else {
                                                    "--select"
                                                }),
                                            );
                                        }
                                        let mark = egui::Rect::from_min_size(
                                            rect.min + vec2(8., PAD + space::SM),
                                            vec2(12., 12.),
                                        );
                                        let radius = if q.multiple { 2 } else { 6 };
                                        painter.rect_stroke(
                                            mark,
                                            radius,
                                            (1., theme.var("--wait")),
                                            egui::StrokeKind::Inside,
                                        );
                                        if picked {
                                            painter.rect_filled(
                                                mark.shrink(3.),
                                                radius,
                                                theme.var("--wait"),
                                            );
                                        }
                                        painter.text(
                                            rect.min + vec2(28., PAD),
                                            egui::Align2::LEFT_TOP,
                                            n,
                                            egui::FontId::monospace(12.),
                                            theme.var("--text-3"),
                                        );
                                        let at = rect.min + vec2(54., PAD);
                                        if let Some(note) = note {
                                            painter.galley(
                                                at + vec2(0., label.size().y + space::SM),
                                                note,
                                                muted,
                                            );
                                        }
                                        painter.galley(at, label, ink);
                                        r
                                    })
                                    .inner;
                                crate::a11y::toggle(&r, picked, &opt.label);
                                if r.clicked() {
                                    self.draft.pick(read, at, n);
                                }
                            }
                            if q.allows_own {
                                let mut own = self
                                    .draft
                                    .choices
                                    .get(at)
                                    .map(|c| c.own.clone())
                                    .unwrap_or_default();
                                let r = ui.add_enabled(
                                    !busy,
                                    TextEdit::singleline(&mut own)
                                        .frame(parts::boxed(theme).fill(theme.var("--ground")))
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Or write your own answer…"),
                                );
                                crate::a11y::field(&r, "Your own answer");
                                track(ui, &r);
                                if r.changed() {
                                    self.draft.write(read, at, &own);
                                }
                                if r.has_focus() && ui.input(|inp| inp.key_pressed(Key::Enter)) {
                                    enter_submit = true;
                                }
                            }
                        }
                    }
                });

            if let Some(why) = &self.refusal {
                parts::failed(ui, theme, why);
            }
            if self.sent {
                ui.colored_label(theme.var("--text-2"), sent_label);
            }

            ui.horizontal(|ui| {
                if secrets {
                    let can_save = ready
                        && !busy
                        && !self.secrets.is_empty()
                        && self.secrets.iter().all(|v| !v.is_empty());
                    let label = if sending {
                        "Answering…"
                    } else {
                        "Save and run"
                    };
                    if (parts::button(ui, theme, parts::Weight::Primary, label, can_save)
                        || (enter_submit && can_save))
                        && let Ok(a) = tsumugi_core::project_secrets::answer(
                            &self.session,
                            read.wait,
                            &read.secrets,
                            &self.secrets,
                        )
                    {
                        ask = Some(a);
                    }
                    if parts::button(ui, theme, parts::Weight::Danger, "Deny", ready && !busy) {
                        ask = deny_ask(&self.session, agent, read);
                    }
                } else {
                    let can_answer = ready && !busy && self.draft.ready(read);
                    let label = if sending { "Answering…" } else { "Answer" };
                    if (parts::button(ui, theme, parts::Weight::Primary, label, can_answer)
                        || (enter_submit && can_answer))
                        && let Ok(replies) = self.draft.replies(read)
                    {
                        ask = Some(Ask::AnswerQuestions {
                            session: self.session.clone(),
                            agent,
                            wait: read.wait,
                            replies,
                        });
                    }
                }
                let leave = parts::compact(ui, theme, "Leave it", !busy);
                crate::a11y::button(&leave, leave_hint);
                if leave.on_hover_text(leave_hint).clicked() {
                    for i in 0..self.secrets.len() {
                        parts::forget(ui.ctx(), secret_field_id(&self.session, read.wait, i));
                    }
                    self.secrets = vec![String::new(); read.secrets.len()];
                    self.folded = true;
                }
                if self.held.as_ref().is_some_and(|(.., none)| *none) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        crate::issues::fallbacks_link(ui, draw);
                    });
                }
            });
        });
        ask
    }
}

#[cfg(test)]
pub(super) fn test_deny_ask(
    session: &str,
    agent: tsumugi_model::Agent,
    read: &QuestionRead,
) -> Option<Ask> {
    deny_ask(session, agent, read)
}
