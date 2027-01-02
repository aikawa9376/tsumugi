pub mod attachments;
mod complete;
pub mod document;
pub mod draft;
pub(crate) mod home;
pub mod inline;
mod keep;
mod nvim;
mod prompt;
mod rows;
#[cfg(test)]
mod tests;
mod thumb;
pub mod tiles;
mod view;
use crate::theme::ScrollExt;
use crate::{client::State, sidebar::Draw, tokens::space};
use eframe::egui::{self, Key, Modifiers};
use std::collections::BTreeSet;
use std::collections::HashMap;
use tsumugi_core::{
    content::{self, Tab, WindowId},
    effect::Effect,
    msg::Msg,
    state::ViewState,
};
use tsumugi_model::EnvironmentId;
use tsumugi_window_shared::{bot_picture, unsettled};
pub(crate) use view::{bytes, chips};

pub type Recall = (Tab, bool, Vec<String>);

/// Whether keys go to the prompt's Neovim through the core.
pub fn types(state: &State) -> bool {
    let view = &state.view;
    !view.floating.focused
        && view.content.focus == content::Area::Prompt
        && !view.tree.filtering
        && !view.sidebar.filtering
        && view.overlays.rename.is_none()
        && state
            .editors
            .existing(view.content.active())
            .is_some_and(|e| e.field.is_some())
}
/// The user's input while the prompt's Neovim has the keys.
pub fn input(state: &State, event: &egui::Event, out: &mut Vec<Msg>, pairs: &mut bool) -> bool {
    let paired = std::mem::take(pairs);
    if state.view.floating.focused
        && let Some(tab) = tsumugi_core::floating::shown(&state.view)
    {
        *pairs = paired;
        return crate::terminal::floating_input(state, &tab, event, out, pairs);
    }
    if !types(state) {
        return false;
    }
    if matches!(state.view.content.active(), Some(Tab::GitHub { .. }))
        && leave(state.view.content.focus, event)
    {
        return false;
    }
    if crate::terminal::key(event, out, pairs, paired) {
        return true;
    }
    let compose = |text: &str, clause: Option<std::ops::Range<usize>>| {
        if let Some(mut editor) = state.editors.existing(state.view.content.active())
            && let Some(field) = &mut editor.field
        {
            text.clone_into(&mut field.preedit);
            field.preedit_cursor = clause.and_then(|r| crate::terminal::preedit_bytes(text, r));
        }
    };
    match event {
        egui::Event::Ime(egui::ImeEvent::Preedit {
            text,
            active_range_chars,
        }) => compose(text, active_range_chars.clone()),
        egui::Event::Paste(text)
        | egui::Event::Text(text)
        | egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
            compose("", None);
            if !text.is_empty() {
                out.push(Msg::Text {
                    text: text.clone(),
                    pasted: matches!(event, egui::Event::Paste(_)),
                });
            }
        }
        _ => return false,
    }
    true
}
pub fn leave(area: content::Area, event: &egui::Event) -> bool {
    area == content::Area::Prompt
        && matches!(
            event,
            egui::Event::Key {
                key: Key::Escape,
                pressed: true,
                ..
            }
        )
}
pub fn holds(area: content::Area, editing: bool) -> bool {
    editing || area == content::Area::Prompt
}
pub fn queue_input(ctx: &egui::Context, events: &mut Vec<egui::Event>) -> bool {
    let Some(id) = ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::unique("queue field"))) else {
        return false;
    };
    if !ctx.memory(|m| m.has_focus(id)) {
        return false;
    }
    events.retain(|event| {
        if let egui::Event::Key {
            key: key @ (Key::Escape | Key::Enter),
            pressed: true,
            modifiers,
            ..
        } = event
            && !modifiers.shift
        {
            ctx.data_mut(|d| d.insert_temp(id.with("finish"), *key == Key::Enter));
            return false;
        }
        true
    });
    true
}

