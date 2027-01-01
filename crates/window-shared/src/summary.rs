//! Counts beside a tree heading, read from the same states as its rows.

use tsumugi_core::completion::Completions;
use tsumugi_core::standing::{self, Replies, Standing};
use tsumugi_core::tree::{
    self,
    nav::{self, Heading, Item, ProjectPart},
};
use tsumugi_model::{TerminalProgram, Tree, github::Listing};
use tsumugi_protocol::WorkSnapshot;

use std::path::Path;
use tsumugi_core::{
    icons::Icon,
    sidebar::{Counts, Identity, Row},
};
use tsumugi_model::{LocalIssue, project::Project};

/// How many rows a heading of a project or of GitHub has, open or folded.
/// `keeper` keeps the projects, `work` the repository.
pub fn heading_total(
    keeper: Option<&WorkSnapshot>,
    work: Option<&WorkSnapshot>,
    item: &Item,
) -> Option<u64> {
    let total = match item {
        Item::ProjectPart(_, id, part) => {
            let project = tree::listed_projects(keeper).iter().find(|p| p.id == *id);
            let issues = |started: bool| {
                tree::listed_issues(keeper)
                    .iter()
                    .filter(|i| i.project.as_deref() == Some(id.as_str()) && !i.hidden)
                    .filter(|i| i.was_started() == started)
                    .count()
            };
            match part {
                ProjectPart::Tasks => issues(true),
                ProjectPart::Issues => issues(false),
                ProjectPart::Repositories => project.map_or(0, |p| p.repositories.len()),
                ProjectPart::Bots => project.map_or(0, |p| p.bots.len()),
                ProjectPart::Resources => project
                    .filter(|p| !p.folder.as_os_str().is_empty())
                    .map_or(0, |p| {
                        tree::listed_resources(keeper)
                            .iter()
                            .filter(|r| r.project == p.folder)
                            .count()
                    }),
            }
        }
        // Nothing is said of a listing with no item, or not read yet.
        Item::GitHub(_, root, listing) => {
            let known = tree::github(work, root)
                .and_then(|r| r.count(*listing))
                .unwrap_or_default();
            let own = if *listing == Listing::Issues {
                nav::issues_in(tree::listed(work), root, tree::listed_issues(work)).len()
            } else {
                0
            };
            return Some(known + own as u64).filter(|n| *n > 0);
        }
        _ => return None,
    };
    Some(total as u64)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub sessions: usize,
    pub terminals: usize,
    pub neovims: usize,
    /// How many stand as each, one per word, those that need the user first.
    pub states: Vec<(Standing, usize)>,
}

impl Summary {
    pub fn is_empty(&self) -> bool {
        self.sessions == 0 && self.terminals == 0 && self.neovims == 0
    }

    fn count(&mut self, standing: Standing) {
        if standing.mark().is_none() {
            return;
        }
        if let Some((_, count)) = self
            .states
            .iter_mut()
            .find(|(s, _)| s.word == standing.word)
        {
            *count += 1;
        } else {
            // What a dialog waits on, and a reply, are told in each row; a
            // count says only that they wait.
            let counted = Standing {
                tip: standing.word.to_owned(),
                ..standing
            };
            self.states.push((counted, 1));
        }
    }

    fn count_terminal(&mut self, terminal: &tsumugi_model::TerminalSession, marks: &Completions) {
        match terminal.program {
            TerminalProgram::Neovim => self.neovims += 1,
            TerminalProgram::Shell | TerminalProgram::Command => self.terminals += 1,
        }
        if let Some(state) = marks.terminal_state(terminal) {
            self.count(standing::of_state(state));
        }
    }

    fn sort_states(&mut self) {
        self.states.sort_by_key(|(s, _)| match s.word {
            "waiting" => 0,
            "failed" | "exited" => 1,
            "working" => 2,
            "done" => 3,
            "background" => 4,
            "starting" => 5,
            _ => 6,
        });
    }

    pub fn label(&self) -> String {
        let mut label = format!(
            "{} sessions, {} terminals, {} Neovims",
            self.sessions, self.terminals, self.neovims
        );
        for (standing, count) in &self.states {
            label.push_str(&format!(", {count} {}", standing.word));
        }
        label
    }
}

