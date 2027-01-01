//! What the tree shows of the work: the sessions and terminals there are
//! and the worktrees they run in, what git says of the files of each
//! worktree whose files are listed, and what each directory listed holds.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::files::Entry;
use tsumugi_model::github::{self, Listing};
use tsumugi_model::project::Project;
use tsumugi_model::repository::{Marks, Standing};
use tsumugi_model::{Interrupted, Session, TerminalSession, Tree};

/// What the tree shows that the host keeps read while it is shown. The
/// sessions are listed whatever the tree shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeSight {
    /// Whether every worktree git knows of is listed, those where nothing
    /// runs too.
    pub every_worktree: bool,
    /// The worktrees whose files are listed, whose marks are read.
    pub marked: BTreeSet<PathBuf>,
    /// The directories whose entries are listed.
    pub listed: BTreeSet<PathBuf>,
    /// The repositories, by their root, whose listings on GitHub are open.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub github: BTreeSet<(PathBuf, Listing)>,
}

/// What the host read for the tree.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TreeWork {
    /// Whether a shell has work, by daemon id. Missing means unknown.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shell_busy: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_issues: Vec<tsumugi_model::LocalIssue>,
    /// Pull requests linked to tasks or local issues, by the local issue id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub linked_pulls: BTreeMap<String, Vec<github::LinkedPull>>,
    /// The projects the user named, archived ones too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<tsumugi_model::project::Project>,
    /// The main checkouts kept at a task's worktrees.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub syncs: Vec<tsumugi_model::project::Sync>,
    /// What each project keeps as its resources.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<tsumugi_model::Resource>,
    /// What each project keeps as its saved commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_commands: Vec<tsumugi_model::SavedCommand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout_templates: Vec<tsumugi_model::LayoutTemplate>,
    /// What each worktree says of how its work stands, by its path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<tsumugi_model::Checkpoint>,
    /// The schedules the host runs, with when each is next due.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<tsumugi_model::Schedule>,
    /// What the runs of the schedules reported, the newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<tsumugi_model::Report>,
    /// What needed the user, as the host keeps it, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<tsumugi_model::Notice>,
    /// The wait of each session that waits on the user, by its id: a number
    /// the host gave as the session began to wait, never given twice by one
    /// run of the host, so an answer can name the wait it answers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub waits: BTreeMap<String, u64>,
    /// Among the sessions whose turn ended, those that wait for the user's
    /// reply; the others only reported. None from a host that does not
    /// judge, which leaves every such session to be taken as waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replies: Option<BTreeSet<String>>,
    /// The starts the usage guard keeps waiting, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_starts: Vec<crate::HeldStart>,
    /// The sessions and terminals as last listed; none before the first
    /// list.
    pub listed: Option<Box<Listed>>,
    /// Why the sessions cannot be listed, while they cannot.
    pub failing: Option<String>,
    /// By the worktree.
    pub marks: BTreeMap<PathBuf, Marks>,
    /// How each worktree listed stands against its branch's base, by its
    /// path; one whose branch cannot be compared is left out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub standings: BTreeMap<PathBuf, Standing>,
    /// By the directory.
    pub entries: BTreeMap<PathBuf, Vec<Entry>>,
    /// What GitHub holds open of each repository on it, by its root.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub github: BTreeMap<PathBuf, github::Repository>,
}

/// Every session and terminal there is, and the tree they are placed in by
/// the worktree each runs in. On the wire the tree holds its terminals by
/// `terminals` alone, which carry their ids.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "WireListed", into = "WireListed")]
pub struct Listed {
    /// As listed, ahead of being placed.
    pub sessions: Vec<Session>,
    pub terminals: Vec<TerminalSession>,
    pub tree: Tree,
    /// What the terminal host took with it, waiting to be brought back.
    pub interrupted: Vec<Interrupted>,
}

#[derive(Serialize, Deserialize)]
struct WireListed {
    sessions: Vec<Session>,
    #[serde(with = "crate::wire::terminals")]
    terminals: Vec<TerminalSession>,
    tree: Tree,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    interrupted: Vec<Interrupted>,
}

impl From<Listed> for WireListed {
    fn from(mut listed: Listed) -> Self {
        for workspace in &mut listed.tree.workspaces {
            for worktree in &mut workspace.worktrees {
                worktree.terminals.clear();
            }
        }
        WireListed {
            sessions: listed.sessions,
            terminals: listed.terminals,
            tree: listed.tree,
            interrupted: listed.interrupted,
        }
    }
}

