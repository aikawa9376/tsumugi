//! What holds for the work of one environment.
use super::widgets::Cx;
use crate::forms::parts::section;
use eframe::egui::Ui;
use tsumugi_core::settings::Settings;

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    section(ui, theme, "Language");
    cx.text(
        ui,
        "Language",
        "Output language for summaries, AI actions and sessions. Leave empty for the environment locale.",
        &now.language,
        1,
        "environment's locale",
        |s, v| s.language = v.trim().to_string(),
    );
    section(ui, theme, "Delegation");
    cx.toggle(
        ui,
        "Consult opener first",
        "Supervised workers and task leaders with a requester ask their opener before asking you.",
        now.delegation.ask_opener,
        |s, on| s.delegation.ask_opener = on,
    );
    section(ui, theme, "Power");
    cx.toggle(
        ui,
        "Keep the work machine awake",
        "While a session or a shell runs on the work machine, even with the window closed; the display still sleeps.",
        now.keep_awake,
        |s, on| s.keep_awake = on,
    );
    section(ui, theme, "Terminals");
    cx.toggle(
        ui,
        "Close successful commands",
        "Close tabs and splits when a command finishes successfully. Its output stays available from the tree. Turn off to keep its windows open.",
        now.close_successful_commands,
        |s, on| s.close_successful_commands = on,
    );
    section(ui, theme, "Starting sessions");
    cx.text(
        ui,
        "Scratch folder",
        "Where scratch sessions run, each in a folder of its own; empty for tsumugi's own.",
        &now.scratch_dir,
        1,
        "~/.local/share/tsumugi/scratch",
        |s, v| s.scratch_dir = v.trim().to_string(),
    );
    cx.toggle(
        ui,
        "Let agents name their sessions",
        "Once it has answered the first prompt, and again when the work turns to something else; a name you give is kept.",
        now.rename_sessions,
        |s, on| s.rename_sessions = on,
    );
    cx.toggle(
        ui,
        "Offer ghq's repositories",
        "The picker lists the repositories ghq keeps, and its file tree ghq's roots.",
        now.picker.ghq,
        |s, on| s.picker.ghq = on,
    );
    cx.text(
        ui,
        "Folders to offer",
        "One a line: the picker lists the folders in each, and its file tree each one.",
        &now.picker.roots.join("\n"),
        3,
        "~/src",
        |s, v| {
            let lines = v.lines().map(str::trim).filter(|l| !l.is_empty());
            s.picker.roots = lines.map(str::to_string).collect();
        },
    );
    super::usage_guard::show(ui, cx, now);
    section(ui, theme, "Details panel");
    cx.number(
        ui,
        "Changes in Log",
        "How many changes the log lists.",
        now.details.log_commits,
        |s, n| s.details.log_commits = n,
    );
    cx.number(
        ui,
        "Lines of a diff",
        "How much of a diff is shown before it is cut.",
        now.details.diff_lines,
        |s, n| s.details.diff_lines = n,
    );
    cx.number(
        ui,
        "Links shown",
        "How many rows of each list the details show before a row that shows them all.",
        now.details.links_shown,
        |s, n| s.details.links_shown = n,
    );
    cx.number(
        ui,
        "Links kept",
        "How many links of each kind the details keep, the newest.",
        now.details.links_kept,
        |s, n| s.details.links_kept = n,
    );
}