fn focus_key() -> egui::Id {
    egui::Id::unique("conversation editor")
}
pub fn editing(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<egui::Id>(focus_key()))
        .is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
}

fn motion(key: Key, m: Modifiers) -> bool {
    m == Modifiers::NONE && matches!(key, Key::J | Key::K)
}
#[derive(Default)]
pub struct Pane {
    views: HashMap<(WindowId, Tab), view::View>,
    emoji: crate::emoji::Emoji,
}
impl crate::pane_router::Pane for Pane {
    fn input(&mut self, state: &State, tab: &Tab, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        let content = &state.view.content;
        if !content.conversation(tab) {
            return false;
        }
        let Some(id) = content.windows.focused_window() else {
            return false;
        };
        let Some(view) = self.views.get_mut(&(id, tab.clone())) else {
            return false;
        };
        let Some(read) = content::conversation_read(&state.view.hosts, tab) else {
            return false;
        };
        if view.thread != read.id || read.messages.is_empty() {
            return false;
        }
        view.input(event, read, tab, out)
    }
    fn editing(&self, ctx: &egui::Context) -> bool {
        editing(ctx)
    }
    fn retain(&mut self, env: &EnvironmentId, sessions: &BTreeSet<String>, _: &BTreeSet<u128>) {
        let keep = |tab: &Tab| !matches!(tab,Tab::Session(e,id) if e==env&&!sessions.contains(id));

        self.views.retain(|(_, tab), _| keep(tab));
    }
    fn show(&mut self, ui: &mut egui::Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool {
        if let Tab::BotHome {
            environment,
            project,
            bot,
        } = tab
        {
            home::show(ui, draw, environment, project, bot);
            return true;
        }
        if matches!(tab, Tab::Draft { .. }) {
            let body = prompt(ui, id, tab, draw);
            draft::show(ui, draw, tab, body);
            return true;
        }
        let client = draw.state;
        let state = &client.view;
        if !state.content.conversation(tab) {
            return false;
        }
        let rect = ui.available_rect_before_wrap();
        let body = prompt(ui, id, tab, draw);
        if !body.is_positive() {
            return true;
        }
        if let Some(focus) = client.focus_for(content::Area::Console, Some(id)) {
            focus.conversation(body);
        }
        let mut history = ui.new_child(egui::UiBuilder::new().id_salt("history").max_rect(body));
        history.shrink_clip_rect(body);
        let ui = &mut history;
        let read = content::conversation_read(&state.hosts, tab);
        // Its heading, over the whole width of the pane.
        let strip = rect.with_max_y(rect.top() + 38.);
        ui.painter()
            .with_clip_rect(rect)
            .rect_filled(strip, 0, draw.theme.var("--ground"));
        let row = strip.shrink2(egui::vec2(16., 0.));
        ui.advance_cursor_after_rect(strip);
        let across = egui::Layout::left_to_right(egui::Align::Center);
        let mut heading = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(across));
        {
            let ui = &mut heading;
            ui.spacing_mut().item_spacing.x = 12.;
            let said = |text: &str, ink| {
                egui::RichText::new(text)
                    .size(12.)
                    .color(draw.theme.var(ink))
            };
            ui.label(said("Conversation", "--text"));
            let env = tab.environment();
            if let Some(bot) = bot_picture::of_tab(state.hosts.work(env), tab) {
                let (slot, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(18.), egui::Sense::hover());
                let portrait = crate::pictures::Portrait::new(env, bot);
                draw.pictures
                    .portrait(ui, draw.state, &portrait, draw.theme, slot);
                ui.label(said(&bot.name, "--text-3"));
            } else {
                ui.label(said("You and the assistant", "--text-3"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let answering = matches!(tab, Tab::Session(env, id)
                    if state.hosts.session(env, id).is_some_and(|(_, s)| s.state.takes_every_key()));
                let label = if answering {
                    "Answer in console"
                } else {
                    "Console"
                };
                if crate::forms::parts::compact(ui,draw.theme,label,true).clicked() {
                    draw.out.push(Msg::SessionConversation {
                        tab: tab.clone(),
                        shown: false,
                    })
                }
            });
        }
        let Some(read) = read else {
            ui.weak("Waiting for messages");
            return true;
        };
        let view = self.views.entry((id, tab.clone())).or_default();
        if view.thread != read.id {
            *view = view::View::new(&read.id)
        }
        view.show(ui, draw, id, tab, read, &mut self.emoji);
        true
    }
}
#[derive(Default)]
pub struct Editors {
    form_issue: std::cell::RefCell<Option<(tsumugi_core::attach::Input, String)>>,
    last_key: Option<std::time::Instant>,
    focused: Option<(Option<WindowId>, Option<Tab>)>,
    tabs: std::cell::RefCell<HashMap<Tab, prompt::Editor>>,
    next: std::cell::RefCell<prompt::Editor>,
}
impl Editors {
    pub fn form_issue(
        &self,
        input: tsumugi_core::attach::Input,
        field: &egui::Response,
        text: &mut String,
    ) -> bool {
        let Some((_, word)) = self
            .form_issue
            .borrow_mut()
            .take_if(|(target, _)| *target == input)
        else {
            return false;
        };
        insert_issue(&field.ctx, field.id, text, &word);
        true
    }
    pub(crate) fn key_pressed(&mut self, view: &mut ViewState) {
        let now = std::time::Instant::now();
        if let Some(last) = self.last_key.replace(now) {
            view.console.expire_escape(now.duration_since(last));
        }
    }