impl From<WireListed> for Listed {
    fn from(wire: WireListed) -> Self {
        Listed {
            tree: wire.tree.with_terminals(&wire.terminals),
            sessions: wire.sessions,
            terminals: wire.terminals,
            interrupted: wire.interrupted,
        }
    }
}

/// One change to what the host read for the tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TreeChange {
    ShellActivity {
        busy: BTreeMap<String, bool>,
    },
    Projects {
        projects: Vec<tsumugi_model::project::Project>,
    },
    Syncs {
        syncs: Vec<tsumugi_model::project::Sync>,
    },
    LocalIssues {
        issues: Vec<tsumugi_model::LocalIssue>,
    },
    LinkedPulls {
        issues: BTreeMap<String, Vec<github::LinkedPull>>,
    },
    Resources {
        resources: Vec<tsumugi_model::Resource>,
    },
    LayoutTemplates {
        templates: Vec<tsumugi_model::LayoutTemplate>,
    },
    SavedCommands {
        commands: Vec<tsumugi_model::SavedCommand>,
    },
    /// What each worktree says of how its work stands.
    Checkpoints {
        checkpoints: Vec<tsumugi_model::Checkpoint>,
    },
    Schedules {
        schedules: Vec<tsumugi_model::Schedule>,
        /// What their runs reported. An older window skips it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reports: Vec<tsumugi_model::Report>,
    },
    /// What needed the user, as the host keeps it, the oldest first.
    Notices {
        notices: Vec<tsumugi_model::Notice>,
    },
    /// The wait of each session that waits on the user, and which of the
    /// sessions whose turn ended wait for a reply. A window that does not
    /// know the second reads the first as it always did.
    Waits {
        waits: BTreeMap<String, u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replies: Option<BTreeSet<String>>,
    },
    /// The starts the usage guard keeps waiting, the oldest first.
    HeldStarts {
        starts: Vec<crate::HeldStart>,
    },
    /// How each worktree listed stands against its branch's base.
    Standings {
        standings: BTreeMap<PathBuf, Standing>,
    },
    Listed {
        listed: Box<Listed>,
    },
    /// The sessions cannot be listed for `error`, or can again.
    Failing {
        error: Option<String>,
    },
    Marks {
        worktree: PathBuf,
        marks: Marks,
    },
    /// The host no longer reads the marks of `worktree`.
    MarksLeft {
        worktree: PathBuf,
    },
    Entries {
        dir: PathBuf,
        entries: Vec<Entry>,
    },
    /// The host no longer lists `dir`.
    EntriesLeft {
        dir: PathBuf,
    },
    /// The repository at `repository` is on GitHub as `github` says, or is
    /// not, or `gh` cannot be run there.
    #[serde(rename = "github")]
    GitHub {
        repository: PathBuf,
        github: Option<Box<github::Repository>>,
    },
}

impl TreeWork {
    /// The tree's facts with `change` made; whether that changed them.
    pub fn apply(&mut self, change: TreeChange) -> bool {
        match change {
            TreeChange::ShellActivity { busy } => set(&mut self.shell_busy, busy),
            TreeChange::LocalIssues { issues } => set(&mut self.local_issues, issues),
            TreeChange::LinkedPulls { issues } => set(&mut self.linked_pulls, issues),
            TreeChange::Projects { projects } => set(&mut self.projects, projects),
            TreeChange::Syncs { syncs } => set(&mut self.syncs, syncs),
            TreeChange::Resources { resources } => set(&mut self.resources, resources),
            TreeChange::LayoutTemplates { templates } => set(&mut self.layout_templates, templates),
            TreeChange::SavedCommands { commands } => set(&mut self.saved_commands, commands),
            TreeChange::Checkpoints { checkpoints } => set(&mut self.checkpoints, checkpoints),
            TreeChange::Schedules { schedules, reports } => {
                let scheduled = set(&mut self.schedules, schedules);
                set(&mut self.reports, reports) | scheduled
            }
            TreeChange::Notices { notices } => set(&mut self.notices, notices),
            TreeChange::Waits { waits, replies } => {
                let waited = set(&mut self.waits, waits);
                set(&mut self.replies, replies) | waited
            }
            TreeChange::HeldStarts { starts } => set(&mut self.held_starts, starts),
            TreeChange::Standings { standings } => set(&mut self.standings, standings),
            TreeChange::Listed { listed } => set(&mut self.listed, Some(listed)),
            TreeChange::Failing { error } => set(&mut self.failing, error),
            TreeChange::Marks { worktree, marks } => {
                self.marks.insert(worktree, marks.clone()) != Some(marks)
            }
            TreeChange::MarksLeft { worktree } => self.marks.remove(&worktree).is_some(),
            TreeChange::Entries { dir, entries } => {
                self.entries.insert(dir, entries.clone()) != Some(entries)
            }
            TreeChange::EntriesLeft { dir } => self.entries.remove(&dir).is_some(),
            TreeChange::GitHub {
                repository,
                github: Some(github),
            } => self.github.insert(repository, (*github).clone()) != Some(*github),
            TreeChange::GitHub {
                repository,
                github: None,
            } => self.github.remove(&repository).is_some(),
        }
    }

