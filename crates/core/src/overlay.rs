//! What is drawn over the window and holds the keys while it is: a menu
//! opened on a row, a tab or a link, a question to answer, a session's new
//! name being typed, the sheet adding an environment, and the banner about the sessions' daemon.

use tsumugi_model::{EnvironmentId, Key, Session};
use tsumugi_protocol::Request;

use crate::actions::Action;
use crate::chrome::{self, Chrome};
use crate::content::{Area, Tab};
use crate::cursor;
use crate::effect::Effect;
use crate::host::Hosts;
use crate::keymap::help::{self, Press};
use crate::keymap::{Context, Keymap, Step};
use crate::msg::Msg;
use crate::picker::{self, PickerView};
use crate::state::ViewState;
use crate::tree::nav::{self, Item};
use crate::update::step;

mod banner;
mod end;
pub(crate) use end::ask_stop;
pub mod confirm;
pub mod context_menu;
pub mod hints;
pub mod lightbox;
pub mod naming;
pub mod pane_hints;
pub mod rename;
pub mod switcher;
#[cfg(test)]
mod tests;

pub use banner::*;
use confirm::Ask;
use context_menu::{Reach, Target};
use lightbox::Lightbox;
use naming::Naming;
pub(crate) use naming::{end_naming, keep_naming, start_naming, type_naming};
use rename::Rename;
pub(crate) use rename::{end_rename, keep_rename, start_rename, type_name};
use switcher::Switcher;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overlays {
    pub menu: Option<Menu>,
    pub confirm: Option<Ask>,
    pub rename: Option<Rename>,
    /// A new file or directory being named in the tree's files.
    pub naming: Option<Naming>,
    /// A new worktree being asked for.
    pub composer: Option<crate::worktree::Composer>,
    /// The worktrees of a repository listed to be cleaned up.
    pub cleanup: Option<crate::worktree::Cleanup>,
    /// The sheet pairing with a work machine is open.
    pub adding: bool,
    /// Whether the picker adding a repository opened the sheet, and opens
    /// again once a machine is paired.
    pub adding_then_pick: bool,
    /// Local issues are opened on this environment and directory.
    pub local_issues: Option<LocalIssues>,
    /// A new task being asked of a project.
    pub new_task: Option<NewTask>,
    /// What was typed in those two sheets, kept while they are put away.
    pub drafts: crate::form_drafts::Drafts,
    /// The field taking a link or a path to attach is open, for this input.
    pub linking: Option<crate::attach::Input>,
    /// A project being made, or the one being changed.
    pub project_sheet: Option<ProjectSheet>,
    /// A bot being made, or the one being changed.
    pub bot_sheet: Option<BotSheet>,
    /// A scheduled run's report being read.
    pub report: Option<crate::report::ReportSheet>,
    /// A lesson candidate being reworded and settled.
    pub lesson: Option<crate::lesson::LessonSheet>,
    /// An ended session being read of.
    pub ended: Option<crate::ended::EndedSheet>,
    /// How many times an ended session was asked about.
    pub ended_asked: u64,
    /// The sheet that takes a resource to keep, or one to describe anew.
    pub resources: Option<ResourceSheet>,
    /// A session's images looked at one at a time.
    pub lightbox: Option<Lightbox>,
    /// A draft image is being edited over the window.
    pub annotation: bool,
    /// The screen being captured for a project's resources.
    pub capture: Option<crate::capture::Capture>,
    /// How many captures were asked for, the last one's id.
    pub captures: u64,
    pub pane_hints: Option<pane_hints::PaneHints>,
    /// The tabs listed while the keys that opened the switcher are held.
    pub switcher: Option<Switcher>,
    pub banner: Banner,
    /// Worktrees still to be offered for deleting, one at a time, once the
    /// question about the one before is answered: the attempts a merge did
    /// not choose.
    pub discards: std::collections::VecDeque<(EnvironmentId, std::path::PathBuf)>,
}

/// The sheet that makes a project in `environment`, or changes the one of
/// `project`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSheet {
    /// The environment whose work host keeps the projects.
    pub environment: EnvironmentId,
    pub project: Option<String>,
    /// The repository a new project is made of, by its environment and
    /// root: a project of its own made a named one.
    pub seed: Option<(EnvironmentId, std::path::PathBuf)>,
}

