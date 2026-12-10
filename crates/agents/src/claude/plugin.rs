//! The Claude Code plugin every session tsumugi starts loads, which tells
//! Claude of the `tsumugi` command it can run from there.

use std::path::Path;

use crate::integration::start_session;

const MANIFEST: &str = include_str!("../../plugin/.claude-plugin/plugin.json");

/// Write the plugin into `dir`, naming `program`, over what an earlier tsumugi
/// wrote there, with the hook for a turn that failed when `stop_failure`: a
/// Claude Code that does not know the event would refuse the hooks it is in.
pub fn install(program: &Path, dir: &Path, stop_failure: bool) -> std::io::Result<()> {
    let manifest = dir.join(".claude-plugin");
    std::fs::create_dir_all(&manifest)?;
    std::fs::write(manifest.join("plugin.json"), MANIFEST)?;
    let skill = dir.join("skills").join("start-session");
    std::fs::create_dir_all(&skill)?;
    std::fs::write(skill.join("SKILL.md"), start_session(program))?;
    let hooks = dir.join("hooks");
    std::fs::create_dir_all(&hooks)?;
    std::fs::write(hooks.join("hooks.json"), self::hooks(program, stop_failure))
}

/// The tools Claude Code writes a file with, each naming it `file_path`.
pub const WRITING_TOOLS: [&str; 3] = ["Edit", "MultiEdit", "Write"];

/// The tools that can leave Claude Code in another directory than before.
const MOVING_TOOLS: [&str; 3] = ["Bash", "EnterWorktree", "ExitWorktree"];

/// The tools Claude Code keeps its plan with: the list it writes whole, and
/// one item made or changed.
pub const PLAN_TOOLS: [&str; 3] = ["TodoWrite", "TaskCreate", "TaskUpdate"];

/// The tool Claude Code asks the user a question with.
pub const ASKING_TOOL: &str = "AskUserQuestion";

/// The notifications that say how the session stands: it waited long for the
/// user, a dialog asks for a permission, or a request asks for input.
const NOTIFICATIONS: [&str; 3] = ["idle_prompt", "permission_prompt", "elicitation_dialog"];

/// The hooks that ask `program` what to tell Claude: once a conversation is
/// cleared and as each prompt arrives; that tell it of each file Claude
/// is about to write and has written; that tell it where Claude is
/// after a tool that can move it; that tell it of each question Claude
/// is about to ask and has had answered; that tell it of each change
/// Claude makes to its plan; and that tell it how Claude stands
/// as its turn ends, a dialog asks for a permission and, when `stop_failure`,
/// a turn fails.
fn hooks(program: &Path, stop_failure: bool) -> String {
    let asked = serde_json::json!([{
        "type": "command",
        "command": format!("{} mcp hook", crate::shell_word(program)),
        "timeout": 5,
    }]);
    let mut hooks = serde_json::json!({"hooks": {
        "Stop": [{"hooks": asked}],
        "Notification": [{"matcher": NOTIFICATIONS.join("|"), "hooks": asked}],
        "PermissionRequest": [{"hooks": asked}],
        "SessionStart": [{"matcher": "clear", "hooks": asked}],
        "UserPromptSubmit": [{"hooks": asked}],
        "PreToolUse": [
            {"matcher": WRITING_TOOLS.join("|"), "hooks": asked},
            {"matcher": ASKING_TOOL, "hooks": asked},
        ],
        "PostToolUse": [
            {"matcher": WRITING_TOOLS.join("|"), "hooks": asked},
            {"matcher": MOVING_TOOLS.join("|"), "hooks": asked},
            {"matcher": ASKING_TOOL, "hooks": asked},
            {"matcher": PLAN_TOOLS.join("|"), "hooks": asked},
        ],
    }});
    if stop_failure {
        hooks["hooks"]["StopFailure"] = serde_json::json!([{"hooks": asked}]);
    }
    serde_json::to_string_pretty(&hooks).expect("the hooks are JSON")
}

