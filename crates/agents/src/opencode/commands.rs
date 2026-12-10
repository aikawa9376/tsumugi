//! The `/` commands OpenCode offers: those its server lists for a directory,
//! asked of OpenCode, and its interface's own, which it lists nowhere.

use std::path::Path;

use serde_json::Value;

use crate::AgentContext;
use crate::commands::Command;

/// The commands `out` lists, as OpenCode's `command.list` answers it: its
/// own such as `init` and `review`, those the configuration's `command`
/// directories and documents define, and its MCP servers' prompts, by the
/// name typed after `/`. None when `out` is not that answer.
///
/// Source: `packages/protocol/src/groups/command.ts` and
/// `packages/core/src/command.ts` in github.com/anomalyco/opencode.
fn listed(out: &str) -> Option<Vec<Command>> {
    let answer: Value = serde_json::from_str(out).ok()?;
    Some(
        answer["data"]
            .as_array()?
            .iter()
            .filter_map(|command| {
                let name = command["name"]
                    .as_str()
                    .filter(|name| !name.is_empty() && !name.chars().any(char::is_whitespace))?;
                Some(Command {
                    name: name.into(),
                    description: command["description"].as_str().unwrap_or_default().into(),
                    argument_hint: String::new(),
                })
            })
            .collect(),
    )
}

/// The commands the server of `context`'s login lists for `dir`, which it
/// takes as where it runs.
pub(super) async fn probe(context: &AgentContext, dir: &Path) -> Option<Vec<Command>> {
    let args = ["api", "command.list", super::STANDALONE].map(String::from);
    let start = crate::launch_in(context, args.to_vec(), Vec::new());
    match super::cli::ask(start, dir, super::cli::ASKED_FOR).await? {
        (Some(0), out) => listed(&out),
        _ => None,
    }
}

/// OpenCode's interface handles its own commands itself, so its server does
/// not list them: the slash commands its interface registers, each by the
/// name its menu shows, the others it answers to in the description. Those
/// that exist only on some screens or releases (`highlights`, `update`,
/// `restart`) are left out. Keep this in step with the `slash:` entries of
/// `packages/tui/src` in github.com/anomalyco/opencode.
pub(super) fn builtins() -> Vec<Command> {
    [
        ("sessions", "Switch session (also /resume, /continue)", ""),
        ("new", "New session", ""),
        ("clear", "Clear session", ""),
        (
            "open",
            "Open session or project (also /projects, /project)",
            "",
        ),
        ("models", "Switch model", ""),
        ("agents", "Switch agent", ""),
        ("usage", "View usage", ""),
        ("mcps", "MCP servers", ""),
        (
            "variants",
            "Switch model variant (also /thinking, /effort)",
            "",
        ),
        ("connect", "Connect an integration (also /login, /auth)", ""),
        ("settings", "Open settings", ""),
        ("status", "View status", ""),
        ("pair", "Pair device (also /web)", ""),
        ("reload", "Reload configuration", ""),
        ("debug", "View debug info", ""),
        ("themes", "Switch theme", ""),
        ("help", "Help", ""),
        ("exit", "Exit the app (also /quit, /q)", ""),
        ("rename", "Rename session", "[title]"),
        ("timeline", "Jump to message", ""),
        ("find", "Find in session", ""),
        ("fork", "Fork session", ""),
        ("compact", "Compact session", ""),
        ("undo", "Undo previous message", ""),
        ("redo", "Redo", ""),
        ("copy", "Copy last assistant message", ""),
        ("export", "Export session transcript", ""),
        ("terminal", "New terminal", ""),
        ("cd", "Change working directory", "<directory>"),
        ("editor", "Open editor", ""),
        ("skills", "Skills", ""),
        ("worktrees", "Manage workspaces", ""),
        (
            "btw",
            "Ask a side question: a one-shot answer from the session's context",
            "[question]",
        ),
        ("diff", "Open diff viewer", ""),
        ("plugins", "Plugins", ""),
        ("stats", "Usage statistics", ""),
    ]
    .into_iter()
    .map(|(name, description, hint)| Command {
        name: name.into(),
        description: description.into(),
        argument_hint: hint.into(),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::Agent;

    #[test]
    fn the_commands_the_server_lists_are_offered_by_their_name_with_their_description() {
        let got = listed(
            r#"{"location":{"directory":"/w"},"data":[
                {"name":"init","description":"guided AGENTS.md setup"},
                {"name":"mcp-server:prompt"},
                {"name":"two words"},
                {"name":""},
                {"description":"no name"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            got.iter()
                .map(|c| (c.name.as_str(), c.description.as_str()))
                .collect::<Vec<_>>(),
            [
                ("init", "guided AGENTS.md setup"),
                ("mcp-server:prompt", "")
            ]
        );
        assert_eq!(listed(r#"{"data":[]}"#), Some(Vec::new()));
    }

    #[test]
    fn what_is_not_a_list_of_commands_is_no_answer() {
        assert_eq!(listed("not json"), None);
        assert_eq!(listed(r#"{"error":"nope"}"#), None);
        assert_eq!(listed(r#"{"data":{"name":"init"}}"#), None);
    }

    #[test]
    fn the_interface_s_own_commands_include_those_that_name_and_move_between_sessions() {
        let all = builtins();
        let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
        for name in ["new", "sessions", "models", "compact", "rename", "exit"] {
            assert!(names.contains(&name), "{name}");
        }
        for command in &all {
            assert!(!command.name.is_empty() && !command.description.is_empty());
            assert!(!command.name.starts_with('/'), "{}", command.name);
        }
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), names.len());
        let hint = |name: &str| {
            all.iter()
                .find(|c| c.name == name)
                .map(|c| c.argument_hint.as_str())
        };
        assert_eq!(hint("cd"), Some("<directory>"));
        assert_eq!(hint("new"), Some(""));
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn the_server_is_asked_in_the_directory_with_a_server_of_its_own() {
        let (dir, opencode) = crate::testing::program(
            "opencode",
            r#"printf '%s|%s' "$*" "$(pwd -P)" > "$0.args"
echo '{"data":[{"name":"review","description":"review changes"}]}'"#,
        );
        let work = tempfile::tempdir().unwrap();
        let mut context = AgentContext::builtin(Agent::OpenCode);
        context.launch.command = vec![opencode.display().to_string()];
        let got = probe(&context, work.path()).await.unwrap();
        assert_eq!(got.len(), 1);
        let asked = std::fs::read_to_string(opencode.with_extension("args")).unwrap();
        assert_eq!(
            asked,
            format!(
                "api command.list --standalone|{}",
                work.path().canonicalize().unwrap().display()
            )
        );
        drop(dir);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn a_server_that_fails_or_answers_nothing_readable_offers_no_commands() {
        let work = tempfile::tempdir().unwrap();
        for body in ["exit 1", "echo not json", "echo '{\"data\":1}'"] {
            let (_dir, opencode) = crate::testing::program("opencode", body);
            let mut context = AgentContext::builtin(Agent::OpenCode);
            context.launch.command = vec![opencode.display().to_string()];
            assert_eq!(probe(&context, work.path()).await, None, "{body}");
        }
        let mut gone = AgentContext::builtin(Agent::OpenCode);
        gone.launch.command = vec!["/nonexistent/opencode".into()];
        assert_eq!(probe(&gone, work.path()).await, None);
    }
}