/// The sheet that makes a bot of the project of `project`, kept by the work
/// host of `environment`, or changes the bot of `bot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotSheet {
    pub environment: EnvironmentId,
    pub project: String,
    pub bot: Option<String>,
}

/// The request for a new task, written for the project of `project` in
/// `environment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTask {
    pub environment: EnvironmentId,
    pub project: String,
    /// Whether the task starts once saved, or waits under Issues.
    pub start: bool,
    /// What is attached to its request, named in it once it is saved.
    pub attached: Vec<std::path::PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalIssues {
    pub place: crate::tree::Place,
    pub selected: Option<String>,
    /// What is attached to the new issue's description, named in it once
    /// it is saved.
    pub attached: Vec<std::path::PathBuf>,
    /// The issue whose title and description are being edited; one at a time.
    pub editing: Option<String>,
    /// What is attached to that edit, named below the description once it is
    /// saved. It is not kept when the edit ends.
    pub edit_attached: Vec<std::path::PathBuf>,
    /// The issues the details were on before this one, the latest last: the
    /// way back after following a row of the dependency tree.
    pub trail: Vec<String>,
}

impl LocalIssues {
    /// Whether the sheet draws this issue's row.
    pub fn shows(&self, issue: &tsumugi_model::LocalIssue) -> bool {
        self.selected
            .as_ref()
            .map_or(!issue.hidden, |id| *id == issue.id)
    }
}

/// The sheet of the resources a project keeps, opened on the place whose
/// project they belong to.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceSheet {
    pub place: crate::tree::Place,
    /// The resource whose label and note are being changed; none while a new
    /// one is typed.
    pub editing: Option<tsumugi_model::Resource>,
    /// Whether the sheet takes a new memo's title instead of a path or an
    /// address.
    pub memo: bool,
}

/// A menu a right click opened, where it was clicked and on what.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub x: f64,
    pub y: f64,
    pub target: Target,
    /// Where the environment of a heading the menu is on works, as the
    /// window knew when it opened.
    pub reach: Reach,
    /// Whether the tab the menu is on shows more than one pane.
    pub split: bool,
    /// The entry moved to by the keys, none until they move.
    pub cursor: Option<usize>,
}

/// An entry of the menu open, and whether a separator goes above it.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuEntry {
    pub action: Action,
    pub label: &'static str,
    pub apart: bool,
}

/// The entries of `menu` in the order it draws them, for the session it is
/// on as `hosts` list it.
pub fn menu_entries(menu: &Menu, hosts: &Hosts) -> Vec<MenuEntry> {
    let target = match &menu.target {
        Target::Row(row) => Target::Row(row.own().clone()),
        other => other.clone(),
    };
    // A bot's row with one Home Chat is for that session.
    let chat = match &target {
        Target::Row(row) => crate::tree::folded_chat(hosts, row),
        _ => None,
    };
    let for_session = chat.map_or_else(|| target.clone(), Target::Row);
    let mut dismiss = false;
    let session = match &for_session {
        Target::Row(Item::Session(environment, id) | Item::Waiting(environment, id))
        | Target::Agent(environment, id)
        | Target::Tab(Tab::Session(environment, id)) => {
            dismiss = hosts.can_dismiss_reply(environment, id);
            let tree = crate::tree::listed(hosts.work(environment));
            nav::find(tree, id).map(|(_, s)| s.clone())
        }
        _ => None,
    };
    let issue = match &target {
        Target::Row(Item::LocalIssue(environment, _, id)) => {
            crate::tree::listed_issues(hosts.work(environment))
                .iter()
                .find(|issue| issue.id == *id)
        }
        _ => None,
    };
    let mut groups = context_menu::groups(&target, session.as_ref(), menu.reach, dismiss);
    if !menu.split {
        for group in &mut groups {
            group.retain(|(action, _)| !context_menu::needs_split(action));
        }
        groups.retain(|group| !group.is_empty());
    }
    if let Target::Tab(Tab::Terminal(env, id)) = &target
        && crate::tree::terminals(hosts.work(env)).iter().any(|t| {
            t.id == *id && t.program == tsumugi_model::TerminalProgram::Shell && !t.floating
        })
    {
        // Beside the splits, well away from what ends the shell.
        match groups.first_mut() {
            Some(group) => group.push((Action::FloatingMove, "Float shell")),
            None => groups.push(vec![(Action::FloatingMove, "Float shell")]),
        }
    }
    if let Some(issue) = issue {
        for group in &mut groups {
            group.retain(|(action, _)| crate::local_issues::applies(action, issue.state));
        }
        groups.retain(|group| !group.is_empty());
    }
    groups
        .into_iter()
        .enumerate()
        .flat_map(|(g, group)| {
            group
                .into_iter()
                .enumerate()
                .map(move |(i, (action, label))| MenuEntry {
                    action,
                    label,
                    apart: g > 0 && i == 0,
                })
        })
        .collect()
}

