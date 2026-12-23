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
    /// The folder the work host keeps for the project, holding its tasks'
    /// folders; the project's own resources are kept for it.
    #[serde(default, skip_serializing_if = "crate::project::no_folder")]
    pub folder: PathBuf,
    /// Its bots, in the order they were made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bots: Vec<crate::bot::Bot>,
    /// The bots it starts on events from outside, at most one for each kind
    /// of event.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<crate::Trigger>,
}

fn no_folder(folder: &Path) -> bool {
    folder.as_os_str().is_empty()
}

/// A repository of a project: the root of its primary checkout, the
/// environment it is in, and the short name the project's tasks know it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Unique in its project, and fit to name a directory.
    pub alias: String,
    pub path: PathBuf,
    /// The environment the repository is in, by its id; none for the one
    /// whose work host keeps the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

impl Member {
    /// Whether the repository is in `environment`, `keeper` being the
    /// environment whose work host keeps the project.
    pub fn is_in(&self, environment: &crate::EnvironmentId, keeper: &crate::EnvironmentId) -> bool {
        match &self.environment {
            Some(id) => id.as_str() == environment.to_string(),
            None => environment == keeper,
        }
    }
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
    /// Why it stayed when the task ended, as work that would be lost; none
    /// while the task works or once nothing keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
}

/// What a worktree's reason for staying, [`TaskMember::kept`], says of commits
/// the main checkout does not hold: the words of the cleanup's reason for it,
/// which is what the reason is told by.
pub const NOT_IN_MAIN: &str = "not in the main checkout";

