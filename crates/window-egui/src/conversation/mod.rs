mod document;
#[cfg(test)]
mod tests;
mod view;
use crate::{pane_router::Live, sidebar::Draw};
use eframe::egui::{self, Key, Modifiers};
use std::collections::HashMap;
use tsumugi_core::{
    content::{self, Tab, WindowId},
    msg::Msg,
    state::ViewState,
};

pub fn editing(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.has_focus(egui::Id::new("conversation editor")))
}

pub fn key(view: &ViewState, key: Key, m: Modifiers) -> bool {
    view.content.reading_conversation()
        && view.content.focus != content::Area::Sidebar
        && (matches!(key, Key::PageDown | Key::PageUp | Key::Home | Key::End)
            || m.command && matches!(key, Key::A | Key::C))
}

#[derive(Default)]
pub struct Pane {
    views: HashMap<(WindowId, Tab), view::View>,
    emoji: crate::emoji::Emoji,
}
impl Pane {
    pub fn retain(&mut self, live: &Live) {
        self.views.retain(|(_,tab),_| !matches!(tab,Tab::Session(env,id) if *env==live.environment&&!live.sessions.contains(id)));
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
    ) -> bool {
        let state = &draw.state.view;
        if !state.content.conversation(tab) {
            return false;
        }
        let Some(read) = content::conversation_read(&state.hosts, tab) else {
            ui.spinner();
            return true;
        };
        ui.horizontal(|ui| {
            if ui.button("Console").clicked() {
                draw.out.push(Msg::SessionConversation {
                    tab: tab.clone(),
                    shown: false,
                })
            }
            if let Some(messages) = content::conversation_earlier(read)
                && ui.button("Load earlier").clicked()
            {
                draw.out.push(Msg::ConversationEarlier {
                    tab: tab.clone(),
                    messages,
                });
            }
        });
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
