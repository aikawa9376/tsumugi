//! What is picked from a list drawn over the window: a session to go to or
//! a directory to start one in, and a past conversation to resume. One is
//! open at a time, and holds the keys while it is.

use std::path::{Path, PathBuf};

use tsumugi_model::{EnvironmentId, GitHubTyped, Key, TerminalProgram};
use tsumugi_protocol::{PastSight, PickSight, Request, WorkSnapshot};

use crate::actions::Action;
use crate::content::{self, Opening, TerminalAsk};
use crate::effect::Effect;
use crate::host::Hosts;
use crate::keymap::{Context, Step};
use crate::msg::Msg;
use crate::settings::{PickerScope, PickerSource};
use crate::state::ViewState;
use crate::tree;
use crate::tree::Place;
use crate::tree::nav;
use crate::update::step;

mod choices;
pub mod commands;
pub mod filer;
pub mod fuzzy;
mod go;
pub mod interrupted;
pub mod layouts;
mod list;
pub mod resume;
pub mod scopes;
pub mod sources;
#[cfg(test)]
mod tests;

pub use choices::*;
use commands::Commands;
use filer::{Filer, Row};
pub use go::*;
use interrupted::Waiting;
pub use list::*;
use resume::Resume;
pub use scopes::Aim;
pub use sources::{
    ActionOffer, BranchOffer, ConversationOffer, FileOffer, NewWorktreeOffer, ResourceOffer,
    WorktreeOffer,
};

/// The most sessions, and the most directories, the picker going to a
/// session lists at once.
const PICKS: usize = 40;

/// The most rows a scope of one source lists.
const ALONE: usize = 100;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PickerView {
    /// The home directory, which the paths drawn write as `~`.
    pub home: PathBuf,
    pub open: Option<Picking>,
    pub(crate) catch_up_view: u64,
    pub(crate) catch_up_cache: std::collections::BTreeMap<EnvironmentId, crate::catch_up::Cached>,
}

/// The picker open.
#[derive(Debug, Clone, PartialEq)]
pub enum Picking {
    /// Go to a session, or start one.
    Go(Box<GoPicker>),
    /// Resume a conversation an agent kept.
    Resume(Resume),
    /// Bring back what the terminal host took with it.
    Interrupted(Waiting),
    /// Run, write, edit or delete a command the project keeps.
    Commands(Commands),
    Layouts(layouts::Layouts),
    /// Go through what needed the user.
    Notices(crate::notices::Listing),
    CatchUp(crate::catch_up::Listing),
}

impl Picking {
    /// What is typed to narrow the list, and the row the cursor is on.
    pub fn list(&self) -> &ListState {
        match self {
            Picking::Go(p) => &p.list,
            Picking::Resume(r) => &r.list,
            Picking::Interrupted(w) => &w.list,
            Picking::Commands(c) => &c.list,
            Picking::Layouts(l) => &l.list,
            Picking::Notices(n) => &n.list,
            Picking::CatchUp(c) => &c.list,
        }
    }

    fn list_mut(&mut self) -> &mut ListState {
        match self {
            Picking::Go(p) => &mut p.list,
            Picking::Resume(r) => &mut r.list,
            Picking::Interrupted(w) => &mut w.list,
            Picking::Commands(c) => &mut c.list,
            Picking::Layouts(l) => &mut l.list,
            Picking::Notices(n) => &mut n.list,
            Picking::CatchUp(c) => &mut c.list,
        }
    }

    pub fn cursor(&self) -> usize {
        self.list().cursor
    }
}

impl PickerView {
    /// What the host keeps listed for the picker going to a session.
    pub fn sight(&self) -> Option<PickSight> {
        match &self.open {
            Some(Picking::Go(p)) if matches!(p.purpose, Purpose::AttachIssue(_)) => None,
            Some(Picking::Go(p)) => Some(PickSight {
                listed: p.filer.expanded().map(Path::to_path_buf).collect(),
                ..PickSight::default()
            }),
            _ => None,
        }
    }

    /// What the host of `environment` keeps listed for the picker going to
    /// a session: that of the environment the directory tree browses lists
    /// its directories too, every other only what it offers; one that
    /// clones lists what is typed asks of GitHub.
    pub fn sight_in(&self, environment: &EnvironmentId) -> Option<PickSight> {
        let Some(Picking::Go(p)) = &self.open else {
            return None;
        };
        let mut sight = self.sight()?;
        if *environment != p.environment {
            sight = PickSight::default();
        }
        let aim = p.aim();
        if aim.sources.contains(&PickerSource::Files) {
            let here = p.searched().iter().map(|s| &s.place);
            let here = here.filter(|place| place.environment == *environment);
            sight.files.extend(here.map(|place| place.worktree.clone()));
        }
        let clones = p.offered.get(environment).is_some_and(|o| o.clones)
            && aim.sources.contains(&PickerSource::Directories);
        if let Some(place) = p.place.as_ref().filter(|pl| pl.environment == *environment)
            && aim.sources.contains(&PickerSource::Branches)
        {
            sight.branches.insert(place.worktree.clone());
        }
        if *environment == p.environment && aim.sources.contains(&PickerSource::Conversations) {
            sight.conversations = sources::conversation_words(aim.query);
        }
        match GitHubTyped::parse(aim.query).filter(|_| clones) {
            Some(GitHubTyped::Owner(_)) => sight.accounts = true,
            Some(GitHubTyped::Repository { owner, .. }) => {
                sight.owners.insert(owner);
            }
            None => {}
        }
        Some(sight)
    }

    /// Which conversations the host of `environment` lists while they are
    /// picked from: only that of the environment the list is of does.
    pub fn past_sight(&self, environment: &EnvironmentId) -> Option<PastSight> {
        match &self.open {
            Some(Picking::Resume(r)) if r.environment == *environment => Some(r.sight()),
            _ => None,
        }
    }
}

/// The child directories of `dir` as the host listed them; none while it
/// has not.
fn listed_dirs(work: Option<&WorkSnapshot>, dir: &Path) -> Option<Vec<PathBuf>> {
    let entries = work?.tree.entries.get(dir)?;
    Some(
        entries
            .iter()
            .filter(|e| e.dir)
            .map(|e| e.path.clone())
            .collect(),
    )
}

