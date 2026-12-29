//! Tidying the bot's memory in a session of its own.
use super::{After, Cx};
use crate::{
    forms::{
        parts::{self, Weight},
        read::Read,
    },
    sidebar::Draw,
};
use eframe::egui::{RichText, Ui};
use std::time::Duration;
use tsumugi_protocol::{Answer, Ask, BotTidy};
use tsumugi_window_shared::bot_sheet::tidied;

#[derive(Default)]
pub struct Memory {
    tidy: Read<BotTidy>,
    diff: bool,
}

impl Memory {
    pub fn reload(&mut self) {
        self.tidy.reload();
    }

    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        let id = cx.bot.id.clone();
        self.tidy.poll(
            ui.ctx(),
            state,
            cx.env,
            || Ask::ReadBotTidy { id },
            |answer| match answer {
                Answer::BotTidy { tidy } => Some(tidy),
                _ => None,
            },
        );
        let tidy = self.tidy.value.as_ref();
        let running = tidy.is_some_and(|t| t.running);
        if running {
            self.tidy.again(ui.ctx(), Duration::from_secs(5));
        }
        let tidy = self.tidy.value.as_ref();
        parts::section(ui, theme, "Memory");
        parts::note(
            ui,
            theme,
            "The memory is tidied in a session of its own: MEMORY.md is rewritten short and what \
             it replaced is kept in the bot's home.",
        );
        let ready = !cx.busy && tidy.is_some();
        let nightly = tidy.is_some_and(|t| t.nightly);
        let label = "Tidy the memory each night";
        if let Some(on) = parts::toggle(ui, theme, label, "", nightly, ready) {
            let id = cx.bot.id.clone();
            cx.send_then(Ask::SetBotTidy { id, on }, After::Memory);
        }
        let moves = tidy.is_some_and(|t| t.new_chat);
        if let Some(on) = parts::toggle(
            ui,
            theme,
            "Move to a new Home Chat after a tidy",
            "A Home Chat that neither works nor waits is ended and a new one started; the \
             earlier conversation stays in the conversation history.",
            moves,
            ready,
        ) {
            let id = cx.bot.id.clone();
            cx.send_then(Ask::SetBotNewChat { id, on }, After::Memory);
        }
        ui.horizontal(|ui| {
            let idle = !cx.busy && !running;
            let label = if running { "Tidying…" } else { "Tidy now" };
            let mut end_chat = None;
            if parts::button(ui, theme, Weight::Plain, label, idle) {
                end_chat = Some(false);
            }
            if cx.running_chat && parts::button(ui, theme, Weight::Plain, "Tidy & end", idle) {
                end_chat = Some(true);
            }
            if tidy.is_some_and(|t| t.last.is_some()) {
                let label = if self.diff {
                    "Hide last tidy"
                } else {
                    "Show last tidy"
                };
                if parts::button(ui, theme, Weight::Plain, label, true) {
                    self.diff = !self.diff;
                }
            }
            if let Some(end_chat) = end_chat {
                let id = cx.bot.id.clone();
                cx.send_then(Ask::TidyBot { id, end_chat }, After::Memory);
            }
        });
        if self.diff
            && let Some(tidy) = tidy
            && let Some(last) = &tidy.last
        {
            parts::note(ui, theme, &tidied(last));
            if !tidy.diff.is_empty() {
                ui.label(RichText::new(&tidy.diff).monospace().size(12.));
            }
        }
        self.tidy.pending.status(ui, theme);
    }
}
