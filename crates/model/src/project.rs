//! A product the user names: the repositories it is made of, each by
//! reference, and the tasks done on it.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The longest a name, an alias and a description may be.
pub const MAX_NAME: usize = 128;
pub const MAX_ALIAS: usize = 64;
pub const MAX_DESCRIPTION: usize = 4096;

/// A project as the work host keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Opaque and never changed, whatever the project is called.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// In the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<Member>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

/// A repository of a project: the root of its primary checkout, and the
/// short name the project's tasks know it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Unique in its project, and fit to name a directory.
    pub alias: String,
    pub path: PathBuf,
}

/// A repository a task changes: the worktree the work host made of it in the
/// task's folder, on a branch of the task's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMember {
    pub alias: String,
    pub path: PathBuf,
    pub branch: String,
    /// The commit it was made from; empty until it is made.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base: String,
    /// Made and set up, so the task's work can go on in it.
    pub ready: bool,
    /// Why it could not be made or set up, until it is tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A main checkout kept at a task's worktree of its repository, so what the
/// user runs there runs the task's work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sync {
    /// The main checkout, by its path: the project's repository.
    pub repository: PathBuf,
    /// The task, by its id.
    pub task: String,
    pub alias: String,
    /// The task's worktree it follows.
    pub worktree: PathBuf,
    /// Where the main checkout stood before, to go back to.
    pub before: SyncBefore,
    /// What it was last given, as a Git tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<String>,
    /// Why it follows the worktree no more, when it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Where a main checkout stood before it was synced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBefore {
    /// The branch it had checked out; none when its HEAD was detached.
    pub branch: Option<String>,
    pub head: String,
}

/// The branch a task's worktrees are made on: `tsumugi/` and the words of
/// `title` Git can carry, ended by the start of the task's `id`, so no two
/// tasks share one.
pub fn task_branch(title: &str, id: &str) -> String {
    let mut words: Vec<String> = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut length = 0;
    words.retain(|w| {
        length += w.len() + 1;
        length <= 40
    });
    let short: String = id.chars().take(8).collect();
    if words.is_empty() {
        format!("tsumugi/task-{short}")
    } else {
        format!("tsumugi/{}-{short}", words.join("-"))
    }
}

impl Project {
    /// The repository the project knows as `alias`.
    pub fn member(&self, alias: &str) -> Option<&Member> {
        self.repositories.iter().find(|m| m.alias == alias)
    }
}

/// Why `name` cannot name a project, if it cannot.
pub fn refuse_name(name: &str) -> Option<&'static str> {
    (name.trim().is_empty() || name.len() > MAX_NAME)
        .then_some("A project needs a name of 1–128 bytes")
}

/// Why `description` cannot describe a project, if it cannot.
pub fn refuse_description(description: &str) -> Option<&'static str> {
    (description.len() > MAX_DESCRIPTION).then_some("A description is at most 4096 bytes")
}

/// Why `alias` cannot name a repository of a project, if it cannot: it
/// names a directory in each task's folder, beside what Tsumugi writes there.
pub fn refuse_alias(alias: &str) -> Option<&'static str> {
    let fits = !alias.is_empty()
        && alias.len() <= MAX_ALIAS
        && alias
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !alias.starts_with(['.', '-']);
    if !fits {
        return Some(
            "An alias is 1–64 letters, digits, '-', '_' or '.', and starts with a letter, a digit or '_'",
        );
    }
    let reserved = ["agents.md", "claude.md"];
    reserved
        .iter()
        .any(|word| alias.eq_ignore_ascii_case(word))
        .then_some("This alias names a file Tsumugi writes in a task's folder")
}

/// The alias a repository at `path` is given when none is: its directory's
/// name, with what an alias cannot hold made `-`.
pub fn alias_for(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut alias: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    while alias.starts_with(['.', '-']) {
        alias.remove(0);
    }
    alias.truncate(MAX_ALIAS);
    if refuse_alias(&alias).is_some() {
        return "repository".into();
    }
    alias
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alias_is_a_plain_directory_name() {
        for good in ["frontend", "api_v2", "web.app", "_infra", "A1"] {
            assert_eq!(refuse_alias(good), None, "{good}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".tsumugi",
            "-x",
            "a/b",
            "a\\b",
            "has space",
            "日本",
            &"a".repeat(65),
        ] {
            assert!(refuse_alias(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn an_alias_cannot_take_the_name_of_a_file_tsumugi_writes() {
        for reserved in ["AGENTS.md", "agents.md", "CLAUDE.md"] {
            assert!(refuse_alias(reserved).is_some(), "{reserved}");
        }
    }

    #[test]
    fn a_repository_is_given_its_directory_s_name_made_fit_for_an_alias() {
        let cases = [
            ("/src/frontend", "frontend"),
            ("/src/my app", "my-app"),
            ("/src/.dotfiles", "dotfiles"),
            ("/src/日本", "repository"),
            ("/", "repository"),
        ];
        for (path, want) in cases {
            assert_eq!(alias_for(Path::new(path)), want, "{path}");
            assert_eq!(refuse_alias(&alias_for(Path::new(path))), None);
        }
    }

    #[test]
    fn a_task_s_branch_is_named_after_its_title_and_kept_apart_by_its_id() {
        let id = "1a2b3c4d5e6f";
        assert_eq!(
            task_branch("Add member editing", id),
            "tsumugi/add-member-editing-1a2b3c4d"
        );
        assert_eq!(task_branch("会員編集", id), "tsumugi/task-1a2b3c4d");
        let long = task_branch(&"word ".repeat(30), id);
        assert!(long.len() <= "tsumugi/".len() + 40 + 9, "{long}");
        assert_ne!(
            task_branch("Same", "aaaaaaaa"),
            task_branch("Same", "bbbbbbbb")
        );
    }

    #[test]
    fn a_name_is_needed_and_bounded() {
        assert_eq!(refuse_name("EC Platform"), None);
        assert!(refuse_name("  ").is_some());
        assert!(refuse_name(&"n".repeat(129)).is_some());
        assert_eq!(refuse_description(""), None);
        assert!(refuse_description(&"d".repeat(4097)).is_some());
    }

    #[test]
    fn a_member_is_found_by_its_alias() {
        let project = Project {
            id: "p".into(),
            name: "EC".into(),
            description: String::new(),
            repositories: vec![Member {
                alias: "api".into(),
                path: "/src/api".into(),
            }],
            archived: false,
        };
        assert_eq!(project.member("api").unwrap().path, Path::new("/src/api"));
        assert!(project.member("web").is_none());
    }
}
