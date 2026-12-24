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
use crate::bulk_issues::RowSelection;
use crate::completion::Completions;
use crate::components::{
    AgentIcon, AgentNamed, DraftMark, FileLook, FileRow, Hue, IconButton, ListRow, RowSlot,
    SessionMark, SlotMark, TerminalMark, glyph, glyph_class, runs_of, session_mark, standing_glyph,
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

/// The kind whose colour a row's place icon is drawn in: a repository's
/// folder and its worktrees' branches in the repository's, a page or an
/// address in a port's. A heading's chevron, a scratch folder and a file
/// stay grey.
fn place_hue(icon: Icon) -> Option<Hue> {
    match icon {
        Icon::Folder | Icon::FolderOpen | Icon::GitBranch => Some(Hue::Repo),
        Icon::World => Some(Hue::Port),
        _ => None,
    }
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
            "A bot of the project; its row stands for its Home Chat, which Enter opens. Several Home Chats are listed under it; its sheet changes it"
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

/// The worktrees of a task that stayed when it ended, in words, each with why.
fn left_words(left: &[(&tsumugi_model::project::TaskMember, &str)]) -> String {
    left.iter()
        .map(|(member, why)| format!("{} ({why})", member.alias))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The mark a task's row draws, how it stands and not what it left behind,
/// which its marks after the title tell; and the tip of the row, that says
/// which worktrees it left behind and why.
fn task_look(
    task: &LocalIssue,
    synced: bool,
    work: Option<&tsumugi_protocol::WorkSnapshot>,
) -> (Option<Glyph>, Option<String>, Option<u64>) {
    let left = task.orphaned();
    let tip = (!left.is_empty()).then(|| {
        let words = left_words(&left);
        if task.unmerged().is_empty() {
            format!(
                "Its worktrees stayed when it ended: {words}. A cleanup, or deleting them, ends this"
            )
        } else {
            format!(
                "Its worktrees stayed when it ended, holding work not yet merged: {words}. Merging their branches into the main checkouts and a cleanup, or deleting them, ends this"
            )
        }
    });
    if synced {
        return (Some(SYNCED), tip, None);
    }
    let status = tsumugi_core::tone::issue_status(task, work);
    (Some(issue_glyph(&status)), tip, status.since)
}

/// What a task left behind, as the marks after its title: the worktrees that
/// hold commits not merged, and those that stayed for another reason.
fn left_marks(task: &LocalIssue) -> (Option<String>, Option<String>) {
    let unmerged = task.unmerged();
    let others: Vec<_> = task
        .orphaned()
        .into_iter()
        .filter(|(_, why)| !tsumugi_model::project::kept_unmerged(why))
        .collect();
    (
        (!unmerged.is_empty()).then(|| {
            format!(
                "Unmerged: its worktrees hold work not yet merged into the main checkout: {}",
                left_words(&unmerged)
            )
        }),
        (!others.is_empty()).then(|| format!("Worktree left: {}", left_words(&others))),
    )
}

/// What a task's or a local issue's row says beside its title, as marks
/// rather than words: the title keeps the room, and these go first.
#[derive(Debug, Clone, Default, PartialEq)]
struct IssueMarks {
    /// Kept by Tsumugi, said only where GitHub's issues are listed beside it.
    local: bool,
    /// A priority that is not normal.
    priority: Option<tsumugi_model::Priority>,
    /// The titles of the issues it still waits for.
    after: Vec<String>,
    /// The words of the mark of the bot that leads it.
    bot: Option<String>,
    /// What says it ended with work not yet merged into the main checkout.
    unmerged: Option<String>,
    /// What says its worktrees stayed when it ended, for another reason.
    left: Option<String>,
}

impl IssueMarks {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The words of the mark of a task led as the bot `bot`, named `name`: that,
/// and the session that requested the task unless that is the bot itself.
fn led_by(name: &str, bot: &str, requester: Option<&tsumugi_model::Requester>) -> String {
    match requester.filter(|r| r.bot.as_deref() != Some(bot)) {
        Some(requester) => format!("Led as {name}, requested by {}", requester.name),
        None => format!("Led as {name}"),
    }
}

/// The words of the mark of a session that runs as the bot named `name`.
fn runs_as(name: &str) -> String {
    format!("Runs as {name}")
}

/// What a local issue's row marks: a priority that is not normal and the
/// issues it still waits for, and that it is local when `beside_github` says
/// issues of GitHub are listed with it.
fn local_marks(issue: &LocalIssue, all: &[LocalIssue], beside_github: bool) -> IssueMarks {
    IssueMarks {
        local: beside_github,
        priority: (!issue.priority.is_normal()).then_some(issue.priority),
        after: issue
            .waiting_on(all)
            .iter()
            .map(|followed| followed.title.clone())
            .collect(),
        bot: None,
        unmerged: None,
        left: None,
    }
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

/// The status mark used by task and issue rows: the icon of the state, in the
/// tone core gives it.
fn issue_glyph(status: &tsumugi_core::tone::IssueStatus) -> Glyph {
    let state = status.state;
    use tsumugi_model::LocalIssueState as State;
    let icon = match state {
        State::Open => Icon::Circle,
        State::Queued => Icon::Clock,
        State::Starting | State::Running => Icon::Loader,
        State::Waiting => Icon::Bell,
        State::Done => Icon::Check,
        State::Failed => Icon::AlertTriangle,
        State::Closed | State::Cancelled => Icon::PlayerStop,
    };
    (
        if !status.pulse && matches!(state, State::Queued | State::Starting | State::Running) {
            "state-glyph pending"
        } else {
            glyph_class(tsumugi_core::tone::local_issue_state(state))
        },
        icon,
        status.label,
    )
}

fn checks_glyph(standing: Standing) -> (&'static str, Icon, &'static str) {
    let (icon, tip) = match standing {
        Standing::Passed => (Icon::Check, "Every check passed"),
        Standing::Failed => (Icon::X, "A check failed"),
        Standing::Pending => (Icon::Loader, "Checks are running"),
    };
    (glyph_class(tsumugi_core::tone::checks(standing)), icon, tip)
}

/// The agent a session's row runs, and the profile it started from as
/// `settings` name it. A session's row of one line in the tree has it only
/// when `agent_in_tree` asks: the details panel says the agent, and the row's
/// room is kept for its name. A waiting row of the inbox always has it.
pub(crate) fn row_agent(tree: &Tree, settings: &Settings, item: &Item) -> Option<AgentNamed> {
    match item {
        Item::Session(..) if !settings.agent_in_tree => None,
        Item::Session(_, id) | Item::Waiting(_, id) => {
            nav::find(tree, id).map(|(_, s)| AgentNamed::of(settings, s))
        }
        _ => None,
    }
}

fn enabled_bot_schedules(schedules: &[tsumugi_model::Schedule], bot: &str) -> usize {
    schedules
        .iter()
        .filter(|s| s.enabled && s.target.bot_mode(bot).is_some())
        .count()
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

/// What the second line of a two-line row says after its agent's icon: its
/// code, then where it runs or who started it.
pub(crate) fn card_meta(parts: [Option<String>; 2]) -> String {
    parts
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The second line of a two-line row: the icon of the agent that runs it,
/// `text`, then `children`.
#[component]
pub(crate) fn CardMeta(
    agent: Option<AgentNamed>,
    text: String,
    #[props(default)] place: String,
    #[props(default)] title: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        div { class: "row-card-meta {place}", title,
            if let Some(AgentNamed { agent, name }) = agent {
                AgentIcon { agent, title: name, size: 12 }
            }
            span { class: "row-card-meta-text", "{text}" }
            {children}
        }
    }
}

/// A directory by its own name and the one it is in.
pub(crate) fn short_dir(path: &Path) -> String {
    let mut parts: Vec<_> = path
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.reverse();
    parts.join("/")
}

/// What a row of work to keep an eye on says beside its name and under it.
struct Card {
    word: &'static str,
    tone: &'static str,
    agent: Option<AgentNamed>,
    meta: String,
}

/// How a session's second line reads. In the whole tree, which lists a
/// session by where it runs, it says who started it; under the active work,
/// which lists it under its starter, where it runs.
fn session_meta(tree: &Tree, session: &tsumugi_model::Session, nested: bool) -> String {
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

#[derive(Default)]
struct IssuePress {
    serial: u64,
    origin: Option<(f64, f64)>,
    consumed: bool,
}

impl IssuePress {
    fn start(&mut self, primary: bool, x: f64, y: f64) -> u64 {
        self.serial += 1;
        self.origin = primary.then_some((x, y));
        self.consumed = false;
        self.serial
    }
    fn cancel(&mut self) {
        self.origin = None;
    }
    fn moved(&mut self, x: f64, y: f64) {
        if self.origin.is_some_and(|(a, b)| (x - a).hypot(y - b) > 5.) {
            self.cancel();
        }
    }
    fn finish(&mut self, serial: u64) -> bool {
        if self.serial != serial || self.origin.take().is_none() {
            return false;
        }
        self.consumed = true;
        true
    }
    fn consume(&mut self) -> bool {
        std::mem::take(&mut self.consumed)
    }
}

#[component]
pub(crate) fn TreeRow(
    item: Item,
    context: RowContext,
    on: RowEvents,
    bulk: Option<(crate::bulk_issues::Group, crate::bulk_issues::Issue)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut press = use_signal(IssuePress::default);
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
    let review_comments = match &own {
        Item::GitHubItem(_, root, Listing::Pulls, number) => tree::github(work, root)
            .and_then(|repo| crate::pull_comments::inbox_mark(work, &repo.slug, *number)),
        _ => None,
    };
    let is_sel = focus.selected;
    let open = view.is_open(&it);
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
                slot: true,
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
                tree::replies(keeper),
                &context.completions.read(),
                &it,
            )
        }
        _ => summarize(
            view.narrowed(it.environment()),
            tree::replies(work),
            &context.completions.read(),
            &it,
        ),
    };
    let has_summary = summary.as_ref().is_some_and(|s| !s.is_empty());
    if let Item::Project(environment, id) = &it {
        let muted = app
            .notices
            .read()
            .mutes
            .project_muted(environment, projects, id);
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
                RowSlot { mark: SlotMark::Place { icon: if open { Icon::ChevronDown } else { Icon::ChevronRight }, hue: None } }
                span { class: "list-row-name", "{name}" }
                if muted {
                    span { class: "muted-mark", title: "Notifications are off; the row still shows how its work stands",
                        IconView { icon: Icon::BellOff, size: 12 }
                    }
                }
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
    // A bot's row with just one Home Chat stands for that session: it shows
    // its state and marks, and what opens, stops or unreads it acts on it.
    let chat = tree::folded_chat(&hosts, &own);
    let sown = chat.as_ref().unwrap_or(&own);
    let mut since = match sown {
        Item::Session(_, id) => nav::find(t, id).and_then(|(_, s)| s.working_since_ms),
        _ => None,
    };
    let mark = match sown {
        Item::Session(_, id) => nav::find(t, id).and_then(|(_, s)| session_mark(s.reads_only())),
        _ => None,
    };
    let project = |id: &str| projects.iter().find(|p| p.id == id);
    let syncs = keeper.map_or(&[][..], |work| work.tree.syncs.as_slice());
    let tasks = keeper.map_or(&[][..], |work| work.tree.local_issues.as_slice());
    let mut task_tip = None;
    let mut marks = IssueMarks::default();
    let linked_pulls = tree::row_pulls(work, &it);
    let mut pull_stage = None;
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
            let (glyph, tip, elapsed) = task.map_or((synced.then_some(SYNCED), None, None), |t| {
                task_look(t, synced, keeper)
            });
            since = elapsed;
            task_tip = tip;
            (marks.unmerged, marks.left) = task.map_or((None, None), left_marks);
            // A task led as a bot says which, by a mark.
            marks.bot = task.and_then(|t| {
                let bot = t.bot.as_deref()?;
                let bots = &project(t.project.as_deref()?)?.bots;
                let led = bots.iter().find(|b| b.id == bot)?;
                Some(led_by(&led.name, bot, t.requester.as_ref()))
            });
            (
                "local-issue-row",
                task.map_or_else(|| id.clone(), |t| t.title.clone()),
                String::new(),
                glyph,
            )
        }
        Item::Bot(_, project_id, id) => {
            // What it starts as is the bot sheet's to show and change.
            let bot = project(project_id).and_then(|p| p.bots.iter().find(|b| &b.id == id));
            // With one Home Chat, its code and how it stands are the bot's.
            let session = chat.as_ref().and_then(|row| match row {
                Item::Session(_, id) => nav::find(t, id).map(|(_, s)| s.clone()),
                _ => None,
            });
            (
                "local-issue-row",
                bot.map_or_else(|| id.clone(), |b| b.name.clone()),
                session
                    .as_ref()
                    .and_then(|s| s.code.as_ref())
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                // Marked by its standing, below.
                None,
            )
        }
        Item::Workspace(_, root) => {
            // A workspace listed for its browser pages alone is in the rows'
            // tree and not in what the host lists.
            let name = t
                .workspace_of(root)
                .or_else(|| view.narrowed(it.environment()).workspace_of(root))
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
            let rows = view.narrowed(it.environment());
            let label = node
                .or_else(|| rows.worktrees().find(|w| &w.worktree.path == path))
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
            // One of several Home Chats of a bot would repeat the bot's name
            // as it is: it says what it is, and its code tells it apart.
            let repeats = t.find(id).is_some_and(|(_, w, s)| {
                projects
                    .iter()
                    .flat_map(|p| &p.bots)
                    .any(|bot| bot.is_home(&w.worktree.path) && bot.name == s.name)
            });
            marks.bot = s
                .as_ref()
                .and_then(|s| tsumugi_model::bot::running_as(projects, tasks, s))
                .map(|bot| runs_as(&bot.name));
            (
                "",
                if repeats {
                    "Home Chat".to_owned()
                } else {
                    s.as_ref()
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| id.clone())
                },
                s.as_ref()
                    .and_then(|s| s.code.as_ref())
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                // Marked by its standing, below.
                None,
            )
        }
        Item::Terminal(_, id) => {
            let terminal = t.terminal(*id).map(|(_, _, s)| s);
            let name = terminal.map(|s| s.name.clone()).unwrap_or_default();
            // Marked by its state, below.
            ("", name, String::new(), None)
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
            pull_stage = found.and_then(|item| item.pull_stage(tsumugi_model::PullState::Open));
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
            // Inside a project it is plain that an issue is local; beside a
            // repository's own GitHub issues it is not.
            let beside_github = view.project_of(&it).is_none()
                && issue
                    .and_then(|issue| t.workspace_of(&issue.dir))
                    .is_some_and(|ws| {
                        tree::github(work, &ws.root)
                            .and_then(|r| r.read(Listing::Issues))
                            .is_some_and(|read| read.as_ref().is_ok_and(|items| !items.is_empty()))
                    });
            if let Some(issue) = issue {
                marks = local_marks(
                    issue,
                    work.map_or(&[][..], |w| &w.tree.local_issues),
                    beside_github,
                );
            }
            (
                "local-issue-row",
                issue.map_or_else(|| id.clone(), |issue| issue.title.clone()),
                String::new(),
                issue.map(|issue| {
                    let status = tsumugi_core::tone::issue_status(issue, work);
                    since = status.since;
                    issue_glyph(&status)
                }),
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
    // A session, and a bot standing for its one Home Chat, are marked as every
    // view of a session marks it.
    let standing_mark = match sown {
        Item::Session(_, id) => nav::find(t, id)
            .and_then(|(_, s)| standing_glyph(&tsumugi_core::standing::of(s, tree::replies(work)))),
        Item::Terminal(_, id) => t
            .terminal(*id)
            .and_then(|(_, _, s)| context.completions.read().terminal_state(s).and_then(glyph)),
        _ => None,
    };
    let glyph_class: Option<(&'static str, Icon, String)> = standing_mark
        .or_else(|| glyph_class.map(|(class, icon, tip)| (class, icon, tip.to_owned())));
    let indent = 14 * view.depth(&it);
    // The tabs of the content that show it.
    let chips = match sown {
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
        Item::Workspace(environment, root)
            if t.workspace_of(root)
                .or_else(|| view.narrowed(environment).workspace_of(root))
                .is_some_and(|w| w.scratch) =>
        {
            Some(Icon::Notes)
        }
        Item::Workspace(_, _) if !open => Some(Icon::Folder),
        Item::Workspace(_, _) => Some(Icon::FolderOpen),
        Item::Worktree(_, _) => Some(Icon::GitBranch),
        _ => None,
    });
    // What the console shows stands out wherever the selection is.
    let kind = match sown {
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
        match sown {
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
    let kind = if linked_pulls.is_empty() {
        kind
    } else {
        format!("{kind} with-linked-pulls")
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
    let config = app.config.read();
    let settings = &config.settings;
    let card = match (&own, sown) {
        (Item::Task(_, id), _) => tasks.iter().find(|i| &i.id == id).and_then(|task| {
            let status = tsumugi_core::tone::issue_status(task, keeper);
            tsumugi_core::tone::issue_needs_watching(status.state).then(|| {
                let session = task
                    .session
                    .as_ref()
                    .and_then(|id| nav::find(tree::listed(keeper), id));
                Card {
                    word: status.label,
                    tone: status.tone.class(),
                    agent: session.map(|(_, s)| AgentNamed::of(settings, s)),
                    meta: session.map_or_else(
                        || short_dir(&task.dir),
                        |(_, s)| session_meta(tree::listed(keeper), s, true),
                    ),
                }
            })
        }),
        (_, Item::Session(_, id)) => nav::find(t, id).and_then(|(_, s)| {
            let standing = tsumugi_core::standing::of(s, tree::replies(work));
            standing.needs_watching().then(|| Card {
                word: standing.word,
                tone: standing.tone.class(),
                agent: Some(AgentNamed::of(settings, s)),
                meta: session_meta(t, s, view.active_only()),
            })
        }),
        _ => None,
    };
    // A session's code is on its second line then.
    let under_name = card
        .as_ref()
        .is_some_and(|card| card.meta.split(" · ").any(|part| part == meta));
    let depth = view.depth(&it);
    let kind = if depth > 0 {
        format!("{kind} nested")
    } else {
        kind
    };
    let kind = if view.is_empty_heading(&it) {
        format!("{kind} empty")
    } else {
        kind
    };
    let kind = if card.is_some() {
        format!("{kind} row-card")
    } else {
        kind
    };
    // What has nothing to say takes a dot, fainter if it never started.
    let unstarted = match &own {
        Item::Session(..) | Item::Terminal(..) | Item::Task(..) => Some(false),
        Item::LocalIssue(..) => Some(true),
        Item::Bot(_, project_id, id) => Some(
            !project(project_id)
                .and_then(|p| p.bots.iter().find(|b| &b.id == id))
                .is_some_and(|bot| tree::running_home_chat(work, bot)),
        ),
        _ => None,
    };
    // A repository keeps its folder where it is, so a sync is said after
    // its name instead.
    let (glyph_class, synced) = match &own {
        Item::Workspace(..) => (None, glyph_class),
        _ => (glyph_class, None),
    };
    let slot = match (glyph_class, unstarted, place_icon) {
        (Some(("state-glyph idle", Icon::Circle, _)), Some(_), _) => SlotMark::Dot {
            unstarted: matches!(own, Item::LocalIssue(..)),
        },
        (Some((class, icon, title)), ..) => SlotMark::State {
            class: class.to_owned(),
            icon,
            title,
        },
        (None, Some(unstarted), _) => SlotMark::Dot { unstarted },
        (None, None, Some(icon)) => SlotMark::Place {
            icon,
            hue: place_hue(icon),
        },
        _ => SlotMark::Empty,
    };
    let selecting = bulk
        .as_ref()
        .is_some_and(|(group, _)| crate::bulk_issues::tree_controls(&app.bulk_tree.read(), group));
    let has_draft = match sown {
        Item::Session(environment, id) | Item::Waiting(environment, id) => context
            .drafted
            .read()
            .contains(&Tab::Session(environment.clone(), id.clone())),
        _ => false,
    };
    // A session listed twice takes its new name on one row: the selected
    // one, or else its worktree's.
    let renames_here = focus.renames_here;
    // A two-line row marks its agent on the second line.
    let agent = row_agent(t, settings, sown).filter(|_| card.is_none());
    let scheduled = match (&own, work) {
        (Item::Bot(_, _, id), Some(work)) => enabled_bot_schedules(&work.tree.schedules, id),
        _ => 0,
    };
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
    let selectable = bulk.is_some();
    let held = it.clone();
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
            style: "padding-left:{8 + indent}px; --depth:{depth}",
            title: row_title,
            onmousedown: move |e: MouseEvent| {
                if !selectable {return;}
                let primary=e.trigger_button()==Some(dioxus::html::input_data::MouseButton::Primary);
                let pos=e.client_coordinates();
                let serial=press.write().start(primary,pos.x,pos.y);
                if primary {
                    let item=held.clone();
                    spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        if press.write().finish(serial) && app.sidebar.peek().panel==tsumugi_core::sidebar::Panel::Tree {
                            RowSelection::Select.run(app, item);
                        }
                    });
                }
            },
            onmousemove: move |e:MouseEvent| {
                if selectable && press.peek().origin.is_some(){
                    let pos=e.client_coordinates();
                    press.write().moved(pos.x,pos.y);
                }
            },
            onmouseleave: move |_| press.write().cancel(),
            onmouseup: move |_| press.write().cancel(),
            onclick: move |e:MouseEvent| {
                if selectable && press.write().consume(){return;}
                if selectable && let Some(action) = RowSelection::click(e.modifiers().ctrl(), e.modifiers().meta()) {
                    action.run(app, here.clone());
                }else{
                    on.onopen.call(here.clone());
                }
            },
            oncontextmenu: menu_opener(app, target),
            {
                let two_lines = card.as_ref().map(|card| (card.agent.clone(), card.meta.clone()));
                let head = rsx! {
                // The checkbox takes the mark's place, so names stay in line.
                if selecting && let Some((group, issue)) = bulk {
                    RowSlot { mark: SlotMark::Empty,
                        {crate::bulk_issues::tree_checkbox(app, task_row.clone(), group, issue)}
                    }
                } else {
                    RowSlot { mark: slot }
                }
                if let Some(number) = number {
                    span { class: "issue-number", title: "Local issue {number}", "{number}" }
                }
                span { class: if card.is_some() { "list-row-name row-card-name" } else { "list-row-name" },
                    if let Item::Session(environment, id) = &own
                        && renames_here
                    {
                        SessionName {
                            environment: environment.clone(), id: id.clone(), name: text.clone(), place: RenamePlace::Sidebar,
                        }
                    } else { "{text}" }
                }
                SessionMark { mark }
                if let Some(runs) = terminal { TerminalMark { runs } }
                if let Some((class, icon, title)) = synced {
                    span { class: "{class}", title, IconView { icon, size: 13 } }
                }
                if card.is_none() && let Some(since) = since {
                    crate::sidebar::WorkElapsed { since }
                }
                if let Some((name, standing)) = remote {
                    span { class: "muted-mark remote-mark", title: "On {name}, another machine: {standing.words()}",
                        crate::connection::StandingDot { mark: standing.mark }
                        IconView { icon: Icon::Server, size: 12 }
                    }
                    if let Some(note) = standing.note {
                        crate::connection::StandingPill { note }
                    }
                }
                if scheduled > 0 {
                    span { class: "muted-mark", title: "Enabled bot schedules",
                        IconView { icon: Icon::Clock, size: 12 }
                        "{scheduled}"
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
                        "{tsumugi_core::tone::worktree_status_word(status)}"
                    }
                }
                if !meta.is_empty() && !under_name {
                    span { class: "list-row-meta", "{meta}" }
                }
                if let Some(stage) = pull_stage {
                    span { class: "pull-stage {tsumugi_core::tone::pull_stage(stage).class()}",
                        "{tsumugi_core::pull_change::stage_label(stage)}"
                    }
                }
                if let Some(mark) = review_comments {
                    span { class: "pull-stage", "{mark}" }
                }
                if !marks.is_empty() {
                    IssueMarksView { marks }
                }
                if !chips.is_empty() {
                    span { class: "tab-where", title: "The tabs showing it", "{chips}" }
                }
                if card.is_some() && let Some(since) = since {
                    crate::sidebar::WorkElapsed { since }
                }
                if let Some(card) = &card {
                    span { class: "row-card-state {card.tone}", "{card.word}" }
                }
                if let Some(AgentNamed { agent, name }) = agent {
                    AgentIcon { agent, title: name }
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
                };
                match two_lines {
                    Some((agent, meta)) => {
                        let title = match &agent {
                            Some(agent) => format!("{} · {meta}", agent.name),
                            None => meta.clone(),
                        };
                        rsx! {
                            div { class: "row-card-head", {head} }
                            CardMeta { agent, text: meta, title }
                        }
                    }
                    None => head,
                }
            }
            if !linked_pulls.is_empty() {
                crate::pull_links::PullLinks { environment: it.environment().clone(), pulls: linked_pulls.into_iter().cloned().collect::<Vec<_>>() }
            }
        }
    }
}

/// The marks after a task's or a local issue's title, each with its words in
/// its tip.
#[component]
fn IssueMarksView(marks: IssueMarks) -> Element {
    let IssueMarks {
        local,
        priority,
        after,
        bot,
        unmerged,
        left,
    } = marks;
    rsx! {
        span { class: "issue-marks",
            if let Some(bot) = bot {
                span { class: "issue-mark", title: "{bot}",
                    IconView { icon: Icon::Cpu, size: 12 }
                }
            }
            if let Some(unmerged) = unmerged {
                span { class: "issue-mark unmerged", title: "{unmerged}",
                    IconView { icon: Icon::GitBranch, size: 12 }
                }
            }
            if let Some(left) = left {
                span { class: "issue-mark left", title: "{left}",
                    IconView { icon: Icon::Folder, size: 12 }
                }
            }
            if local {
                span { class: "issue-mark", title: "A local issue: kept by Tsumugi, not on GitHub",
                    IconView { icon: Icon::DeviceDesktop, size: 12 }
                }
            }
            if let Some(priority) = priority {
                span {
                    class: if priority == tsumugi_model::Priority::High { "issue-mark priority-high" } else { "issue-mark priority-low" },
                    title: "{priority.word()} priority",
                    IconView { icon: if priority == tsumugi_model::Priority::High { Icon::ChevronUp } else { Icon::ChevronDown }, size: 14 }
                }
            }
            if !after.is_empty() {
                span { class: "issue-mark after", title: "Waits for: {after.join(\", \")}",
                    IconView { icon: Icon::Link, size: 12 }
                    "{after.len()}"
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
    let agent = {
        let hosts = app.hosts.read();
        row_agent(
            tree::listed(hosts.work(&environment)),
            &app.config.read().settings,
            &item,
        )
    };
    let sub = format!("{} · {}", waiting.workspace, waiting.words());
    let sub_tip = match &agent {
        Some(agent) => format!("{} · {sub}", agent.name),
        None => sub.clone(),
    };
    let target = Target::Row(item.clone());
    let bell = SlotMark::State {
        class: "state-glyph wait".to_owned(),
        icon: Icon::Bell,
        title: waiting.words().to_string(),
    };
    rsx! {
        ListRow {
            kind: if shown { "row-card tinted shown" } else { "row-card tinted" },
            selected: is_sel,
            onclick: move |_| on.onopen.call(item.clone()),
            oncontextmenu: menu_opener(app, target),
            div { class: "row-card-head",
                RowSlot { mark: bell }
                span { class: "list-row-name row-card-name",
                    "{waiting.session.name}"
                    SessionMark { mark: session_mark(waiting.session.reads_only()) }
                }
            }
            CardMeta { agent, text: sub, title: sub_tip }
        }
    }
}

/// The classes of a status chip: the soft pill, in the tone of the status.
fn status_class(status: tsumugi_model::WorktreeStatus) -> String {
    format!(
        "standing-pill status-chip {}",
        tsumugi_core::tone::worktree_status(status).class()
    )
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

    #[test]
    fn a_repository_s_rows_and_a_page_s_take_the_colour_of_their_kind_and_headings_stay_grey() {
        for (icon, hue) in [
            (Icon::Folder, Some(Hue::Repo)),
            (Icon::FolderOpen, Some(Hue::Repo)),
            (Icon::GitBranch, Some(Hue::Repo)),
            (Icon::World, Some(Hue::Port)),
            (Icon::ChevronRight, None),
            (Icon::ChevronDown, None),
            (Icon::Notes, None),
            (Icon::File, None),
        ] {
            assert_eq!(place_hue(icon), hue, "{icon:?}");
        }
    }

    #[test]
    fn a_second_line_joins_what_there_is_and_keeps_the_end_of_the_directory() {
        assert_eq!(
            card_meta([Some("T3QP".into()), Some("tsumugi-wt/355".into())]),
            "T3QP · tsumugi-wt/355"
        );
        assert_eq!(card_meta([None, Some("Family".into())]), "Family");
        assert_eq!(
            short_dir(Path::new("/home/a/tsumugi-wt/355")),
            "tsumugi-wt/355"
        );
        assert_eq!(short_dir(Path::new("r")), "r");
    }

    #[test]
    fn a_status_chip_is_the_soft_pill_in_the_tone_of_the_status() {
        use tsumugi_model::WorktreeStatus::*;
        for (status, class) in [
            (Todo, "standing-pill status-chip idle"),
            (InProgress, "standing-pill status-chip run"),
            (InReview, "standing-pill status-chip wait"),
            (Completed, "standing-pill status-chip done"),
        ] {
            assert_eq!(status_class(status), class, "{status:?}");
        }
    }

    #[test]
    fn a_check_mark_is_drawn_in_the_tone_of_how_the_checks_stand() {
        for (standing, class) in [
            (Standing::Passed, "state-glyph done"),
            (Standing::Failed, "state-glyph fail"),
            (Standing::Pending, "state-glyph run"),
        ] {
            assert_eq!(checks_glyph(standing).0, class);
        }
    }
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
    fn a_bot_row_counts_only_its_enabled_bot_schedules() {
        use tsumugi_model::{BotScheduleMode, Cadence, Schedule, ScheduleTarget};
        let schedule = |target, enabled| Schedule {
            id: "schedule".into(),
            number: 1,
            name: "Check".into(),
            prompt: "check".into(),
            dir: Default::default(),
            profile: None,
            timezone: "UTC".into(),
            cadence: Cadence::Every { minutes: 30 },
            target,
            enabled,
            grace_minutes: 12,
            next_ms: None,
            last: None,
            held_ms: None,
        };
        let bot = |id: &str, mode| ScheduleTarget::Bot {
            bot: id.into(),
            mode,
        };
        let schedules = [
            schedule(bot("b", BotScheduleMode::Chat), true),
            schedule(bot("b", BotScheduleMode::Task), true),
            schedule(bot("b", BotScheduleMode::Chat), false),
            schedule(bot("another", BotScheduleMode::Task), true),
            schedule(ScheduleTarget::Tidy { bot: "b".into() }, true),
        ];
        assert_eq!(enabled_bot_schedules(&schedules, "b"), 2);
        assert_eq!(enabled_bot_schedules(&schedules, "missing"), 0);
    }

    #[test]
    fn a_session_row_marks_the_bot_it_runs_as() {
        assert_eq!(runs_as("Dev"), "Runs as Dev");
    }

    #[test]
    fn a_task_row_names_its_requester_in_the_tip_of_the_bot_mark_unless_it_is_the_bot() {
        let by = |bot: Option<&str>, name: &str| tsumugi_model::Requester {
            session: tsumugi_model::SessionId::new(),
            bot: bot.map(Into::into),
            name: name.into(),
            holder: None,
        };
        assert_eq!(led_by("Dev", "b1", None), "Led as Dev");
        assert_eq!(
            led_by("Dev", "b1", Some(&by(Some("b1"), "Dev"))),
            "Led as Dev",
            "the bot that queued its own task says nothing more"
        );
        assert_eq!(
            led_by("Dev", "b1", Some(&by(Some("b2"), "Planner"))),
            "Led as Dev, requested by Planner"
        );
        assert_eq!(
            led_by("Dev", "b1", Some(&by(None, "scratch"))),
            "Led as Dev, requested by scratch"
        );
    }

    #[test]
    fn a_local_issue_row_marks_a_priority_that_is_not_normal_and_what_it_waits_for_and_says_no_words()
     {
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
            requester: None,
        };
        use tsumugi_model::{LocalIssueState as State, Priority};
        let all = [
            issue("a", State::Running, Priority::Normal, &[]),
            issue("b", State::Done, Priority::Normal, &[]),
            issue("c", State::Open, Priority::Low, &["a", "b"]),
            issue("d", State::Open, Priority::High, &[]),
        ];
        assert!(
            local_marks(&all[0], &all, false).is_empty(),
            "its state is the mark before it, and a normal priority says nothing"
        );
        let low = local_marks(&all[2], &all, false);
        assert_eq!(low.priority, Some(Priority::Low));
        assert_eq!(
            low.after,
            ["Title of a"],
            "only what it still waits for, and finished work is not counted"
        );
        assert_eq!(
            local_marks(&all[3], &all, false).priority,
            Some(Priority::High)
        );
        assert!(
            !local_marks(&all[0], &all, false).local,
            "inside a project it is plain that an issue is local"
        );
        assert!(
            local_marks(&all[0], &all, true).local,
            "beside GitHub's issues it is told by a mark"
        );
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
            requester: None,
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
            requester: None,
        };

        let (glyph, tip, _) = task_look(&task, false, None);
        // How it ended stays the mark's; what it left is a mark after the title.
        assert_eq!(
            glyph,
            Some(("state-glyph done", Icon::Check, "done · worktree left"))
        );
        let tip = tip.unwrap();
        assert!(tip.contains("api (2 changed files)"), "{tip}");
        assert!(!tip.contains("web"), "{tip}");
        let (unmerged, left) = left_marks(&task);
        assert_eq!(unmerged, None, "changes not committed are not unmerged");
        assert!(left.unwrap().contains("api (2 changed files)"));
        assert_eq!(
            task_look(&task, true, None).0,
            Some(SYNCED),
            "a sync shows first"
        );

        let done = LocalIssue {
            members: vec![member("api", None)],
            ..task
        };
        assert_eq!(
            task_look(&done, false, None),
            (Some(("state-glyph done", Icon::Check, "done")), None, None)
        );
    }

    #[test]
    fn a_working_issue_pulses_even_before_its_start_time_is_known() {
        let status = tsumugi_core::tone::IssueStatus {
            state: tsumugi_model::LocalIssueState::Running,
            label: "running",
            tone: tsumugi_core::standing::Tone::Working,
            pulse: true,
            since: None,
        };
        assert_eq!(
            issue_glyph(&status),
            ("state-glyph run", Icon::Loader, "running")
        );
    }

    #[test]
    fn task_and_issue_rows_use_the_session_status_palette() {
        use tsumugi_model::LocalIssueState as State;
        let cases = [
            (State::Open, "state-glyph idle", Icon::Circle),
            (State::Queued, "state-glyph pending", Icon::Clock),
            (State::Starting, "state-glyph pending", Icon::Loader),
            (State::Running, "state-glyph pending", Icon::Loader),
            (State::Waiting, "state-glyph wait", Icon::Bell),
            (State::Done, "state-glyph done", Icon::Check),
            (State::Failed, "state-glyph fail", Icon::AlertTriangle),
            (State::Closed, "state-glyph idle", Icon::PlayerStop),
            (State::Cancelled, "state-glyph idle", Icon::PlayerStop),
        ];
        for (state, class, icon) in cases {
            let (mark, _, _) = task_look(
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
                    requester: None,
                },
                false,
                None,
            );
            let (actual, actual_icon, tip) = mark.unwrap();
            assert_eq!(tip, state.word(), "the words are the mark's tip");
            assert_eq!(actual, class, "{state:?}");
            assert_eq!(actual_icon, icon, "{state:?}");
        }
    }

    #[test]
    fn a_task_unmerged_keeps_how_it_ended_as_its_mark_and_says_unmerged_after_its_title() {
        use tsumugi_model::LocalIssueState as State;
        let task = |state, kept: Option<&str>| LocalIssue {
            hidden: false,
            id: "t".into(),
            number: 0,
            dir: "/tasks/t".into(),
            title: "t".into(),
            body: String::new(),
            state,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p".into()),
            members: vec![tsumugi_model::project::TaskMember {
                alias: "api".into(),
                path: "/tasks/t/api".into(),
                branch: "tsumugi/api".into(),
                base: String::new(),
                ready: true,
                error: None,
                kept: kept.map(Into::into),
            }],
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
            requester: None,
        };
        let commits = format!("2 commits {}", tsumugi_model::project::NOT_IN_MAIN);
        for (state, class, icon) in [
            (State::Done, "state-glyph done", Icon::Check),
            (State::Failed, "state-glyph fail", Icon::AlertTriangle),
            (State::Closed, "state-glyph idle", Icon::PlayerStop),
        ] {
            let task = task(state, Some(&commits));
            let (glyph, _, _) = task_look(&task, false, None);
            let (actual, actual_icon, _) = glyph.unwrap();
            assert_eq!((actual, actual_icon), (class, icon), "{state:?}");
            let (unmerged, left) = left_marks(&task);
            assert!(unmerged.unwrap().contains("api (2 commits"), "{state:?}");
            assert_eq!(left, None);
        }
        // A task still at work has left nothing yet.
        let running = task(State::Running, Some(&commits));
        assert_eq!(left_marks(&running), (None, None));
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
    fn the_second_line_of_a_session_leaves_its_agent_to_the_icon() {
        use tsumugi_model::Agent;

        let started = session("s").agent(Agent::Codex).cwd("/home/a/wt/355");
        let tree = tree().sessions([started]).build();
        let (_, session) = tree.sessions().next().unwrap();
        for nested in [true, false] {
            let meta = session_meta(&tree, session, nested);
            assert!(meta.ends_with("wt/355"), "{meta}");
            assert!(!meta.contains("Codex"), "{meta}");
        }
    }

    #[test]
    fn a_session_row_marks_its_agent_only_when_the_setting_asks_and_a_waiting_row_always() {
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
            let marked = |settings: &Settings, item: &Item| {
                row_agent(&tree, settings, item).map(|a| (a.agent.key(), a.name))
            };
            let marks = Some((id, label.to_owned()));
            assert_eq!(marked(&quiet, &session()), None);
            assert_eq!(marked(&named, &session()), marks);
            for settings in [&quiet, &named] {
                let waiting = Item::Waiting(EnvironmentId::unbound(), id.into());
                assert_eq!(marked(settings, &waiting), marks);
            }
        }
        for item in [
            Item::Workspace(EnvironmentId::unbound(), "/project".into()),
            Item::Worktree(EnvironmentId::unbound(), "/project".into()),
            Item::Terminal(EnvironmentId::unbound(), 1),
            Item::Session(EnvironmentId::unbound(), "missing".into()),
        ] {
            assert_eq!(row_agent(&tree, &named, &item), None);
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

#[cfg(test)]
mod press_tests {
    use super::*;
    #[test]
    fn only_a_still_primary_hold_selects_and_consumes_one_click() {
        let mut p = IssuePress::default();
        let short = p.start(true, 0., 0.);
        p.cancel();
        assert!(!p.finish(short));
        let drag = p.start(true, 0., 0.);
        p.moved(4., 4.);
        assert!(!p.finish(drag));
        let other = p.start(false, 0., 0.);
        assert!(!p.finish(other));
        let hold = p.start(true, 0., 0.);
        p.moved(2., 1.);
        assert!(!p.finish(short));
        assert!(p.finish(hold));
        p.cancel();
        assert!(p.consume());
        assert!(!p.consume());
    }
}