    /// The tree as last listed, or an empty one.
    pub fn tree(&self) -> &Tree {
        static EMPTY: Tree = Tree {
            workspaces: Vec::new(),
        };
        self.listed.as_ref().map_or(&EMPTY, |l| &l.tree)
    }

    /// Every session as last listed.
    pub fn sessions(&self) -> &[Session] {
        self.listed.as_ref().map_or(&[], |l| &l.sessions)
    }

    /// Every terminal as last listed.
    pub fn terminals(&self) -> &[TerminalSession] {
        self.listed.as_ref().map_or(&[], |l| &l.terminals)
    }

    /// The session's bot or task names its project. Older sessions can also
    /// be placed by their starting folder. Otherwise follow the opener or
    /// use the only project that lists the repository.
    pub fn project_of<'a>(&'a self, mut session: &'a Session) -> Option<&'a Project> {
        let tree = &self.listed.as_ref()?.tree;
        let projects = &self.projects;
        let mut seen = BTreeSet::new();
        let mut fallback = None;
        while seen.insert(&session.id) {
            if let Some(bot) = session.home_chat.as_ref().or(session.started_as.as_ref())
                && let Some(project) = projects
                    .iter()
                    .find(|p| p.bots.iter().any(|b| b.id == *bot))
            {
                return Some(project);
            }
            if let Some(id) = self
                .local_issues
                .iter()
                .find(|issue| issue.session.as_ref() == Some(&session.id))
                .and_then(|issue| issue.project.as_ref())
                && let Some(project) = projects.iter().find(|p| p.id == *id)
            {
                return Some(project);
            }
            // A directory can locate old records without granting them a bot's identity.
            let dir = session.started_dir();
            if let Some(project) = projects.iter().find(|p| {
                !p.archived
                    && (p.bots.iter().any(|bot| bot.is_home(dir))
                        || (!p.folder.as_os_str().is_empty() && dir.starts_with(&p.folder)))
            }) {
                return Some(project);
            }
            // An ancestor's unambiguous repository outranks the child's repository.
            let (workspace, checkout, _) = tree.find(&session.id)?;
            let mut matches = projects.iter().filter(|p| {
                !p.archived
                    && p.repositories.iter().any(|member| {
                        member.environment.is_none()
                            && (member.path == checkout.worktree.repo
                                || member.path == workspace.root)
                    })
            });
            if let Some(only) = matches.next()
                && matches.next().is_none()
            {
                fallback = Some(only);
            }
            let Some(next) = tree.reports_to(session) else {
                break;
            };
            session = next;
        }
        fallback
    }

    /// What the terminal host took with it, as last listed.
    pub fn interrupted(&self) -> &[Interrupted] {
        self.listed.as_ref().map_or(&[], |l| &l.interrupted)
    }
}

/// `slot` holding `value`; whether it held something else.
fn set<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        return false;
    }
    *slot = value;
    true
}

#[cfg(test)]
mod tests {
    use tsumugi_model::testing::session;

    use super::*;
    use crate::testing::listed;

    #[test]
    fn listed_sends_terminals_once_and_restores_their_worktrees() {
        use tsumugi_model::testing::shell;
        let original = listed()
            .terminals([shell(1, "/r/a"), shell(2, "/r/b")])
            .build();
        assert_eq!(
            original
                .tree
                .worktrees()
                .map(|w| w.terminals.len())
                .sum::<usize>(),
            2
        );
        let wire = serde_json::to_value(&original).unwrap();
        for workspace in wire["tree"]["workspaces"].as_array().unwrap() {
            for worktree in workspace["worktrees"].as_array().unwrap() {
                assert_eq!(worktree["terminals"], serde_json::json!([]));
            }
        }
        assert_eq!(serde_json::from_value::<Listed>(wire).unwrap(), original);
    }

    /// The sessions `ids` listed anew.
    fn listing(ids: &[&str]) -> TreeChange {
        TreeChange::Listed {
            listed: Box::new(listed().sessions(ids.iter().copied().map(session)).build()),
        }
    }

    fn notices(ids: &[u64]) -> TreeChange {
        TreeChange::Notices {
            notices: ids
                .iter()
                .map(|id| tsumugi_model::Notice {
                    id: *id,
                    kind: tsumugi_model::NoticeKind::Done,
                    session: "a".into(),
                    name: "a".into(),
                    workspace: "w".into(),
                    at_ms: 0,
                    reason: String::new(),
                })
                .collect(),
        }
    }