/// Only the keeper's bot headings group terminals across worktrees.
pub fn bot_heading(
    tree: &Tree,
    projects: &[Project],
    marks: &Completions,
    row: &Item,
) -> Option<Summary> {
    let Item::Heading(_, path, kind @ (Heading::Terminals | Heading::Neovim)) = row else {
        return None;
    };
    let bot = projects
        .iter()
        .filter(|p| !p.archived)
        .flat_map(|p| &p.bots)
        .find(|bot| bot.is_home(path))?;
    let (_, terminals) = nav::bot_terminals(tree, &bot.home)
        .into_iter()
        .find(|(h, _)| h == kind)?;
    let mut summary = Summary::default();
    for terminal in terminals {
        summary.count_terminal(terminal, marks);
    }
    summary.sort_states();
    Some(summary)
}

/// The caller supplies the full tree for an environment, the filtered tree
/// for rows under it. Folds do not affect the work counted here.
pub fn summarize(
    tree: &Tree,
    replies: Replies,
    marks: &Completions,
    row: &Item,
) -> Option<Summary> {
    let folder = match row {
        Item::InTask(_, own) => match own.as_ref() {
            Item::Heading(_, path, _)
                if !tree
                    .workspaces
                    .iter()
                    .any(|ws| ws.git && ws.worktrees.iter().any(|w| w.worktree.path == *path)) =>
            {
                Some(path.as_path())
            }
            _ => None,
        },
        _ => None,
    };
    let row = row.own();
    let heading = match row {
        Item::Project(..) | Item::Workspace(..) | Item::Worktree(..) => None,
        Item::Across(_, _, heading) | Item::Heading(_, _, heading)
            if !matches!(heading, Heading::Files | Heading::Browser) =>
        {
            Some(*heading)
        }
        _ => return None,
    };
    let mut summary = Summary::default();
    for workspace in &tree.workspaces {
        if matches!(row, Item::Workspace(_, root) | Item::Across(_, root, _) if *root != workspace.root)
        {
            continue;
        }
        for worktree in &workspace.worktrees {
            if let Some(folder) = folder {
                if workspace.git || !worktree.worktree.path.starts_with(folder) {
                    continue;
                }
            } else if matches!(row, Item::Worktree(_, path) | Item::Heading(_, path, _) if *path != worktree.worktree.path)
            {
                continue;
            }
            if heading.is_none() || heading == Some(Heading::Sessions) {
                for session in &worktree.sessions {
                    summary.sessions += 1;
                    summary.count(standing::of(session, replies));
                }
            }
            if heading != Some(Heading::Sessions) {
                let listed = heading.map(|h| nav::under(row.environment(), worktree, h, &[]));
                for terminal in &worktree.terminals {
                    if listed.as_ref().is_some_and(|rows| {
                        !rows.contains(&Item::Terminal(row.environment().clone(), terminal.id))
                    }) {
                        continue;
                    }
                    summary.count_terminal(terminal, marks);
                }
            }
        }
    }
    summary.sort_states();
    Some(summary)
}