/// What holds the keys over the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    LocalIssues,
    NewTask,
    ProjectSheet,
    BotSheet,
    Report,
    Lesson,
    Ended,
    Resources,
    Menu,
    KeysHelp,
    Picker,
    Rename,
    Naming,
    Composer,
    Cleanup,
    Adding,
    Confirm,
    Lightbox,
    Annotation,
    Capture,
    PaneHints,
    Switcher,
    /// The field taking a link or a path to attach.
    Linking,
}

/// Every overlay open, the one that takes a key first.
pub fn holding(overlays: &Overlays, picker: &PickerView, chrome: &Chrome) -> Vec<Holder> {
    [
        (overlays.annotation, Holder::Annotation),
        (overlays.menu.is_some(), Holder::Menu),
        // The stills cover the window, a form asking for them too.
        (
            overlays.capture.as_ref().is_some_and(|c| c.choosing()),
            Holder::Capture,
        ),
        (chrome.keys_help.is_some(), Holder::KeysHelp),
        (picker.open.is_some(), Holder::Picker),
        (overlays.rename.is_some(), Holder::Rename),
        (overlays.naming.is_some(), Holder::Naming),
        (overlays.linking.is_some(), Holder::Linking),
        (overlays.composer.is_some(), Holder::Composer),
        (overlays.cleanup.is_some(), Holder::Cleanup),
        (overlays.adding, Holder::Adding),
        (overlays.local_issues.is_some(), Holder::LocalIssues),
        (overlays.new_task.is_some(), Holder::NewTask),
        (overlays.project_sheet.is_some(), Holder::ProjectSheet),
        (overlays.bot_sheet.is_some(), Holder::BotSheet),
        (overlays.report.is_some(), Holder::Report),
        (overlays.lesson.is_some(), Holder::Lesson),
        (overlays.ended.is_some(), Holder::Ended),
        (overlays.resources.is_some(), Holder::Resources),
        (overlays.confirm.is_some(), Holder::Confirm),
        (overlays.lightbox.is_some(), Holder::Lightbox),
        (overlays.pane_hints.is_some(), Holder::PaneHints),
        (overlays.switcher.is_some(), Holder::Switcher),
    ]
    .into_iter()
    .filter_map(|(open, holder)| open.then_some(holder))
    .collect()
}

/// What takes the keys before anything in the window does.
pub fn holder(state: &ViewState) -> Option<Holder> {
    holding(&state.overlays, &state.picker, &state.chrome)
        .first()
        .copied()
}

/// Whether text typed or pasted goes nowhere while `held` are open: an
/// overlay that types takes it in its own field, and one that does not
/// takes none. A menu left open closes on the next key, and lets text by.
pub fn takes_text_away(held: &[Holder]) -> bool {
    held.iter().any(|h| *h != Holder::Menu)
}

/// Whether the menu bar's entries wait while `held` are open: behind the
/// picker, a question, a name being typed or the sheet adding an
/// environment, which hold the keys. A menu or
/// the keys help is put away for them.
pub fn holds_menu_bar(held: &[Holder]) -> bool {
    held.iter().any(|h| {
        matches!(
            h,
            Holder::Picker
                | Holder::Rename
                | Holder::Naming
                | Holder::Composer
                | Holder::Cleanup
                | Holder::Adding
                | Holder::LocalIssues
                | Holder::NewTask
                | Holder::ProjectSheet
                | Holder::BotSheet
                | Holder::Report
                | Holder::Lesson
                | Holder::Ended
                | Holder::Resources
                | Holder::Confirm
                | Holder::Lightbox
                | Holder::Annotation
                | Holder::Capture
                | Holder::PaneHints
                | Holder::Switcher
                | Holder::Linking
        )
    })
}

