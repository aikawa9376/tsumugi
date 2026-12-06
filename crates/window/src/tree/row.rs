//! One row of the tree: its marks, its name and what it says beside it, the
//! tabs that show it, and what a click or a right click on it does.

use std::collections::HashSet;
use std::path::Path;

use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::context_menu::{Reach, Target};
use tsumugi_core::settings::Settings;
use tsumugi_core::tree;
use tsumugi_model::github::{Listing, Standing};
use tsumugi_model::project::Project;
use tsumugi_model::{EnvironmentId, InboxItem, LocalIssue, TerminalSession, Tree};

use super::signals::use_row_focus;
use super::summary::{WorkSummary, summarize};
use crate::bridge::AppCtx;
use crate::completion::Completions;
use crate::components::{
    AgentBadge, DraftMark, FileLook, FileRow, IconButton, ListRow, PlaceMark, SessionMark,
    StateGlyph, TerminalMark, glyph, runs_of, session_glyph, session_mark,
};
use crate::content::Tab;
use crate::files;
use crate::icons::{Icon, IconView};
use crate::nav::{self, Item};
use crate::rename::{Place as RenamePlace, SessionName};
use crate::shell::overlays::menu_opener;

fn disclosure(item: &Item, open: bool) -> Option<Icon> {
    let foldable = match item {
        Item::Task(..)
        | Item::ProjectPart(..)
        | Item::Across(..)
        | Item::Heading(..)
        | Item::GitHub(..) => true,
        Item::InTask(_, own) => matches!(
            own.as_ref(),
            Item::Worktree(..) | Item::Heading(..) | Item::File { dir: true, .. }
        ),
        Item::InProject(_, own) => return disclosure(own, open),
        _ => false,
    };
    foldable.then_some(if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    })
}

/// What the worktree at `path` says of how its work stands.
fn checkpoint_at<'a>(
    work: Option<&'a tsumugi_protocol::WorkSnapshot>,
    path: &std::path::Path,
) -> Option<&'a tsumugi_model::Checkpoint> {
    work.and_then(|work| work.tree.checkpoints.iter().find(|c| c.worktree == path))
}

/// The status the worktree at `path` is in, for its row's chip.
fn checkpoint_status(
    work: Option<&tsumugi_protocol::WorkSnapshot>,
    path: &std::path::Path,
) -> Option<tsumugi_model::WorktreeStatus> {
    checkpoint_at(work, path).and_then(|c| c.status)
}

/// What a sidebar row is, told when the pointer rests on it.
pub(crate) fn row_tip(item: &Item) -> &'static str {
    match item {
        Item::Workspace(_, _) => {
            "A workspace: a git repository or a directory sessions run in. Enter folds it; n starts a session there"
        }
        Item::Worktree(_, _) => {
            "A worktree: a checkout of the repository, on a branch of its own. A click folds or unfolds it; Enter or l unfolds it while folded, else opens its session; n starts a session in it, s a shell"
        }
        Item::Session(_, _) | Item::Waiting(_, _) => "A session. Enter opens it",
        Item::Terminal(_, _) => {
            "A terminal tsumugi runs. Enter shows it; closing its tab leaves it running"
        }
        Item::Browser(..) => "A page of the browser. Enter shows it; closing its tab ends the page",
        Item::Across(..) => {
            "What runs in every worktree of the repository, of one kind. Enter folds it"
        }
        Item::Gathered(own) | Item::InTask(_, own) | Item::InProject(_, own) => row_tip(own),
        Item::Project(..) => {
            "A project: the repositories of one product, its material and the sessions working across them. Enter folds it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Tasks) => {
            "The tasks of the project, each led by a session of its own. Enter folds it; n starts a task"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Bots) => {
            "The project's bots, each an agent kept with a soul and a memory of its own. Enter folds it"
        }
        Item::Bot(..) => {
            "A bot of the project, with its Home Chat under it. Enter opens its Home Chat; its sheet changes it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Repositories) => {
            "The repositories of the project and what runs in each. Enter folds it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Resources) => {
            "The material kept for the whole project, which its sessions are told. Enter folds it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Issues) => {
            "The project's tasks saved and not started. Enter folds it; n saves one"
        }
        Item::Resource(..) => "Material kept for the project. Enter opens it",
        Item::Task(..) => {
            "A task of the project and what its work runs. Enter folds it; g s starts one not started"
        }
        Item::Heading(..) => "What runs in the worktree, of one kind. Enter folds it",
        Item::File { dir: true, .. } => {
            "A directory of the worktree. l goes into it, h folds it or the one it is in, Enter folds or unfolds it"
        }
        Item::File { .. } => "A file of the worktree",
        Item::GitHub(_, _, Listing::Issues) => {
            "Local issues and issues open on GitHub. Enter folds it"
        }
        Item::GitHub(..) => {
            "What is open on GitHub of the repository, as gh sees it there. Enter folds it"
        }
        Item::GitHubItem(_, _, Listing::Pulls, _) => {
            "A pull request open on GitHub. Enter shows it with its comments, g x opens it in the browser; n starts a session in a worktree at its head"
        }
        Item::GitHubItem(..) => {
            "An issue open on GitHub. Enter shows it with its comments, g x opens it in the browser; n starts a session on it"
        }
        Item::LocalIssue(..) => "A local issue. Enter shows its description; ▸ starts work on it",
        Item::GitHubFailed(..) => "Why gh could not say what is open on GitHub",
        Item::Pending(..) => {
            "A worktree being made. It goes once a session's draft opens in it; one that failed stays until x puts it away"
        }
    }
}

/// What the row of a worktree being made says: its name, the step it is
/// at or why one failed, and a mark of how it stands.
fn pending_look(
    pending: &tsumugi_core::worktree::Pending,
) -> (
    &'static str,
    String,
    String,
    Option<(&'static str, Icon, &'static str)>,
) {
    use tsumugi_core::worktree::{PIPELINE, Progress};
    let steps = pending.steps();
    let at = steps
        .iter()
        .position(|(_, progress)| matches!(progress, Progress::Running | Progress::Failed))
        .unwrap_or(0);
    let counted = format!("{}/{}", at + 1, PIPELINE.len());
    match &pending.failed {
        Some(why) => (
            "dim pending failed",
            pending.new.name.clone(),
            format!("{} failed · {why}", PIPELINE[at].doing()),
            Some(("state-glyph fail", Icon::X, "It could not be made")),
        ),
        None => (
            "dim pending",
            pending.new.name.clone(),
            format!("{} · {counted}", PIPELINE[at].doing()),
            Some(("state-glyph run", Icon::Loader, "Being made")),
        ),
    }
}

