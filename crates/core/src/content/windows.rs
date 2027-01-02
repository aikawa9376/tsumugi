//! What the keys and clicks do to the content: move the focus among the
//! windows, split, close and arrange them, go through the tabs, and open
//! what a row stands for.

use std::path::{Path, PathBuf};

use tsumugi_model::github::Listing;
use tsumugi_model::{EnvironmentId, TerminalProgram};

use super::{
    Area, Axis, Content, Dir, Opening, Shown, Spot, Tab, TabKind, TerminalAsk, browser_worktree,
    closing, corner, cycled, draft, draft_at, home_area, moved, settled, shows_prompt, spot_of,
};
use crate::actions::Action;
use crate::details;
use crate::effect::Effect;
use crate::state::ViewState;
use crate::tree::Place;
use crate::tree::nav::Item;
use crate::tree::{self, nav};

/// How much of its split a window grows or shrinks by a key.
const RESIZE_STEP: f64 = 0.05;

/// The keys go to `to`, unless it is a side panel that is hidden; a window
/// there is focused first.
fn go(state: &mut ViewState, to: Spot) {
    let layout = state.chrome.panels.layout;
    let hidden = (to.area == Area::Sidebar && !layout.show_sidebar)
        || (to.area == Area::Details && !layout.show_details);
    if hidden {
        return;
    }
    let view = &mut state.content;
    if let Some(w) = to.window
        && view.windows.focused_window() != Some(w)
    {
        view.windows.focus(w);
    }
    let entering = to.area == Area::Sidebar && view.focus != Area::Sidebar;
    if matches!(to.area, Area::Console | Area::Prompt) {
        view.windows.promote_preview();
    }
    view.focus = settled(to.area, shows_prompt(view.active()));
    if entering {
        crate::sidebar::follow_shown(state);
    }
}