/// The areas of bindings `holder` reads its keys from, the first first.
pub fn contexts_of(holder: Holder) -> &'static [Context] {
    match holder {
        Holder::Confirm => &[Context::Confirm, Context::Overlay],
        Holder::Lightbox => &[Context::Lightbox],
        Holder::Annotation => &[Context::Annotation],
        Holder::PaneHints => &[],
        Holder::Switcher => &[Context::Overlay, Context::Global],
        Holder::Rename | Holder::Naming | Holder::Linking => &[],
        Holder::Menu
        | Holder::KeysHelp
        | Holder::Picker
        | Holder::Composer
        | Holder::Cleanup
        | Holder::Adding
        | Holder::LocalIssues
        | Holder::NewTask
        | Holder::ProjectSheet
        | Holder::BotSheet
        | Holder::Report
        | Holder::Lesson
        | Holder::Ended
        | Holder::Resources
        | Holder::Capture => &[Context::Overlay],
    }
}

/// What `key` runs while `holder` holds the keys, by `keymap`.
pub fn action_over(keymap: &Keymap, holder: Holder, key: &Key) -> Option<Action> {
    match keymap.resolve(contexts_of(holder), &[], key) {
        Step::Run(action) => Some(action),
        Step::Wait | Step::Nothing => None,
    }
}

/// A key while an overlay holds the keys.
pub(crate) fn press(state: &mut ViewState, key: Key) -> Vec<Effect> {
    let Some(holder) = holder(state) else {
        return Vec::new();
    };
    let action = action_over(&state.chrome.keymap, holder, &key);
    match holder {
        Holder::Menu => menu_key(state, action),
        Holder::Picker => picker::press(state, &key),
        Holder::Composer => crate::worktree::composer_key(state, &key),
        Holder::Cleanup => crate::worktree::cleanup_key(state, &key),
        Holder::Confirm => match action {
            Some(Action::OverlayChoose) => answer(state, true),
            Some(Action::OverlayClose) => answer(state, false),
            // The choice a question holds is flipped by its own letter.
            None if key.key == "b" && !key.ctrl && !key.alt && !key.meta => {
                crate::worktree::toggle(state)
            }
            _ => Vec::new(),
        },
        Holder::KeysHelp => {
            let chrome = &mut state.chrome;
            let here = chrome.keys_help.as_deref().unwrap_or_default();
            match help::press(&chrome.keymap, here, &key) {
                Press::Close => chrome::close_keys_help(chrome),
                Press::Scroll(lines) => vec![Effect::ScrollKeysHelp(lines)],
                Press::Nothing => Vec::new(),
            }
        }
        Holder::Annotation => action.into_iter().map(Effect::Annotation).collect(),
        Holder::Lightbox => match action {
            Some(action) => lightbox::act(state, action),
            None => Vec::new(),
        },
        Holder::PaneHints => pane_hints::press(state, key),
        Holder::Switcher => match action {
            Some(Action::TabRecent | Action::OverlayDown) => switcher::step(state, 1),
            Some(Action::TabRecentPrev | Action::OverlayUp) => switcher::step(state, -1),
            Some(Action::OverlayChoose) => switcher::commit(state),
            Some(Action::OverlayClose) => switcher::cancel(state),
            _ => Vec::new(),
        },
        // The sheet's options are the window's: it moves among them and
        // chooses one itself.
        Holder::Adding => match action {
            Some(Action::OverlayClose) => adding(state, false),
            _ => Vec::new(),
        },
        Holder::LocalIssues => match action {
            Some(Action::OverlayClose) => {
                crate::form_drafts::put_away_issues(state);
                Vec::new()
            }
            Some(Action::AttachMenu) => crate::attach::menu(state),
            _ => Vec::new(),
        },
        Holder::NewTask => match action {
            Some(Action::OverlayClose) => {
                crate::form_drafts::put_away_task(state);
                Vec::new()
            }
            Some(Action::AttachMenu) => crate::attach::menu(state),
            _ => Vec::new(),
        },
        Holder::ProjectSheet => match action {
            Some(Action::OverlayClose) => {
                state.overlays.project_sheet = None;
                Vec::new()
            }
            _ => Vec::new(),
        },
        Holder::BotSheet => match action {
            Some(Action::OverlayClose) => {
                state.overlays.bot_sheet = None;
                Vec::new()
            }
            _ => Vec::new(),
        },
        Holder::Report => crate::report::act(state, action),
        Holder::Lesson => crate::lesson::act(state, action),
        Holder::Ended => crate::ended::act(state, action),
        Holder::Capture => crate::capture::act(state, action),
        Holder::Resources => match action {
            Some(Action::OverlayClose) => {
                state.overlays.resources = None;
                Vec::new()
            }
            _ => Vec::new(),
        },
        // Renaming, the keys are its field's; none act behind it.
        Holder::Rename | Holder::Naming | Holder::Linking => Vec::new(),
    }
}

