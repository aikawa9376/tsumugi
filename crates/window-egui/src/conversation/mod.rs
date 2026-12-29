mod document;
pub(crate) mod home;
mod prompt;
#[cfg(test)]
mod tests;
mod thumb;
mod view;
use crate::{pane_router::Live, sidebar::Draw};
use eframe::egui::{self, Key, Modifiers};
use std::collections::HashMap;
use tsumugi_core::{
    content::{self, Tab, WindowId},
    msg::Msg,
    state::ViewState,
};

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
pub fn key(view: &ViewState, key: Key, m: Modifiers) -> bool {
    view.content.reading_conversation()
        && view.content.focus != content::Area::Sidebar
        && (matches!(key, Key::PageDown | Key::PageUp | Key::Home | Key::End)
            || motion(key, m)
            || m.command && matches!(key, Key::A | Key::C))
}

#[derive(Default)]
pub struct Pane {
    editors: HashMap<Tab, prompt::Editor>,
    views: HashMap<(WindowId, Tab), view::View>,
    emoji: crate::emoji::Emoji,
}
impl Pane {
    pub fn recall(&mut self, steps: impl Iterator<Item = (Tab, bool, Vec<String>)>) {
        for (tab, back, sent) in steps {
            if let Some(e) = self.editors.get_mut(&tab) {
                e.recall(back, sent)
            }
        }
    }
    pub fn retain(&mut self, live: &Live) {
        self.editors.retain(|tab,_|!matches!(tab,Tab::Session(env,id) if *env==live.environment&&!live.sessions.contains(id)));
        self.views.retain(|(_,tab),_| !matches!(tab,Tab::Session(env,id) if *env==live.environment&&!live.sessions.contains(id)));
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
    ) -> bool {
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
            if ui.button("Console").clicked() {
                draw.out.push(Msg::SessionConversation {
                    tab: tab.clone(),
                    shown: false,
                })
            }
            if let Some(messages) = read.and_then(content::conversation_earlier)
                && ui.button("Load earlier").clicked()
            {
                draw.out.push(Msg::ConversationEarlier {
                    tab: tab.clone(),
                    messages,
                });
            }
        });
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