    pub(crate) fn focus_changed(&mut self, view: &mut ViewState) {
        let content = &view.content;
        let focused = (content.focus == content::Area::Prompt && !view.floating.focused)
            .then(|| (content.windows.focused_window(), content.active()));
        if self.focused.as_ref().map(|(id, tab)| (*id, tab.as_ref())) == focused {
            return;
        }
        if let Some((_, tab)) = self.focused.take() {
            self.stop(tab.as_ref());
            view.prompt.mode = ("normal", "NORMAL");
        }
        self.focused = focused.map(|(id, tab)| (id, tab.cloned()));
    }

    fn stop(&self, tab: Option<&Tab>) {
        if let Some(mut editor) = self.existing(tab) {
            editor.pending_keys.clear();
            editor.start_writing = false;
            if let Some(field) = &editor.field {
                field.stop_writing();
            }
        }
    }

    fn editor(&self, tab: Option<&Tab>) -> std::cell::RefMut<'_, prompt::Editor> {
        match tab {
            None => self.next.borrow_mut(),
            Some(tab) => std::cell::RefMut::map(self.tabs.borrow_mut(), |all| {
                all.entry(tab.clone()).or_default()
            }),
        }
    }

    pub fn prompt_busy(&self, tab: Option<&Tab>) -> bool {
        self.existing(tab).is_some_and(|editor| {
            editor.start_writing
                || !editor.pending_keys.is_empty()
                || editor.field.as_ref().is_some_and(nvim::Field::busy)
        })
    }