/// The arguments that load the plugin, written afresh into `dir` for the
/// session about to start; none when it cannot be written, as the session
/// runs without it.
pub fn args(program: &Path, dir: &Path, stop_failure: bool) -> Vec<String> {
    match install(program, dir, stop_failure) {
        Ok(()) => super::plugin_args(dir),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_is_written_as_claude_code_loads_one() {
        let dir = tempfile::tempdir().unwrap();
        install(Path::new("/bin/tsumugi"), dir.path(), false).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(".claude-plugin/plugin.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["name"], "tsumugi");
        let skill =
            std::fs::read_to_string(dir.path().join("skills/start-session/SKILL.md")).unwrap();
        assert!(skill.starts_with("---\nname: start-session\n"));
    }

    #[test]
    fn the_plugin_asks_tsumugi_about_the_session_s_name_after_a_clear_and_at_each_prompt() {
        let dir = tempfile::tempdir().unwrap();
        install(
            Path::new("/Applications/My Tsumugi/tsumugi"),
            dir.path(),
            false,
        )
        .unwrap();
        let hooks: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("hooks/hooks.json")).unwrap(),
        )
        .unwrap();
        let asked = "'/Applications/My Tsumugi/tsumugi' mcp hook";
        let start = &hooks["hooks"]["SessionStart"][0];
        assert_eq!(start["matcher"], "clear");
        assert_eq!(start["hooks"][0]["type"], "command");
        assert_eq!(start["hooks"][0]["command"], asked);
        let prompt = &hooks["hooks"]["UserPromptSubmit"][0];
        assert_eq!(prompt["hooks"][0]["command"], asked);
    }

    #[test]
    fn the_plugin_tells_tsumugi_of_each_write_before_and_after_it() {
        let dir = tempfile::tempdir().unwrap();
        install(Path::new("/bin/tsumugi"), dir.path(), false).unwrap();
        let hooks: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("hooks/hooks.json")).unwrap(),
        )
        .unwrap();
        for event in ["PreToolUse", "PostToolUse"] {
            let around = &hooks["hooks"][event][0];
            assert_eq!(around["matcher"], "Edit|MultiEdit|Write", "{event}");
            assert_eq!(
                around["hooks"][0]["command"], "/bin/tsumugi mcp hook",
                "{event}"
            );
        }
    }

    #[test]
    fn the_plugin_tells_tsumugi_where_claude_is_after_each_tool_that_can_move_it() {
        let dir = tempfile::tempdir().unwrap();
        install(Path::new("/bin/tsumugi"), dir.path(), false).unwrap();
        let hooks: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("hooks/hooks.json")).unwrap(),
        )
        .unwrap();
        let after = &hooks["hooks"]["PostToolUse"][1];
        assert_eq!(after["matcher"], "Bash|EnterWorktree|ExitWorktree");
        assert_eq!(after["hooks"][0]["command"], "/bin/tsumugi mcp hook");
    }

    #[test]
    fn the_plugin_tells_tsumugi_of_each_question_before_and_after_it_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        install(Path::new("/bin/tsumugi"), dir.path(), false).unwrap();
        let hooks: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("hooks/hooks.json")).unwrap(),
        )
        .unwrap();
        for (event, at) in [("PreToolUse", 1), ("PostToolUse", 2)] {
            let around = &hooks["hooks"][event][at];
            assert_eq!(around["matcher"], "AskUserQuestion", "{event}");
            assert_eq!(
                around["hooks"][0]["command"], "/bin/tsumugi mcp hook",
                "{event}"
            );
        }
    }

    #[test]
    fn the_plugin_tells_tsumugi_of_each_change_claude_makes_to_its_plan() {
        let hooks = written(false);
        let after = &hooks["hooks"]["PostToolUse"][3];
        assert_eq!(after["matcher"], "TodoWrite|TaskCreate|TaskUpdate");
        assert_eq!(after["hooks"][0]["command"], "/bin/tsumugi mcp hook");
        assert!(hooks["hooks"]["PreToolUse"].as_array().unwrap().len() == 2);
    }

    fn written(stop_failure: bool) -> serde_json::Value {
        let dir = tempfile::tempdir().unwrap();
        install(Path::new("/bin/tsumugi"), dir.path(), stop_failure).unwrap();
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("hooks/hooks.json")).unwrap())
            .unwrap()
    }

    #[test]
    fn the_plugin_tells_tsumugi_when_a_turn_ends_and_when_a_dialog_asks_for_a_permission() {
        let hooks = written(false);
        for event in ["Stop", "PermissionRequest"] {
            let hook = &hooks["hooks"][event][0];
            assert_eq!(
                hook["hooks"][0]["command"], "/bin/tsumugi mcp hook",
                "{event}"
            );
            assert_eq!(hook["hooks"][0]["timeout"], 5, "{event}");
            assert!(
                hook.get("matcher").is_none(),
                "{event} is told of every one"
            );
        }
    }

    #[test]
    fn the_plugin_hears_only_the_notifications_that_say_how_the_session_stands() {
        let hooks = written(false);
        let hook = &hooks["hooks"]["Notification"][0];
        assert_eq!(
            hook["matcher"],
            "idle_prompt|permission_prompt|elicitation_dialog"
        );
        assert_eq!(hook["hooks"][0]["command"], "/bin/tsumugi mcp hook");
    }

    #[test]
    fn the_stop_failure_hook_is_written_only_when_asked_for() {
        assert!(written(false)["hooks"].get("StopFailure").is_none());
        let hooks = written(true);
        assert_eq!(
            hooks["hooks"]["StopFailure"][0]["hooks"][0]["command"],
            "/bin/tsumugi mcp hook"
        );
        assert!(hooks["hooks"].get("Stop").is_some());
    }

    #[test]
    fn writing_it_again_replaces_what_an_earlier_tsumugi_wrote() {
        let dir = tempfile::tempdir().unwrap();
        install(Path::new("/old/tsumugi"), dir.path(), false).unwrap();
        install(Path::new("/new/tsumugi"), dir.path(), false).unwrap();
        let skill =
            std::fs::read_to_string(dir.path().join("skills/start-session/SKILL.md")).unwrap();
        assert!(skill.contains("/new/tsumugi session start"));
        assert!(!skill.contains("/old/tsumugi"));
    }
}
