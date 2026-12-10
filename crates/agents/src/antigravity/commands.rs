//! The `/` commands Antigravity CLI offers: its interface's own, which it
//! lists only in its documentation, and the skills found on disk where it
//! runs.
//!
//! `agy acp` does list its commands (`available_commands_update`), but
//! opening a session there saves a conversation in the user's history each
//! time, which a probe repeated every minute must not do.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::commands::Command;

/// The folders, in a workspace root and in the home directory, that hold
/// customizations: the current name and the older ones `agy` still reads.
// https://antigravity.google/docs/skills and the `agy-customizations` skill
// `agy` carries; the search of every spelling was checked against
// `agy acp`'s `available_commands_update` for a directory in a repository.
const FOLDERS: [&str; 4] = [".agents", ".agent", "_agents", "_agent"];

/// Where the user's skills are, under the home directory. `.agents/skills`
/// is not in the documentation, but `agy` reads it all the same.
const USER: [&str; 4] = [
    ".gemini/config/skills",
    ".gemini/antigravity-cli/skills",
    ".gemini/skills",
    ".agents/skills",
];

/// The skills `agy` would offer in `dir`: those of the workspace, found in
/// `dir` and each directory above it up to the repository's root, nearest
/// first, then the user's, which `home` names. A name offered once is not
/// offered again.
pub(super) fn found(dir: &Path, home: Option<&Path>) -> Vec<Command> {
    let mut folders = Vec::new();
    for ancestor in dir.ancestors() {
        folders.extend(FOLDERS.iter().map(|f| ancestor.join(f).join("skills")));
        if ancestor.join(".git").exists() {
            break;
        }
    }
    folders.extend(
        home.into_iter()
            .flat_map(|h| USER.iter().map(|f| h.join(f))),
    );
    let mut seen: HashSet<String> = builtins().into_iter().map(|c| c.name).collect();
    folders
        .iter()
        .flat_map(|folder| skills(folder))
        .filter(|c| seen.insert(c.name.clone()))
        .collect()
}

/// The skills in `folder`: each a folder of its own holding a `SKILL.md`,
/// by name.
fn skills(folder: &Path) -> Vec<Command> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| {
            let text = std::fs::read_to_string(path.join("SKILL.md")).ok()?;
            let fallback = path.file_name()?.to_str()?;
            skill(&text, fallback)
        })
        .collect()
}

/// The command a `SKILL.md` makes: named as its front matter says, else as
/// its folder, `fallback`, and described as the front matter does.
fn skill(text: &str, fallback: &str) -> Option<Command> {
    let front = front_matter(text)?;
    let name = value(&front, "name").unwrap_or_else(|| fallback.to_string());
    if name.is_empty() || name.chars().any(char::is_whitespace) {
        return None;
    }
    Some(Command {
        description: value(&front, "description")?,
        name,
        argument_hint: String::new(),
    })
}

/// The lines between the `---` lines that open `text`.
fn front_matter(text: &str) -> Option<Vec<&str>> {
    let mut lines = text.lines();
    (lines.next()?.trim_end() == "---").then_some(())?;
    let front: Vec<&str> = lines
        .by_ref()
        .take_while(|l| l.trim_end() != "---")
        .collect();
    Some(front)
}

/// What the top-level `key` of the front matter holds: a plain or quoted
/// value on its line, or a block scalar (`>-`, `|`) on the indented lines
/// after it, which become one line.
fn value(front: &[&str], key: &str) -> Option<String> {
    let at = front.iter().position(|l| {
        l.strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    })?;
    let rest = front[at].split_once(':')?.1.trim();
    let text = if rest.starts_with(['>', '|']) {
        front[at + 1..]
            .iter()
            .take_while(|l| l.trim().is_empty() || l.starts_with([' ', '\t']))
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        unquoted(rest).to_string()
    };
    (!text.is_empty()).then_some(text)
}