/// Run `action` on the content, where the keys are now. From a side panel
/// an action is on the selected row; from elsewhere, on what the focused
/// window shows.
pub(crate) fn act(state: &mut ViewState, action: Action) -> Vec<Effect> {
    if action == Action::WindowEdit {
        return super::switch_editing(state);
    }
    let area = state.content.focus;
    let on_list = matches!(area, Area::Sidebar | Area::Details);
    let shown = {
        let l = state.chrome.panels.layout;
        Shown {
            sidebar: l.show_sidebar,
            details: l.show_details,
        }
    };
    let here = spot_of(area, &state.content.windows);
    let prompts_of = |t: Option<&Tab>| home_area(t) == Area::Prompt;
    let view = &mut state.content;
    if matches!(
        action,
        Action::TabMerge(_) | Action::TabMergeLast | Action::WindowToTab | Action::WindowOnly
    ) {
        view.windows.promote_preview();
    }

    let edit = |view: &mut super::ContentView, f: &dyn Fn(&mut Content<Tab>)| {
        let before = view.windows.focused_window();
        f(&mut view.windows);
        if before != view.windows.focused_window() {
            view.focus = home_area(view.active());
        }
        Vec::new()
    };
    match action {
        Action::WindowLeft | Action::WindowDown | Action::WindowUp | Action::WindowRight => {
            let d = match action {
                Action::WindowLeft => Dir::Left,
                Action::WindowDown => Dir::Down,
                Action::WindowUp => Dir::Up,
                _ => Dir::Right,
            };
            // Each spot is found before `go` is told it, which changes the
            // content.
            let vertical = matches!(d, Dir::Up | Dir::Down);
            let to = moved(
                here,
                d,
                &view.windows,
                |tab| {
                    if vertical {
                        shows_prompt(tab)
                    } else {
                        prompts_of(tab)
                    }
                },
                shown,
            );
            go(state, to);
            Vec::new()
        }
        Action::WindowNext | Action::WindowPrev => {
            let to = cycled(
                here,
                action == Action::WindowNext,
                &view.windows,
                prompts_of,
                shown,
            );
            go(state, to);
            Vec::new()
        }
        Action::WindowTop | Action::WindowBottom => {
            let to = corner(
                action == Action::WindowTop,
                &view.windows,
                prompts_of,
                shown,
            );
            go(state, to);
            Vec::new()
        }
        Action::WindowBack => {
            if let Some(to) = view.came_from
                && !to.window.is_some_and(|w| view.windows.shows(w).is_none())
            {
                go(state, to);
            }
            Vec::new()
        }
        Action::WindowSplit | Action::WindowVsplit | Action::WindowNew => {
            let axis = if action == Action::WindowVsplit {
                Axis::Row
            } else {
                Axis::Column
            };
            let (environment, dir) = view.place.as_ref().map_or_else(
                || (state.hosts.environment.clone(), view.scratch.clone()),
                |p| (p.environment.clone(), p.worktree.clone()),
            );
            let draft = draft_at(view, environment, dir);
            view.windows.split(axis, draft);
            view.focus = Area::Prompt;
            Vec::new()
        }
        Action::WindowQuit => closing(view, Content::close_window),
        Action::WindowOnly => closing(view, Content::only),
        Action::TabClose => closing(view, Content::close_tab),
        Action::WindowMoveLeft => edit(view, &|c| c.move_to_edge(Dir::Left)),
        Action::WindowMoveDown => edit(view, &|c| c.move_to_edge(Dir::Down)),
        Action::WindowMoveUp => edit(view, &|c| c.move_to_edge(Dir::Up)),
        Action::WindowMoveRight => edit(view, &|c| c.move_to_edge(Dir::Right)),
        Action::WindowExchange => edit(view, &Content::exchange),
        Action::WindowRotate => edit(view, &Content::rotate),
        Action::WindowJump => crate::overlay::pane_hints::open(state),
        Action::WindowLayoutTall | Action::WindowLayoutFat | Action::WindowLayoutGrid => {
            use super::Preset;
            let preset = match action {
                Action::WindowLayoutTall => Preset::Tall,
                Action::WindowLayoutFat => Preset::Fat,
                _ => Preset::Grid,
            };
            let content = &mut state.content;
            if content
                .windows
                .current()
                .is_some_and(|tab| matches!(tab.root(), super::Node::Split(..)))
            {
                content.drag = None;
                content.moving = None;
                content.windows.arrange(preset);
            }
            Vec::new()
        }
        Action::WindowEqualize => edit(view, &Content::equalize),
        Action::WindowWider => edit(view, &|c| c.resize(Axis::Row, RESIZE_STEP)),
        Action::WindowNarrower => edit(view, &|c| c.resize(Axis::Row, -RESIZE_STEP)),
        Action::WindowTaller => edit(view, &|c| c.resize(Axis::Column, RESIZE_STEP)),
        Action::WindowShorter => edit(view, &|c| c.resize(Axis::Column, -RESIZE_STEP)),
        Action::WindowMaximizeWidth => edit(view, &|c| c.maximize(Axis::Row)),
        Action::WindowZoomToggle => edit(view, &Content::toggle_zoom),
        Action::WindowMaximizeHeight => edit(view, &|c| c.maximize(Axis::Column)),
        Action::WindowToTab => edit(view, &Content::to_new_tab),
        Action::TabMerge(n) => edit(view, &|c| c.merge_into_numbered_tab(n)),
        Action::TabMergeLast => edit(view, &Content::merge_into_last_tab),
        Action::TabGo(n) => edit(view, &|c| c.go_to_numbered_tab(n)),
        Action::TabLast => edit(view, &Content::go_to_last_tab),
        Action::TabRecent => crate::overlay::switcher::step(state, 1),
        Action::TabRecentPrev => crate::overlay::switcher::step(state, -1),
        Action::TabNextSame => edit(view, &|c| c.cycle_tab_of(1, Tab::kind)),
        Action::TabPrevSame => edit(view, &|c| c.cycle_tab_of(-1, Tab::kind)),
        Action::TabCloseFiles => closing(view, |c| c.close_showing(|t| t.kind() == TabKind::File)),
        Action::TabMovePrev => edit(view, &|c| c.shift_tab(-1)),
        Action::TabMoveNext => edit(view, &|c| c.shift_tab(1)),
        // The tabs of the area the keys are in: the details panel's sheets
        // there, the content's tabs elsewhere.
        Action::TabNext | Action::TabPrev => {
            let delta = if action == Action::TabNext { 1 } else { -1 };
            if area == Area::Details {
                return details::step_tab(&mut state.details, delta);
            }
            edit(view, &|c| c.cycle_tab(delta))
        }
        Action::CursorClose => {
            let Some(item) = tree::close_target(state) else {
                return Vec::new();
            };
            let things =
                nav::stands_for(&item, tree::terminals(state.hosts.work(item.environment())));
            if things.is_empty() {
                return Vec::new();
            }
            super::close_showing(&mut state.content, |t| things.contains(t), None);
            Vec::new()
        }
        Action::SessionNew
            if let Some(Item::GitHubItem(environment, root, listing, number)) =
                crate::sidebar::selected(state).filter(|_| on_list) =>
        {
            on_github(state, environment, &root, listing, number)
        }
        Action::SessionNew
            if let Some(
                Item::Project(environment, project)
                | Item::ProjectPart(environment, project, nav::ProjectPart::Tasks),
            ) = crate::sidebar::selected(state).filter(|_| on_list) =>
        {
            crate::form_drafts::open_task(state, environment, project, true);
            Vec::new()
        }
        Action::SessionNew
            if let Some(Item::ProjectPart(environment, project, nav::ProjectPart::Issues)) =
                crate::sidebar::selected(state).filter(|_| on_list) =>
        {
            crate::form_drafts::open_task(state, environment, project, false);
            Vec::new()
        }
        Action::SessionNew => match place_here(state, on_list) {
            Some(p) => draft(&mut state.content, p.environment, p.worktree, true),
            None => Vec::new(),
        },
        Action::SessionScratch => {
            let scratch = state.content.scratch.clone();
            draft(
                &mut state.content,
                state.hosts.environment.clone(),
                scratch,
                true,
            )
        }
        Action::BrowserOpen => {
            let environment = if on_list {
                crate::sidebar::selected(state).map(|item| item.environment().clone())
            } else {
                state.content.active().map(|tab| tab.environment().clone())
            }
            .unwrap_or_else(|| super::shown_environment(state));
            let worktree = browser_worktree(state, &environment, on_list);
            state
                .content
                .windows
                .open(Tab::browser(environment, worktree));
            state.content.focus = Area::Console;
            Vec::new()
        }
        Action::ShellVsplit | Action::ShellSplit => {
            let Some(id) = state.content.windows.focused_window() else {
                return Vec::new();
            };
            state.content.windows.promote_preview();
            let axis = if action == Action::ShellVsplit {
                Axis::Row
            } else {
                Axis::Column
            };
            let Some(place) = place_here(state, false).or_else(|| {
                let Tab::Viewer(env, file) = state.content.active()? else {
                    return None;
                };
                Some(Place::at(env, file.parent()?))
            }) else {
                return Vec::new();
            };
            vec![Effect::StartTerminal(TerminalAsk {
                place,
                runs: TerminalProgram::Shell,
                file: None,
                opening: Opening::Beside(id, axis),
                line: None,
                col: None,
                focus: true,
            })]
        }
        Action::ShellOpen | Action::NeovimOpen => {
            let runs = if action == Action::NeovimOpen {
                TerminalProgram::Neovim
            } else {
                TerminalProgram::Shell
            };
            match place_here(state, on_list) {
                Some(place) => vec![Effect::StartTerminal(TerminalAsk {
                    place,
                    runs,
                    file: None,
                    opening: if !on_list
                        && action == Action::ShellOpen
                        && matches!(state.content.active(), Some(Tab::Terminal(..)))
                    {
                        Opening::Tab
                    } else {
                        Opening::Existing
                    },
                    line: None,
                    col: None,
                    focus: true,
                })],
                None => Vec::new(),
            }
        }
        Action::SessionNext | Action::SessionPrev => {
            let environment = state.hosts.environment_of(state.content.active()).clone();
            let next = nav::next_session(
                tree::listed(state.hosts.work(&environment)),
                state.content.active(),
                state.content.place.as_ref(),
                action == Action::SessionNext,
            );
            match next {
                Some(id) => show_session(state, environment, id),
                None => Vec::new(),
            }
        }
        Action::PlaceNext | Action::PlacePrev | Action::PlaceLast => {
            switch_place(state, action);
            Vec::new()
        }
        Action::WorkspaceNext | Action::WorkspacePrev => {
            let environment = state.hosts.environment_of(state.content.active()).clone();
            let next = nav::next_workspace(
                tree::listed(state.hosts.work(&environment)),
                state.content.active(),
                state.content.place.as_ref(),
                state
                    .content
                    .last_shown
                    .get(&environment)
                    .unwrap_or(&Default::default()),
                action == Action::WorkspaceNext,
            );
            match next {
                Some(id) => show_session(state, environment, id),
                None => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

fn switch_place(state: &mut ViewState, action: Action) {
    use super::worktrees::TabGroup;
    let hosts = &state.hosts;
    let online = |env: &EnvironmentId| {
        hosts.get(env).is_some_and(|host| {
            host.work.is_some()
                && !host.failed()
                && !matches!(host.link, crate::host::Link::Refused { .. })
        })
    };
    let mut full = tree::TreeView::default();
    let sidebar = if state.tree.filter.is_empty() && !state.tree.organize.active_only {
        &state.tree
    } else {
        full.organize = state.tree.organize.clone();
        full.organize.active_only = false;
        tree::build(
            &mut full,
            hosts,
            &state.content.pages(),
            &state.content.homes_unlisted(hosts),
            None,
        );
        &full
    };
    let mut order = Vec::new();
    let mut headings = Vec::new();
    for row in sidebar.rows() {
        let group = match row {
            Item::Project(env, id) => TabGroup::Project(env.to_string(), id.clone()),
            Item::Workspace(env, root) if sidebar.depth(row) == 0 => {
                state.content.layouts.group(&Place::at(env, root))
            }
            _ => continue,
        };
        if online(row.environment()) && !order.contains(&group) {
            order.push(group);
            headings.push(row);
        }
    }
    let forward = (action != Action::PlaceLast).then_some(action == Action::PlaceNext);
    let view = &mut state.content;
    let Some(group) = view.layouts.destination(&order, forward, online) else {
        return;
    };
    let row = headings[order.iter().position(|g| g == &group).unwrap()].clone();
    view.layouts.go_to(&mut view.windows, &group);
    view.focus = home_area(view.active());
    view.place = match &row {
        Item::Project(env, id) => tree::listed_projects(hosts.work(env))
            .iter()
            .find(|p| &p.id == id)
            .map(|p| Place::at(env, &p.folder)),
        Item::Workspace(env, root) => Some(Place::at(env, root)),
        _ => None,
    };
    state.tree.selected = Some(row);
    view.layouts.selected = state.tree.named_project();
    if let Some(tab) = view.active() {
        tree::keep_cursor(&mut state.tree, tab.clone());
    }
    if state.sidebar.panel == crate::sidebar::Panel::Agents {
        crate::sidebar::follow_shown(state);
    }
}

/// A new session on the pull request or issue numbered `number` of the
/// repository at `root`, its first prompt naming it: an issue's in the
/// repository's checkout, a pull request's in a worktree made for it that
/// starts at its head.
fn on_github(
    state: &mut ViewState,
    environment: EnvironmentId,
    root: &Path,
    listing: Listing,
    number: u64,
) -> Vec<Effect> {
    let work = state.hosts.work(&environment);
    let Some(item) = tree::github(work, root).and_then(|r| r.item(listing, number)) else {
        return Vec::new();
    };
    let kind = match listing {
        Listing::Pulls => "Pull request",
        Listing::Issues => "Issue",
    };
    let prompt = format!("{kind} #{number}: {}\n{}\n", item.title, item.url);
    match listing {
        Listing::Pulls => vec![Effect::PullWorktree {
            environment,
            repository: root.to_path_buf(),
            number,
            prompt,
        }],
        Listing::Issues => {
            let row = Item::GitHubItem(environment.clone(), root.to_path_buf(), listing, number);
            match nav::place_of(tree::listed(work), &row) {
                Some(place) => draft_written(state, environment, place.worktree, prompt),
                None => Vec::new(),
            }
        }
    }
}

/// A new session's draft shown in `worktree` with `prompt` written in it,
/// the keys in the prompt.
pub(crate) fn draft_written(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    prompt: String,
) -> Vec<Effect> {
    let mut effects = draft(&mut state.content, environment, worktree, true);
    effects.push(Effect::PromptRestore {
        tab: state.content.active().cloned(),
        text: prompt,
        images: Vec::new(),
    });
    effects
}

pub(crate) fn open_pull_request_draft(
    state: &mut ViewState,
    environment: EnvironmentId,
    pull: tsumugi_model::github::PullKey,
    draft: tsumugi_protocol::PullRequestCommentsDraft,
) -> Vec<Effect> {
    let claim = tsumugi_protocol::PullRequestCommentsDraftClaim {
        pull,
        revision: draft.revision,
    };
    let content = &mut state.content;
    if let Some(tab) = content.drafts.claims.iter().find_map(|(tab, held)| {
        matches!(tab, Tab::Draft { environment: host, worktree, .. }
            if host == &environment && worktree == &draft.worktree && held == &claim)
        .then(|| tab.clone())
    }) {
        content.go_to_place(Place::at(&environment, draft.worktree));
        content.windows.open_in(tab, Opening::Existing);
        content.focus = Area::Prompt;
        return Vec::new();
    }
    let effects = draft_written(state, environment, draft.worktree, draft.text);
    if let Some(tab) = state.content.active().cloned() {
        state.content.drafts.claims.insert(tab, claim);
    }
    effects
}

/// Where something new starts: the selected row's worktree, from a side
/// panel, or else the one in the middle; nowhere from an environment's
/// heading.
fn place_here(state: &ViewState, on_list: bool) -> Option<Place> {
    if !on_list
        && let Some(Tab::Browser {
            environment,
            worktree,
            ..
        }) = state.content.active()
    {
        return Some(Place::at(environment, worktree.clone()));
    }
    let selected = crate::sidebar::selected(state);
    match selected.as_ref().filter(|_| on_list) {
        // Where to start in a project is picked among its repositories.
        Some(Item::Project(..)) => None,
        selected => selected
            .and_then(|c| nav::place_of(tree::listed(state.hosts.work(c.environment())), c))
            .or_else(|| state.content.place.clone()),
    }
}

/// Open the session `id` of `environment` wherever it runs, as opening its
/// row does, and select its row, but leave the keys where they are.
pub(crate) fn show_session(
    state: &mut ViewState,
    environment: EnvironmentId,
    id: String,
) -> Vec<Effect> {
    let work = state.hosts.work(&environment);
    let Some((p, _)) = nav::find(tree::listed(work), &id) else {
        return Vec::new();
    };
    let p = Place::at(&environment, p);
    let tab = Tab::Session(environment, id);
    let standing = tree::bot_row_of(&state.tree.keeper(), work, &tab);
    if let Some(row) = nav::row_of_with(
        state.tree.rows(),
        tree::listed(work),
        tab.environment(),
        Some(&tab),
        &p,
        standing,
    ) {
        state.tree.selected = Some(row);
    }
    if !state.content.find_live(&tab) {
        state.content.go_to_place(p);
    }
    state.content.windows.open(tab);
    Vec::new()
}

/// Edit the file at `path` of `environment`, one that need not be under any
/// worktree, in the Neovim already on it or in one started in its folder,
/// with the keys.
pub(crate) fn edit_file(
    state: &mut ViewState,
    environment: EnvironmentId,
    path: std::path::PathBuf,
) -> Vec<Effect> {
    let terminals = tree::terminals(state.hosts.work(&environment));
    let folder = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let place = Place::at(&environment, folder.clone());
    let item = Item::File {
        environment,
        worktree: folder.clone(),
        path: path.clone(),
        dir: false,
    };
    let open = nav::stands_for(&item, terminals)
        .into_iter()
        .find(|t| matches!(t, Tab::Terminal(_, _)));
    let content = &mut state.content;
    match open {
        Some(tab) => {
            content.go_to_place(place);
            content.windows.open(tab);
            content.focus = Area::Console;
            Vec::new()
        }
        None => vec![Effect::StartTerminal(TerminalAsk {
            place,
            runs: TerminalProgram::Neovim,
            file: Some(path),
            opening: super::Opening::Existing,
            line: None,
            col: None,
            focus: true,
        })],
    }
}

/// Open the file at `path` of `environment` as its row in the tree opens, in
/// the worktree it lies in or else its own folder, where a thing already
/// shown opens, with the keys; the tree's selection stays where it is.
pub(crate) fn open_file(
    state: &mut ViewState,
    environment: EnvironmentId,
    path: PathBuf,
    how: Opening,
) -> Vec<Effect> {
    open_project_file(state, environment, path, how, None, (None, None))
}

pub(crate) fn open_file_at(
    state: &mut ViewState,
    environment: EnvironmentId,
    path: PathBuf,
    line: Option<u32>,
    col: Option<u32>,
) -> Vec<Effect> {
    open_project_file(
        state,
        environment,
        path,
        Opening::Existing,
        None,
        (line, col),
    )
}

fn open_project_file(
    state: &mut ViewState,
    environment: EnvironmentId,
    path: PathBuf,
    how: Opening,
    project: Option<&str>,
    (line, col): (Option<u32>, Option<u32>),
) -> Vec<Effect> {
    let work = state.hosts.work(&environment);
    let listed = tree::listed(work);
    let worktree = tsumugi_model::innermost(listed.worktrees().map(|w| &w.worktree.path), &path)
        .cloned()
        .or_else(|| path.parent().map(|d| d.to_path_buf()))
        .unwrap_or_default();
    let item = Item::File {
        environment: environment.clone(),
        worktree: worktree.clone(),
        path,
        dir: false,
    };
    let local = state.hosts.is_local(&environment);
    let opens = match &item {
        // A memo, and a bot's soul and memory, are for writing in: Neovim,
        // not the Markdown viewer.
        Item::File { path, worktree, .. }
            if tsumugi_model::is_memo_path(path) || tsumugi_model::bot::is_bot_file(path) =>
        {
            nav::Opens::Edit(worktree.clone(), path.clone())
        }
        _ => nav::opens_with(
            &item,
            listed,
            tree::terminals(work),
            local,
            state.extra_viewers,
        ),
    };
    let content = &mut state.content;
    match opens {
        nav::Opens::Shows(thing, place) => {
            let place = place.unwrap_or_else(|| Place::at(&environment, worktree));
            if let Some(id) = project {
                content.layouts.go_to(
                    &mut content.windows,
                    &super::worktrees::TabGroup::Project(environment.to_string(), id.into()),
                );
                content.place = Some(place);
            } else {
                content.go_to_place(place);
            }
            content.windows.open_in(thing, how);
            content.focus = Area::Console;
            if let (Some(line), Some(window)) = (line, content.windows.focused_window()) {
                return vec![Effect::Viewer {
                    environment,
                    window,
                    action: crate::viewers::ViewerAction::Location(line, col),
                }];
            }
            Vec::new()
        }
        nav::Opens::Edit(worktree, file) => vec![Effect::StartTerminal(TerminalAsk {
            place: Place::at(&environment, worktree),
            runs: TerminalProgram::Neovim,
            file: Some(file),
            opening: how,
            line,
            col,
            focus: true,
        })],
        nav::Opens::Unavailable => vec![Effect::Notice(super::REMOTE_PREVIEW.into())],
        nav::Opens::Fold | nav::Opens::Draft(_) | nav::Opens::LocalIssue(..) => Vec::new(),
    }
}

pub(crate) fn project_at(state: &ViewState, place: &Place) -> Option<String> {
    match state.content.layouts.group(place) {
        super::worktrees::TabGroup::Project(_, id) => Some(id),
        _ => None,
    }
}

pub(crate) fn follow_group(state: &mut ViewState, item: &Item) {
    use super::worktrees::TabGroup;
    let work = state.hosts.work(item.environment());
    let layouts = &state.content.layouts;
    let group = match item.own() {
        Item::Project(env, id)
        | Item::ProjectPart(env, id, _)
        | Item::Resource(env, id, _)
        | Item::Bot(env, id, _) => TabGroup::Project(env.to_string(), id.clone()),
        Item::Task(env, id) => {
            let Some(task) = tree::listed_issues(work).iter().find(|task| task.id == *id) else {
                return;
            };
            match &task.project {
                Some(project) => TabGroup::Project(env.to_string(), project.clone()),
                None => layouts.group(&Place::at(env, &task.dir)),
            }
        }
        _ => {
            let Some(place) = nav::place_of(tree::listed(work), item) else {
                return;
            };
            layouts.group(&place)
        }
    };
    state
        .content
        .layouts
        .go_to(&mut state.content.windows, &group);
}

/// Show a cursor's session or terminal, or a file already open, leaving
/// the sidebar's keys and both of its cursors where they are.
pub(crate) fn preview_row(state: &mut ViewState, item: &Item) -> Vec<Effect> {
    let work = state.hosts.work(item.environment());
    let tabs = match item.own() {
        Item::Bot(environment, project, id) => vec![bot_tab(state, environment, project, id)],
        _ => nav::stands_for(item, tree::terminals(work)),
    };
    let tab = tabs
        .iter()
        .find(|tab| state.content.windows.shows_anywhere(tab))
        .or_else(|| {
            tabs.iter()
                .find(|tab| matches!(tab, Tab::Session(..) | Tab::Terminal(..)))
        });
    let Some(tab) = tab.cloned() else {
        follow_group(state, item);
        return Vec::new();
    };
    let place = tree::place_of_tab(tree::listed(work), tree::terminals(work), &tab);
    if !state.content.find_live(&tab)
        && let Some(place) = place
    {
        state.content.go_to_place(place);
    }
    state.content.windows.open_preview(tab.clone());
    tree::keep_cursor(&mut state.tree, tab);
    Vec::new()
}

/// Open the resource of `id` a project of `environment` keeps: a path as its
/// file opens, any address as the system opens it.
fn open_resource(
    project: &str,
    state: &mut ViewState,
    environment: &EnvironmentId,
    id: &str,
    how: Opening,
) -> Vec<Effect> {
    let Some(resource) = tree::listed_resources(state.hosts.work(environment))
        .iter()
        .find(|r| r.id == id)
        .cloned()
    else {
        return Vec::new();
    };
    match resource.reach() {
        tsumugi_model::Reach::Path => open_project_file(
            state,
            environment.clone(),
            PathBuf::from(resource.target),
            how,
            Some(project),
            (None, None),
        ),
        tsumugi_model::Reach::Address => vec![Effect::Open {
            environment: environment.clone(),
            target: resource.target,
        }],
    }
}

/// What shows the bot of `id` of the project of `project`: its Home Chat
/// while one runs, or else its start screen.
fn bot_tab(state: &ViewState, environment: &EnvironmentId, project: &str, id: &str) -> Tab {
    let work = state.hosts.work(environment);
    tree::listed_bot(work, project, id)
        .and_then(|bot| nav::home_chats(tree::listed(work), bot).into_iter().next())
        .map_or_else(
            || Tab::BotHome {
                environment: environment.clone(),
                project: project.to_owned(),
                bot: id.to_owned(),
            },
            |session| Tab::Session(environment.clone(), session),
        )
}

/// Open the Home Chat of the bot of `id` of the project of `project`: the
/// one running shows where `how` says, and otherwise the work host resumes
/// its last conversation or starts one, shown as it starts.
pub(crate) fn open_bot(
    state: &mut ViewState,
    environment: &EnvironmentId,
    project: &str,
    id: &str,
    how: Opening,
) -> Vec<Effect> {
    let work = state.hosts.work(environment);
    let running = tree::listed_bot(work, project, id)
        .and_then(|bot| nav::home_chats(tree::listed(work), bot).into_iter().next());
    match running {
        Some(session) => {
            let tab = Tab::Session(environment.clone(), session);
            let place = tree::place_of_tab(tree::listed(work), tree::terminals(work), &tab);
            let local = state.hosts.is_local(environment);
            let effects = super::show(&mut state.content, tab, place, Some(how), local);
            state.content.focus = home_area(state.content.active());
            effects
        }
        None => {
            let content = &mut state.content;
            let bot = Item::Bot(environment.clone(), project.to_owned(), id.to_owned());
            content.awaited = Some((bot, content.active().cloned(), content.focus));
            vec![Effect::ChangeProject {
                environment: environment.clone(),
                ask: tsumugi_protocol::Ask::OpenBotChat {
                    id: id.to_owned(),
                    fresh: false,
                    force: false,
                },
            }]
        }
    }
}

/// Open a row where `how` says, or as anything else opens a thing when it
/// says nothing. Only the keys that open rather than split fold a row, and on a
/// folded one they unfold it first. With `take_keys`, the keys go to what
/// opened: the prompt of a draft, or the console.
pub(crate) fn open_row(
    state: &mut ViewState,
    item: Item,
    how: Option<Opening>,
    take_keys: bool,
) -> Vec<Effect> {
    if let Item::Resource(environment, project, id) = &item {
        state.tree.selected = Some(item.clone());
        return open_resource(
            project,
            state,
            environment,
            id,
            how.unwrap_or(Opening::Existing),
        );
    }
    if let Item::Bot(environment, project, id) = &item {
        state.tree.selected = Some(item.clone());
        return open_bot(
            state,
            environment,
            project,
            id,
            how.unwrap_or(Opening::Existing),
        );
    }
    let work = state.hosts.work(item.environment());
    let terminals = tree::terminals(work);
    let view = &mut state.tree;
    view.selected = Some(item.clone());
    let in_place = matches!(how, None | Some(Opening::Existing));
    let unfolds = nav::unfolds(&item, &view.folds);
    if in_place && unfolds {
        view.folds.set(&item, true);
        return Vec::new();
    }
    let local = state.hosts.is_local(item.environment());
    let opens = nav::opens_with(
        &item,
        view.narrowed(item.environment()),
        terminals,
        local,
        state.extra_viewers,
    );
    let toggles = unfolds || matches!(opens, nav::Opens::Fold);
    let content = &mut state.content;
    let show = |content: &mut super::ContentView, thing: Tab| match how {
        Some(how) => content.windows.open_in(thing, how),
        None => content.windows.open(thing),
    };
    match opens {
        nav::Opens::LocalIssue(place, id) => {
            state.overlays.local_issues = Some(crate::overlay::LocalIssues {
                place,
                selected: Some(id),
                attached: Vec::new(),
                editing: None,
                edit_attached: Vec::new(),
                trail: Vec::new(),
            });
            return Vec::new();
        }
        nav::Opens::Fold if in_place => view.folds.toggle(&item),
        nav::Opens::Fold => {}
        nav::Opens::Shows(thing, p) => {
            if !(in_place && content.find_live(&thing))
                && let Some(p) = p
            {
                content.go_to_place(p);
            }
            show(content, thing);
        }
        // Returned at once: the Neovim takes the keys once it has started, and
        // until then they would go to whatever tab is active.
        nav::Opens::Edit(worktree, file) => {
            return vec![Effect::StartTerminal(TerminalAsk {
                place: Place::at(item.environment(), worktree),
                runs: TerminalProgram::Neovim,
                file: Some(file),
                opening: how.unwrap_or(Opening::Existing),
                line: None,
                col: None,
                focus: take_keys,
            })];
        }
        nav::Opens::Draft(worktree) => {
            let draft = draft_at(content, item.environment().clone(), worktree.clone());
            content.go_to_place(Place::at(item.environment(), worktree));
            show(content, draft);
        }
        nav::Opens::Unavailable => {
            return vec![Effect::Notice(super::REMOTE_PREVIEW.into())];
        }
    }
    if take_keys && !toggles {
        match content.active() {
            Some(Tab::Draft { .. }) => {
                content.focus = Area::Prompt;
            }
            Some(tab) => content.focus = home_area(Some(tab)),
            None => {}
        }
    }
    Vec::new()
}

/// A row clicked: one with rows under it folds or unfolds, a worktree's too,
/// which a key opens once it is unfolded, for a click has no other way to
/// fold it; any other row opens in place and takes the keys.
pub(crate) fn click_row(state: &mut ViewState, item: Item) -> Vec<Effect> {
    let folds = match &item {
        Item::Bot(environment, project, id) => {
            let work = state.hosts.work(environment);
            tree::listed_bot(work, project, id)
                .is_some_and(|bot| !nav::chats_under_bot(tree::listed(work), bot).is_empty())
        }
        _ => nav::holds(&item),
    };
    if !state.content.windows.is_empty() || state.content.layouts.each().next().is_some() {
        follow_group(state, &item);
    }
    if !folds {
        return open_row(state, item, Some(Opening::Existing), true);
    }
    let view = &mut state.tree;
    view.folds.toggle(&item);
    view.selected = Some(item);
    Vec::new()
}

/// The window `id` clicked, which takes the focus.
pub(crate) fn focus_window(state: &mut ViewState, id: super::WindowId) -> Vec<Effect> {
    if state.content.windows.focused_window() == Some(id) {
        state.content.windows.promote_preview();
        if state.console.direct || state.console.reading {
            return Vec::new();
        }
    } else {
        state.content.windows.focus(id);
    }
    state.content.focus = home_area(state.content.active());
    Vec::new()
}

/// The tab at `at`, counted from 0, shown.
pub(crate) fn show_tab(state: &mut ViewState, at: usize) -> Vec<Effect> {
    state.content.windows.go_to_tab(at);
    state.content.focus = home_area(state.content.active());
    Vec::new()
}

/// A window showing `tab` focused, as a menu opened on its tab asks.
pub(crate) fn reveal(state: &mut ViewState, tab: &Tab) -> Vec<Effect> {
    state.content.windows.reveal(tab);
    Vec::new()
}