/// The mark of how a pull request's checks stand, drawn as a session's
/// state is.
/// The mark of a task, or a repository of a project, synced with the main
/// checkouts: the work there is the task's.
const SYNCED: (&str, Icon, &str) = (
    "state-glyph synced",
    Icon::Refresh,
    "The main checkout shows this task's work",
);

/// A row's mark: its class, icon and pointer label.
type Glyph = (&'static str, Icon, &'static str);

/// The mark of a task that ended with worktrees of its own left behind.
const UNMERGED: Glyph = (
    "state-glyph wait",
    Icon::GitBranch,
    "It ended with work not yet merged into the main checkout",
);

/// What a task's row says after its title, the mark it draws, and the tip
/// that says which worktrees it left behind and why, for one left unmerged.
fn task_look(task: &LocalIssue, synced: bool) -> (String, Option<Glyph>, Option<String>) {
    let left = task.orphaned();
    let tip = (!left.is_empty()).then(|| {
        let left: Vec<String> = left
            .iter()
            .map(|(member, why)| format!("{} ({why})", member.alias))
            .collect();
        format!(
            "Its worktrees stayed when it ended, holding work not yet merged: {}. Merging their branches into the main checkouts and a cleanup, or deleting them, ends this",
            left.join("; ")
        )
    });
    let glyph = if synced {
        Some(SYNCED)
    } else if tip.is_some() {
        Some(UNMERGED)
    } else {
        Some(issue_glyph(task.state))
    };
    (task.standing().to_owned(), glyph, tip)
}

/// What a local issue's row says after its title: that it is local, how it
/// stands, a priority that is not normal, and the issues it still waits for.
fn local_meta(issue: &LocalIssue, all: &[LocalIssue]) -> String {
    let mut meta = format!("Local · {}", issue.state.word());
    if !issue.priority.is_normal() {
        meta.push_str(&format!(" · {}", issue.priority.word()));
    }
    let waiting: Vec<&str> = issue
        .waiting_on(all)
        .iter()
        .map(|followed| followed.title.as_str())
        .collect();
    if !waiting.is_empty() {
        meta.push_str(&format!(" · after {}", waiting.join(", ")));
    }
    meta
}

/// The number a task's or a local issue's row writes before its title, as
/// `#12`: the one `tsumugi issue list` names it by. `tasks` are the issues of
/// the machine that keeps it; no other row has one, a GitHub issue's own
/// number being its own business.
fn number_tag(item: &Item, tasks: &[LocalIssue]) -> Option<String> {
    let (Item::Task(_, id) | Item::LocalIssue(_, _, id)) = item else {
        return None;
    };
    tasks.iter().find(|issue| &issue.id == id)?.tag()
}

/// The status mark used by task and issue rows, in the session palette.
fn issue_glyph(state: tsumugi_model::LocalIssueState) -> Glyph {
    use tsumugi_model::LocalIssueState as State;
    match state {
        State::Open | State::Queued | State::Starting => {
            ("state-glyph idle", Icon::Circle, state.word())
        }
        State::Running => ("state-glyph run", Icon::Loader, state.word()),
        State::Waiting => ("state-glyph wait", Icon::Bell, state.word()),
        State::Done => ("state-glyph done", Icon::Check, state.word()),
        State::Failed => ("state-glyph fail", Icon::AlertTriangle, state.word()),
        State::Closed | State::Cancelled => ("state-glyph idle", Icon::PlayerStop, state.word()),
    }
}

fn checks_glyph(standing: Standing) -> (&'static str, Icon, &'static str) {
    match standing {
        Standing::Passed => ("state-glyph done", Icon::Check, "Every check passed"),
        Standing::Failed => ("state-glyph fail", Icon::X, "A check failed"),
        Standing::Pending => ("state-glyph run", Icon::Loader, "Checks are running"),
    }
}

/// The label of the agent a session's row runs, and the profile it started
/// from as `settings` name it. A session's row in the tree has it only when
/// `agent_in_tree` asks: the details panel says the agent, and the row's room
/// is kept for its name. A waiting row of the inbox always has it.
pub(crate) fn row_badge(tree: &Tree, settings: &Settings, item: &Item) -> Option<String> {
    match item {
        Item::Session(..) if !settings.agent_in_tree => None,
        Item::Session(_, id) | Item::Waiting(_, id) => nav::find(tree, id).map(|(_, s)| {
            settings.started_as(s.agent, &s.profile, s.home.as_deref(), &s.profile_name)
        }),
        _ => None,
    }
}

/// Whether `shown` shows the file at `path`: in its viewer, or in the Neovim
/// started on it.
pub(crate) fn shows_file(shown: Option<&Tab>, terminals: &[TerminalSession], path: &Path) -> bool {
    match shown {
        Some(Tab::Viewer(_, p)) => p == path,
        Some(Tab::Terminal(_, id)) => terminals
            .iter()
            .any(|t| t.id == *id && t.file.as_deref() == Some(path)),
        _ => false,
    }
}

fn short(path: &Path) -> String {
    tsumugi_core::picker::short(path, &crate::paths::home())
}

/// What rows share: the tree's structure, the sessions' states and the
/// drafts written for them. Each row follows its own selection separately.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct RowContext {
    pub(crate) structure: ReadSignal<tree::TreeView>,
    pub(crate) completions: ReadSignal<Completions>,
    pub(crate) drafted: ReadSignal<HashSet<Tab>>,
}

/// What a row asks the window to do.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct RowEvents {
    /// Open the row as a click does.
    pub(crate) onopen: EventHandler<Item>,
    /// Take a workspace out of the tree, or close a worktree.
    pub(crate) onclose: EventHandler<Item>,
}

/// The `+` of a project's row: a menu of what starts work there,
/// opened under the pointer.
fn start_menu(app: AppCtx, item: Item) -> EventHandler<MouseEvent> {
    EventHandler::new(move |e: MouseEvent| {
        e.stop_propagation();
        let at = e.client_coordinates();
        app.dispatch(Msg::MenuOpen {
            x: at.x,
            y: at.y,
            target: Target::Start(item.clone()),
            reach: Reach::Here,
        });
    })
}