/// The menu's keys: they move through its entries and run the one moved
/// to; any other key closes it and does nothing else.
fn menu_key(state: &mut ViewState, action: Option<Action>) -> Vec<Effect> {
    let Some(menu) = state.overlays.menu.as_mut() else {
        return Vec::new();
    };
    let len = menu_entries(menu, &state.hosts).len();
    let delta = match action {
        Some(Action::OverlayDown) => 1,
        Some(Action::OverlayUp) => -1,
        Some(Action::OverlayChoose) => {
            let chosen = menu
                .cursor
                .and_then(|at| menu_entries(menu, &state.hosts).into_iter().nth(at));
            return match chosen {
                Some(entry) => {
                    let target = menu.target.clone();
                    run_menu(state, target, entry.action)
                }
                None => Vec::new(),
            };
        }
        _ => return close_menu(state),
    };
    menu.cursor = Some(match menu.cursor {
        Some(at) => cursor::wrap(at, delta, len),
        None if delta > 0 => 0,
        None => len.saturating_sub(1),
    });
    Vec::new()
}

pub(crate) fn open_menu(state: &mut ViewState, menu: Menu) -> Vec<Effect> {
    let mut effects = Vec::new();
    if menu_entries(&menu, &state.hosts).is_empty() {
        return effects;
    }
    // A project's heading and its `+` are in Agents too: only what is chosen
    // there goes to the tree.
    let stays = matches!(menu.target, Target::Start(_) | Target::Heading(_));
    if let Some(panel) = menu_panel(&menu.target)
        && panel != state.sidebar.panel
        && !stays
    {
        effects.extend(crate::sidebar::switch(state, panel));
    }
    state.overlays.menu = Some(menu);
    effects
}

fn menu_panel(target: &Target) -> Option<crate::sidebar::Panel> {
    match target {
        Target::Row(_) | Target::Start(_) | Target::Heading(_) => Some(crate::sidebar::Panel::Tree),
        Target::Agent(..) => Some(crate::sidebar::Panel::Agents),
        _ => None,
    }
}

pub(crate) fn close_menu(state: &mut ViewState) -> Vec<Effect> {
    state.overlays.menu = None;
    Vec::new()
}

/// Run what a menu entry names on what the menu was opened on, as its key
/// would with that row selected, that tab shown or that link selected.
pub(crate) fn run_menu(state: &mut ViewState, target: Target, action: Action) -> Vec<Effect> {
    if target.in_details()
        && state
            .overlays
            .menu
            .as_ref()
            .is_none_or(|menu| menu.target != target)
    {
        return Vec::new();
    }
    state.overlays.menu = None;
    if action == Action::FloatingMove
        && let Target::Tab(tab) = &target
    {
        return crate::floating::request_move(state, Some(tab), true);
    }
    let mut effects = menu_panel(&target)
        .map(|panel| crate::sidebar::switch(state, panel))
        .unwrap_or_default();
    let (at, area) = match target {
        Target::Agent(environment, id) => (
            Msg::SidebarSelect(crate::sidebar::NodeKey::session(environment, id)),
            Area::Sidebar,
        ),
        Target::Row(item) | Target::Start(item) | Target::Heading(item) => {
            (Msg::TreeSelect(Some(item)), Area::Sidebar)
        }
        Target::Tab(tab) => (Msg::TabReveal(tab), Area::Console),
        Target::Link { at, .. }
        | Target::Pinned { at, .. }
        | Target::Commit { at }
        | Target::Change { at } => (Msg::DetailsSelect(at), Area::Details),
        Target::Panel | Target::Code => (Msg::Focus(Area::Details), Area::Details),
        Target::Lines(tab) => (Msg::TabReveal(tab), Area::Console),
        // What it attaches to is the input asking, which the menu leaves be.
        Target::Attach(_) => {
            effects.push(Effect::Perform(action));
            return effects;
        }
    };
    effects.extend(step(state, at));
    effects.extend(step(state, Msg::Focus(area)));
    effects.push(Effect::Perform(action));
    effects
}

pub(crate) fn adding(state: &mut ViewState, open: bool) -> Vec<Effect> {
    state.overlays.adding = open;
    state.overlays.adding_then_pick = false;
    Vec::new()
}