/// The part of `tree`, of the environment keeping the projects, the
/// project `id` lists, the workspaces of its tasks' folders too, for its row
/// to count all its work there.
pub fn project_tree(tree: &Tree, projects: &[Project], issues: &[LocalIssue], id: &str) -> Tree {
    let tasks: Vec<std::path::PathBuf> = issues
        .iter()
        .filter(|i| i.project.as_deref() == Some(id))
        .map(|i| i.dir.clone())
        .collect();
    let roots: Vec<&std::path::Path> = projects
        .iter()
        .filter(|p| p.id == id && !p.archived)
        .flat_map(|p| p.repositories.iter())
        .filter(|m| m.environment.is_none())
        .map(|m| m.path.as_path())
        .collect();
    Tree {
        workspaces: tree
            .workspaces
            .iter()
            .filter(|ws| {
                roots.contains(&ws.root.as_path())
                    || tasks.iter().any(|dir| ws.root.starts_with(dir))
            })
            .cloned()
            .collect(),
    }
}
/// How a session's second line reads. In the whole tree, which lists a
/// session by where it runs, it says who started it; under the active work,
/// which lists it under its starter, where it runs.
pub fn session_meta(tree: &Tree, session: &tsumugi_model::Session, nested: bool) -> String {
    let started = (!nested)
        .then(|| match &session.requester {
            Some(requester) => Some(format!("Requested by {}", requester.name)),
            None => session.parent.and_then(|by| {
                tree.sessions()
                    .find(|(_, s)| s.delegation == Some(by))
                    .map(|(_, s)| format!("Started by {}", s.name))
            }),
        })
        .flatten();
    card_meta([
        session.code.as_ref().map(ToString::to_string),
        Some(started.unwrap_or_else(|| short_dir(&session.cwd))),
    ])
}
/// A directory by its own name and the one it is in.
pub fn short_dir(path: &Path) -> String {
    let mut parts: Vec<_> = path
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.reverse();
    parts.join("/")
}
/// What the second line of a two-line row says after its agent's icon: its
/// code, then where it runs or who started it.
pub fn card_meta(parts: [Option<String>; 2]) -> String {
    parts
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}
pub fn summary(c: &Counts) -> impl Iterator<Item = (usize, &'static str, Icon, &'static str)> {
    [
        (c.active(), "agent-total active", Icon::Loader, "run"),
        (c.waiting, "agent-total waiting", Icon::Bell, "wait"),
        (c.failed, "agent-total failed", Icon::AlertTriangle, "fail"),
        (c.idle + c.resting, "agent-total idle", Icon::Circle, "idle"),
    ]
    .into_iter()
    .filter(|(n, _, _, label)| !matches!(*label, "wait" | "fail") || *n > 0)
}
/// The states a project's heading counts: those it has any of.
pub fn project_counts(
    c: &Counts,
) -> impl Iterator<Item = (usize, &'static str, Icon, &'static str)> {
    summary(c).filter(|(n, ..)| *n > 0)
}
pub fn row_name(row: &Row) -> String {
    row.session
        .as_ref()
        .map(|s| s.name.clone())
        .unwrap_or_else(|| match &row.key.identity {
            Identity::Parent(id) => format!("Parent {}", &id[..id.len().min(8)]),
            Identity::Session(id) => id.clone(),
            Identity::Project(_) => row.heading.clone().unwrap_or_default(),
        })
}
/// What the second line of a session says after its agent's icon: its code,
/// then what is under it, who requested it, or where it runs. The guide line
/// says who started it.
pub fn agent_meta(row: &Row) -> String {
    let session = row.session.as_ref();
    let last = if row.children > 0 {
        Some("Family".to_owned())
    } else {
        session.map(|s| match &s.requester {
            Some(requester) => format!("Requested by {}", requester.name),
            None => short_dir(&s.cwd),
        })
    };
    card_meta([
        session.and_then(|s| s.code.as_ref().map(ToString::to_string)),
        last,
    ])
}
#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::completion::{Completions, Viewed};
    use tsumugi_core::tree::nav::{self, Heading, Item};
    use tsumugi_model::testing::{session, shell, tree};
    use tsumugi_model::{EnvironmentId, State, TerminalProgram, Wait};

    /// What each state of the summary stands for, as words, and how many.
    fn words(summary: &Summary) -> Vec<(&'static str, usize)> {
        summary.states.iter().map(|(s, n)| (s.word, *n)).collect()
    }

    /// A host that judges the turns that ended of `ids` to wait for a reply.
    fn replying(ids: &[&str]) -> std::collections::BTreeSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    fn environment() -> EnvironmentId {
        EnvironmentId::unbound()
    }

    #[test]
    fn bot_headings_count_subfolders_and_file_editors_only_in_their_own_home() {
        let projects = [tsumugi_model::testing::project("p", "P")
            .bot("b", "Bot", "/bot")
            .build()];
        let mut editor = shell(3, "/bot/memory");
        editor.program = TerminalProgram::Neovim;
        editor.file = Some("/bot/MEMORY.md".into());
        let tree = tree()
            .found("/bot", None)
            .found("/bot/memory", None)
            .found("/bot2", None)
            .terminal(shell(1, "/bot"))
            .terminal(shell(2, "/bot/memory"))
            .terminal(editor)
            .terminal(shell(4, "/bot2"))
            .build();
        let counts = |kind| {
            let row = Item::Heading(environment(), "/bot".into(), kind);
            let s = bot_heading(&tree, &projects, &Completions::default(), &row).unwrap();
            (s.sessions, s.terminals, s.neovims)
        };
        assert_eq!(counts(Heading::Terminals), (0, 2, 0));
        assert_eq!(counts(Heading::Neovim), (0, 0, 1));
        let bot = Item::Bot(environment(), "p".into(), "b".into());
        assert!(bot_heading(&tree, &projects, &Completions::default(), &bot).is_none());
    }

    #[test]
    fn a_task_folder_heading_counts_its_subfolders_but_not_its_worktrees() {
        let tree = tree()
            .found("/task", None)
            .found("/task/sub", None)
            .checkout("/task/repo", "/repo", "branch")
            .session(session("one").cwd("/task"))
            .session(session("two").cwd("/task/sub"))
            .session(session("three").cwd("/task/repo"))
            .build();
        let row = Item::InTask(
            "t".into(),
            Box::new(Item::Heading(
                environment(),
                "/task".into(),
                Heading::Sessions,
            )),
        );
        assert_eq!(
            summarize(&tree, Some(&replying(&[])), &Completions::default(), &row)
                .unwrap()
                .sessions,
            2
        );
    }

    #[test]
    fn idle_work_keeps_its_totals_without_redundant_state_counts() {
        let mut command = shell(1, "/api");
        command.state = Some(State::Done);
        let tree = tree()
            .session(session("idle").cwd("/api").state(State::Idle))
            .session(session("seen").cwd("/api").state(State::Done))
            .terminal(command)
            .build();
        let marks = Completions::default()
            .updated(&tree, Some(Viewed::Session("seen")))
            .updated(&tree, Some(Viewed::Terminal(1)));
        for row in [
            Item::Project(environment(), "p1".into()),
            Item::Workspace(environment(), "/api".into()),
            Item::Worktree(environment(), "/api".into()),
            Item::Heading(environment(), "/api".into(), Heading::Sessions),
            Item::Across(environment(), "/api".into(), Heading::Terminals),
        ] {
            let summary = summarize(&tree, Some(&replying(&[])), &marks, &row).unwrap();
            assert!(!summary.is_empty());
            assert!(summary.states.is_empty(), "{row:?}: {summary:?}");
            assert!(!summary.label().contains("idle"));
        }
        let summary = summarize(
            &tree,
            Some(&replying(&[])),
            &marks,
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!((summary.sessions, summary.terminals), (2, 1));
    }

    #[test]
    fn parent_summaries_count_each_session_once_across_worktrees() {
        let tree = tree()
            .session(session("run").cwd("/api").state(State::Working))
            .session(
                session("wait")
                    .cwd("/api/topic")
                    .state(State::Waiting(Wait::Input)),
            )
            .session(session("elsewhere").cwd("/web").state(State::Failed))
            .checkout("/api", "/api", "main")
            .checkout("/api/topic", "/api", "topic")
            .build();
        let marks = Completions::default();
        let summary = summarize(
            &tree,
            Some(&replying(&[])),
            &marks,
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!(summary.sessions, 3);
        assert_eq!(summary.terminals, 0);
        assert_eq!(
            words(&summary),
            vec![("waiting", 1), ("failed", 1), ("working", 1)]
        );
        for row in [
            Item::Workspace(environment(), "/api".into()),
            Item::Across(environment(), "/api".into(), Heading::Sessions),
        ] {
            let summary = summarize(&tree, Some(&replying(&[])), &marks, &row).unwrap();
            assert_eq!(summary.sessions, 2);
            assert_eq!(words(&summary), vec![("waiting", 1), ("working", 1)]);
        }
        let summary = summarize(
            &tree,
            Some(&replying(&[])),
            &marks,
            &Item::Worktree(environment(), "/api/topic".into()),
        )
        .unwrap();
        assert_eq!(summary.sessions, 1);
        assert_eq!(words(&summary), vec![("waiting", 1)]);
    }

    #[test]
    fn headings_use_the_filtered_scope_but_an_environment_can_use_all_work() {
        let full = tree()
            .session(
                session("keep")
                    .name("keep")
                    .cwd("/api")
                    .state(State::Working),
            )
            .session(
                session("hide")
                    .name("hide")
                    .cwd("/api")
                    .state(State::Failed),
            )
            .build();
        let narrowed = nav::narrowed(&full, "keep");
        let marks = Completions::default();
        let row = Item::Heading(environment(), "/api".into(), Heading::Sessions);
        let summary = summarize(&narrowed, Some(&replying(&[])), &marks, &row).unwrap();
        assert_eq!(summary.sessions, 1);
        assert_eq!(words(&summary), vec![("working", 1)]);
        assert_eq!(
            summarize(
                &full,
                Some(&replying(&[])),
                &marks,
                &Item::Project(environment(), "p1".into())
            )
            .unwrap()
            .sessions,
            2
        );
    }

    #[test]
    fn summaries_group_wait_reasons_and_keep_special_states_distinct() {
        let tree = tree()
            .session(
                session("permission")
                    .cwd("/api")
                    .state(State::Waiting(Wait::Permission)),
            )
            .session(
                session("input")
                    .cwd("/api")
                    .state(State::Waiting(Wait::Input)),
            )
            .session(session("starting").cwd("/api").state(State::Starting))
            .session(session("background").cwd("/api").state(State::Background))
            .session(session("idle").cwd("/api").state(State::Idle))
            .session(session("done").cwd("/api").state(State::Done))
            .build();
        let marks = Completions::default().updated(&tree, Some(Viewed::Session("done")));
        let summary = summarize(
            &tree,
            Some(&replying(&[])),
            &marks,
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!(summary.sessions, 6);
        assert_eq!(
            words(&summary),
            vec![("waiting", 2), ("background", 1), ("starting", 1)]
        );
        // The turn that ended is counted waiting once it waits for a reply.
        let asked = summarize(
            &tree,
            Some(&replying(&["done"])),
            &Completions::default(),
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!(
            words(&asked),
            vec![("waiting", 3), ("background", 1), ("starting", 1)]
        );
    }

    #[test]
    fn terminal_headings_count_only_their_rows_and_use_acknowledged_states() {
        let mut running = shell(1, "/api");
        running.state = Some(State::Working);
        let mut done = shell(2, "/api");
        done.state = Some(State::Done);
        let mut editor = shell(3, "/api");
        editor.program = TerminalProgram::Neovim;
        editor.file = Some("/api/readme.md".into());
        editor.state = Some(State::Failed);
        let tree = tree()
            .terminal(running)
            .terminal(done)
            .terminal(editor)
            .terminal(shell(4, "/api"))
            .build();
        let marks = Completions::default().updated(&tree, Some(Viewed::Terminal(2)));
        let row = Item::Heading(environment(), "/api".into(), Heading::Terminals);
        let summary = summarize(&tree, Some(&replying(&[])), &marks, &row).unwrap();
        assert_eq!(summary.sessions, 0);
        assert_eq!(summary.terminals, 3);
        assert_eq!(words(&summary), vec![("working", 1)]);
        let all = summarize(
            &tree,
            Some(&replying(&[])),
            &marks,
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!(all.terminals, 3);
        assert_eq!(all.neovims, 1);
        assert!(words(&all).contains(&("failed", 1)));
    }

    #[test]
    fn neovims_do_not_count_as_terminals_in_parent_summaries() {
        let mut editor = shell(2, "/api");
        editor.program = TerminalProgram::Neovim;
        let mut on_file = editor.clone();
        on_file.id = 3;
        on_file.file = Some("/api/readme.md".into());
        let tree = tree()
            .session(session("agent").cwd("/api").state(State::Working))
            .terminal(shell(1, "/api"))
            .terminal(editor)
            .terminal(on_file)
            .build();
        let summary = summarize(
            &tree,
            Some(&replying(&[])),
            &Completions::default(),
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!(summary.sessions, 1);
        assert_eq!(summary.terminals, 1);
        assert_eq!(words(&summary), vec![("working", 1)]);
        assert_eq!(
            summary.label(),
            "1 sessions, 1 terminals, 2 Neovims, 1 working"
        );
    }

    #[test]
    fn each_program_heading_counts_only_its_kind_and_state() {
        let mut terminal = shell(1, "/api");
        terminal.state = Some(State::Failed);
        let mut editor = shell(2, "/api");
        editor.program = TerminalProgram::Neovim;
        editor.state = Some(State::Working);
        let tree = tree()
            .session(
                session("agent")
                    .cwd("/api")
                    .state(State::Waiting(Wait::Input)),
            )
            .terminal(terminal)
            .terminal(editor)
            .build();
        for (heading, counts, states) in [
            (Heading::Sessions, (1, 0, 0), vec![("waiting", 1)]),
            (Heading::Terminals, (0, 1, 0), vec![("failed", 1)]),
            (Heading::Neovim, (0, 0, 1), vec![("working", 1)]),
        ] {
            for row in [
                Item::Heading(environment(), "/api".into(), heading),
                Item::Across(environment(), "/api".into(), heading),
            ] {
                let summary =
                    summarize(&tree, Some(&replying(&[])), &Completions::default(), &row).unwrap();
                assert_eq!(
                    (summary.sessions, summary.terminals, summary.neovims),
                    counts
                );
                assert_eq!(words(&summary), states);
            }
        }
        let all = summarize(
            &tree,
            Some(&replying(&[])),
            &Completions::default(),
            &Item::Project(environment(), "p1".into()),
        )
        .unwrap();
        assert_eq!((all.sessions, all.terminals, all.neovims), (1, 1, 1));
        assert_eq!(all.states.iter().map(|(_, count)| count).sum::<usize>(), 3);
    }

    #[test]
    fn empty_scopes_have_no_badges_and_leaves_and_files_have_no_summary() {
        let tree = tree().build();
        let marks = Completions::default();
        assert!(
            summarize(
                &tree,
                Some(&replying(&[])),
                &marks,
                &Item::Project(environment(), "p1".into())
            )
            .unwrap()
            .is_empty()
        );
        for row in [
            Item::Heading(environment(), "/api".into(), Heading::Files),
            Item::Session(environment(), "missing".into()),
        ] {
            assert!(summarize(&tree, Some(&replying(&[])), &marks, &row).is_none());
        }
    }
}