/// What the picker going to a session lists from every environment
/// `hosts` holds, best first for what is typed, each session standing as
/// `tree` shows it; the directories alone while it adds to the tree. Each
/// source of the scope searched lists its rows in turn.
pub fn go_rows(picker: &GoPicker, state: &ViewState) -> Vec<Choice> {
    let (home, hosts, tree) = (state.picker.home.as_path(), &state.hosts, &state.tree);
    if matches!(picker.purpose, Purpose::AttachIssue(_)) {
        let Some(work) = hosts.work(&picker.environment) else {
            return Vec::new();
        };
        return crate::attach::matching_issues(
            &work.tree.local_issues,
            picker.current.id.as_deref(),
            picker.place.as_ref().map(|p| p.worktree.as_path()),
            &picker.list.query,
        )
        .into_iter()
        .map(|i| {
            Choice::Issue(IssueOffer {
                environment: picker.environment.clone(),
                id: i.id.clone(),
                number: i.number,
                title: i.title.clone(),
                state: i.state,
            })
        })
        .collect();
    }
    let aim = picker.aim();
    let query = aim.query;
    let limit = picker.limit();
    let directories = aim.sources.contains(&PickerSource::Directories);
    // A shell or a Neovim opens on the machine the picker was opened on;
    // going to a session or adding a repository may be done on any.
    let offering = |environment: &EnvironmentId| {
        matches!(picker.purpose, Purpose::Go | Purpose::Add) || *environment == picker.environment
    };
    let hosts_offering = || {
        hosts
            .each()
            .filter(|(environment, _)| offering(environment))
    };
    if directories {
        let github = hosts_offering().filter_map(|(environment, host)| {
            Some(GitHubOffers {
                environment,
                offers: picker.offered.get(environment)?,
                listed: &host.work.as_ref()?.pick,
            })
        });
        if let Some(rows) = github_choices(query, github, PICKS) {
            return rows;
        }
    }
    // A scope of one source has the room to itself.
    let cap = match aim.sources.len() {
        1 => ALONE,
        _ => PICKS,
    };
    let mut rows = Vec::new();
    let sessions_only =
        aim.sources.contains(&PickerSource::Sessions) && Narrowing::new(query).states.is_some();
    for source in aim.sources {
        if sessions_only && *source != PickerSource::Sessions {
            continue;
        }
        match source {
            PickerSource::Sessions => {
                let mut offers = Vec::new();
                for (environment, host) in hosts.each() {
                    offers.extend(choices::sessions_in(
                        environment,
                        tree::listed(host.work.as_ref()),
                        tree::replies(host.work.as_ref()),
                        tree.completions.on(environment),
                        &tree.changes,
                        limit,
                    ));
                }
                if limit.is_some() {
                    rows.extend(
                        matching_sessions(&offers, query, cap)
                            .into_iter()
                            .map(Choice::Session),
                    );
                } else {
                    rows.extend(session_rows(&offers, query, cap));
                }
            }
            PickerSource::Terminals => {
                if picker.purpose == Purpose::Go {
                    rows.extend(choices::terminals(state, limit, query, cap));
                }
            }
            PickerSource::Projects => {
                if picker.purpose == Purpose::Go {
                    let own = &hosts.environment;
                    let projects = tree::listed_projects(hosts.own().work.as_ref());
                    rows.extend(choices::project_rows(own, projects, query, cap));
                }
            }
            PickerSource::Directories => {
                let mut found = Vec::new();
                for (environment, _) in hosts_offering() {
                    let offered = picker.offered.get(environment).cloned().unwrap_or_default();
                    let running = picker
                        .running
                        .get(environment)
                        .map_or(&[][..], Vec::as_slice);
                    found.extend(candidates(
                        environment,
                        running,
                        &offered.recent,
                        &offered.ghq,
                        &offered.listed,
                    ));
                }
                rows.extend(directory_rows(&found, query, home, cap));
                let clones = hosts_offering().filter_map(|(environment, _)| {
                    clone_offer(environment, picker.offered.get(environment)?, query)
                });
                let help =
                    github_help(query, picker.offered.values()).then_some(Choice::GitHubHelp);
                rows.extend(clones.map(Choice::Clone).chain(help));
            }
            PickerSource::Worktrees => rows.extend(sources::worktrees(
                hosts,
                limit,
                picker.place.as_ref(),
                query,
                cap,
            )),
            PickerSource::Resources => {
                rows.extend(sources::resources(
                    hosts,
                    limit,
                    picker.resource_focus.as_ref().or(picker.place.as_ref()),
                    query,
                    cap,
                ));
            }
            PickerSource::Files => {
                rows.extend(sources::files(hosts, picker.searched(), query, cap));
            }
            PickerSource::Actions => {
                let running = tree.selected.as_ref().is_some_and(|row| {
                    let crate::tree::nav::Item::Bot(environment, project, id) = row.own() else {
                        return false;
                    };
                    let work = hosts.work(environment);
                    crate::tree::listed_bot(work, project, id)
                        .is_some_and(|bot| crate::tree::running_home_chat(work, bot))
                });
                rows.extend(sources::actions(query, cap, running));
            }
            PickerSource::Branches => {
                rows.extend(sources::branches(hosts, picker.place.as_ref(), query, cap));
            }
            PickerSource::Bots => rows.extend(sources::bots(hosts, limit, query, cap)),
            PickerSource::Conversations => {
                rows.extend(sources::conversations(
                    hosts,
                    &picker.environment,
                    query,
                    cap,
                ));
            }
        }
    }
    let within = |c: &Choice| match c {
        Choice::Directory(d) if !picker.within.is_empty() => {
            picker.within.iter().any(|dir| d.path.starts_with(dir))
        }
        _ => true,
    };
    match picker.purpose {
        Purpose::Go => rows,
        Purpose::Attach(_) => rows
            .into_iter()
            .filter(|c| matches!(c, Choice::File(_) | Choice::Resource(_)))
            .collect(),
        purpose => rows
            .into_iter()
            .filter(|c| {
                !matches!(c, Choice::Scratch | Choice::Session(_) | Choice::Bot(_)) && within(c)
            })
            .chain((purpose == Purpose::Add).then_some(Choice::Pair))
            .collect(),
    }
}