/// A work machine paired from the sheet, which closes; the picker that
/// opened it opens again, to list the machine's directories too.
pub(crate) fn paired(state: &mut ViewState) -> Vec<Effect> {
    let then_pick = state.overlays.adding_then_pick;
    adding(state, false);
    match then_pick {
        true => crate::picker::open(state, crate::picker::Purpose::Add),
        false => Vec::new(),
    }
}

pub(crate) fn ask(state: &mut ViewState, ask: Ask) -> Vec<Effect> {
    state.overlays.confirm = Some(ask);
    Vec::new()
}

/// Ask to discard the change the details panel's cursor is on; a file in
/// conflict is told it cannot be.
pub(crate) fn ask_discard(state: &mut ViewState) -> Vec<Effect> {
    let environment = state.details.shown.environment.clone();
    let work = state.hosts.whole(&environment);
    let Some(change) = crate::details::selected_change(&state.details, work) else {
        return Vec::new();
    };
    if change.is_conflicted() {
        return vec![Effect::Notice(format!(
            "{} is in conflict; resolve it before you discard it",
            change.path
        ))];
    }
    let Some(worktree) = state.details.shown.worktree.clone() else {
        return Vec::new();
    };
    state.overlays.confirm = Some(Ask::DiscardChanges {
        environment,
        worktree,
        changes: vec![change],
    });
    Vec::new()
}

/// Ask to abort the operation Git has not finished in the worktree the
/// details panel shows; with none, say so.
pub(crate) fn ask_abort(state: &mut ViewState) -> Vec<Effect> {
    let Some(worktree) = state.details.shown.worktree.clone() else {
        return Vec::new();
    };
    let environment = state.details.shown.environment.clone();
    let work = state.hosts.whole(&environment);
    let Some(operation) =
        crate::details::branch(&state.details, work).and_then(|branch| branch.operation)
    else {
        return vec![Effect::Notice(
            "No merge, rebase, cherry-pick or revert is in progress".into(),
        )];
    };
    state.overlays.confirm = Some(Ask::AbortOperation {
        environment,
        worktree,
        operation,
    });
    Vec::new()
}

/// Ask to force push, or to amend, the worktree the details panel shows.
pub(crate) fn ask_rewrite(state: &mut ViewState, amend: bool) -> Vec<Effect> {
    let Some(worktree) = state.details.shown.worktree.clone() else {
        return Vec::new();
    };
    let environment = state.details.shown.environment.clone();
    state.overlays.confirm = Some(if amend {
        Ask::AmendCommit {
            environment,
            worktree,
        }
    } else {
        Ask::ForcePush {
            environment,
            worktree,
        }
    });
    Vec::new()
}