#[component]
pub(crate) fn TreeRow(item: Item, context: RowContext, on: RowEvents) -> Element {
    let app = use_context::<AppCtx>();
    let focus = use_row_focus(app.tree, item.clone());
    let focus = focus.read();
    let view = context.structure.read();
    let hosts = app.hosts.read();
    let work = hosts.work(item.environment());
    let t = tree::listed(work);
    let terminals = tree::terminals(work);
    let marks = work.map(|w| &w.tree.marks);
    let content = app.content.read();
    let content_now = &content.windows;
    let shows = content_now.focused().cloned();
    let it = item;
    let own = it.own().clone();
    let is_sel = focus.selected;
    let open = view.folds.is_open(&it);
    // A project's work can be on several machines, so no row stands back
    // for being of another environment than the one shown.
    let elsewhere = false;
    // A task's files are listed under it, wrapped as its rows are.
    if let Item::File {
        environment,
        worktree,
        path,
        dir,
    } = &own
    {
        // Hidden or ignored files stand back, as fern draws them.
        let back = files::is_hidden(path)
            || marks
                .and_then(|m| m.get(worktree))
                .is_some_and(|m| m.ignores(path));
        let look = FileLook {
            dir: *dir,
            back,
            shown: !*dir && shows_file(shows.as_ref(), terminals, path),
            editing: nav::edited(&own, terminals),
            elsewhere,
        };
        let status = marks
            .and_then(|m| m.get(worktree))
            .and_then(|m| m.of(path, *dir));
        // A file stands in its viewer's tabs and its Neovim's.
        let chips = if *dir {
            String::new()
        } else {
            let mut at = content_now.tabs_showing(&Tab::Viewer(environment.clone(), path.clone()));
            for t in terminals.iter().filter(|t| t.file.as_ref() == Some(path)) {
                at.extend(content_now.tabs_showing(&Tab::Terminal(environment.clone(), t.id)));
            }
            at.sort_unstable();
            at.dedup();
            at.iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let here = it.clone();
        return rsx! {
            FileRow {
                path: path.clone(),
                depth: view.depth(&it),
                look,
                open,
                disclosure: disclosure(&it, open),
                selected: is_sel,
                title: row_tip(&it).to_owned(),
                onclick: move |_| on.onopen.call(here.clone()),
                oncontextmenu: menu_opener(app, Target::Row(it.clone())),
                if !chips.is_empty() {
                    span { class: "tab-where", title: "The tabs showing it", "{chips}" }
                }
                if let Some(mark) = status {
                    span { class: if mark == 'A' { "file-status added" } else { "file-status" }, "{mark}" }
                }
            }
        };
    }
    // The projects, and their tasks, are kept by the window's own
    // environment, whichever environment the row is of.
    let keeper = hosts.own().work.as_ref();
    let projects = keeper.map_or(&[][..], |work| work.tree.projects.as_slice());
    let summary = match &it {
        // A project counts all its work, whatever the filter keeps.
        Item::Project(_, id) => {
            let issues = keeper.map_or(&[][..], |work| work.tree.local_issues.as_slice());
            summarize(
                &project_tree(t, projects, issues, id),
                &context.completions.read(),
                &it,
            )
        }
        _ => summarize(
            view.narrowed(it.environment()),
            &context.completions.read(),
            &it,
        ),
    };
    let has_summary = summary.as_ref().is_some_and(|s| !s.is_empty());
    if let Item::Project(_, id) = &it {
        let name = projects
            .iter()
            .find(|p| &p.id == id)
            .map_or_else(|| id.clone(), |p| p.name.clone());
        let here = it.clone();
        let kind = if has_summary {
            "head project with-summary"
        } else {
            "head project"
        };
        return rsx! {
            ListRow {
                kind,
                selected: is_sel,
                style: "padding-left:8px",
                title: row_tip(&it).to_owned(),
                onclick: move |_| on.onopen.call(here.clone()),
                oncontextmenu: menu_opener(app, Target::Row(it.clone())),
                PlaceMark { icon: if open { Icon::ChevronDown } else { Icon::ChevronRight } }
                span { class: "list-row-name", "{name}" }
                if let Some(summary) = summary {
                    WorkSummary { summary }
                }
                IconButton {
                    icon: Icon::Plus,
                    place: "list-row-start",
                    title: "Start work here: a task, a shell, Neovim, or a repository added to the project",
                    onclick: start_menu(app, it.clone()),
                }
            }
        };
    }
    let mark = match &own {
        Item::Session(_, id) => nav::find(t, id).and_then(|(_, s)| session_mark(s.reads_only())),
        _ => None,
    };
    let project = |id: &str| projects.iter().find(|p| p.id == id);
    let syncs = keeper.map_or(&[][..], |work| work.tree.syncs.as_slice());
    let tasks = keeper.map_or(&[][..], |work| work.tree.local_issues.as_slice());
    let mut task_tip = None;
    let number = number_tag(
        &own,
        if matches!(own, Item::LocalIssue(..)) {
            work.map_or(&[][..], |w| w.tree.local_issues.as_slice())
        } else {
            tasks
        },
    );
    let (kind, text, meta, glyph_class) = match &own {
        Item::Project(_, id) => (
            "head",
            project(id).map_or_else(|| id.clone(), |p| p.name.clone()),
            String::new(),
            None,
        ),
        Item::ProjectPart(_, id, part) => {
            let of_project = || {
                tasks
                    .iter()
                    .filter(|i| i.project.as_deref() == Some(id.as_str()) && !i.hidden)
            };
            let count = match part {
                nav::ProjectPart::Tasks => of_project().filter(|i| i.was_started()).count(),
                nav::ProjectPart::Issues => of_project().filter(|i| !i.was_started()).count(),
                nav::ProjectPart::Repositories => project(id).map_or(0, |p| p.repositories.len()),
                nav::ProjectPart::Bots => project(id).map_or(0, |p| p.bots.len()),
                nav::ProjectPart::Resources => project(id).map_or(0, |p| {
                    keeper.map_or(0, |work| {
                        work.tree
                            .resources
                            .iter()
                            .filter(|r| !p.folder.as_os_str().is_empty() && r.project == p.folder)
                            .count()
                    })
                }),
            };
            ("group", part.name().to_string(), count.to_string(), None)
        }
        Item::Task(_, id) => {
            let task = tasks.iter().find(|i| &i.id == id);
            let synced = syncs.iter().any(|s| &s.task == id && s.error.is_none());
            let (meta, glyph, tip) = task
                .map_or((String::new(), synced.then_some(SYNCED), None), |t| {
                    task_look(t, synced)
                });
            task_tip = tip;
            // A task led as a bot says which.
            let led = task.and_then(|t| {
                let bot = t.bot.as_deref()?;
                let bots = &project(t.project.as_deref()?)?.bots;
                bots.iter().find(|b| b.id == bot).map(|b| b.name.clone())
            });
            let meta = match led {
                Some(bot) if meta.is_empty() => format!("as {bot}"),
                Some(bot) => format!("as {bot} · {meta}"),
                None => meta,
            };
            (
                "local-issue-row",
                task.map_or_else(|| id.clone(), |t| t.title.clone()),
                meta,
                glyph,
            )
        }
        Item::Bot(_, project_id, id) => {
            // What it starts as is the bot sheet's to show and change.
            let bot = project(project_id).and_then(|p| p.bots.iter().find(|b| &b.id == id));
            (
                "local-issue-row",
                bot.map_or_else(|| id.clone(), |b| b.name.clone()),
                String::new(),
                None,
            )
        }
        Item::Workspace(_, root) => {
            let name = t
                .workspace_of(root)
                .map(|w| w.name.clone())
                .unwrap_or_else(|| short(root));
            // As the rows list it: a project lists a repository's other
            // worktrees beside it, each a workspace of its own named by its
            // branch.
            let listed = view
                .narrowed(it.environment())
                .workspaces
                .iter()
                .find(|w| &w.root == root);
            let branch = listed.and_then(|w| w.branch.clone());
            let beside = listed.is_some_and(nav::taken_apart);
            let name = match (beside, &branch) {
                (true, Some(branch)) => format!("{name} · {branch}"),
                (true, None) => format!("{name} · {}", short(root)),
                (false, _) => name,
            };
            // Under a named project, a repository says the task it shows,
            // or else how many of the project's tasks are at work on it.
            let under = match view.project_of(&it) {
                Some(Item::Project(_, id)) => project(id),
                _ => None,
            };
            let keeper_id = &hosts.environment;
            let member = under.and_then(|p| {
                p.repositories
                    .iter()
                    .find(|m| &m.path == root && m.is_in(it.environment(), keeper_id))
            });
            let synced = member.and_then(|_| {
                syncs
                    .iter()
                    .find(|s| &s.repository == root && s.error.is_none())
            });
            let shows = synced.and_then(|s| tasks.iter().find(|i| i.id == s.task));
            let meta = match (under, member, shows) {
                (_, _, Some(task)) => format!("shows {}", task.title),
                // A repository stands for its main checkout, by its branch.
                (Some(project), Some(member), None) => {
                    let working = tasks
                        .iter()
                        .filter(|i| i.project.as_deref() == Some(project.id.as_str()))
                        .filter(|i| i.state.is_active())
                        .filter(|i| i.members.iter().any(|m| m.alias == member.alias))
                        .count();
                    let working = match working {
                        0 => None,
                        1 => Some("1 task".to_owned()),
                        n => Some(format!("{n} tasks")),
                    };
                    let head = branch.clone();
                    [head, working]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · ")
                }
                _ => String::new(),
            };
            ("head", name, meta, synced.map(|_| SYNCED))
        }
        Item::Worktree(_, path) => {
            let node = t.worktrees().find(|w| &w.worktree.path == path);
            let label = node
                .and_then(|w| w.worktree.branch.clone())
                .or_else(|| path.file_name().map(|f| f.to_string_lossy().into_owned()))
                .unwrap_or_else(|| short(path));
            let empty = node.is_none_or(|w| w.sessions.is_empty() && w.terminals.is_empty());
            (
                if empty { "dim mono vacant" } else { "dim mono" },
                label,
                String::new(),
                None,
            )
        }
        Item::Heading(_, _, heading) | Item::Across(_, _, heading) => {
            ("group", heading.name().to_string(), String::new(), None)
        }
        Item::Session(_, id) => {
            let s = nav::find(t, id).map(|(_, s)| s.clone());
            (
                "",
                s.as_ref()
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| id.clone()),
                s.as_ref()
                    .and_then(|s| s.code.as_ref())
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                s.and_then(|s| session_glyph(s.rest, context.completions.read().state(&s))),
            )
        }
        Item::Terminal(_, id) => {
            let terminal = t.terminal(*id).map(|(_, _, s)| s);
            let name = terminal.map(|s| s.name.clone()).unwrap_or_default();
            let state =
                terminal.and_then(|s| context.completions.read().terminal_state(s).and_then(glyph));
            ("", name, String::new(), state)
        }
        Item::GitHub(_, root, listing) => {
            let count = tree::github(work, root)
                .and_then(|r| r.count(*listing))
                .unwrap_or_default()
                + if *listing == Listing::Issues {
                    work.map_or(0, |work| {
                        nav::issues_in(t, root, &work.tree.local_issues).len() as u64
                    })
                } else {
                    0
                };
            let count = if count > 0 {
                count.to_string()
            } else {
                String::new()
            };
            ("group", listing.name().to_string(), count, None)
        }
        Item::GitHubItem(_, root, listing, number) => {
            let found = tree::github(work, root).and_then(|r| r.item(*listing, *number));
            (
                if found.is_some_and(|i| i.draft) {
                    "github-item dim"
                } else {
                    "github-item"
                },
                found.map_or_else(|| format!("#{number}"), |i| i.title.clone()),
                found.map(|i| i.author.clone()).unwrap_or_default(),
                found
                    .and_then(|i| i.pull.as_ref())
                    .and_then(|p| p.checks.standing())
                    .map(checks_glyph),
            )
        }
        Item::LocalIssue(_, _, id) => {
            let issue =
                work.and_then(|work| work.tree.local_issues.iter().find(|issue| &issue.id == id));
            (
                "local-issue-row",
                issue.map_or_else(|| id.clone(), |issue| issue.title.clone()),
                issue.map_or_else(
                    || "Local".into(),
                    |issue| local_meta(issue, work.map_or(&[][..], |w| &w.tree.local_issues)),
                ),
                issue.map(|issue| issue_glyph(issue.state)),
            )
        }
        Item::GitHubFailed(_, root, listing) => {
            let why = tree::github(work, root)
                .and_then(|r| r.read(*listing))
                .and_then(|read| read.as_ref().err())
                .cloned()
                .unwrap_or_default();
            ("dim", why, String::new(), None)
        }
        Item::Browser(_, _, id) => {
            let page = Tab::Browser {
                environment: it.environment().clone(),
                worktree: std::path::PathBuf::new(),
                id: *id,
            };
            let name = crate::browser::title(&page);
            // A page freed to save memory is dimmed and says so; it loads
            // again where it was when it is shown.
            let freed = crate::browser::is_freed(&page);
            (
                if freed { "dim" } else { "" },
                name.unwrap_or_else(|| "New page".into()),
                if freed { "Freed".into() } else { String::new() },
                None,
            )
        }
        Item::Pending(_, _, id) => match view.making.iter().find(|p| p.id == *id) {
            Some(pending) => pending_look(pending),
            None => ("dim", String::new(), String::new(), None),
        },
        Item::Resource(_, _, id) => {
            let kept = keeper.and_then(|work| work.tree.resources.iter().find(|r| &r.id == id));
            (
                "",
                kept.map_or_else(|| id.clone(), |r| r.title()),
                kept.map(|r| r.target.clone()).unwrap_or_default(),
                None,
            )
        }
        Item::File { .. }
        | Item::Waiting(_, _)
        | Item::Gathered(_)
        | Item::InTask(..)
        | Item::InProject(..) => ("", String::new(), String::new(), None),
    };
    let indent = 14 * view.depth(&it);
    // The tabs of the content that show it.
    let chips = match &own {
        Item::Session(environment, id) => {
            content_now.tabs_showing(&Tab::Session(environment.clone(), id.clone()))
        }
        Item::Terminal(environment, id) => {
            content_now.tabs_showing(&Tab::Terminal(environment.clone(), *id))
        }
        Item::Browser(environment, worktree, id) => content_now.tabs_showing(&Tab::Browser {
            environment: environment.clone(),
            worktree: worktree.clone(),
            id: *id,
        }),
        _ => Vec::new(),
    }
    .iter()
    .map(usize::to_string)
    .collect::<Vec<_>>()
    .join(" ");
    let row_title = task_tip.unwrap_or_else(|| row_tip(&it).to_owned());
    let terminal = match &own {
        Item::Terminal(_, id) => Some(runs_of(terminals, *id)),
        _ => None,
    };
    let place_icon = disclosure(&it, open).or_else(|| match &own {
        Item::Browser(..) => Some(Icon::World),
        Item::Resource(_, _, id) => Some(
            match keeper
                .and_then(|work| work.tree.resources.iter().find(|r| &r.id == id))
                .map(tsumugi_model::Resource::reach)
            {
                Some(tsumugi_model::Reach::Path) => Icon::File,
                _ => Icon::World,
            },
        ),
        Item::Workspace(_, root) if t.workspace_of(root).is_some_and(|w| w.scratch) => {
            Some(Icon::Notes)
        }
        Item::Workspace(_, _) if !open => Some(Icon::Folder),
        Item::Workspace(_, _) => Some(Icon::FolderOpen),
        Item::Worktree(_, _) => Some(Icon::GitBranch),
        _ => None,
    });
    // What the console shows stands out wherever the selection is.
    let kind = match &own {
        Item::Browser(environment, worktree, id)
            if shows
                == Some(Tab::Browser {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    id: *id,
                }) =>
        {
            format!("{kind} shown")
        }
        Item::Session(environment, id)
            if shows == Some(Tab::Session(environment.clone(), id.clone())) =>
        {
            format!("{kind} shown")
        }
        Item::Terminal(environment, id)
            if shows == Some(Tab::Terminal(environment.clone(), *id)) =>
        {
            format!("{kind} shown")
        }
        _ => kind.to_string(),
    };
    let kind = if elsewhere {
        format!("{kind} elsewhere")
    } else {
        kind
    };
    // What finished or was marked unread, or holds what did, is drawn bold
    // until it is seen.
    let unread = {
        let marks = context.completions.read();
        match &own {
            Item::Session(_, id) => nav::find(t, id).is_some_and(|(_, s)| marks.unread(s)),
            Item::Terminal(_, id) => t.terminal(*id).is_some_and(|(_, _, s)| {
                marks.terminal_state(s) == Some(&tsumugi_model::State::Done)
            }),
            Item::Worktree(_, path) => t
                .worktrees()
                .find(|w| &w.worktree.path == path)
                .is_some_and(|w| w.sessions.iter().any(|s| marks.unread(s))),
            // As the rows list it: a task's worktrees are not the
            // repository's.
            Item::Workspace(environment, root) => view
                .narrowed(environment)
                .workspace_of(root)
                .is_some_and(|w| w.sessions().any(|s| marks.unread(s))),
            _ => false,
        }
    };
    let kind = if unread {
        format!("{kind} unread")
    } else {
        kind
    };
    let muted = {
        let notices = app.notices.read();
        match &own {
            Item::Workspace(environment, path) | Item::Worktree(environment, path) => {
                notices.mutes.is_muted(environment, path)
            }
            _ => false,
        }
    };
    let pinned = matches!(&own, Item::Workspace(..) | Item::Worktree(..))
        && match &own {
            Item::Workspace(environment, path) | Item::Worktree(environment, path) => {
                view.organize.is_pinned(environment, path)
            }
            _ => false,
        };
    // Work on another machine says which, and how it is reached, on its
    // workspace's row.
    let remote = match &own {
        Item::Workspace(environment, _) if *environment != hosts.environment => Some((
            app.environment_name(environment),
            crate::connection::standing_of(&app, environment),
        )),
        _ => None,
    };
    let sleeping = match &own {
        Item::Worktree(_, path) => t
            .worktrees()
            .find(|w| &w.worktree.path == path)
            .is_some_and(|w| w.sleeping()),
        _ => false,
    };
    let kind = if has_summary {
        format!("{kind} with-summary")
    } else {
        kind
    };
    let target = Target::Row(it.clone());
    // Only a worktree has work to stand in a status: a workspace's row, for
    // its main checkout, offers none to set or clear, so it would keep one
    // an agent said there for good.
    let status = match &own {
        Item::Worktree(_, path) => checkpoint_status(work, path),
        _ => None,
    };
    // Where a session can start, a button starts one there.
    let starts = matches!(it, Item::Workspace(_, _) | Item::Worktree(_, _));
    // A workspace is taken out of the tree, a worktree closed, while
    // something runs there to hold its row up.
    let closes = match &it {
        Item::Workspace(_, _) => Some("Remove from the tree"),
        Item::Worktree(_, path) => t
            .worktrees()
            .find(|w| &w.worktree.path == path)
            .filter(|w| !w.sessions.is_empty() || !w.terminals.is_empty())
            .map(|_| "Close: end what runs here"),
        Item::Pending(_, _, id) => view
            .making
            .iter()
            .find(|p| p.id == *id && p.failed.is_some())
            .map(|_| "Put this row away"),
        _ => None,
    };
    let has_draft = match &own {
        Item::Session(environment, id) | Item::Waiting(environment, id) => context
            .drafted
            .read()
            .contains(&Tab::Session(environment.clone(), id.clone())),
        _ => false,
    };
    // A session listed twice takes its new name on one row: the selected
    // one, or else its worktree's.
    let renames_here = focus.renames_here;
    let badge = row_badge(t, &app.config.read().settings, &own);
    let here = it.clone();
    let close = it.clone();
    // A task is stopped while it works and taken off the list once it does not.
    let task_action = match &own {
        Item::Task(_, id) => work
            .and_then(|work| work.tree.local_issues.iter().find(|issue| &issue.id == id))
            .map(|task| {
                if task.state.can_hide() {
                    (
                        tsumugi_core::actions::Action::TaskHide,
                        Icon::X,
                        "Take the task off the list",
                    )
                } else {
                    (
                        tsumugi_core::actions::Action::TaskStop,
                        Icon::PlayerStop,
                        "Stop the task: end what runs for it",
                    )
                }
            }),
        _ => None,
    };
    let task_row = it.clone();
    let local_issue = if let Item::LocalIssue(_, _, id) = &it {
        work.and_then(|work| work.tree.local_issues.iter().find(|issue| &issue.id == id))
            .cloned()
    } else {
        None
    };
    rsx! {
        ListRow {
            kind,
            selected: is_sel,
            style: "padding-left:{8 + indent}px",
            title: row_title,
            onclick: move |_| on.onopen.call(here.clone()),
            oncontextmenu: menu_opener(app, target),
            if let Some((g, icon, tip)) = glyph_class {
                StateGlyph { class: g, icon, size: 13, title: tip }
            }
            if let Some(icon) = place_icon {
                PlaceMark { icon }
            }
            if let Some(runs) = terminal { TerminalMark { runs } }
            if let Some(number) = number {
                span { class: "issue-number", title: "Local issue {number}", "{number}" }
            }
            span { class: "list-row-name",
                if let Item::Session(environment, id) = &own
                    && renames_here
                {
                    SessionName {
                        environment: environment.clone(), id: id.clone(), name: text.clone(), place: RenamePlace::Sidebar,
                    }
                } else { "{text}" }
            }
            SessionMark { mark }
            if let Some((name, standing)) = remote {
                span { class: "muted-mark remote-mark", title: "On {name}, another machine: {standing.words()}",
                    crate::connection::StandingDot { mark: standing.mark }
                    IconView { icon: Icon::Server, size: 12 }
                }
                if let Some(note) = standing.note {
                    crate::connection::StandingPill { note }
                }
            }
            if pinned {
                span { class: "muted-mark", title: "Pinned: it stays at the top",
                    IconView { icon: Icon::Highlight, size: 12 }
                }
            }
            if sleeping {
                span { class: "muted-mark", title: "Asleep: its sessions' programs are stopped; Wake brings them back",
                    IconView { icon: Icon::SunMoon, size: 12 }
                }
            }
            if muted {
                span { class: "muted-mark", title: "Notifications are off; the row still shows how its work stands",
                    IconView { icon: Icon::BellOff, size: 12 }
                }
            }
            if has_draft {
                DraftMark {}
            }
            if let Some(summary) = summary {
                WorkSummary { summary }
            }
            if let Some(status) = status {
                span {
                    class: "{status_class(status)}",
                    title: "{status.label()}: click to show only the worktrees in this status, again to show all",
                    onclick: move |e| {
                        e.stop_propagation();
                        let text = tsumugi_core::tree::nav::status_toggled(&app.tree.read().filter, status);
                        app.dispatch(Msg::TreeFilter(text));
                    },
                    "{status.label()}"
                }
            }
            if !meta.is_empty() {
                span { class: "list-row-meta", "{meta}" }
            }
            if !chips.is_empty() {
                span { class: "tab-where", title: "The tabs showing it", "{chips}" }
            }
            if let Some(label) = badge {
                AgentBadge { label }
            }
            if starts {
                IconButton {
                    icon: Icon::Plus,
                    place: "list-row-start",
                    title: "Start work here: a session, a local issue, a shell, or Neovim",
                    onclick: start_menu(app, it.clone()),
                }
            }
            if let Some(issue) = local_issue {
                crate::local_issues::StartIssue { environment: it.environment().clone(), issue: issue.clone() }
                crate::local_issues::HideIssue { environment: it.environment().clone(), issue }
            }
            if let Some((action, icon, tip)) = task_action {
                IconButton {
                    icon,
                    place: "list-row-close",
                    title: tip,
                    onclick: move |e: Event<MouseData>| {
                        e.stop_propagation();
                        app.dispatch(Msg::MenuRun { target: Target::Row(task_row.clone()), action: action.clone() });
                    },
                }
            }
            if let Some(tip) = closes {
                IconButton {
                    icon: Icon::X,
                    place: "list-row-close",
                    title: tip,
                    onclick: move |e: Event<MouseData>| {
                        e.stop_propagation();
                        on.onclose.call(close.clone());
                    },
                }
            }
        }
    }
}