/// The rows of [`go_rows`] as drawn: each session and directory of a work
/// machine names the machine it is on.
pub fn go_lines(picker: &GoPicker, state: &ViewState) -> Vec<Line> {
    let hosts = &state.hosts;
    labelled_lines(&go_rows(picker, state), &state.picker.home, |environment| {
        (*environment != hosts.environment).then(|| hosts.name(environment))
    })
}

/// The rows of the picker's directory tree, each open directory's as the
/// host listed them.
pub fn tree_rows(picker: &GoPicker, work: Option<&WorkSnapshot>) -> Vec<Row> {
    picker
        .filer
        .rows(|dir| listed_dirs(work, dir).unwrap_or_default())
}

/// Open the picker for `purpose` on the sessions and the directories the
/// tree lists; what else is offered follows once the host lists it. The
/// home directory starts open: nearly every pick in the tree begins inside
/// it.
pub(crate) fn open(state: &mut ViewState, purpose: Purpose) -> Vec<Effect> {
    let running = state
        .hosts
        .each()
        .map(|(environment, host)| {
            let running = tree::listed(host.work.as_ref())
                .worktrees()
                .map(|w| w.worktree.path.clone())
                .collect();
            (environment.clone(), running)
        })
        .collect();
    let environment = match purpose {
        Purpose::AttachIssue(input) => crate::attach::environment_of(state, input),
        _ => content::focused_environment(state),
    };
    let work = state.hosts.work(&environment);
    let home = home_of(state, &environment);
    let within = match purpose {
        Purpose::Shell | Purpose::Neovim => project_dirs(state, &environment),
        _ => Vec::new(),
    };
    let files = searched_files(state);
    let place = followed(state, &files).or_else(|| state.content.place.clone());
    let mut picker = GoPicker {
        current: current_project(state, files.first().map(|s| &s.place).or(place.as_ref())),
        resource_focus: {
            let shown = &state.details.shown;
            shown
                .resource_context
                .as_ref()
                .or_else(|| shown.project.as_ref().and(shown.worktree.as_ref()))
                .map(|path| Place::at(&shown.environment, path.clone()))
        },
        running,
        purpose,
        within,
        environment,
        home: home.clone(),
        scopes: if matches!(purpose, Purpose::Attach(_)) {
            PickerScope::attachable()
        } else {
            state.config.settings.picker.scopes.clone()
        },
        place,
        files,
        ..GoPicker::new(Filer::new([home]))
    };
    if let Purpose::AttachIssue(input) = purpose {
        use crate::attach::Input;
        picker.scopes.clear();
        picker.place = match input {
            Input::NewTask => None,
            Input::IssueEdit | Input::LocalIssue => state
                .overlays
                .local_issues
                .as_ref()
                .map(|s| s.place.clone()),
            Input::Prompt => state.content.place.clone(),
        };
        picker.current.id = match input {
            Input::NewTask => state.overlays.new_task.as_ref().map(|t| t.project.clone()),
            Input::Prompt => state
                .details
                .shown
                .project
                .clone()
                .or_else(|| current_project(state, picker.place.as_ref()).id),
            _ => current_project(state, picker.place.as_ref()).id,
        };
    } else {
        enter(&mut picker, work);
    }
    state.picker.open = Some(Picking::Go(Box::new(picker)));
    Vec::new()
}

fn current_project(state: &ViewState, at: Option<&Place>) -> CurrentProject {
    let hosts = &state.hosts;
    let keeper = &hosts.environment;
    let mut current = CurrentProject::default();
    let id = crate::sidebar::selected(state)
        .as_ref()
        .and_then(|row| state.tree.project_of(row))
        .and_then(|row| match row {
            nav::Item::Project(_, id) => Some(id.clone()),
            _ => None,
        })
        .or_else(|| content::project_at(state, at?));
    if let Some(project) = tree::listed_projects(hosts.own().work.as_ref())
        .iter()
        .find(|p| Some(&p.id) == id.as_ref())
    {
        current.id = id;
        current.folder = Some(Place::at(keeper, &project.folder));
        for (env, _) in hosts.each() {
            current.roots.extend(
                project
                    .repositories
                    .iter()
                    .filter(|m| m.is_in(env, keeper))
                    .map(|m| Place::at(env, &m.path)),
            );
        }
    } else if let Some(at) = at
        && let Some(ws) = tree::listed(hosts.work(&at.environment)).workspace_of(&at.worktree)
    {
        current.roots.push(Place::at(&at.environment, &ws.root));
    }
    for (env, host) in hosts.each() {
        for ws in &tree::listed(host.work.as_ref()).workspaces {
            if !current.contains(env, &ws.root) {
                continue;
            }
            for w in &ws.worktrees {
                let path = &w.worktree.path;
                current.files.push(sources::Searched {
                    place: Place::at(env, path),
                    within: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                });
            }
        }
    }
    if current.files.len() == 1 {
        current.files[0].within.clear();
    }
    current
}

/// The worktrees whose files the picker searches: those of the row under
/// the tree's cursor, a task's those of its folder and a project's its
/// repositories' own checkouts, else those of the worktree shown. A
/// project's other worktrees are left to their own rows: a task's are all
/// named after their repository and would crowd out its checkouts.
fn searched_files(state: &ViewState) -> Vec<sources::Searched> {
    use crate::tree::nav::{self, Item};
    let selected = crate::sidebar::selected(state);
    let at = match selected.as_ref().map(Item::own) {
        Some(
            Item::Project(environment, _)
            | Item::ProjectPart(environment, ..)
            | Item::Resource(environment, ..),
        ) => {
            // A project's repositories lie anywhere, so each is named by
            // its own directory.
            return project_roots(state, environment)
                .into_iter()
                .map(|dir| sources::Searched {
                    within: dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    place: Place::at(environment, dir),
                })
                .collect();
        }
        Some(Item::Task(environment, id)) => tree::listed_issues(state.hosts.own().work.as_ref())
            .iter()
            .find(|t| t.id == *id)
            .map(|t| Place::at(environment, t.dir.clone())),
        Some(row) => nav::place_of(tree::listed(state.hosts.work(row.environment())), row),
        None => None,
    };
    let Some(at) = at.or_else(|| state.content.place.clone()) else {
        return Vec::new();
    };
    sources::searched_in(tree::listed(state.hosts.work(&at.environment)), &at)
}