/// `text` without the quotes around it.
fn unquoted(text: &str) -> &str {
    ["\"", "'"]
        .iter()
        .find_map(|q| text.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(text)
}

// Antigravity's interface handles its commands itself and lists them only in
// its documentation; keep this in step with it, leaving out the commands
// only its App has. Aliases are offered by their own names.
// https://antigravity.google/docs/cli/reference.md; `run-workflow` is a skill
// `agy` carries, which `agy acp` lists too.
pub(super) fn builtins() -> Vec<Command> {
    [
        ("add-dir", "Add a directory to the workspace", "<path>"),
        ("agents", "Switch agents and watch background subagents", ""),
        (
            "agy-customizations",
            "Create, fix or explain rules, skills, plugins, hooks and MCP servers",
            "[request]",
        ),
        (
            "antigravity-guide",
            "Answer questions about using Antigravity",
            "[question]",
        ),
        ("artifact", "Open the artifact review panel", ""),
        ("boost", "Run multi-agent deep reasoning", "<task>"),
        ("branch", "Branch the conversation", "[project_id]"),
        ("browser", "Delegate web tasks to a browser agent", "<task>"),
        ("btw", "Ask a side question in the background", "<query>"),
        ("changelog", "Show release notes", ""),
        ("clear", "Clear the terminal and start a conversation", ""),
        ("codesearch", "Search the code", "<query>"),
        (
            "compact",
            "Summarize the conversation to free context",
            "[message]",
        ),
        ("config", "Open the settings editor", ""),
        ("context", "Show context usage", ""),
        ("conversation", "Open the conversation picker", ""),
        ("copy", "Copy a response", "[n|btw]"),
        ("credits", "Show remaining AI credits", ""),
        ("cs", "Search the code", "<query>"),
        ("diff", "Inspect changes, turns and commits", ""),
        ("effort", "Set the reasoning effort", "[level]"),
        ("exit", "Close Antigravity", ""),
        ("feedback", "Send feedback", ""),
        ("fork", "Branch the conversation", "[project_id]"),
        (
            "goal",
            "Work until the goal is verified complete",
            "<objective>",
        ),
        (
            "grill-me",
            "Be interviewed about a plan before work starts",
            "[task]",
        ),
        ("help", "Show commands and shortcuts", ""),
        ("hooks", "Browse hooks", ""),
        ("keybindings", "Edit keyboard shortcuts", ""),
        (
            "learn",
            "Capture corrections as rules or skills",
            "[instruction]",
        ),
        ("logout", "Sign out", ""),
        ("mcp", "Manage MCP servers", ""),
        ("model", "Choose the model", ""),
        ("new", "Clear the terminal and start a conversation", ""),
        ("open", "Open a path in the system editor", "<path>"),
        ("permissions", "Manage tool permissions", ""),
        ("plan", "Draft an implementation plan", "[task]"),
        ("plugin", "Manage plugins", ""),
        ("plugins", "Manage plugins", ""),
        ("quit", "Close Antigravity", ""),
        ("quota", "Show model quota usage", ""),
        ("remote-control", "Toggle Remote Control", "[on/off]"),
        ("rename", "Name the conversation", "<name>"),
        ("resume", "Reopen a conversation", ""),
        ("rewind", "Roll the conversation back to a message", ""),
        (
            "run-workflow",
            "Write and run a dynamic workflow script",
            "",
        ),
        (
            "schedule",
            "Run a task once or on a schedule",
            "<when> <task>",
        ),
        ("search", "Search the code", "<query>"),
        ("settings", "Open the settings editor", ""),
        ("skills", "Browse skills; reload re-reads them", ""),
        ("statusline", "Customize the status bar", ""),
        ("swarm", "Run a swarm of workers and a verifier", "<task>"),
        ("switch", "Open the conversation picker", ""),
        ("tasks", "Manage background shell tasks", ""),
        ("teamwork", "Run collaborative multi-agent teams", "<task>"),
        ("title", "Set terminal title updates", "[on/off]"),
        ("undo", "Roll the conversation back to a message", ""),
        ("usage", "Show model quota usage", ""),
        ("voice", "Talk to the agent or dictate a prompt", ""),
    ]
    .into_iter()
    .map(|(name, description, argument_hint)| Command {
        name: name.into(),
        description: description.into(),
        argument_hint: argument_hint.into(),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, folder: &str, skill: &str, text: &str) {
        let dir = root.join(folder).join(skill);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), text).unwrap();
    }

    fn names(commands: &[Command]) -> Vec<&str> {
        commands.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn a_skill_is_named_and_described_by_its_front_matter() {
        let plain = "---\nname: deploy\ndescription: Deploy the service\n---\nbody\n";
        assert_eq!(
            skill(plain, "folder"),
            Some(Command {
                name: "deploy".into(),
                description: "Deploy the service".into(),
                argument_hint: String::new()
            })
        );
        let folded = "---\nname: \"grilling\"\ndescription: >-\n  Grill the user.\n  Use when asked.\n\nother: 1\n---\n";
        let got = skill(folded, "folder").unwrap();
        assert_eq!(got.name, "grilling");
        assert_eq!(got.description, "Grill the user. Use when asked.");
    }

    #[test]
    fn a_skill_without_a_name_takes_its_folder_s_and_one_without_a_description_is_left_out() {
        let text = "---\ndescription: 'Quoted'\n---\n";
        assert_eq!(skill(text, "folder").unwrap().name, "folder");
        assert_eq!(skill(text, "folder").unwrap().description, "Quoted");
        assert_eq!(skill("---\nname: x\n---\n", "x"), None);
        assert_eq!(skill("no front matter", "x"), None);
        assert_eq!(
            skill("---\nname: two words\ndescription: d\n---\n", "x"),
            None
        );
    }

    #[test]
    fn the_workspace_skills_are_found_from_the_directory_up_to_the_repository_root() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        let deep = repo.join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let skill = |name: &str, d: &str| format!("---\nname: {name}\ndescription: {d}\n---\n");
        write(&deep, ".agents/skills", "near", &skill("near", "Near"));
        write(&repo, ".agents/skills", "far", &skill("far", "Far"));
        write(&repo, ".agent/skills", "old", &skill("old", "Old"));
        write(&repo, "_agents/skills", "under", &skill("under", "Under"));
        write(
            &repo,
            ".agents/skills",
            "shadowed",
            &skill("near", "Shadowed"),
        );
        write(
            &repo,
            ".agents/workflows",
            "flow",
            &skill("flow", "Not a skill"),
        );
        write(
            root.path(),
            ".agents/skills",
            "outside",
            &skill("outside", "Beyond"),
        );
        let got = found(&deep, None);
        assert_eq!(names(&got), ["near", "far", "old", "under"]);
        assert_eq!(got[0].description, "Near");
    }

    #[test]
    fn the_user_s_skills_follow_the_workspace_s_and_builtins_are_not_offered_twice() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("work");
        let home = root.path().join("home");
        std::fs::create_dir_all(&dir).unwrap();
        let skill = |name: &str| format!("---\nname: {name}\ndescription: d\n---\n");
        write(&dir, ".agents/skills", "mine", &skill("mine"));
        write(&home, ".gemini/config/skills", "global", &skill("global"));
        write(&home, ".agents/skills", "shared", &skill("shared"));
        write(&home, ".agents/skills", "plan", &skill("plan"));
        write(&home, ".agents/skills", "mine", &skill("mine"));
        assert_eq!(
            names(&found(&dir, Some(&home))),
            ["mine", "global", "shared"]
        );
        assert_eq!(names(&found(&dir, None)), ["mine"]);
    }

    #[test]
    fn a_missing_directory_has_no_skills() {
        assert!(
            found(
                Path::new("/nonexistent/dir"),
                Some(Path::new("/nonexistent/home"))
            )
            .is_empty()
        );
    }

    #[test]
    fn the_catalog_has_each_command_once_and_no_blank_names() {
        let all = builtins();
        let unique: HashSet<_> = names(&all).into_iter().collect();
        assert_eq!(unique.len(), all.len());
        assert!(
            all.iter()
                .all(|c| !c.name.is_empty() && !c.description.is_empty())
        );
        assert!(unique.contains("plan") && unique.contains("compact") && unique.contains("quit"));
    }
}