/// A session waiting on the user, listed again below the tree.
#[component]
pub(crate) fn WaitingRow(environment: EnvironmentId, waiting: InboxItem, on: RowEvents) -> Element {
    let app = use_context::<AppCtx>();
    let item = Item::Waiting(environment.clone(), waiting.session.id.clone());
    let selected = use_memo({
        let item = item.clone();
        move || app.tree.read().selected.as_ref() == Some(&item)
    });
    let is_sel = selected();
    let shown = app.content.read().active()
        == Some(&Tab::Session(
            environment.clone(),
            waiting.session.id.clone(),
        ));
    let badge = {
        let hosts = app.hosts.read();
        row_badge(
            tree::listed(hosts.work(&environment)),
            &app.config.read().settings,
            &item,
        )
    };
    let sub = format!("{} · {}", waiting.workspace, waiting.wait);
    let target = Target::Row(item.clone());
    rsx! {
        ListRow {
            kind: if shown { "shown" } else { "" },
            selected: is_sel,
            onclick: move |_| on.onopen.call(item.clone()),
            oncontextmenu: menu_opener(app, target),
            span { class: "state-glyph wait", title: "waiting", style: "margin-top:2px",
                IconView { icon: Icon::Bell, size: 13 }
            }
            div { class: "sidebar-inbox-text",
                span { class: "list-row-name",
                    "{waiting.session.name}"
                    SessionMark { mark: session_mark(waiting.session.reads_only()) }
                }
                span { class: "sidebar-inbox-sub", "{sub}" }
            }
            if let Some(label) = badge {
                AgentBadge { label }
            }
        }
    }
}