/// Whether the reason a task's worktree stayed names commits the main checkout
/// does not hold, as opposed to changes not committed, a lock or a missing
/// branch.
pub fn kept_unmerged(why: &str) -> bool {
    why.contains(NOT_IN_MAIN)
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

/// The most characters a task's title holds: it names the task wherever it
/// is shown, so it is decided short, and its request says the rest.
pub const TASK_TITLE_CHARS: usize = 25;

/// A task's title as given, trimmed, or none when it is empty or holds more
/// than [`TASK_TITLE_CHARS`] characters, however many bytes they take.
pub fn task_title(given: &str) -> Option<&str> {
    let title = given.trim();
    (!title.is_empty() && title.chars().count() <= TASK_TITLE_CHARS).then_some(title)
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
    /// Whether a local workspace belongs to this active project.
    pub fn includes_workspace(&self, root: &Path) -> bool {
        !self.archived
            && ((!no_folder(&self.folder) && root.starts_with(&self.folder))
                || self
                    .repositories
                    .iter()
                    .any(|m| m.environment.is_none() && m.path == root))
    }

    /// The repository the project knows as `alias`.
    pub fn member(&self, alias: &str) -> Option<&Member> {
        self.repositories.iter().find(|m| m.alias == alias)
    }

    /// The bot of the project `selector` names: its id, its name ignoring
    /// case, or the start of its id when one bot's id alone starts so.
    pub fn bot(&self, selector: &str) -> Option<&crate::bot::Bot> {
        let selector = selector.trim();
        if selector.is_empty() {
            return None;
        }
        self.bots
            .iter()
            .find(|b| b.id == selector)
            .or_else(|| {
                self.bots
                    .iter()
                    .find(|b| b.name.eq_ignore_ascii_case(selector))
            })
            .or_else(|| {
                let mut started = self.bots.iter().filter(|b| b.id.starts_with(selector));
                match (started.next(), started.next()) {
                    (Some(one), None) => Some(one),
                    _ => None,
                }
            })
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

/// The workspaces of `tree`, of `environment`, that no project of
/// `projects` not archived names, in the tree's order: each is listed as a
/// project of its own. The workspaces in a task's folder, of `tasks`, are
/// listed under the task instead, and those in the tasks' folder of a
/// project not archived are listed nowhere, so a task deleted leaves no
/// folder of its own at the top. `keeper` is the environment whose work host
/// keeps the projects.
pub fn unnamed(
    tree: &crate::Tree,
    environment: &crate::EnvironmentId,
    keeper: &crate::EnvironmentId,
    projects: &[Project],
    tasks: &[PathBuf],
) -> Vec<PathBuf> {
    let named = |root: &Path| {
        projects.iter().filter(|p| !p.archived).any(|p| {
            p.repositories
                .iter()
                .any(|m| m.path == root && m.is_in(environment, keeper))
        })
    };
    let tasks_kept = |root: &Path| {
        environment == keeper
            && projects.iter().filter(|p| !p.archived).any(|p| {
                !p.folder.as_os_str().is_empty() && root.starts_with(p.folder.join("tasks"))
            })
    };
    tree.workspaces
        .iter()
        .map(|ws| &ws.root)
        .filter(|root| {
            !named(root) && !tasks.iter().any(|dir| root.starts_with(dir)) && !tasks_kept(root)
        })
        .cloned()
        .collect()
}

#[test]
fn resources_follow_only_an_unambiguous_project() {
    let a = crate::testing::project("a", "A")
        .repo("/shared")
        .repo("/one")
        .folder("/a")
        .build();
    let b = crate::testing::project("b", "B")
        .repo("/shared")
        .folder("/b")
        .build();
    for (root, expected) in [
        ("/shared", "/shared"),
        ("/one", "/a"),
        ("/other", "/other"),
        ("/a/tasks/t", "/a"),
        ("/b/bots/b", "/b"),
    ] {
        assert_eq!(
            resource_root(&[a.clone(), b.clone()], Path::new(root)),
            Path::new(expected)
        );
    }
}

/// Shared repositories keep their own resources unless a project was named.
pub fn resource_root<'a>(projects: &'a [Project], root: &'a Path) -> &'a Path {
    let mut owners = projects
        .iter()
        .filter(|p| !no_folder(&p.folder) && p.includes_workspace(root));
    match (owners.next(), owners.next()) {
        (Some(owner), None) => &owner.folder,
        _ => root,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_s_title_is_at_most_twenty_five_characters_however_many_bytes() {
        assert_eq!(task_title("  会員編集  "), Some("会員編集"));
        let full = "会".repeat(25);
        assert_eq!(task_title(&full), Some(full.as_str()));
        assert_eq!(task_title(&"会".repeat(26)), None);
        assert_eq!(
            task_title("abcdefghijabcdefghijabcde"),
            Some("abcdefghijabcdefghijabcde")
        );
        assert_eq!(task_title("abcdefghijabcdefghijabcdef"), None);
        assert_eq!(task_title(" \t"), None);
    }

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
                environment: None,
            }],
            archived: false,
            folder: PathBuf::new(),
            bots: Vec::new(),
            triggers: Vec::new(),
        };
        assert_eq!(project.member("api").unwrap().path, Path::new("/src/api"));
        assert!(project.member("web").is_none());
    }

    mod filing {
        use super::super::*;
        use crate::EnvironmentId;
        use crate::testing::{project, session, tree};

        fn here() -> EnvironmentId {
            EnvironmentId::new("here")
        }

        fn sample() -> crate::Tree {
            tree()
                .session(session("a").cwd("/api"))
                .session(session("b").cwd("/web"))
                .session(session("c").cwd("/notes"))
                .session(session("d").cwd("/scratch"))
                .checkout("/api", "/api", "main")
                .checkout("/web", "/web", "main")
                .found("/notes", None)
                .scratch("/scratch")
                .build()
        }

        fn unnamed_here(projects: &[Project], tasks: &[PathBuf]) -> Vec<PathBuf> {
            unnamed(&sample(), &here(), &here(), projects, tasks)
        }

        #[test]
        fn what_no_project_names_is_listed_as_a_project_of_its_own() {
            let projects = [project("p1", "EC").repo("/api").build()];
            assert_eq!(
                unnamed_here(&projects, &[]),
                [PathBuf::from("/notes"), "/web".into(), "/scratch".into()]
            );
        }

        #[test]
        fn an_archived_project_names_none_of_its_repositories() {
            let projects = [project("p1", "EC").repo("/api").archived().build()];
            assert_eq!(unnamed_here(&projects, &[]).len(), 4);
        }

        #[test]
        fn a_repository_is_named_only_in_its_own_environment() {
            let there = EnvironmentId::new("there");
            let projects = [project("p1", "EC").repo_in("/web", "there").build()];
            assert!(unnamed_here(&projects, &[]).contains(&PathBuf::from("/web")));
            let unnamed_there = unnamed(&sample(), &there, &here(), &projects, &[]);
            assert!(!unnamed_there.contains(&PathBuf::from("/web")));
        }

        #[test]
        fn a_repository_of_the_keeping_environment_names_none() {
            let member = Member {
                alias: "api".into(),
                path: "/api".into(),
                environment: None,
            };
            assert!(member.is_in(&here(), &here()));
            assert!(!member.is_in(&EnvironmentId::new("there"), &here()));
        }

        #[test]
        fn a_task_s_folder_is_listed_as_no_project() {
            let t = tree()
                .session(session("lead").cwd("/tasks/t1"))
                .found("/tasks/t1", None)
                .build();
            assert!(unnamed(&t, &here(), &here(), &[], &[PathBuf::from("/tasks/t1")]).is_empty());
        }

        #[test]
        fn a_folder_left_by_a_deleted_task_is_listed_as_no_project() {
            let t = tree()
                .session(session("lead").cwd("/data/p1/tasks/gone"))
                .session(session("work").cwd("/data/p1/tasks/gone/api"))
                .session(session("old").cwd("/data/p2/tasks/old"))
                .found("/data/p1/tasks/gone", None)
                .checkout(
                    "/data/p1/tasks/gone/api",
                    "/data/p1/tasks/gone/api",
                    "tsumugi/gone",
                )
                .found("/data/p2/tasks/old", None)
                .build();
            let projects = [
                project("p1", "EC").folder("/data/p1").build(),
                project("p2", "Old").folder("/data/p2").archived().build(),
            ];
            assert_eq!(
                unnamed(&t, &here(), &here(), &projects, &[]),
                [PathBuf::from("/data/p2/tasks/old")],
                "an archived project's tasks leave their folders listed"
            );
            let there = EnvironmentId::new("there");
            assert_eq!(unnamed(&t, &there, &here(), &projects, &[]).len(), 3);
        }
    }
}
