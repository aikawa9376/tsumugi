//! The `/` commands Cursor CLI offers: its interface's own, which it lists
//! only in its documentation, and the custom commands and skills it reads
//! from files, which are read from the same files here instead of asked of
//! it.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::commands::Command;

// Cursor's interface handles its built-in commands itself and lists them only
// in its documentation; keep this in step with it, leaving out the aliases
// the table names.
// https://cursor.com/docs/cli/reference/slash-commands
pub(super) fn builtins() -> Vec<Command> {
    [
        ("model", "Select a model", "[filter]"),
        (
            "run-everything",
            "Toggle Run Everything or show its status",
            "[on|off|status]",
        ),
        (
            "plan",
            "Switch to Plan mode, show the current plan, or submit a prompt in Plan mode",
            "[prompt]",
        ),
        ("ask", "Toggle Ask mode for read-only questions", ""),
        (
            "debug",
            "Toggle Debug mode or submit a prompt in Debug mode",
            "[prompt]",
        ),
        (
            "goal",
            "Give the agent a long-lived objective to work towards",
            "[objective]",
        ),
        (
            "logs",
            "Show the debug log path and copy it to the clipboard",
            "",
        ),
        ("update", "Update Cursor Agent to the latest version", ""),
        (
            "max-mode",
            "Toggle Max Mode on legacy request-based plans",
            "",
        ),
        ("rename", "Rename the current chat session", "<name>"),
        ("clear", "Start a new chat session", ""),
        ("resume", "Open recent chats and resume one", ""),
        ("fork", "Fork the current chat into a new session", ""),
        (
            "summarize",
            "Summarize the conversation to reduce context",
            "",
        ),
        ("rewind", "Jump back to a previous message", ""),
        ("vim", "Toggle Vim keys", ""),
        ("line-numbers", "Toggle line numbers in code blocks", ""),
        ("show-thinking", "Toggle thinking block display", ""),
        (
            "status-indicators",
            "Toggle terminal title status indicators",
            "",
        ),
        ("shell", "Enter Shell Mode", "[command]"),
        ("about", "Show CLI version, system, and account info", ""),
        (
            "setup-terminal",
            "Configure terminal newline keybindings",
            "",
        ),
        ("help", "Show help", "[command]"),
        ("feedback", "Share feedback with the team", "<message>"),
        ("open", "Open the repository's Git root in Cursor", ""),
        (
            "copy-request-id",
            "Copy the last request ID to the clipboard",
            "",
        ),
        (
            "copy-conversation-id",
            "Copy the current conversation ID to the clipboard",
            "",
        ),
        ("logout", "Sign out from Cursor", ""),
        ("quit", "Exit", ""),
        ("exit", "Exit", ""),
        (
            "mcp",
            "Manage MCP servers and list tools for a server",
            "[list|list-tools] [identifier]",
        ),
        ("plugin", "Manage plugins and marketplaces", "[subcommand]"),
        ("config", "Configure CLI settings interactively", ""),
        ("copy", "Copy a previous user message to the clipboard", ""),
        (
            "sandbox",
            "Configure sandbox mode and network access settings",
            "",
        ),
    ]
    .into_iter()
    .map(|(name, description, hint)| Command {
        name: name.into(),
        description: description.into(),
        argument_hint: hint.into(),
    })
    .collect()
}

/// The folders of the project, and of the user's home, Cursor loads skills
/// from, as they sit under `.cursor`, `.agents`, `.claude` and `.codex`.
/// https://cursor.com/docs/skills
const SKILL_FOLDERS: [&str; 4] = [".cursor", ".agents", ".claude", ".codex"];

/// The custom commands and skills Cursor finds for a session in `dir`, its
/// own folder being `root` and the user's home `home`: the project's before
/// the user's, commands before skills, and the first of a name kept.
///
/// A custom command is a Markdown file in a `commands` folder, named by the
/// file (https://cursor.com/docs/agent/chat/commands). A skill is a folder
/// holding a `SKILL.md` whose front matter describes it.
pub(super) fn found(root: &Path, dir: &Path, home: &Path) -> Vec<Command> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut take = |commands: Vec<Command>| {
        for command in commands {
            if seen.insert(command.name.clone()) {
                found.push(command);
            }
        }
    };
    take(custom(&dir.join(".cursor/commands"), "Project command"));
    take(custom(&root.join("commands"), "User command"));
    for folder in SKILL_FOLDERS {
        take(skills(&dir.join(folder).join("skills")));
    }
    take(skills(&root.join("skills")));
    for folder in SKILL_FOLDERS {
        take(skills(&home.join(folder).join("skills")));
    }
    found
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// A name that can be typed after `/`.
fn typable(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.chars().any(char::is_whitespace)
}

fn custom(folder: &Path, kind: &str) -> Vec<Command> {
    children(folder)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|e| e == "md") && path.is_file())
        .filter_map(|path| {
            let name = path.file_stem()?.to_str().filter(|n| typable(n))?;
            Some(Command {
                name: name.into(),
                description: kind.into(),
                argument_hint: String::new(),
            })
        })
        .collect()
}

/// A skill's `SKILL.md` is small; what follows its head is not read.
const HEAD: u64 = 16 * 1024;