/// The classes of a status chip, each spelled out so the stylesheet test can
/// see that a source writes them.
fn status_class(status: tsumugi_model::WorktreeStatus) -> &'static str {
    use tsumugi_model::WorktreeStatus::*;
    match status {
        Todo => "standing-pill status-todo",
        InProgress => "standing-pill status-in-progress",
        InReview => "standing-pill status-in-review",
        Completed => "standing-pill status-completed",
    }
}

/// The part of `tree`, of the environment keeping the projects, the
/// project `id` lists, the workspaces of its tasks' folders too, for its row
/// to count all its work there.
fn project_tree(tree: &Tree, projects: &[Project], issues: &[LocalIssue], id: &str) -> Tree {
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

#[cfg(test)]
mod tests {
    use tsumugi_model::EnvironmentId;
    use tsumugi_model::TerminalProgram;
    use tsumugi_model::testing::{session, tree};

    use super::*;
    use crate::shell::status_bar::mode_tip;

    #[test]
    fn task_folders_and_their_foldable_rows_show_their_open_state() {
        let env = EnvironmentId::unbound();
        let wrap = |row| Item::InTask("t".into(), Box::new(row));
        let rows = [
            Item::Task(env.clone(), "t".into()),
            wrap(Item::Worktree(env.clone(), "/t/r".into())),
            wrap(Item::Heading(
                env.clone(),
                "/t/r".into(),
                nav::Heading::Files,
            )),
            wrap(Item::Heading(
                env.clone(),
                "/t/r".into(),
                nav::Heading::Sessions,
            )),
            wrap(Item::File {
                environment: env.clone(),
                worktree: "/t/r".into(),
                path: "/t/r/src".into(),
                dir: true,
            }),
        ];
        for row in rows {
            assert_eq!(disclosure(&row, false), Some(Icon::ChevronRight));
            assert_eq!(disclosure(&row, true), Some(Icon::ChevronDown));
        }
        assert_eq!(
            disclosure(&wrap(Item::Session(env, "s".into())), false),
            None
        );
    }

    #[test]
    fn a_local_issue_row_names_a_priority_that_is_not_normal_and_what_it_waits_for() {
        let issue = |id: &str, state, priority, after: &[&str]| LocalIssue {
            hidden: false,
            id: id.into(),
            number: 0,
            dir: "/p".into(),
            title: format!("Title of {id}"),
            body: String::new(),
            state,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: None,
            members: Vec::new(),
            priority,
            after: after.iter().map(|id| (*id).into()).collect(),
            bot: None,
        };
        use tsumugi_model::{LocalIssueState as State, Priority};
        let all = [
            issue("a", State::Running, Priority::Normal, &[]),
            issue("b", State::Done, Priority::Normal, &[]),
            issue("c", State::Open, Priority::Low, &["a", "b"]),
            issue("d", State::Open, Priority::High, &[]),
        ];
        assert_eq!(local_meta(&all[0], &all), "Local · running");
        assert_eq!(
            local_meta(&all[2], &all),
            "Local · open · low · after Title of a"
        );
        assert_eq!(local_meta(&all[3], &all), "Local · open · high");
    }

    #[test]
    fn a_task_s_or_a_local_issue_s_row_writes_its_number_and_no_other_row_does() {
        let env = tsumugi_model::EnvironmentId::default();
        let issue = |id: &str, number| LocalIssue {
            hidden: false,
            id: id.into(),
            number,
            dir: "/p".into(),
            title: "t".into(),
            body: String::new(),
            state: tsumugi_model::LocalIssueState::Open,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: None,
            members: Vec::new(),
            priority: tsumugi_model::Priority::Normal,
            after: Vec::new(),
            bot: None,
        };
        let all = [issue("a", 12), issue("b", 0)];
        let local = |id: &str| Item::LocalIssue(env.clone(), "/p".into(), id.into());
        let task = |id: &str| Item::Task(env.clone(), id.into());
        assert_eq!(number_tag(&local("a"), &all).as_deref(), Some("#12"));
        assert_eq!(number_tag(&task("a"), &all).as_deref(), Some("#12"));
        assert_eq!(number_tag(&local("b"), &all), None, "an unnumbered issue");
        assert_eq!(number_tag(&local("gone"), &all), None);
        assert_eq!(
            number_tag(
                &Item::GitHubItem(env, "/r".into(), Listing::Issues, 12),
                &all
            ),
            None,
            "a GitHub issue keeps its own number out of it"
        );
    }

    #[test]
    fn a_task_that_left_a_worktree_behind_is_marked_unmerged_and_says_why() {
        let member = |alias: &str, kept: Option<&str>| tsumugi_model::project::TaskMember {
            alias: alias.into(),
            path: format!("/tasks/t/{alias}").into(),
            branch: format!("tsumugi/{alias}"),
            base: String::new(),
            ready: true,
            error: None,
            kept: kept.map(Into::into),
        };
        let task = LocalIssue {
            hidden: false,
            id: "t".into(),
            number: 0,
            dir: "/tasks/t".into(),
            title: "t".into(),
            body: String::new(),
            state: tsumugi_model::LocalIssueState::Done,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p".into()),
            members: vec![member("api", Some("2 changed files")), member("web", None)],
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        };

        let (meta, glyph, tip) = task_look(&task, false);
        assert_eq!(meta, "done · unmerged");
        assert_eq!(glyph, Some(UNMERGED));
        let tip = tip.unwrap();
        assert!(tip.contains("api (2 changed files)"), "{tip}");
        assert!(!tip.contains("web"), "{tip}");
        assert_eq!(task_look(&task, true).1, Some(SYNCED), "a sync shows first");

        let done = LocalIssue {
            members: vec![member("api", None)],
            ..task
        };
        assert_eq!(
            task_look(&done, false),
            (
                "done".to_owned(),
                Some(("state-glyph done", Icon::Check, "done")),
                None
            )
        );
    }

    #[test]
    fn task_and_issue_rows_use_the_session_status_palette() {
        use tsumugi_model::LocalIssueState as State;
        let cases = [
            (State::Open, "state-glyph idle", Icon::Circle),
            (State::Queued, "state-glyph idle", Icon::Circle),
            (State::Starting, "state-glyph idle", Icon::Circle),
            (State::Running, "state-glyph run", Icon::Loader),
            (State::Waiting, "state-glyph wait", Icon::Bell),
            (State::Done, "state-glyph done", Icon::Check),
            (State::Failed, "state-glyph fail", Icon::AlertTriangle),
            (State::Closed, "state-glyph idle", Icon::PlayerStop),
            (State::Cancelled, "state-glyph idle", Icon::PlayerStop),
        ];
        for (state, class, icon) in cases {
            let (got, mark, _) = task_look(
                &LocalIssue {
                    hidden: false,
                    id: "task".into(),
                    number: 0,
                    dir: "/task".into(),
                    title: "task".into(),
                    body: String::new(),
                    state,
                    record: None,
                    session: None,
                    error: None,
                    schedule: None,
                    attempts: Vec::new(),
                    project: Some("project".into()),
                    members: Vec::new(),
                    priority: Default::default(),
                    after: Vec::new(),
                    bot: None,
                },
                false,
            );
            assert_eq!(got, state.word());
            let (actual, actual_icon, _) = mark.unwrap();
            assert_eq!(actual, class, "{state:?}");
            assert_eq!(actual_icon, icon, "{state:?}");
        }
    }

    #[test]
    fn a_project_counts_the_work_of_its_repositories() {
        let t = tree()
            .session(session("a").cwd("/api"))
            .session(session("b").cwd("/notes"))
            .checkout("/api", "/api", "main")
            .found("/notes", None)
            .build();
        let projects = [tsumugi_model::testing::project("p1", "EC")
            .repo("/api")
            .build()];
        let roots = |id: &str| -> Vec<std::path::PathBuf> {
            project_tree(&t, &projects, &[], id)
                .workspaces
                .into_iter()
                .map(|ws| ws.root)
                .collect()
        };
        assert_eq!(roots("p1"), [std::path::PathBuf::from("/api")]);
    }

    #[test]
    fn a_worktree_row_shows_the_status_its_checkpoint_says_and_none_when_it_says_nothing() {
        let mut work = tsumugi_protocol::WorkSnapshot::default();
        work.tree.checkpoints = vec![tsumugi_model::Checkpoint {
            worktree: "/w".into(),
            comment: "tests are red".into(),
            status: Some(tsumugi_model::WorktreeStatus::InProgress),
            noted: String::new(),
            updated_ms: 1,
        }];
        assert_eq!(
            checkpoint_status(Some(&work), "/w".as_ref()),
            Some(tsumugi_model::WorktreeStatus::InProgress)
        );
        assert_eq!(checkpoint_status(Some(&work), "/other".as_ref()), None);
        assert_eq!(checkpoint_status(None, "/w".as_ref()), None);
    }

    #[test]
    fn a_file_is_shown_by_its_viewer_or_by_the_neovim_started_on_it() {
        let nvim = TerminalSession {
            id: 7,
            program: TerminalProgram::Neovim,
            file: Some("/w/a.rs".into()),
            ..Default::default()
        };
        let terminals = [nvim];
        let path = Path::new("/w/a.rs");
        assert!(shows_file(
            Some(&Tab::Terminal(EnvironmentId::unbound(), 7)),
            &terminals,
            path
        ));
        assert!(!shows_file(
            Some(&Tab::Terminal(EnvironmentId::unbound(), 8)),
            &terminals,
            path
        ));
        assert!(shows_file(
            Some(&Tab::Viewer(EnvironmentId::unbound(), "/w/b.png".into())),
            &terminals,
            Path::new("/w/b.png")
        ));
        assert!(!shows_file(None, &terminals, path));
    }

    #[test]
    fn a_session_row_names_its_agent_only_when_the_setting_asks_and_a_waiting_row_always() {
        use tsumugi_model::Agent;

        let sessions = [Agent::Claude, Agent::Codex].map(|agent| {
            session(agent.key())
                .agent(agent)
                .name("Review")
                .cwd("/project")
        });
        let tree = tree().sessions(sessions).build();
        let quiet = Settings::default();
        let named = Settings {
            agent_in_tree: true,
            ..Settings::default()
        };
        assert!(!quiet.agent_in_tree);
        for (id, label) in [("claude", "Claude Code"), ("codex", "Codex")] {
            let session = || Item::Session(EnvironmentId::unbound(), id.into());
            assert_eq!(row_badge(&tree, &quiet, &session()), None);
            assert_eq!(row_badge(&tree, &named, &session()).as_deref(), Some(label));
            for settings in [&quiet, &named] {
                assert_eq!(
                    row_badge(
                        &tree,
                        settings,
                        &Item::Waiting(EnvironmentId::unbound(), id.into())
                    )
                    .as_deref(),
                    Some(label)
                );
            }
        }
        for item in [
            Item::Workspace(EnvironmentId::unbound(), "/project".into()),
            Item::Worktree(EnvironmentId::unbound(), "/project".into()),
            Item::Terminal(EnvironmentId::unbound(), 1),
            Item::Session(EnvironmentId::unbound(), "missing".into()),
        ] {
            assert_eq!(row_badge(&tree, &named, &item), None);
        }
    }

    #[test]
    fn tips_that_hold_for_any_agent_name_the_session_rather_than_claude_code() {
        for tip in [
            mode_tip("DIRECT", false),
            row_tip(&Item::Session(EnvironmentId::unbound(), "s1".into())),
            row_tip(&Item::Waiting(EnvironmentId::unbound(), "s1".into())),
        ] {
            assert!(!tip.contains("Claude"), "{tip}");
        }
    }
}