/// The first of the worktrees `searched` that is in git, whose branches
/// and whose project's resources the picker offers: the worktree its files
/// are searched in, or the first git worktree inside a folder outside git.
fn followed(state: &ViewState, searched: &[sources::Searched]) -> Option<Place> {
    searched
        .iter()
        .find(|s| {
            tree::listed(state.hosts.work(&s.place.environment))
                .workspace_of(&s.place.worktree)
                .is_some_and(|ws| ws.git)
        })
        .map(|s| s.place.clone())
}

/// The directories of the named project the tree's cursor is in: its
/// repositories and every worktree of them the tree lists, each once, since
/// git lists a repository's own checkout among its worktrees.
fn project_dirs(state: &ViewState, environment: &EnvironmentId) -> Vec<PathBuf> {
    let roots = project_roots(state, environment);
    let worktrees = tree::listed(state.hosts.work(environment))
        .workspaces
        .iter()
        .filter(|ws| roots.contains(&ws.root))
        .flat_map(|ws| ws.worktrees.iter().map(|w| w.worktree.path.clone()));
    let mut dirs = roots.clone();
    for dir in worktrees {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// The repositories of the named project the tree's cursor is in, on
/// `environment`.
fn project_roots(state: &ViewState, environment: &EnvironmentId) -> Vec<PathBuf> {
    let Some(id) = state.tree.named_project() else {
        return Vec::new();
    };
    let keeper = &state.hosts.environment;
    let projects = tree::listed_projects(state.hosts.own().work.as_ref());
    let Some(project) = projects.iter().find(|p| p.id == id) else {
        return Vec::new();
    };
    project
        .repositories
        .iter()
        .filter(|m| m.is_in(environment, keeper))
        .map(|m| m.path.clone())
        .collect()
}

/// Open the list of past conversations.
pub(crate) fn open_resume(state: &mut ViewState) -> Vec<Effect> {
    state.picker.open = Some(Picking::Resume(resume::open(state)));
    Vec::new()
}

/// Open the list of what the terminal host of `environment` took with it.
pub(crate) fn open_interrupted(state: &mut ViewState, environment: EnvironmentId) -> Vec<Effect> {
    state.picker.open = Some(Picking::Interrupted(Waiting {
        environment,
        ..Waiting::default()
    }));
    Vec::new()
}

pub(crate) fn close(view: &mut PickerView) -> Vec<Effect> {
    view.open = None;
    Vec::new()
}

/// Narrow the list by `text` from now on, from the first row when it
/// changed.
pub(crate) fn query(view: &mut PickerView, text: String) -> Vec<Effect> {
    if let Some(open) = &mut view.open {
        open.list_mut().set_query(text);
    }
    Vec::new()
}

/// Search the scope `at` of the picker going to a session, what is typed
/// staying.
pub(crate) fn scope(view: &mut PickerView, at: usize) -> Vec<Effect> {
    if let Some(Picking::Go(p)) = &mut view.open {
        p.set_scope(at);
    }
    Vec::new()
}

/// List every directory's conversations, or the directory's again.
pub(crate) fn every(view: &mut PickerView) -> Vec<Effect> {
    if let Some(Picking::Resume(r)) = &mut view.open {
        r.toggle_every();
    }
    Vec::new()
}

/// Whether `key` asks for the action on Ctrl+`letter`, which is also on
/// Ctrl+Shift+`shifted`: a keyboard integration that follows the input-context
/// feed rewrites the first, but not a key held with Shift.
pub fn either(key: &Key, letter: &str, shifted: &str) -> bool {
    key.ctrl
        && !key.alt
        && !key.meta
        && match key.shift {
            false => key.key == letter,
            true => key.key.eq_ignore_ascii_case(shifted),
        }
}

/// A key the picker's query field does not type with, or any key in its
/// directory tree.
pub(crate) fn press(state: &mut ViewState, key: &Key) -> Vec<Effect> {
    if matches!(key.key.as_str(), "PageDown" | "PageUp")
        && !(key.ctrl || key.alt || key.shift || key.meta)
        && let Some(open) = &state.picker.open
        && !matches!(open, Picking::Go(p) if p.mode == Mode::Tree)
        && !matches!(open,Picking::Layouts(l) if l.stage!=layouts::Stage::List)
        && !matches!(open, Picking::Commands(c) if c.stage != commands::Stage::List)
    {
        let len = rows_len(state);
        let delta = if key.key == "PageDown" { 10 } else { -10 };
        let cursor = crate::cursor::clamp(open.cursor(), delta, len);
        if let Some(open) = &mut state.picker.open {
            open.list_mut().cursor = cursor;
        }
        return Vec::new();
    }
    if matches!(state.picker.open, Some(Picking::Layouts(_))) {
        return layouts::press(state, key);
    }
    if matches!(state.picker.open, Some(Picking::Commands(_))) {
        return commands::press(state, key);
    }
    let ctrl = key.ctrl && !key.alt && !key.meta;
    if ctrl
        && matches!(state.picker.open, Some(Picking::Resume(_)))
        && let Some(effects) = resume::act(state, key)
    {
        return effects;
    }
    let browsed = browsed(state);
    let work = state.hosts.work(&browsed);
    let tree = matches!(&state.picker.open, Some(Picking::Go(p)) if p.mode == Mode::Tree);
    let action = picker_action(&state.chrome.keymap, tree, key);
    if action == Some(Action::OverlayClose) {
        return close(&mut state.picker);
    }
    if let Some(then) = Then::of(key)
        && matches!(state.picker.open, Some(Picking::Go(_)))
    {
        if let Some(offer) = clone_under_cursor(state) {
            return clone(state, offer, then);
        }
        return match under_cursor(state) {
            Some((environment, dir)) => then_in(state, then, environment, dir),
            None => Vec::new(),
        };
    }
    if ctrl
        && (key.key == "o" || !key.shift && key.key == "Enter")
        && let Some(Picking::Go(p)) = &state.picker.open
        && p.mode == Mode::List
    {
        return match go_rows(p, state).into_iter().nth(p.list.cursor) {
            Some(Choice::Project(project)) if key.key == "Enter" => {
                let effects = step(state, Msg::PickerClose);
                crate::form_drafts::open_task(state, project.environment, project.id, true);
                effects
            }
            Some(Choice::Branch(b)) if key.key == "o" => {
                close(&mut state.picker);
                vec![Effect::SwitchBranch {
                    environment: b.environment,
                    worktree: b.worktree,
                    to: b.point,
                }]
            }
            _ => Vec::new(),
        };
    }
    let Some(open) = &mut state.picker.open else {
        return Vec::new();
    };
    match open {
        // Shift is part of the key: a keyboard integration that follows the
        // input-context feed rewrites Ctrl+f, but not a key held with Shift.
        Picking::Go(p) if ctrl && key.shift && key.key.eq_ignore_ascii_case("f") => {
            p.toggle_mode();
            return Vec::new();
        }
        Picking::Go(p) if ctrl && key.key.eq_ignore_ascii_case("g") && p.mode == Mode::List => {
            p.step_scope(if key.shift { -1 } else { 1 });
            return Vec::new();
        }
        Picking::Go(p) if p.mode == Mode::Tree => {
            let Some(action) = action else {
                return Vec::new();
            };
            return match tree_key(p, &action, work) {
                Some(dir) => start_in_environment(state, browsed, dir),
                None => Vec::new(),
            };
        }
        Picking::Resume(r) if either(key, "a", "l") => {
            r.toggle_every();
            return Vec::new();
        }
        Picking::Resume(r) if ctrl && key.key == "g" => {
            r.cycle_group();
            return Vec::new();
        }
        Picking::CatchUp(_) if ctrl && key.key == "r" => {
            return crate::catch_up::requested(state, None);
        }
        // Not Ctrl+Shift+U: input methods take it to type a code point.
        Picking::Notices(_) if either(key, "u", "m") => return crate::notices::toggle(state),
        Picking::Notices(_) if either(key, "a", "l") => return crate::notices::read_all(state),
        _ => {}
    }
    let delta = match action {
        Some(Action::OverlayChoose) => {
            let at = open.cursor();
            return choose(state, at);
        }
        Some(Action::OverlayDown) => 1,
        Some(Action::OverlayUp) => -1,
        _ => return Vec::new(),
    };
    let len = rows_len(state);
    if let Some(open) = &mut state.picker.open {
        open.list_mut().step(delta, len);
    }
    Vec::new()
}

fn rows_len(state: &ViewState) -> usize {
    let (view, hosts, notices) = (&state.picker, &state.hosts, &state.notices);
    match &view.open {
        Some(Picking::Go(p)) => go_rows(p, state).len(),
        Some(Picking::Resume(r)) => {
            resume::rows(r, &view.home, hosts.work(&r.environment)).map_or(0, |r| r.len())
        }
        Some(Picking::Interrupted(w)) => interrupted::rows(w, &view.home, hosts).len(),
        Some(Picking::Layouts(l)) => layouts::rows(l, hosts).len(),
        Some(Picking::Commands(c)) => commands::rows(c, hosts).len(),
        Some(Picking::CatchUp(view)) => {
            crate::catch_up::rows_len(view, hosts.work(&view.environment))
        }
        Some(Picking::Notices(n)) => crate::notices::rows(notices, hosts, &n.list.query).len(),
        None => 0,
    }
}

pub(crate) fn folder(state: &mut ViewState, row: Row, toggle: bool) -> Vec<Effect> {
    if let Some(Picking::Go(p)) = &mut state.picker.open
        && p.mode == Mode::Tree
        && tree_rows(p, state.hosts.work(&p.environment)).contains(&row)
    {
        p.entering = None;
        p.filer.select(row, toggle);
    }
    Vec::new()
}

/// The filer's action in the directory tree; the directory chosen, when
/// one is.
fn tree_key(
    picker: &mut GoPicker,
    action: &Action,
    work: Option<&WorkSnapshot>,
) -> Option<PathBuf> {
    let rows = tree_rows(picker, work);
    let filer = &mut picker.filer;
    match action {
        Action::FilerDown => filer.down(&rows),
        Action::FilerUp => filer.up(&rows),
        Action::FilerInto => enter(picker, work),
        Action::FilerOut => filer.close(&rows),
        Action::FilerHidden => filer.toggle_hidden(),
        Action::FilerOpen => return filer.chosen(),
        _ => {}
    }
    None
}

/// Open the directory under the tree's cursor and move onto its first
/// child; into one the host has not listed yet, once it has.
fn enter(picker: &mut GoPicker, work: Option<&WorkSnapshot>) {
    let Some(at) = picker.filer.cursor().cloned() else {
        return;
    };
    let listed = listed_dirs(work, &at.path);
    picker.filer.open(|_| listed.clone().unwrap_or_default());
    picker.entering = listed.is_none().then_some(at);
}

/// The row `at` chosen, by its place among those drawn.
pub(crate) fn choose(state: &mut ViewState, at: usize) -> Vec<Effect> {
    let chosen = match &state.picker.open {
        Some(Picking::Go(p)) => go_rows(p, state).into_iter().nth(at),
        Some(Picking::Resume(_)) => return resume::choose(state, at),
        Some(Picking::Interrupted(_)) => return interrupted::choose(state, at),
        Some(Picking::Layouts(_)) => return layouts::choose(state, at),
        Some(Picking::Commands(_)) => return commands::choose(state, at),
        Some(Picking::CatchUp(_)) => return crate::catch_up::choose(state, at),
        Some(Picking::Notices(_)) => return crate::notices::choose(state, at),
        None => None,
    };
    match chosen {
        Some(Choice::Issue(i)) => {
            let Some(Picking::Go(p)) = &state.picker.open else {
                return Vec::new();
            };
            let Purpose::AttachIssue(input) = p.purpose else {
                return Vec::new();
            };
            close(&mut state.picker);
            let word = if i.number == 0 {
                i.title
            } else {
                format!("#{}", i.number)
            };
            let mut effects = vec![Effect::InsertIssue(input, word)];
            if input == crate::attach::Input::Prompt {
                effects.extend(step(state, Msg::Focus(content::Area::Prompt)));
            }
            effects
        }
        Some(Choice::Scratch) => {
            let environment = browsed(state);
            let scratch = scratch_of(state, &environment);
            start_in_environment(state, environment, scratch)
        }
        Some(Choice::Directory(c)) => start_in_environment(state, c.environment, c.path),
        Some(Choice::Clone(offer)) => {
            let then = match &state.picker.open {
                Some(Picking::Go(p)) => Then::for_purpose(p.purpose),
                _ => Then::Start,
            };
            clone(state, offer, then)
        }
        Some(Choice::Terminal(t)) => {
            close(&mut state.picker);
            if t.floating {
                state.floating.open = true;
                crate::floating::select(state, t.environment, t.id);
                Vec::new()
            } else {
                let place = Place::at(&t.environment, t.cwd);
                let mut effects = step(
                    state,
                    Msg::Show {
                        thing: content::Tab::Terminal(t.environment, t.id),
                        place: Some(place),
                        how: None,
                    },
                );
                effects.extend(step(state, Msg::Focus(content::Area::Console)));
                effects
            }
        }
        Some(Choice::Session(s)) => {
            close(&mut state.picker);
            content::show_session(state, s.environment, s.id)
        }
        Some(Choice::Worktree(w)) => {
            close(&mut state.picker);
            go_to_worktree(state, w)
        }
        Some(Choice::NewWorktree(n)) => {
            close(&mut state.picker);
            let row = nav::Item::Worktree(n.environment, n.from);
            let effects = crate::worktree::composer::open(state, &row);
            if let Some(composer) = state.overlays.composer.as_mut() {
                composer.name = n.name;
            }
            effects
        }
        Some(Choice::Resource(r)) if let Some(into) = attaching(state) => {
            close(&mut state.picker);
            crate::attach::add(state, into, vec![PathBuf::from(&r.resource.target)])
        }
        Some(Choice::File(f)) if let Some(into) = attaching(state) => {
            close(&mut state.picker);
            crate::attach::add(state, into, vec![f.absolute()])
        }
        Some(Choice::Resource(r)) => {
            close(&mut state.picker);
            vec![open_resource(&r)]
        }
        Some(Choice::Bot(b)) => {
            close(&mut state.picker);
            match b.path() {
                Some(path) => vec![Effect::OpenFile {
                    environment: b.environment,
                    path,
                    how: Opening::Existing,
                }],
                None => content::open_bot(
                    state,
                    &b.environment,
                    &b.bot.project,
                    &b.bot.id,
                    Opening::Existing,
                ),
            }
        }
        Some(Choice::File(f)) => {
            close(&mut state.picker);
            vec![Effect::OpenFile {
                environment: f.environment.clone(),
                path: f.absolute(),
                how: Opening::Existing,
            }]
        }
        Some(Choice::Action(a)) => {
            close(&mut state.picker);
            match a.action() {
                // Only the window has the attached pane and its viewport.
                Some(
                    action @ (Action::ConsolePrevPrompt
                    | Action::ConsoleNextPrompt
                    | Action::ConsoleCopyLastOutput
                    | Action::ConsoleReadLastOutput),
                ) => vec![Effect::Perform(action)],
                Some(action) => step(
                    state,
                    Msg::Perform {
                        action,
                        key: None,
                        probe: Box::default(),
                    },
                ),
                None => Vec::new(),
            }
        }
        Some(Choice::Branch(b)) => {
            close(&mut state.picker);
            go_to_branch(state, b)
        }
        Some(Choice::Conversation(c)) => {
            close(&mut state.picker);
            resume::show_or_resume(state, c.environment, c.found.past, c.session)
        }
        Some(Choice::Owner(owner)) => query(&mut state.picker, GitHubTyped::owner_query(&owner)),
        Some(Choice::GitHubHelp) => query(&mut state.picker, GitHubTyped::PREFIX.to_string()),
        Some(Choice::Project(p)) => {
            close(&mut state.picker);
            reveal(state, nav::Item::Project(p.environment, p.id))
        }
        Some(Choice::Pair) => {
            let mut effects = step(state, Msg::PickerClose);
            effects.extend(step(state, Msg::AddingOpen));
            state.overlays.adding_then_pick = true;
            effects
        }
        None => Vec::new(),
    }
}

/// What the picker open attaches the file chosen to, when it was opened to.
fn attaching(state: &ViewState) -> Option<crate::attach::Input> {
    match &state.picker.open {
        Some(Picking::Go(p)) => match p.purpose {
            Purpose::Attach(into) => Some(into),
            _ => None,
        },
        _ => None,
    }
}

/// Go to the branch `b`: to the worktree it is checked out in, else to a
/// worktree made to check it out.
fn go_to_branch(state: &mut ViewState, b: sources::BranchOffer) -> Vec<Effect> {
    if let Some(path) = b.checked_out.clone() {
        return go_to_worktree(
            state,
            WorktreeOffer {
                environment: b.environment,
                path,
                name: String::new(),
                place: String::new(),
            },
        );
    }
    let new = tsumugi_model::NewWorktree {
        name: b.local(),
        start: b.point,
        branch: None,
        checkout: true,
    };
    crate::worktree::begin_in(state, b.environment, b.worktree, new)
}

/// Open the picker on the branches of the repository of the worktree at
/// `place`: stepped to the first scope that offers branches alone, else to
/// the first that offers them at all.
pub(crate) fn open_branches(state: &mut ViewState, place: Place) -> Vec<Effect> {
    let effects = open(state, Purpose::Go);
    if let Some(Picking::Go(p)) = &mut state.picker.open {
        let alone = p
            .scopes
            .iter()
            .position(|s| s.sources == [PickerSource::Branches]);
        let any = || {
            p.scopes
                .iter()
                .position(|s| s.sources.contains(&PickerSource::Branches))
        };
        if let Some(at) = alone.or_else(any) {
            p.scope = at;
        }
        p.place = Some(place);
    }
    effects
}

/// Reveal the worktree even when its project or workspace was folded.
fn go_to_worktree(state: &mut ViewState, w: WorktreeOffer) -> Vec<Effect> {
    let root = tree::listed(state.hosts.work(&w.environment))
        .workspace_of(&w.path)
        .map(|ws| ws.root.clone());
    if let Some(id) = content::project_at(state, &Place::at(&w.environment, &w.path)) {
        state.tree.folds.set(
            &nav::Item::Project(state.hosts.environment.clone(), id),
            true,
        );
    }
    let folds = &mut state.tree.folds;
    if let Some(root) = root {
        folds.set(&nav::Item::Workspace(w.environment.clone(), root), true);
    }
    let row = nav::Item::Worktree(w.environment, w.path);
    let row = nav::standing_for(state.tree.rows(), &row).unwrap_or(row);
    reveal(state, row)
}

fn reveal(state: &mut ViewState, row: nav::Item) -> Vec<Effect> {
    state.tree.folds.set(&row, true);
    content::follow_group(state, &row);
    if let Some(tab) = state.content.active().cloned() {
        tree::keep_cursor(&mut state.tree, tab);
    }
    state.tree.selected = Some(row);
    crate::sidebar::switch_to_selected(state, crate::sidebar::Panel::Tree)
}

/// What opening `offer` asks of the window, as opening a pinned row of the
/// details panel does: an address as a page of the browser, a path in its
/// viewer or Neovim.
fn open_resource(offer: &ResourceOffer) -> Effect {
    let resource = &offer.resource;
    let environment = offer.environment.clone();
    let web = resource.target.starts_with("http://") || resource.target.starts_with("https://");
    match resource.reach() {
        tsumugi_model::Reach::Path => Effect::OpenFile {
            environment,
            path: PathBuf::from(&resource.target),
            how: Opening::Existing,
        },
        tsumugi_model::Reach::Address if web => Effect::OpenAddress {
            environment,
            worktree: resource.project.clone(),
            url: resource.target.clone(),
            how: Opening::Existing,
        },
        tsumugi_model::Reach::Address => Effect::Open {
            environment,
            target: resource.target.clone(),
        },
    }
}

/// A directory chosen as the directory tree browses it, in the environment
/// it browses: a new session's draft there, its first prompt to write.
pub(crate) fn start_in(state: &mut ViewState, dir: PathBuf) -> Vec<Effect> {
    let environment = browsed(state);
    start_in_environment(state, environment, dir)
}

/// The environment the directory tree browses, the window's own while the
/// picker is not open on it.
fn browsed(state: &ViewState) -> EnvironmentId {
    match &state.picker.open {
        Some(Picking::Go(p)) => p.environment.clone(),
        _ => state.hosts.environment.clone(),
    }
}

/// Where a scratch session of `environment` runs, as its host says.
fn scratch_of(state: &ViewState, environment: &EnvironmentId) -> PathBuf {
    if *environment == state.hosts.environment {
        return state.content.scratch().to_path_buf();
    }
    state
        .hosts
        .work(environment)
        .and_then(|w| w.config.configured.as_ref())
        .map(|c| c.scratch.clone())
        .unwrap_or_else(|| state.content.scratch().to_path_buf())
}

/// The home directory of `environment`'s host, as it says; the window's own
/// while it has not said, which is the host's when both run on one computer.
fn home_of(state: &ViewState, environment: &EnvironmentId) -> PathBuf {
    said_home(state, environment).unwrap_or_else(|| state.picker.home.clone())
}

fn said_home(state: &ViewState, environment: &EnvironmentId) -> Option<PathBuf> {
    state
        .hosts
        .work(environment)
        .and_then(|w| w.config.configured.as_ref())
        .map(|c| c.home.clone())
        .filter(|home| !home.as_os_str().is_empty())
}

/// A directory of `environment` chosen: a new session's draft there, its
/// first prompt to write, or the directory kept in the tree while the picker
/// adds to it.
fn start_in_environment(
    state: &mut ViewState,
    environment: EnvironmentId,
    dir: PathBuf,
) -> Vec<Effect> {
    if let Some(Picking::Go(p)) = &state.picker.open
        && p.purpose != Purpose::Go
    {
        let then = Then::for_purpose(p.purpose);
        return then_in(state, then, environment, dir);
    }
    close(&mut state.picker);
    content::draft(&mut state.content, environment, dir, true)
}

/// What a row's directory is taken for: a new session's draft there, as
/// choosing it does, a shell or Neovim there, or its workspace kept in the
/// tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Start,
    Shell,
    Neovim,
    Keep,
}

impl Then {
    /// What choosing a directory does in a picker opened for `purpose`.
    fn for_purpose(purpose: Purpose) -> Self {
        match purpose {
            Purpose::Go => Then::Start,
            Purpose::Add => Then::Keep,
            Purpose::Shell => Then::Shell,
            Purpose::Neovim => Then::Neovim,
            Purpose::Attach(_) | Purpose::AttachIssue(_) => Then::Start,
        }
    }

    /// Bound as `Mod+s` and `Mod+e` open a shell and Neovim elsewhere.
    fn of(key: &Key) -> Option<Self> {
        if either(key, "e", "e") {
            return Some(Then::Neovim);
        }
        if !key.ctrl || key.alt || key.meta || key.shift {
            return None;
        }
        Some(match key.key.as_str() {
            "s" => Then::Shell,
            "t" => Then::Keep,
            _ => return None,
        })
    }
}

/// The directory of `environment` the row under the cursor stands for: in
/// the list, a directory's own, the worktree a session runs in, or the
/// scratch folder; in the directory tree, the directory selected.
fn under_cursor(state: &ViewState) -> Option<(EnvironmentId, PathBuf)> {
    let Some(Picking::Go(p)) = &state.picker.open else {
        return None;
    };
    if p.mode == Mode::Tree {
        return Some((p.environment.clone(), p.filer.cursor()?.path.clone()));
    }
    match go_rows(p, state).into_iter().nth(p.list.cursor)? {
        Choice::Scratch => {
            let environment = browsed(state);
            let scratch = scratch_of(state, &environment);
            Some((environment, scratch))
        }
        Choice::Session(s) => {
            let tree = tree::listed(state.hosts.work(&s.environment));
            let (worktree, _) = tree::nav::find(tree, &s.id)?;
            Some((s.environment.clone(), worktree.to_path_buf()))
        }
        Choice::Terminal(t) => Some((t.environment, t.cwd)),
        Choice::Directory(c) => Some((c.environment, c.path)),
        Choice::Worktree(w) => Some((w.environment, w.path)),
        Choice::Branch(b) => b.checked_out.map(|path| (b.environment, path)),
        Choice::Clone(_)
        | Choice::Owner(_)
        | Choice::GitHubHelp
        | Choice::Pair
        | Choice::Project(_)
        | Choice::NewWorktree(_)
        | Choice::Issue(_)
        | Choice::Resource(_)
        | Choice::Bot(_)
        | Choice::File(_)
        | Choice::Action(_)
        | Choice::Conversation(_) => None,
    }
}

/// The repository the row under the cursor offers to clone, if it offers one.
fn clone_under_cursor(state: &ViewState) -> Option<CloneOffer> {
    let Some(Picking::Go(p)) = &state.picker.open else {
        return None;
    };
    if p.mode == Mode::Tree {
        return None;
    }
    match go_rows(p, state).into_iter().nth(p.list.cursor)? {
        Choice::Clone(offer) => Some(offer),
        _ => None,
    }
}

/// Clone the repository `offer` names, the picker closed, its directory to
/// be taken for `then` once it is cloned.
fn clone(state: &mut ViewState, offer: CloneOffer, then: Then) -> Vec<Effect> {
    close(&mut state.picker);
    vec![Effect::Clone {
        environment: offer.environment,
        target: offer.target,
        then,
    }]
}

/// The repository cloned into `dir` of `environment` kept in the tree, then
/// taken for `then`, as its row was chosen, whatever the window shows by now.
pub(crate) fn cloned(
    state: &mut ViewState,
    environment: EnvironmentId,
    dir: PathBuf,
    then: Then,
) -> Vec<Effect> {
    if then == Then::Keep {
        return take(state, then, environment, dir);
    }
    let mut effects = take(state, Then::Keep, environment.clone(), dir.clone());
    effects.extend(take(state, then, environment, dir));
    effects
}

/// `then` done in `dir` of `environment`, the picker closed.
fn then_in(
    state: &mut ViewState,
    then: Then,
    environment: EnvironmentId,
    dir: PathBuf,
) -> Vec<Effect> {
    close(&mut state.picker);
    take(state, then, environment, dir)
}

fn take(
    state: &mut ViewState,
    then: Then,
    environment: EnvironmentId,
    dir: PathBuf,
) -> Vec<Effect> {
    let runs = match then {
        Then::Start => return content::draft(&mut state.content, environment, dir, true),
        Then::Shell => TerminalProgram::Shell,
        Then::Neovim => TerminalProgram::Neovim,
        Then::Keep => {
            let project = state.tree.named_project();
            let keeper = state.hosts.environment.clone();
            if environment == keeper || project.is_none() {
                return vec![Effect::Host {
                    environment,
                    request: Request::KeepWorkspace { dir, project },
                }];
            }
            // The projects are kept elsewhere: the environment keeps the
            // directory listed, and the keeper adds it to the project.
            let ask = tsumugi_protocol::Ask::AddProjectRepository {
                id: project.unwrap_or_default(),
                dir: dir.clone(),
                alias: None,
                environment: Some(environment.to_string()),
            };
            return vec![
                Effect::Host {
                    environment,
                    request: Request::KeepWorkspace { dir, project: None },
                },
                Effect::ChangeProject {
                    environment: keeper,
                    ask,
                },
            ];
        }
    };
    vec![Effect::StartTerminal(TerminalAsk {
        place: Place::at(&environment, dir),
        runs,
        file: None,
        opening: Opening::Existing,
        line: None,
        col: None,
        focus: true,
    })]
}

/// What each host offered taken into the list, and what the host of the
/// environment the tree browses offered into the tree: the tree lists the
/// roots offered after those it has, what is open in it staying open.
pub(crate) fn take_offers(view: &mut PickerView, hosts: &Hosts) {
    let Some(Picking::Go(picker)) = &mut view.open else {
        return;
    };
    let offered: std::collections::BTreeMap<EnvironmentId, tsumugi_protocol::Offers> = hosts
        .each()
        .filter_map(|(environment, host)| {
            let offers = host.work.as_ref()?.pick.offers.clone()?;
            Some((environment.clone(), offers))
        })
        .collect();
    if picker.offered == offered {
        return;
    }
    let roots = offered.get(&picker.environment).cloned();
    let roots_new = picker.offered.get(&picker.environment) != roots.as_ref();
    picker.offered = offered;
    if let Some(roots) = roots.filter(|_| roots_new) {
        picker.filer.add_roots(roots.roots.iter().cloned());
    }
}

/// The cursor stays on the row it was on while the rows move under it, as
/// sessions change state or a host offers more, not on whatever comes to sit
/// at its place; on the first row once that row is gone. Moving it, or
/// typing, puts it where that says.
pub(crate) fn keep_cursor(state: &mut ViewState) {
    if let Some(Picking::CatchUp(catch_up)) = &mut state.picker.open {
        crate::catch_up::keep_cursor(catch_up, state.hosts.work(&catch_up.environment));
        return;
    }
    let Some(Picking::Go(picker)) = &state.picker.open else {
        return;
    };
    let rows = go_rows(picker, state);
    let Some(Picking::Go(picker)) = &mut state.picker.open else {
        return;
    };
    if let Some((list, on)) = &picker.held
        && *list == picker.list
        && rows.get(picker.list.cursor).is_none_or(|c| !c.same_row(on))
    {
        picker.list.cursor = rows.iter().position(|c| c.same_row(on)).unwrap_or(0);
    }
    picker.held = rows
        .get(picker.list.cursor)
        .map(|c| (picker.list.clone(), c.clone()));
}

/// A directory opened before the host listed it is moved into once it
/// lists it, while the cursor is still on it.
pub(crate) fn take_listed(view: &mut PickerView, hosts: &Hosts) {
    let Some(Picking::Go(picker)) = &mut view.open else {
        return;
    };
    let work = hosts.work(&picker.environment);
    let Some(at) = picker.entering.clone() else {
        return;
    };
    let Some(listed) = listed_dirs(work, &at.path) else {
        return;
    };
    picker.entering = None;
    if picker.filer.cursor() == Some(&at) {
        picker.filer.open(|_| listed.clone());
    }
}

fn picker_action(map: &crate::keymap::Keymap, tree: bool, key: &Key) -> Option<Action> {
    let contexts: &[Context] = if tree {
        &[Context::Filer, Context::Overlay]
    } else {
        &[Context::Overlay]
    };
    let mut step = map.resolve(contexts, &[], key);
    if tree
        && matches!(&step, Step::Run(action) if action.spec().name.starts_with("window."))
        && matches!(map.resolve(&[Context::Filer], &[], key), Step::Run(action) if action.spec().name.starts_with("window."))
    {
        static DEFAULTS: std::sync::LazyLock<crate::keymap::Keymap> =
            std::sync::LazyLock::new(crate::keymap::Keymap::defaults);
        step = DEFAULTS.resolve(contexts, &[], key);
    }
    match step {
        Step::Run(action) => Some(action),
        Step::Wait | Step::Nothing => None,
    }
}