    fn existing(&self, tab: Option<&Tab>) -> Option<std::cell::RefMut<'_, prompt::Editor>> {
        match tab {
            None => Some(self.next.borrow_mut()),
            Some(tab) => {
                std::cell::RefMut::filter_map(self.tabs.borrow_mut(), |all| all.get_mut(tab)).ok()
            }
        }
    }

    fn github_text(&self, tab: &Tab, text: &str) {
        let mut editors = self.tabs.borrow_mut();
        let editor = editors.entry(tab.clone()).or_default();
        if editor.text != text {
            text.clone_into(&mut editor.text);
            if let Some(field) = &editor.field {
                field.replace(text);
            }
        }
    }

    fn github_sent(&self, tab: &Tab, sent: &str) {
        if let Some(editor) = self.tabs.borrow_mut().get_mut(tab)
            && editor.text == sent
        {
            editor.text.clear();
            if let Some(field) = &editor.field {
                field.consume(sent.to_owned());
            }
        }
    }

    fn start(&self, tab: Option<&Tab>) {
        self.editor(tab).start_writing = true;
    }
    /// Puts `text` after what is written for `tab`.
    pub fn add(&self, tab: &Tab, text: &str) {
        let mut editors = self.tabs.borrow_mut();
        let editor = editors.entry(tab.clone()).or_default();
        if !editor.text.is_empty() {
            editor.text.push('\n');
        }
        // Kept here too, for the Neovim may be let go before it tells of it.
        editor.text.push_str(text);
        if let Some(field) = &editor.field {
            field.append(text.lines().map(Into::into).collect());
        }
    }
    pub fn append_queued(&self, tab: &Tab, text: &str) {
        let mut editor = self.editor(Some(tab));
        if !text.is_empty() {
            let suffix = tsumugi_core::prompt::queue::edit_suffix(&editor.text, text);
            editor.text.push_str(&suffix);
            if let Some(field) = &editor.field {
                field.append(
                    suffix
                        .strip_prefix('\n')
                        .unwrap_or(&suffix)
                        .split('\n')
                        .map(Into::into)
                        .collect(),
                );
            }
        }
    }
    pub fn empty(&self, tab: &Tab) -> bool {
        self.tabs
            .borrow()
            .get(tab)
            .is_some_and(prompt::Editor::empty)
    }
    /// Carries out what the core has for the prompt shown.
    pub fn effect(&self, view: &ViewState, effect: &tsumugi_core::effect::Effect) -> bool {
        if let Effect::InsertIssue(input, word) = effect {
            if *input == tsumugi_core::attach::Input::Prompt {
                let mut editor = self.editor(view.content.active());
                if let Some(field) = &editor.field {
                    return field.effect(effect);
                }
                editor.issue = Some(word.clone());
            } else {
                self.form_issue.replace(Some((*input, word.clone())));
            }
            return true;
        }
        if let Effect::PromptShow(tab) = effect {
            if let Some(draft @ Tab::Draft { .. }) = tab
                && view.prompt.still_taking(None)
            {
                self.tabs
                    .borrow_mut()
                    .insert(draft.clone(), self.next.take());
            }
            // Each tab keeps its own buffer, cursor and attachments.
            if let Some(mut editor) = self.existing(tab.as_ref()) {
                editor.reset_recall();
            }
            return true;
        }
        if matches!(
            effect,
            Effect::PromptRoot(_)
                | Effect::PromptCommands(_)
                | Effect::PromptOffer(_)
                | Effect::PromptIssues(_)
        ) {
            let tab = view.content.active();
            if matches!(tab, None | Some(Tab::Session(..) | Tab::Draft { .. })) {
                let mut editor = self.editor(tab);
                editor
                    .completion
                    .retain(|old| std::mem::discriminant(old) != std::mem::discriminant(effect));
                editor.completion.push(effect.clone());
                if let Some(field) = &editor.field {
                    field.effect(effect);
                }
            }
            return true;
        }
        if matches!(effect, Effect::StartWriting) {
            self.start(view.content.active());
            return true;
        }
        if matches!(effect, Effect::PromptKey(_)) {
            let mut editor = self.editor(view.content.active());
            if let Some(field) = &editor.field {
                return field.effect(effect);
            }
            editor.pending_keys.push(effect.clone());
            return true;
        }
        let Some(mut editor) = self.existing(view.content.active()) else {
            return false;
        };
        if matches!(effect, tsumugi_core::effect::Effect::TakePrompt) {
            editor.sending = true;
            return true;
        }
        editor.field.as_ref().is_some_and(|f| f.effect(effect))
    }
    /// The draft of `tab` became a session: what was written went.
    pub fn started(&mut self, tab: &Tab) {
        self.tabs.get_mut().remove(tab);
    }
    pub fn retain(&mut self, env: &EnvironmentId, sessions: &BTreeSet<String>) {
        self.tabs
            .get_mut()
            .retain(|tab, _| !matches!(tab,Tab::Session(e,id) if e==env&&!sessions.contains(id)));
    }
}