/// The question answered: yes asks done what it asked about.
pub(crate) fn answer(state: &mut ViewState, yes: bool) -> Vec<Effect> {
    let Some(ask) = state.overlays.confirm.take() else {
        return Vec::new();
    };
    if matches!(ask, Ask::DeleteWorktree { .. }) {
        let mut effects = if yes {
            crate::worktree::delete_confirmed(ask)
        } else {
            Vec::new()
        };
        effects.extend(crate::worktree::offer_next_discard(state));
        return effects;
    }
    // Not running a script is an answer too: the worktree goes on without it.
    if matches!(ask, Ask::SetupWorktree { .. }) {
        return crate::worktree::answered(ask, yes);
    }
    if !yes {
        return Vec::new();
    }
    let stop = |environment: &EnvironmentId, session: Session| Effect::Host {
        environment: environment.clone(),
        request: Request::Stop {
            session: Box::new(session),
        },
    };
    match ask {
        Ask::EndTerminal(environment, id, _) | Ask::EndNeovim(environment, id) => {
            end::end_terminal(state, environment, id)
        }
        Ask::EndAll(nav::Heading::Browser, tabs) => {
            let pages: std::collections::HashSet<_> = tabs.into_iter().collect();
            crate::content::close_showing(&mut state.content, |t| pages.contains(t), None);
            Vec::new()
        }
        Ask::EndAll(_, tabs) => {
            let mut effects = Vec::new();
            for tab in tabs {
                match tab {
                    Tab::Terminal(environment, id) => {
                        effects.push(Effect::EndShell { environment, id })
                    }
                    Tab::Session(environment, id) => {
                        if let Some((_, s)) = state.hosts.session(&environment, &id) {
                            effects.push(stop(&environment, s.clone()));
                        }
                    }
                    _ => {}
                }
            }
            effects
        }
        Ask::Stop(environment, session) => vec![stop(&environment, session)],
        Ask::KillProcess(environment, session, process) => vec![Effect::Host {
            environment,
            request: Request::Kill {
                session: Box::new(session),
                process,
            },
        }],
        Ask::RestartDaemon(environment) => vec![Effect::RestartDaemon(environment)],
        Ask::DiscardChanges {
            environment,
            worktree,
            changes,
        } => vec![Effect::Git {
            environment,
            worktree,
            op: tsumugi_protocol::GitOp::Discard { changes },
            prompt: false,
        }],
        Ask::ForcePush {
            environment,
            worktree,
        } => vec![Effect::Git {
            environment,
            worktree,
            op: tsumugi_protocol::GitOp::Push { lease: true },
            prompt: false,
        }],
        Ask::AbortOperation {
            environment,
            worktree,
            ..
        } => vec![Effect::Git {
            environment,
            worktree,
            op: tsumugi_protocol::GitOp::Abort,
            prompt: false,
        }],
        Ask::CherryPick {
            environment,
            worktree,
            commit,
        } => vec![Effect::Git {
            environment,
            worktree,
            op: tsumugi_protocol::GitOp::CherryPick { commit: commit.id },
            prompt: false,
        }],
        Ask::RevertCommit {
            environment,
            worktree,
            commit,
        } => vec![Effect::Git {
            environment,
            worktree,
            op: tsumugi_protocol::GitOp::Revert { commit: commit.id },
            prompt: false,
        }],
        Ask::PullWrite {
            environment,
            repository,
            number,
            write,
        } => {
            if matches!(write, tsumugi_model::github::Write::Reviewers { .. })
                && !crate::pull_change::supports_handoff(&state.hosts, &environment)
            {
                return Vec::new();
            }
            vec![Effect::GitHubWrite {
                environment,
                repository,
                listing: tsumugi_model::github::Listing::Pulls,
                number,
                write,
                prompt: false,
            }]
        }
        Ask::AmendCommit {
            environment,
            worktree,
        } => crate::prompt::begin_commit(state, environment, worktree, true),
        Ask::RemoveWorkspace {
            environment,
            root,
            sessions,
            terminals,
            ..
        } => {
            let ends = terminals.iter().map(|id| Effect::EndShell {
                environment: environment.clone(),
                id: *id,
            });
            let dropped = Effect::Host {
                environment: environment.clone(),
                request: Request::DropWorkspace {
                    root,
                    project: None,
                },
            };
            sessions
                .into_iter()
                .map(|s| stop(&environment, s))
                .chain(ends)
                .chain([dropped])
                .collect()
        }
        // Answered before the match, with the next discard offered.
        Ask::DeleteWorktree { .. } => Vec::new(),
        ask @ (Ask::MergeWorktree { .. } | Ask::ResolveMerge { .. }) => {
            crate::worktree::merge_confirmed(ask)
        }
        ask @ Ask::SleepWorktree { .. } => crate::worktree::slept_confirmed(ask),
        Ask::CleanUpWorktrees {
            environment,
            doomed,
        } => crate::worktree::deletions(&environment, doomed),
        Ask::SetupWorktree { .. } => Vec::new(),
        Ask::NewBotChat {
            environment,
            id,
            name,
            ..
        } => vec![Effect::NewBotChat {
            environment,
            id,
            name,
            force: true,
        }],
        Ask::CancelWake {
            environment, id, ..
        } => vec![Effect::ChangeProject {
            environment,
            ask: tsumugi_protocol::Ask::DeleteSchedule { id },
        }],
        Ask::DeleteBot {
            environment, id, ..
        } => vec![Effect::ChangeProject {
            environment,
            ask: tsumugi_protocol::Ask::DeleteBot { id },
        }],
        Ask::CloseWorktree {
            environment,
            sessions,
            terminals,
            ..
        }
        | Ask::StopTask {
            environment,
            sessions,
            terminals,
            ..
        } => {
            let ends = terminals.iter().map(|id| Effect::EndShell {
                environment: environment.clone(),
                id: *id,
            });
            sessions
                .into_iter()
                .map(|s| stop(&environment, s))
                .chain(ends)
                .collect()
        }
    }
}
