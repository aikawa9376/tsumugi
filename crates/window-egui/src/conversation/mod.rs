mod complete;
mod document;
pub(crate) mod home;
mod inline;
mod prompt;
mod rows;
#[cfg(test)]
mod tests;
mod thumb;
mod view;
use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, Key, Modifiers};
use std::collections::BTreeSet;
use std::collections::HashMap;
use tsumugi_core::{
    content::{self, Tab, WindowId},
    msg::Msg,
    state::ViewState,
};
use tsumugi_model::EnvironmentId;

pub type Recall = (Tab, bool, Vec<String>);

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
        let client = draw.state;
        let state = &client.view;
        if !state.content.conversation(tab) {
            return false;
        }
        let body = prompt(ui, id, tab, draw);
        if !body.is_positive() {
            return true;
        }
        let mut history = ui.new_child(egui::UiBuilder::new().id_salt("history").max_rect(body));
        history.shrink_clip_rect(body);
        let ui = &mut history;
        let read = content::conversation_read(&state.hosts, tab);
        ui.horizontal(|ui| {
            ui.label("Conversation");
            ui.weak("You and the assistant");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Console").clicked() {
                    draw.out.push(Msg::SessionConversation {
                        tab: tab.clone(),
                        shown: false,
                    })
                }
            });
        });
        if let Some(messages) = read.and_then(content::conversation_earlier)
            && ui.button("Load earlier").clicked()
        {
            draw.out.push(Msg::ConversationEarlier {
                tab: tab.clone(),
                messages,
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
pub fn switch(response: &egui::Response, view: &ViewState, tab: &Tab, out: &mut Vec<Msg>) {
    if matches!(tab, Tab::Session(..)) {
        response.context_menu(|ui| {
            let shown = view.content.conversation(tab);
            if ui
                .button(if shown { "Console" } else { "Conversation" })
                .clicked()
            {
                out.push(Msg::SessionConversation {
                    tab: tab.clone(),
                    shown: !shown,
                });
                ui.close();
            }
        });
    }
}

#[derive(Default)]
pub struct Editors(std::cell::RefCell<HashMap<Tab, prompt::Editor>>);
impl Editors {
    pub fn retain(&mut self, env: &EnvironmentId, sessions: &BTreeSet<String>) {
        self.0
            .get_mut()
            .retain(|tab, _| !matches!(tab,Tab::Session(e,id) if e==env&&!sessions.contains(id)));
    }
}

pub fn prompt(ui: &mut egui::Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> egui::Rect {
    let rect = ui.available_rect_before_wrap();
    let Tab::Session(env, session) = tab else {
        return rect;
    };
    let client = draw.state;
    let state = &client.view;
    let mut editors = client.editors.0.borrow_mut();
    for (target, back, sent) in client.recalls.take() {
        if let Some(editor) = editors.get_mut(&target) {
            editor.recall(back, sent)
        }
    }
    let editor = editors.entry(tab.clone()).or_default();
    let settings = state.hosts.settings(env, &state.config.settings);
    let pending = tsumugi_core::question::pending(state.hosts.whole(env), session).is_some()
        || tsumugi_core::held::asked_by(state.hosts.work(env), session)
            .next()
            .is_some();
    let width = (rect.width() - 56.).max(1.);
    let wrapped = ui.painter().layout(
        editor.text.clone(),
        egui::FontId::monospace(13.),
        draw.theme.var("--text"),
        width,
    );
    let rows = prompt::rows(
        wrapped.rows.len(),
        settings.prompt_min_rows,
        settings.prompt_max_rows,
    );
    let extra = if pending { 180. } else { 0. } + editor.extra();
    let h = (rows as f32 * 17. + 48. + extra).min(rect.height() * 0.65);
    let mut foot = rect.shrink(8.);
    foot.min.y = foot.max.y - h;
    if !foot.is_positive() {
        return rect;
    }
    let mut bottom = ui.new_child(egui::UiBuilder::new().id_salt("compose").max_rect(foot));
    bottom.shrink_clip_rect(foot);
    let focused = state.content.focus == content::Area::Prompt
        && state.content.windows.focused_window() == Some(id);
    let painter = bottom.painter();
    painter.rect_filled(foot, 10, draw.theme.var("--raised"));
    if focused {
        painter.rect_stroke(
            foot,
            10,
            (2., draw.theme.var("--focus-border")),
            egui::StrokeKind::Inside,
        );
    }
    let inside = foot.shrink2(egui::vec2(14., 8.));
    let mut fields = bottom.new_child(egui::UiBuilder::new().max_rect(inside));
    fields.shrink_clip_rect(inside);
    egui::ScrollArea::vertical()
        .max_height(inside.height())
        .show(&mut fields, |ui| editor.show(ui, draw, id, tab, rows));
    let mut body = rect;
    body.max.y = foot.min.y - 8.;
    body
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
    let Some(n) = prompt::digit(*key, *modifiers) else {
        return false;
    };
    // In the console the digit is the program's: its own dialog takes it.
    let Some(tab) = state
        .view
        .content
        .active()
        .filter(|tab| state.view.content.conversation(tab))
    else {
        return false;
    };
    let Tab::Session(env, s) = tab else {
        return false;
    };
    let Some(read) = tsumugi_core::question::pending(state.view.hosts.whole(env), s) else {
        return false;
    };
    state
        .editors
        .0
        .borrow_mut()
        .get_mut(tab)
        .is_some_and(|editor| editor.pick(n, read))
}