fn focus_prompt(draw: &mut Draw<'_>, pane: Option<(WindowId, &Tab)>) {
    if let Some((id, _)) = pane {
        draw.out.push(Msg::WindowFocus(id));
    }
    draw.out.push(Msg::Focus(content::Area::Prompt));
}

fn drop_target(ui: &egui::Ui, pane: egui::Rect, busy: bool) -> bool {
    !busy && ui.rect_contains_pointer(pane)
}

pub fn prompt(ui: &mut egui::Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> egui::Rect {
    dock(ui, Some((id, tab)), draw)
}

pub(crate) fn scratch_prompt(ui: &mut egui::Ui, draw: &mut Draw<'_>) -> egui::Rect {
    dock(ui, None, draw)
}

fn dock(ui: &mut egui::Ui, pane: Option<(WindowId, &Tab)>, draw: &mut Draw<'_>) -> egui::Rect {
    let rect = ui.available_rect_before_wrap();
    let tab = pane.map(|(_, tab)| tab);
    if !content::shows_prompt(tab) {
        return rect;
    }
    let client = draw.state;
    let state = &client.view;
    let env = state.hosts.environment_of(tab);
    for (target, back, sent) in client.recalls.take() {
        client.editors.editor(Some(&target)).recall(back, sent);
    }
    let mut editor = client.editors.editor(tab);
    let settings = state.hosts.settings(env, &state.config.settings);
    let inner = rect.shrink2(egui::vec2(space::LG, 0.));
    let width = (inner.width() - prompt::LEAD).max(1.);
    let lines = editor
        .field
        .as_ref()
        .map(nvim::Field::rows)
        .unwrap_or_else(|| {
            let galley = ui.painter().layout(
                editor.text.clone(),
                egui::FontId::monospace(13.),
                draw.theme.var("--text"),
                width,
            );
            galley.rows.len()
        });
    let cell = editor.field.as_ref().map_or(17., |f| f.cell);
    let rows = prompt::rows(lines, settings.prompt_min_rows, settings.prompt_max_rows);
    let queue = tab.and_then(|tab| {
        tsumugi_core::prompt::queue::card(&state.hosts, &draw.state.readings, &state.prompt, tab)
    });
    let band = queue.as_ref().map_or(0., |_| editor.band_height());
    let extra = editor.extra();
    // What is written keeps its room, however much waits before it.
    let h = (rows as f32 * cell + 48. + extra).min(rect.height() * 0.65) + band;
    let mut foot = rect;
    foot.min.y = foot.max.y - h;
    if !foot.is_positive() {
        return rect;
    }
    client.focus_frame.dock(state, pane.map(|(id, _)| id), foot);
    let mut bottom = ui.new_child(egui::UiBuilder::new().id_salt("compose").max_rect(foot));
    bottom.shrink_clip_rect(foot);
    if state.content.focus == content::Area::Console
        && state.content.windows.focused_window() == pane.map(|(id, _)| id)
    {
        bottom.set_opacity(0.45);
    }
    let painter = bottom.painter();
    painter.rect_filled(foot, 0, draw.theme.var("--raised"));
    painter.hline(
        foot.x_range(),
        foot.top() + 0.5,
        (1., draw.theme.var("--divider")),
    );
    let card = bottom.interact(foot, bottom.scope_id().with("card"), egui::Sense::click());
    if card.clicked() {
        focus_prompt(draw, pane);
    }
    let (above, below) = foot.split_top_bottom_at_y(foot.top() + band);
    if let (Some(tab), Some(queue)) = (tab, queue) {
        let room = above.shrink2(egui::vec2(space::LG, 0.));
        let mut ui = bottom.new_child(egui::UiBuilder::new().id_salt("queue").max_rect(room));
        ui.shrink_clip_rect(above);
        editor.queue(&mut ui, draw, tab, queue);
    } else if let Some(tab) = tab {
        editor.finish_queue(ui.ctx(), draw.state, tab, true);
    }
    let inside = below
        .shrink2(egui::vec2(0., space::BASE))
        .translate(egui::vec2(0., 2.));
    let mut fields = bottom.new_child(egui::UiBuilder::new().max_rect(inside));
    fields.shrink_clip_rect(inside);
    egui::ScrollArea::vertical()
        .max_height(inside.height())
        .content_margin(egui::Margin::symmetric(space::LG as i8, 0))
        .show_scroll(&mut fields, draw.theme, |ui| {
            editor.show(ui, draw, pane, rows)
        });
    if state.content.active() == tab && drop_target(ui, rect, editor.drop_busy(state, tab)) {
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
    let above = rect.with_max_y(foot.min.y);
    let Some((id, tab)) = pane else { return above };
    let read = state.content.conversation(tab);
    let asked = editor.asks(ui, draw, id, tab, above);
    drop(editor);
    let mut editors = client.editors.tabs.borrow_mut();
    // A Neovim for each of the few tabs written in last; the others' text is kept.
    if editors.values().filter(|e| e.field.is_some()).count() > 4
        && let Some(oldest) = editors
            .values_mut()
            .filter(|e| e.field.is_some())
            .min_by_key(|e| e.field.as_ref().map(|f| f.used))
    {
        oldest.field = None;
    }
    let mut body = above;
    // A conversation is read to its end above the card.
    if read {
        body.max.y = (body.max.y - asked).max(body.min.y);
    }
    body
}

/// Whether what is typed goes to a dialog the console of `tab` shows.
fn answering(state: &ViewState, tab: &Tab) -> bool {
    let Tab::Session(env, session) = tab else {
        return false;
    };
    !state.content.conversation(tab)
        && (state.console.dialog && state.content.active() == Some(tab)
            || state
                .hosts
                .session(env, session)
                .is_some_and(|(_, s)| s.state.takes_every_key()))
}

pub fn card_key(state: &State, event: &egui::Event) -> bool {
    let egui::Event::Key {
        key,
        modifiers,
        pressed: true,
        ..
    } = event
    else {
        return false;
    };
    let Some(tab) = state.view.content.active() else {
        return false;
    };
    // Over the console the keys are the program's until the card is pressed.
    let mut editors = state.editors.tabs.borrow_mut();
    let Some(editor) = editors.get_mut(tab) else {
        return false;
    };
    if !editor.card_pressed() && !state.view.content.conversation(tab) {
        return false;
    }
    if *key == Key::Escape && editor.card_pressed() {
        editor.leave_card();
        return true;
    }
    let Tab::Session(env, s) = tab else {
        return false;
    };
    let read = tsumugi_core::question::pending(state.view.hosts.whole(env), s).or_else(|| {
        tsumugi_core::held::asked_by(state.view.hosts.work(env), s)
            .min_by_key(|h| h.paused)
            .map(|h| &h.question)
    });
    let Some(read) = read else {
        return false;
    };
    if let Some(n) = prompt::digit(*key, *modifiers) {
        return editor.pick(n, read);
    }
    if *key == Key::Enter && modifiers.is_none() {
        return editor.submit_card(read);
    }
    false
}

#[derive(Default)]
struct Delivery {
    keeper: keep::Keeper,
    posting: Option<(Tab, String)>,
}

pub fn part() -> Box<dyn crate::part::Part> {
    Box::<Delivery>::default()
}

impl crate::part::Part for Delivery {
    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.keeper.work(ctx, draw.state);
        for (tab, editor) in draw.state.editors.tabs.borrow_mut().iter_mut() {
            editor.check_queue_focus(ctx, draw.state, tab);
        }
    }
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match &effect {
            Effect::PromptRestore {
                tab: Some(tab @ Tab::GitHub { .. }),
                text,
                ..
            } => {
                if self.posting.take().is_none() {
                    state.editors.github_text(tab, text);
                }
                return None;
            }
            Effect::GitHubWrite { prompt: true, .. } => {
                if let Some(tab @ Tab::GitHub { .. }) = state.view.content.active()
                    && let Some(editor) = state.editors.tabs.borrow().get(tab)
                {
                    self.posting = Some((tab.clone(), editor.text.clone()));
                }
            }
            Effect::PromptSent => {
                if let Some((tab, text)) = self.posting.take() {
                    state.editors.github_sent(&tab, &text);
                }
            }
            _ => {}
        }
        if matches!(effect, Effect::TakePrompt) {
            if state.view.content.active().is_none() {
                let mut editor = state.editors.editor(None);
                editor.receive_field(
                    state.view.content.focus == content::Area::Prompt,
                    state,
                    out,
                );
                let env = &state.view.hosts.environment;
                let message = if editor.empty() {
                    Msg::PromptEmpty
                } else if !state.connected_in(env)
                    || state.view.config.scratch.as_os_str().is_empty()
                    || state.is_remote(env) && !self.keeper.ready()
                {
                    out.push(Msg::Notice(
                        "Wait until the work machine is connected to send the prompt".into(),
                    ));
                    Msg::PromptRetained
                } else {
                    Msg::PromptTaken(Box::new(editor.taken()))
                };
                out.push(message);
            } else if !state.editors.effect(&state.view, &effect) {
                out.push(Msg::PromptEmpty);
            }
            return None;
        }
        if let Effect::PromptRecall {
            tab: None,
            back,
            sent,
        } = &effect
        {
            state.editors.editor(None).recall(*back, sent.clone());
            return None;
        }
        let Effect::SendPrompt(taken) = effect else {
            return Some(effect);
        };
        let Some(Tab::Session(env, session)) = taken.tab.as_ref() else {
            out.push(Msg::PromptRetained);
            return None;
        };
        if !state.connected_in(env) {
            out.extend([Msg::PromptRetained, Msg::Notice("Host unavailable".into())]);
            return None;
        }
        let ask = tsumugi_protocol::Ask::SubmitPrompt {
            session: session.clone(),
            agent: taken.agent,
            text: taken.sent_text(),
            images: taken.pictures(),
            wait: None,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let tab = Tab::Session(env.clone(), session.clone());
        let written = unsettled::context(&tab, &taken.text, &taken.images);
        let answer = state.ask_prompt(env, ask, written);
        state
            .editors
            .tabs
            .borrow_mut()
            .entry(tab)
            .or_default()
            .submitted = Some(rx);
        state.background(async move {
            if let Some(error) = tsumugi_window_shared::link::failure(answer.await) {
                vec![Msg::PromptRetained, Msg::Notice(error)]
            } else {
                let _ = tx.send(*taken);
                vec![Msg::PromptWent(true)]
            }
        });
        None
    }
}

#[test]
fn github_template_and_acknowledgement_belong_to_their_tab() {
    let tab = Tab::GitHub {
        environment: Default::default(),
        repository: "/work".into(),
        listing: tsumugi_model::github::Listing::Pulls,
        number: 42,
    };
    let editors = Editors::default();
    editors.github_text(&tab, "React: ");
    assert!(!editors.empty(&tab));
    editors.github_sent(&tab, "React: ");
    assert!(editors.empty(&tab));
    editors.github_text(&tab, "next comment");
    editors.github_sent(&tab, "earlier comment");
    assert_eq!(editors.tabs.borrow()[&tab].text, "next comment");
}

fn insert_issue(ctx: &egui::Context, id: egui::Id, text: &mut String, word: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let end = text.chars().count();
    let [a, b] = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(end)))
        .sorted_cursors();
    let byte = |n| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    let range = byte(a.index.0)..byte(b.index.0);
    let added = tsumugi_core::attach::issue_text(text[..range.start].chars().next_back(), word);
    text.replace_range(range, &added);
    let cursor = CCursor::new(a.index.0.min(end) + added.chars().count());
    state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}