    fn waits(waits: &[(&str, u64)]) -> TreeChange {
        TreeChange::Waits {
            waits: waits.iter().map(|(id, n)| (id.to_string(), *n)).collect(),
            replies: None,
        }
    }

    fn entries(dir: &str, names: &[&str]) -> TreeChange {
        TreeChange::Entries {
            dir: dir.into(),
            entries: names
                .iter()
                .map(|n| Entry {
                    path: PathBuf::from(dir).join(n),
                    dir: false,
                })
                .collect(),
        }
    }

    #[test]
    fn bot_launches_and_older_sessions_in_project_folders_belong_to_the_project() {
        let mut work = TreeWork::default();
        work.apply(listing(&["chat"]));
        work.projects = vec![
            tsumugi_model::testing::project("p", "ADE")
                .folder("/projects/p")
                .bot("planner", "Planner", "/homes/plan")
                .build(),
            tsumugi_model::testing::project("q", "Other")
                .folder("/projects/q")
                .build(),
        ];
        for (home, worker, dir, expected) in [
            (Some("planner"), None, "/projects/q", Some("p")),
            (None, Some("planner"), "/projects/q", Some("p")),
            (None, None, "/homes/plan", Some("p")),
            (None, None, "/projects/p/bots/old", Some("p")),
            (None, None, "/projects/plus", None),
        ] {
            let mut chat = session("chat").build();
            chat.home_chat = home.map(String::from);
            chat.started_as = worker.map(String::from);
            chat.started_in = Some(dir.into());
            assert_eq!(
                work.project_of(&chat).map(|p| p.id.as_str()),
                expected,
                "{dir}"
            );
        }
    }

    #[test]
    fn a_change_says_whether_it_changed_anything() {
        let mut work = TreeWork::default();
        // (change, whether it changed the work)
        let cases = [
            (listing(&["a"]), true),
            (listing(&["a"]), false),
            (listing(&[]), true),
            (TreeChange::Failing { error: None }, false),
            (
                TreeChange::Failing {
                    error: Some("no daemon".into()),
                },
                true,
            ),
            (notices(&[1]), true),
            (notices(&[1]), false),
            (notices(&[1, 2]), true),
            (waits(&[("a", 1)]), true),
            (waits(&[("a", 1)]), false),
            (waits(&[("a", 2)]), true),
            (entries("/w", &["a.rs"]), true),
            (entries("/w", &["a.rs"]), false),
            (entries("/w", &["b.rs"]), true),
            (TreeChange::EntriesLeft { dir: "/w".into() }, true),
            (TreeChange::EntriesLeft { dir: "/w".into() }, false),
            (
                TreeChange::Marks {
                    worktree: "/w".into(),
                    marks: Marks::default(),
                },
                true,
            ),
            (
                TreeChange::MarksLeft {
                    worktree: "/w".into(),
                },
                true,
            ),
        ];
        for (change, changed) in cases {
            assert_eq!(work.apply(change.clone()), changed, "{change:?}");
        }
    }

    #[test]
    fn a_repository_on_github_is_kept_until_it_is_said_to_be_no_more() {
        let mut work = TreeWork::default();
        let on = |slug: &str| TreeChange::GitHub {
            repository: "/r".into(),
            github: Some(Box::new(github::Repository::new(slug))),
        };
        let off = TreeChange::GitHub {
            repository: "/r".into(),
            github: None,
        };
        assert!(work.apply(on("o/r")));
        assert!(!work.apply(on("o/r")));
        assert!(work.apply(on("o/s")));
        assert_eq!(work.github["/r".as_ref() as &std::path::Path].slug, "o/s");
        assert!(work.apply(off.clone()));
        assert!(!work.apply(off));
        assert!(work.github.is_empty());
    }

    #[test]
    fn nothing_listed_yet_is_an_empty_tree() {
        let mut work = TreeWork::default();
        assert_eq!(work.tree(), &Tree::default());
        assert!(work.sessions().is_empty());
        work.apply(listing(&["a", "b"]));
        let ids: Vec<_> = work.sessions().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn what_the_host_left_is_dropped_whole() {
        let mut work = TreeWork::default();
        work.apply(entries("/w", &["a.rs"]));
        work.apply(entries("/v", &["b.rs"]));
        work.apply(TreeChange::EntriesLeft { dir: "/w".into() });
        assert_eq!(
            work.entries.keys().collect::<Vec<_>>(),
            [&PathBuf::from("/v")]
        );
    }
}
