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
    editors: HashMap<Tab, prompt::Editor>,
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
        self.editors.retain(|tab, _| keep(tab));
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
        for (target, back, sent) in client.recalls.take() {
            if let Some(editor) = self.editors.get_mut(&target) {
                editor.recall(back, sent)
            }
        }
        let rect = ui.available_rect_before_wrap();
        let pending = matches!(tab,Tab::Session(env,s) if tsumugi_core::question::pending(state.hosts.whole(env),s).is_some()||tsumugi_core::held::asked_by(state.hosts.work(env),s).next().is_some());
        let h = if pending {
            rect.height() * 0.55
        } else {
            130f32.min(rect.height() * 0.45)
        };
        let mut foot = rect;
        foot.min.y = rect.max.y - h;
        let mut bottom = ui.new_child(egui::UiBuilder::new().id_salt("compose").max_rect(foot));
        bottom.shrink_clip_rect(foot);
        egui::ScrollArea::vertical()
            .max_height(h)
            .show(&mut bottom, |ui| {
                self.editors
                    .entry(tab.clone())
                    .or_default()
                    .show(ui, draw, id, tab);
            });
        let mut body = rect;
        body.max.y = foot.min.y - 4.;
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
