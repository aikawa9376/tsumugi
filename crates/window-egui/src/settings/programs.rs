//! The programs started beside the agents: the shell and Neovim.
use super::widgets::Cx;
use crate::forms::parts::section;
use eframe::egui::Ui;
use tsumugi_core::settings::Settings;
use tsumugi_model::config::{format_command, format_env, parse_command, parse_env};

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    let work = cx.draw.state.view.hosts.work(cx.env);
    let made = work.and_then(|w| w.config.configured.as_ref());
    let login = made.map(|c| c.login_shell.as_str()).unwrap_or_default();
    let login = format!("{login} -l");
    section(ui, theme, "Shell");
    ui.push_id("shell", |ui| {
        cx.text(
            ui,
            "Command",
            "The shell a shell tab runs, with its arguments; empty for your login shell, started as a login shell.",
            &format_command(&now.shell.command),
            1,
            &login,
            |s, v| {
                if let Some(command) = parse_command(v) {
                    s.shell.command = command;
                }
            },
        );
        cx.text(
            ui,
            "Environment",
            "Variables set for it, one a line as NAME=value.",
            &format_env(&now.shell.env),
            3,
            "LANG=en_US.UTF-8",
            |s, v| s.shell.env = parse_env(v),
        );
    });
    section(ui, theme, "Neovim");
    ui.push_id("neovim", |ui| {
        cx.text(
            ui,
            "Command",
            "The Neovim a Neovim tab runs, with its arguments; empty for nvim. It reads your own configuration.",
            &format_command(&now.neovim.command),
            1,
            "nvim",
            |s, v| {
                if let Some(command) = parse_command(v) {
                    s.neovim.command = command;
                }
            },
        );
        cx.toggle(
            ui,
            "Start through the shell",
            "Run by your shell as an interactive login shell, so what its startup files set reaches it.",
            now.neovim.via_shell,
            |s, on| s.neovim.via_shell = on,
        );
        cx.toggle(
            ui,
            "Follow Tsumugi theme",
            "Draw Neovim tabs and the prompt in Tsumugi's colours, whatever their configuration chooses. Applies to a Neovim started afterwards.",
            now.neovim.follow_theme,
            |s, on| s.neovim.follow_theme = on,
        );
        cx.text(
            ui,
            "Environment",
            "Variables set for it, one a line as NAME=value.",
            &format_env(&now.neovim.env),
            3,
            "",
            |s, v| s.neovim.env = parse_env(v),
        );
    });
}