fn skills(folder: &Path) -> Vec<Command> {
    children(folder)
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_str().filter(|n| typable(n))?;
            let mut text = String::new();
            File::open(path.join("SKILL.md"))
                .ok()?
                .take(HEAD)
                .read_to_string(&mut text)
                .ok()?;
            let text = text.replace("\r\n", "\n");
            // A skill whose front matter says so is for the model alone.
            if front_matter(&text, "user-invocable").as_deref() == Some("false") {
                return None;
            }
            Some(Command {
                name: name.into(),
                description: front_matter(&text, "description").unwrap_or_default(),
                argument_hint: String::new(),
            })
        })
        .collect()
}

/// The value of `key` in the front matter of `markdown`, the lines of a
/// folded or literal block joined by a space.
fn front_matter(markdown: &str, key: &str) -> Option<String> {
    let rest = markdown.strip_prefix("---\n")?;
    let (head, _) = rest.split_once("\n---")?;
    let mut lines = head.lines();
    let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
    let value = value.trim();
    if !value.is_empty() && !value.starts_with(['>', '|']) {
        return Some(value.trim_matches(['"', '\'']).to_string());
    }
    let block: Vec<&str> = lines
        .take_while(|line| line.starts_with([' ', '\t']))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    Some(block.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn names(commands: &[Command]) -> Vec<&str> {
        commands.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn the_interface_s_own_commands_are_listed_by_the_name_typed_after_the_slash() {
        let commands = builtins();
        for name in [
            "model",
            "plan",
            "summarize",
            "resume",
            "clear",
            "mcp",
            "quit",
        ] {
            assert!(names(&commands).contains(&name), "{name}");
        }
        assert!(commands.iter().all(|c| typable(&c.name)));
        let mut unique = names(&commands);
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), commands.len());
        let model = commands.iter().find(|c| c.name == "model").unwrap();
        assert_eq!(model.argument_hint, "[filter]");
    }

    #[test]
    fn a_markdown_file_in_a_commands_folder_is_a_command_named_by_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (project, root, home) = (
            dir.path().join("r"),
            dir.path().join("cursor"),
            dir.path().join("home"),
        );
        write(&project.join(".cursor/commands/review.md"), "# Review");
        write(&project.join(".cursor/commands/notes.txt"), "no");
        write(&project.join(".cursor/commands/two words.md"), "no");
        write(&project.join(".cursor/commands/.hidden.md"), "no");
        write(&root.join("commands/ship.md"), "# Ship");
        let got = found(&root, &project, &home);
        assert_eq!(names(&got), ["review", "ship"]);
        assert_eq!(got[0].description, "Project command");
        assert_eq!(got[1].description, "User command");
    }

    #[test]
    fn the_projects_command_wins_over_a_user_command_of_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let (project, root) = (dir.path().join("r"), dir.path().join("cursor"));
        write(&project.join(".cursor/commands/ship.md"), "");
        write(&root.join("commands/ship.md"), "");
        let got = found(&root, &project, dir.path());
        assert_eq!(names(&got), ["ship"]);
        assert_eq!(got[0].description, "Project command");
    }

    #[test]
    fn a_profile_s_own_folder_is_where_user_commands_and_skills_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let (own, usual) = (dir.path().join("own"), dir.path().join("home/.cursor"));
        write(&own.join("commands/mine.md"), "");
        write(&usual.join("commands/usual.md"), "");
        write(
            &own.join("skills/deploy/SKILL.md"),
            "---\ndescription: d\n---\n",
        );
        let got = found(&own, &dir.path().join("r"), &dir.path().join("none"));
        assert_eq!(names(&got), ["mine", "deploy"]);
    }

    #[test]
    fn a_skill_is_a_folder_with_a_skill_file_described_by_its_front_matter() {
        let dir = tempfile::tempdir().unwrap();
        let (project, root, home) = (
            dir.path().join("r"),
            dir.path().join("cursor"),
            dir.path().join("home"),
        );
        write(
            &project.join(".cursor/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: \"Deploy the app\"\n---\n# Deploy\n",
        );
        write(
            &project.join(".agents/skills/folded/SKILL.md"),
            "---\nname: folded\ndescription: >\n  First line\n  second line\nmetadata: x\n---\n",
        );
        write(
            &root.join("skills/model-only/SKILL.md"),
            "---\nname: model-only\ndescription: x\nuser-invocable: false\n---\n",
        );
        write(&root.join("skills/bare/SKILL.md"), "no front matter\n");
        write(&root.join("skills/empty/notes.md"), "no skill file");
        write(
            &home.join(".claude/skills/shared/SKILL.md"),
            "---\ndescription: s\n---\n",
        );
        let got = found(&root, &project, &home);
        let described: Vec<(&str, &str)> = got
            .iter()
            .map(|c| (c.name.as_str(), c.description.as_str()))
            .collect();
        assert_eq!(
            described,
            [
                ("deploy", "Deploy the app"),
                ("folded", "First line second line"),
                ("bare", ""),
                ("shared", "s"),
            ]
        );
    }

    #[test]
    fn a_missing_or_unreadable_folder_offers_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let none = dir.path().join("none");
        assert!(found(&none, &none, &none).is_empty());
        let file = dir.path().join("file");
        write(&file, "x");
        assert!(found(&file, &file, &file).is_empty());
    }
}
