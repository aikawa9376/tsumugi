//! The MCP servers for selected bots, each with a switch for this bot.
use super::Cx;
use crate::{
    forms::{
        parts::{self, Weight},
        read::Read,
    },
    sidebar::Draw,
};
use eframe::egui::{RichText, Ui};
use tsumugi_core::{actions::Action, msg::Msg};
use tsumugi_protocol::{Answer, Ask, McpServerView};
use tsumugi_window_shared::{bot_sheet::selected_bots, link::failure};

#[derive(Default)]
pub struct Servers {
    listed: Read<Result<Vec<McpServerView>, String>>,
}

impl Servers {
    pub fn show(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, cx: &mut Cx<'_>) {
        let (state, theme) = (draw.state, draw.theme);
        self.listed.poll(
            ui.ctx(),
            state,
            cx.env,
            || Ask::ReadMcpServers,
            |answer| {
                Some(match answer {
                    Answer::McpServers(list) => Ok(selected_bots(*list)),
                    other => Err(failure(other)
                        .unwrap_or_else(|| "The work host did not list the servers".into())),
                })
            },
        );
        parts::section(ui, theme, "MCP servers");
        let mut retry = false;
        match &self.listed.value {
            None => parts::note(ui, theme, "Reading the servers…"),
            Some(Err(text)) => {
                retry = true;
                parts::failed(ui, theme, text);
            }
            Some(Ok(servers)) if servers.is_empty() => parts::note(
                ui,
                theme,
                "Servers set to Selected bots only in Settings → MCP servers show here.",
            ),
            Some(Ok(servers)) => {
                for view in servers {
                    ui.horizontal_wrapped(|ui| {
                        let mut on = cx.bot.mcp_servers.contains(&view.server.id);
                        let check =
                            |ui: &mut Ui| parts::check(ui, &mut on, view.server.name.as_str());
                        if ui.add_enabled_ui(!cx.busy, check).inner.changed() {
                            cx.send(Ask::SetBotMcpServer {
                                id: cx.bot.id.clone(),
                                server: view.server.id.clone(),
                                on,
                            });
                        }
                        for hold in view.holds(Some(cx.agent)) {
                            let ink = theme.var("--wait");
                            ui.label(RichText::new(hold.label()).size(12.).color(ink));
                        }
                    });
                }
            }
        }
        self.listed.pending.status(ui, theme);
        ui.horizontal(|ui| {
            if parts::button(ui, theme, Weight::Plain, "Open Settings", true) {
                draw.out.push(Msg::Perform {
                    action: Action::SettingsOpen,
                    key: None,
                    probe: Box::default(),
                });
            }
            let label = if retry { "Retry" } else { "Refresh" };
            if parts::button(ui, theme, Weight::Plain, label, true) {
                self.listed.reload();
            }
        });
    }
}
