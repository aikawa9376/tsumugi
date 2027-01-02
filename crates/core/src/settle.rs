//! What must hold across slices after every message: each rule brings one
//! slice in line with the others, and runs in the order listed.

use tsumugi_model::EnvironmentId;
use tsumugi_model::config::UsageSettings;
use tsumugi_model::usage::ShownLimits;
use tsumugi_protocol::{HostPath, Request, Sight};

use crate::content::Tab;
use crate::effect::Effect;
use crate::state::ViewState;
use crate::{chrome, config, console, content, details, overlay, picker, prompt, tree};

type Rule = fn(&mut ViewState, &mut Vec<Effect>);

const RULES: &[Rule] = &[
    config_taken,
    chrome_zoom,
    content_listed,
    content_homes,
    content_place,
    content_last_shown,
    content_drafts,
    overlay::pane_hints::settle,
    content_kept,
    content_panels,
    content_focus,
    content_spot,
    prompt_shown,
    console_area,
    console_dialog,
    console_listed,
    console_live,
    console_freed,
    prompt_recalled,
    prompt_composed,
    prompt_images,
    prompt_offered,
    prompt_commands,
    tree_failing,
    tree_rows,
    tree_kept,
    tree_switched,
    sidebar_rows,
    tree_attention,
    board_synced,
    tree_filter_left,
    overlay_rename,
    overlay_naming,
    details_shown,
    details_told,
    details_usage,
    details_about,
    details_refreshed,
    details_gone,
    details_tabs,
    picker_offered,
    picker_kept,
    picker_listed,
    content_conversation_tails,
    |state, _| content::clear_focused(state),
    |state, effects| effects.extend(content::broadcast::settle(state)),
    watched,
];

fn sidebar_rows(state: &mut ViewState, _: &mut Vec<Effect>) {
    state.sidebar.rebuild(&state.hosts);
}

/// The configuration the host read is the one the window works by.
fn config_taken(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(config::take_in(state));
    state
        .content
        .diff_views
        .set_aligned_default(state.config.settings.diff_aligned);
}

/// The window is drawn at the zoom the settings name.
fn chrome_zoom(state: &mut ViewState, effects: &mut Vec<Effect>) {
    let zoom = state.config.settings.zoom;
    effects.extend(chrome::follow_setting(&mut state.chrome, zoom));
}

/// What a new listing means for the windows: they follow their sessions,
/// give up those that ended, and bring back the tab kept from the last run.
fn content_listed(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(content::listed(state));
}

/// A directory browser pages hang under that is listed no longer is looked
/// for, to close them once it is gone.
fn content_homes(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(content::follow_homes(state));
}

/// The worktree in the middle follows what the focused window shows.
fn content_place(state: &mut ViewState, _: &mut Vec<Effect>) {
    let work = state
        .hosts
        .work(state.hosts.environment_of(state.content.active()));
    content::follow_place(&mut state.content, work);
}

/// The session shown is its workspace's last shown.
fn content_last_shown(state: &mut ViewState, _: &mut Vec<Effect>) {
    let work = state
        .hosts
        .work(state.hosts.environment_of(state.content.active()));
    content::remember_shown(&mut state.content, work);
}

/// A draft no window shows is given up.
fn content_drafts(state: &mut ViewState, _: &mut Vec<Effect>) {
    content::forget_drafts(&mut state.content);
}

/// The content is kept for the next run.
fn content_kept(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(content::keep_content(&mut state.content));
}

/// Hiding the panel that has the keys gives them to the console.
fn content_panels(state: &mut ViewState, _: &mut Vec<Effect>) {
    content::follow_panels(&mut state.content, &state.chrome.panels.layout);
}

/// A shell shown takes the keys from a prompt that goes away with it.
fn content_focus(state: &mut ViewState, _: &mut Vec<Effect>) {
    content::settle_focus(&mut state.content);
}

/// Where the keys were is remembered as they move; coming into the prompt
/// from elsewhere stops reading the console and asks the session there for
/// what was typed into it.
fn content_spot(state: &mut ViewState, effects: &mut Vec<Effect>) {
    if content::follow_spot(&mut state.content) {
        effects.extend(console::prompt_entered(state));
    }
}

/// The prompt shows what is written for what the focused window shows.
fn prompt_shown(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(prompt::follow_shown(state));
}

/// Keys meant for one area do not carry over to another.
fn console_area(state: &mut ViewState, _: &mut Vec<Effect>) {
    console::keep_to_area(state);
}

/// The session shown has a dialog of its agent's own open as the host saw.
fn console_dialog(state: &mut ViewState, _: &mut Vec<Effect>) {
    console::follow_dialog(state);
}

/// A list of the sessions drops the inputs kept for those no longer listed.
fn console_listed(state: &mut ViewState, _: &mut Vec<Effect>) {
    console::keep_listed(state);
}

/// Another tab shown is shown live.
fn console_live(state: &mut ViewState, _: &mut Vec<Effect>) {
    console::live_when_shown(state);
}

/// What was typed into a session while every key went to it is asked for
/// once the keys stop going there.
fn console_freed(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(console::ask_when_freed(state));
}

/// The history the host read for a step through the prompts sent puts the
/// prompt it steps to in the prompt.
fn prompt_recalled(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(prompt::recalled(state));
}

/// A prompt the host composed goes where it was written for, or is put back.
fn prompt_composed(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(prompt::send::composed(state));
}

/// Images attached or taken away leave none selected.
fn prompt_images(state: &mut ViewState, _: &mut Vec<Effect>) {
    prompt::keep_selection(&mut state.prompt);
}

/// The prompt's Neovim is offered after `@` what the window lists now.
fn prompt_offered(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(prompt::offer(state));
}

/// The prompt's Neovim is offered after `/` the commands the host read for
/// what is shown.
fn prompt_commands(state: &mut ViewState, effects: &mut Vec<Effect>) {
    effects.extend(prompt::offer_commands(state));
}

/// The status line says why the sessions cannot be listed, while they
/// cannot.
fn tree_failing(state: &mut ViewState, effects: &mut Vec<Effect>) {
    let work = state.hosts.own().work.as_ref();
    effects.extend(tree::tell_failing(
        &mut state.tree,
        &mut state.chrome.status,
        work,
    ));
}

/// The tree's rows are built from what the host listed.
fn tree_rows(state: &mut ViewState, _: &mut Vec<Effect>) {
    let pages = state.content.pages();
    let unlisted = state.content.homes_unlisted(&state.hosts);
    tree::build(
        &mut state.tree,
        &state.hosts,
        &pages,
        &unlisted,
        state.content.active(),
    );
    if tree::unfold_new_pages(&mut state.tree, &state.hosts, &pages, &unlisted) {
        tree::build(
            &mut state.tree,
            &state.hosts,
            &pages,
            &unlisted,
            state.content.active(),
        );
    }
    tree::go_into(&mut state.tree);
    tree::land(&mut state.tree);
}

/// A selected row that leaves the rows gives way to another.
fn tree_kept(state: &mut ViewState, _: &mut Vec<Effect>) {
    let showing = state.content.showing();
    let work = state
        .hosts
        .work(state.hosts.environment_of(showing.tab.as_ref()));
    tree::keep_selection(&mut state.tree, &showing, work);
}

/// The selection follows the focused window to what it now shows.
fn tree_switched(state: &mut ViewState, _: &mut Vec<Effect>) {
    let showing = state.content.showing();
    let work = state
        .hosts
        .work(state.hosts.environment_of(showing.tab.as_ref()));
    tree::follow_switch(
        &mut state.tree,
        &showing,
        work,
        state.content.focus == crate::content::Area::Sidebar,
    );
}

/// Update unread marks and the order in which session states changed.
fn tree_attention(state: &mut ViewState, _: &mut Vec<Effect>) {
    let shown = state.content.active().cloned();
    state.tree.completions.retain_hosts(&state.hosts);
    for (environment, host) in state.hosts.each() {
        // A restarting host can send a snapshot before it has listed sessions.
        let Some(work) = host.work.as_ref().filter(|work| work.tree.listed.is_some()) else {
            continue;
        };
        tree::see_completions(
            &mut state.tree,
            environment,
            shown.as_ref(),
            state.chrome.focused,
            Some(work),
        );
        state.tree.changes.see(environment, work.tree.tree());
    }
}

/// The board takes in the states the hosts list, and its cursor stays with
/// its card.
fn board_synced(state: &mut ViewState, _: &mut Vec<Effect>) {
    let (hosts, completions) = (&state.hosts, &state.tree.completions);
    state.board.sync(hosts, completions);
}

/// Leaving the sidebar, or opening a menu, stops typing into the filter.
fn tree_filter_left(state: &mut ViewState, effects: &mut Vec<Effect>) {
    let left =
        state.content.focus != crate::content::Area::Sidebar || state.overlays.menu.is_some();
    effects.extend(tree::leave_filter(&mut state.tree, left));
}

/// A name being typed goes when its row or its tab is no longer shown.
fn overlay_rename(state: &mut ViewState, _: &mut Vec<Effect>) {
    overlay::keep_rename(state);
}

/// A new entry being named goes when its directory is no longer shown.
fn overlay_naming(state: &mut ViewState, _: &mut Vec<Effect>) {
    overlay::keep_naming(state);
}

/// Details keeps following the sidebar when it takes focus from there.
fn details_shown(state: &mut ViewState, _: &mut Vec<Effect>) {
    use content::Area;
    // The cursor is passing rows: the panel waits for the one it rests on.
    if state.sidebar.due.is_some() {
        return;
    }
    match state.content.focus {
        Area::Sidebar => state.details.sidebar_tab = Some(state.content.active().cloned()),
        Area::Details
            if state.details.sidebar_tab.as_ref().map(Option::as_ref)
                == Some(state.content.active()) => {}
        _ => state.details.sidebar_tab = None,
    }
    let (showing, nothing_of) = details_showing(state);
    let menu_target = state
        .overlays
        .menu
        .as_ref()
        .filter(|m| m.target.in_details())
        .map(|_| {
            (
                state.details.shown.environment.clone(),
                state.details.shown.worktree.clone(),
            )
        });
    let bot = if state.details.sidebar_tab.is_some()
        && showing.tab.is_none()
        && let Some(row) = crate::sidebar::selected(state)
        && let tree::nav::Item::Bot(_, project, id) = row.own()
    {
        Some((project.clone(), id.clone()))
    } else {
        None
    };
    let project = showing.place.as_ref().and_then(|place| {
        tree::listed_projects(state.hosts.work(&place.environment))
            .iter()
            .find(|p| p.folder == place.worktree)
    });
    let id = project.map(|p| p.id.clone());
    state.details.shown.resource_context = showing.place.as_ref().and_then(|place| {
        let work = state.hosts.work(&place.environment)?;
        let id = state.tree.named_project()?;
        let root = &work.tree.tree().workspace_of(&place.worktree)?.root;
        let mut matches = work
            .tree
            .projects
            .iter()
            .filter(|p| p.includes_workspace(root));
        matches.next()?;
        matches.next()?;
        work.tree
            .projects
            .iter()
            .find(|p| p.id == id && p.includes_workspace(root) && !p.folder.as_os_str().is_empty())
            .map(|p| p.folder.clone())
    });
    details::retarget(&mut state.details, |shown| {
        shown.project = id;
        shown.bot = bot;
    });
    details::follow(&mut state.details, &showing);
    if let Some(environment) = nothing_of
        && state.details.shown.environment != environment
    {
        state.details.shown.environment = environment;
    }
    if let Some((environment, path)) = menu_target
        && (environment != state.details.shown.environment || path != state.details.shown.worktree)
    {
        state.overlays.menu = None;
    }
}

/// What the details panel is to read by, and, when it is nothing, the
/// environment of the row that has nothing to tell.
fn details_showing(state: &ViewState) -> (content::Showing, Option<EnvironmentId>) {
    use crate::tree::nav::{self, Item};

    let shown = state.content.showing();
    if state.details.sidebar_tab.is_none() {
        return (shown, None);
    }
    let Some(row) = crate::sidebar::selected(state) else {
        return (shown, None);
    };
    let own = row.own();
    let work = state.hosts.work(own.environment());
    if let Item::Bot(environment, project, id) = own
        && let Some(bot) = tree::listed_bot(work, project, id)
    {
        let chat = work.and_then(|w| nav::sole_home_chat(w.tree.tree(), bot));
        return (
            content::Showing {
                tab: chat.map(|id| Tab::Session(environment.clone(), id)),
                place: Some(tree::Place::at(environment, bot.home.clone())),
            },
            None,
        );
    }
    // What the cursor shows in a window, the window already tells.
    let tabs = nav::stands_for(own, tree::terminals(work));
    let leaves = |tab: &Tab| shown.tab.as_ref() == Some(tab);
    if tabs.iter().any(leaves)
        || matches!(
            own,
            Item::Session(..) | Item::Waiting(..) | Item::Terminal(..) | Item::GitHubItem(..)
        )
    {
        return (shown, None);
    }
    let worktree = match own {
        Item::Project(_, id) | Item::ProjectPart(_, id, _) | Item::Resource(_, id, _) => {
            tree::listed_projects(work)
                .iter()
                .find(|p| p.id == *id && !p.folder.as_os_str().is_empty())
                .map(|p| &p.folder)
        }
        Item::Workspace(_, path)
        | Item::Worktree(_, path)
        | Item::Across(_, path, _)
        | Item::Heading(_, path, _)
        | Item::Browser(_, path, _)
        | Item::GitHub(_, path, _)
        | Item::File { worktree: path, .. }
        | Item::LocalIssue(_, path, _) => Some(path),
        // A task is worked in a folder the work host keeps for it, which its
        // leader's conversations were kept in.
        Item::Task(_, id) => tree::listed_issues(work)
            .iter()
            .find(|issue| issue.id == *id)
            .map(|issue| &issue.dir),
        _ => None,
    };
    match worktree {
        Some(path) => (
            content::Showing {
                tab: None,
                place: Some(crate::tree::Place::at(own.environment(), path.clone())),
            },
            None,
        ),
        None => (content::Showing::default(), Some(own.environment().clone())),
    }
}

/// The details panel is open with its side panel and reads by the settings.
fn details_told(state: &mut ViewState, _: &mut Vec<Effect>) {
    let open = state.chrome.panels.layout.show_details;
    let settings = &state.config.settings;
    details::follow_settings(&mut state.details, open, &settings.details, &settings.panel);
    if state.sidebar.due.is_none() {
        let selected = crate::sidebar::selected(state);
        details::follow_selected(&mut state.details, selected.as_ref());
    }
}

/// The details panel shows the account usage of the agent the focused
/// window's prompt goes to, while that agent has usage limits.
fn details_usage(state: &mut ViewState, _: &mut Vec<Effect>) {
    let environment = &state.details.shown.environment;
    let tab = state
        .content
        .active()
        .filter(|t| t.environment() == environment)
        .cloned();
    let agent = content::agent_of(state, tab.as_ref());
    let account = tsumugi_protocol::Account {
        agent,
        home: content::home_of(state, tab.as_ref()),
    };
    let work = state.hosts.work(environment);
    let settings = state.hosts.settings(environment, &state.config.settings);
    let profile_id = content::profile_of(state, tab.as_ref());
    let usage_limits = settings
        .find_profile(&profile_id)
        .filter(|p| p.agent() == agent && p.home == account.home)
        .map_or(ShownLimits::ALL, |p| p.usage_limits);
    let facts = work.and_then(|w| w.agents.of(agent));
    details::follow_usage(
        &mut state.details,
        tab.as_ref(),
        account,
        facts,
        usage_limits,
    );
}

/// The overview's About tells of the session shown as the settings name its
/// profile, and of the workspace and worktree it works in.
fn details_about(state: &mut ViewState, _: &mut Vec<Effect>) {
    let d = &state.details;
    let work = state.hosts.whole(&d.shown.environment);
    let about = details::shown_session(d, work.map(|w| w.work()))
        .map(|s| {
            let stats = details::stats(d, work).unwrap_or_default();
            let worktree = d.shown.worktree.as_deref();
            let workspace = worktree
                .and_then(|w| tree::listed(work.map(|w| w.work())).workspace_of(w))
                .map(|w| w.root.as_path());
            let settings = state
                .hosts
                .settings(&d.shown.environment, &state.config.settings);
            let tasks = tree::listed_issues(work.map(|w| w.work()));
            let task = worktree.and_then(|w| {
                tasks
                    .iter()
                    .find(|t| !t.dir.as_os_str().is_empty() && w.starts_with(&t.dir))
            });
            if d.shown.layout.session.as_ref().is_some_and(|surface| {
                !surface
                    .placed()
                    .any(|p| p.component == details::Component::Session)
            }) {
                let mut facts = details::about_facts(s, &stats, settings, workspace, worktree);
                if let Some(task) = task {
                    facts.push(details::Fact::plain("Task", task.title.clone()));
                }
                return facts;
            }
            let local = d.shown.environment == state.hosts.environment;
            let machine = (!local).then(|| state.hosts.name(&d.shown.environment));
            let place = details::shown_place(
                d,
                work,
                machine,
                local.then_some(state.picker.home.as_path()),
            );
            let facts = details::place_facts(
                s,
                &place,
                workspace,
                worktree,
                task.map(|t| t.title.as_str()),
            );
            details::session_details(s, &stats, settings, facts, tsumugi_model::time::now_ms())
        })
        .unwrap_or_default();
    if state.details.shown.about != about {
        state.details.shown.about = about;
    }
}

/// What the host read again for the spot the details panel shows moves its
/// selection along, or steps back from a row opened that is gone.
fn details_refreshed(state: &mut ViewState, _: &mut Vec<Effect>) {
    let work = state.hosts.whole(&state.details.shown.environment);
    details::refresh(&mut state.details, work);
}

/// A subagent or process opened that the overview no longer lists is gone
/// back from.
fn details_gone(state: &mut ViewState, _: &mut Vec<Effect>) {
    let work = state
        .hosts
        .work(&state.details.shown.environment)
        .map(|w| &w.details);
    details::forget_gone(&mut state.details, work);
}

fn details_tabs(state: &mut ViewState, _: &mut Vec<Effect>) {
    let work = state
        .hosts
        .get(&state.details.shown.environment)
        .and_then(|host| host.versioned_work());
    details::settle_tabs(&mut state.details, work);
}

/// What the host offered the picker is taken into its list and its tree.
fn picker_offered(state: &mut ViewState, _: &mut Vec<Effect>) {
    picker::take_offers(&mut state.picker, &state.hosts);
}

/// The picker's cursor stays on its row while the rows move under it.
fn picker_kept(state: &mut ViewState, _: &mut Vec<Effect>) {
    picker::keep_cursor(state);
}

/// A directory opened in the picker's tree before it was listed is moved
/// into once it is.
fn picker_listed(state: &mut ViewState, _: &mut Vec<Effect>) {
    picker::take_listed(&mut state.picker, &state.hosts);
}

fn content_conversation_tails(state: &mut ViewState, _: &mut Vec<Effect>) {
    if state.content.conversation_tails.is_empty() {
        return;
    }
    let visible = state
        .content
        .windows
        .current()
        .map(|tab| tab.visible_windows())
        .unwrap_or_default();
    state
        .content
        .conversation_tails
        .retain(|tab, (conversation, _)| {
            let Tab::Session(environment, id) = tab else {
                return false;
            };
            visible.iter().any(|w| &w.shows == tab)
                && state
                    .hosts
                    .session(environment, id)
                    .is_some_and(|(_, s)| s.session_id == *conversation)
        });
}

/// Ask each host once when what the window needs from it changes.
fn watched(state: &mut ViewState, effects: &mut Vec<Effect>) {
    let environments: Vec<_> = state.hosts.each().map(|(e, _)| e.clone()).collect();
    let sights: Vec<_> = environments
        .iter()
        .map(|environment| sight(state, environment))
        .collect();
    let mut sights = environments
        .into_iter()
        .zip(sights)
        .collect::<std::collections::HashMap<_, _>>();
    for (environment, host) in state.hosts.each_mut() {
        let Some(sight) = sights.remove(environment) else {
            continue;
        };
        if host.watched == sight {
            continue;
        }
        host.watched = sight.clone();
        effects.push(Effect::Host {
            environment: environment.clone(),
            request: Request::Watch(Box::new(sight)),
        });
    }
}

/// What the window shows that the host of `environment` keeps read.
pub(crate) fn sight(state: &ViewState, environment: &EnvironmentId) -> Sight {
    let shown = content::shown_environment(state) == *environment;
    let described = state.details.shown.environment == *environment;
    let mut shown_part = if described {
        details::sight(&state.details)
    } else {
        // The foot of the details tells the machine of the environment the
        // tree is at, which its host samples while the details are read.
        let at = state
            .tree
            .environment_at(&content::shown_environment(state))
            == *environment;
        Sight {
            details: at && state.details.shown.open,
            ..Sight::default()
        }
    };
    if shown {
        shown_part.commands = prompt::commands_sight(state);
    }
    for tab in state.content.windows.in_sight() {
        if let Tab::Diff {
            environment: e,
            worktree,
            spot,
        } = tab
            && e == environment
        {
            use tsumugi_model::repository::Spot;
            // A tab on a change, or on a file of it, shows the stream of
            // every file of the change beside the list of them, and offers
            // the changes of the branch, which its comparison names.
            let structural = state.content.diff_views.of(e, worktree).uses_structural();
            let reads = match spot.as_ref() {
                // Difftastic's view of the file opened is read on request.
                Spot::Diff(rev, change) | Spot::Lines(rev, change) if structural => vec![
                    Spot::Diff(rev.clone(), change.clone()),
                    Spot::Files(rev.clone()),
                    Spot::Branch,
                ],
                Spot::Files(rev) | Spot::Diff(rev, _) | Spot::Lines(rev, _) => vec![
                    Spot::Stream(rev.clone()),
                    Spot::Files(rev.clone()),
                    Spot::Branch,
                ],
                other => vec![other.clone()],
            };
            // The files shown whole are read whole beside the stream.
            let mut reads = reads;
            if let Spot::Files(rev) | Spot::Diff(rev, _) | Spot::Lines(rev, _) = spot.as_ref() {
                let files = state
                    .hosts
                    .work(e)
                    .and_then(|w| w.details.repository(worktree, &Spot::Files(rev.clone())))
                    .and_then(|r| match &r.listing {
                        Ok(tsumugi_model::repository::Listing::Files(files)) => Some(&files[..]),
                        _ => None,
                    })
                    .unwrap_or_default();
                for path in state.content.diff_views.unfolded(e, worktree) {
                    if let Some(change) = files.iter().find(|f| f.path == path) {
                        reads.push(Spot::Whole(rev.clone(), change.clone()));
                    }
                }
            }
            for spot in reads {
                let read = tsumugi_protocol::RepositorySight {
                    worktree: worktree.clone(),
                    spot,
                };
                if !shown_part.repositories.contains(&read) {
                    shown_part.repositories.push(read);
                }
            }
        }
    }
    let mut sight = Sight {
        carries: true,
        agents: described && details::lists_profiles(&state.details),
        task_usage: state
            .overlays
            .local_issues
            .as_ref()
            .filter(|sheet| &sheet.place.environment == environment)
            .and_then(|sheet| sheet.selected.clone()),
        // Asking for the agent's own suggestion can also start a configured
        // generator. The footer must not start a model or assume remote settings.
        suggestions: match state.content.active() {
            Some(Tab::Session(e, id))
                if e == environment
                    && state.hosts.is_local(e)
                    && state.content.focus == content::Area::Prompt
                    && state.prompt.mode.0 == "insert"
                    && state.config.settings.suggestions.enabled
                    && state.config.settings.suggestions.generator.is_none() =>
            {
                [id.clone()].into()
            }
            _ => Default::default(),
        },
        // A session in a console still shows the card of what it asks.
        questions: state
            .content
            .windows
            .in_sight()
            .into_iter()
            .filter(|tab| !state.content.conversation(tab))
            .filter_map(|tab| match tab {
                Tab::Session(e, id) if e == environment => Some(id.clone()),
                _ => None,
            })
            .collect(),
        conversations: state
            .content
            .windows
            .in_sight()
            .into_iter()
            .filter(|tab| state.content.conversation(tab))
            .filter_map(|tab| match tab {
                Tab::Session(e, id) if e == environment => Some(id.clone()),
                _ => None,
            })
            // The cards of a board that is shown say what was last said.
            .chain(
                state
                    .content
                    .windows
                    .in_sight()
                    .iter()
                    .any(|tab| matches!(tab, Tab::Board(_)))
                    .then(|| board_sessions(state, environment))
                    .into_iter()
                    .flatten(),
            )
            .collect(),
        // A window that shows no meter says so, rather than leave the host
        // to sample what its own settings name.
        system: shown_part
            .details
            .then(|| details::meters(&state.details).unwrap_or(UsageSettings::NONE)),
        tree: {
            let mut tree = tree::sight(&state.tree, environment);
            if described
                && state.details.shown.open
                && details::shows(&state.details, details::Component::BotFiles)
                && let Some(w) = state.hosts.work(environment)
                && let Some(bot) = state.details.shown.bot(w)
            {
                let skills = bot.skills();
                tree.listed.insert(skills.clone());
                tree.listed.extend(
                    w.tree
                        .entries
                        .get(&skills)
                        .into_iter()
                        .flatten()
                        .filter(|f| f.dir)
                        .map(|f| f.path.clone()),
                );
            }
            if described
                && state.details.shown.open
                && details::shows(&state.details, details::Component::ProjectRepositories)
                && let Some(project) = state
                    .hosts
                    .work(environment)
                    .and_then(|w| state.details.shown.project(w))
            {
                tree.marked
                    .extend(project.repositories.iter().map(|m| m.path.clone()));
            }
            if described
                && let Some(root) =
                    details::pulls_wanted(&state.details, state.hosts.work(environment))
            {
                tree.github
                    .insert((root, tsumugi_model::github::Listing::Pulls));
            }
            tree
        },
        linked_pulls: linked_pulls(state, environment),
        // The list of conversations being picked from wins over History,
        // which reads again once the list closes.
        past: state
            .picker
            .past_sight(environment)
            .or(shown_part.past.take()),
        pick: state.picker.sight_in(environment),
        place: content::prompt_place(state)
            .filter(|p| p.environment == *environment)
            .map(|p| HostPath::local(&p.worktree)),
        // A Neovim a window hides behind its document's viewer is shown all
        // the same, so the host does not ask it to quit.
        terminals: state
            .content
            .shown_in_layouts()
            .into_iter()
            .filter_map(|tab| match tab {
                Tab::Terminal(e, id) if e == environment => Some(*id),
                _ => None,
            })
            .chain(content::hidden_terminals(
                &state.content,
                environment,
                tree::terminals(state.hosts.work(environment)),
            ))
            .collect(),
        ..shown_part
    };
    sight.tails = sight
        .conversations
        .iter()
        .map(|id| (id.clone(), content::CONVERSATION_TAIL))
        .collect();
    for (tab, (_, messages)) in &state.content.conversation_tails {
        if let Tab::Session(e, id) = tab
            && e == environment
            && let Some(tail) = sight.tails.get_mut(id)
        {
            *tail = *messages;
        }
    }
    sight
}

fn linked_pulls(
    state: &ViewState,
    environment: &EnvironmentId,
) -> tsumugi_protocol::LinkedPullSight {
    if !crate::pull_change::supports_handoff(&state.hosts, environment) {
        return Default::default();
    }
    let work = state.hosts.work(environment);
    let mut sight = tsumugi_protocol::LinkedPullSight::default();
    if state.chrome.panels.layout.show_sidebar && state.sidebar.panel == crate::sidebar::Panel::Tree
    {
        sight.pulls.extend(
            state
                .tree
                .rows()
                .iter()
                .filter(|row| row.environment() == environment)
                .flat_map(|row| tree::row_pulls(work, row))
                .map(|link| link.key.clone()),
        );
    }
    if let Some(sheet) = &state.overlays.local_issues
        && &sheet.place.environment == environment
    {
        sight.pulls.extend(
            tree::listed_issues(work)
                .iter()
                .filter(|issue| sheet.shows(issue))
                .flat_map(|issue| tree::issue_pulls(work, &issue.id))
                .map(|link| link.key.clone()),
        );
    }
    sight
}

/// `state` with every rule applied once, and what the rules ask done.
pub fn settle(state: &mut ViewState) -> Vec<Effect> {
    let mut effects = Vec::new();
    for rule in RULES {
        rule(state, &mut effects);
    }
    effects
}

/// The sessions the host of an environment lists, which the cards of a board are of.
fn board_sessions(state: &ViewState, environment: &EnvironmentId) -> Vec<String> {
    tree::listed(state.hosts.work(environment))
        .sessions()
        .map(|(_, s)| s.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use tsumugi_model::Agent;
    use tsumugi_model::testing::session;
    use tsumugi_model::usage::ShownLimits;
    use tsumugi_protocol::{AgentFacts, AgentsWork};

    use crate::config::testing::configured;
    use crate::content::Tab;
    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use crate::testing::{here, listed, snapshot};
    use crate::tree::Place;

    #[test]
    fn a_host_without_its_first_listing_preserves_unread_marks_and_change_order() {
        use crate::testing::listing;
        let sessions = || listing([session("a").cwd("/r")]);
        let run = Scenario::new()
            .event(sessions())
            .send(Msg::SessionMarkUnread {
                environment: here(),
                id: "a".into(),
            })
            .event(snapshot())
            .event(sessions());
        assert_eq!(run.state().tree.completions.unread_count(), 1);
        assert_eq!(run.state().tree.changes.last(&here(), "a"), 0);
        let gone = run.event(snapshot().listed(listed()));
        assert_eq!(gone.state().tree.completions.unread_count(), 0);
    }

    #[test]
    fn about_follows_the_profile_name_on_the_sessions_machine() {
        use crate::config::testing::settings_file;
        use crate::testing::{listing, show, there};
        let config = |name: &str| {
            format!(
                "profile = \"work\"\n[[profiles]]\nid = \"work\"\nagent = \"claude\"\nname = \"{name}\""
            )
        };
        let run = Scenario::new()
            .event(configured(&config("Local")))
            .send(Msg::EnvironmentOpened {
                environment: there(),
                name: "There".into(),
            })
            .event_from(
                there(),
                listing([session("a")
                    .cwd("/r")
                    .agent(Agent::Claude)
                    .profile("work", None)
                    .profile_name("Original")])
                .with(|w| w.config.settings = Some(settings_file(&config("Remote")))),
            )
            .send(show(Tab::Session(there(), "a".into())))
            .send(Msg::Focus(crate::content::Area::Console));
        let named = |run: &Scenario, name: &str| {
            run.state()
                .details
                .shown
                .about
                .iter()
                .any(|fact| fact.label == "Agent setup" && fact.value.contains(name))
        };
        assert!(named(&run, "Remote"));
        let run = run.tell_from(
            there(),
            tsumugi_protocol::ConfigChange::Settings {
                file: settings_file(&config("Renamed")),
            },
        );
        assert!(named(&run, "Renamed"));
    }

    #[test]
    fn about_names_the_task_on_the_sessions_own_machine() {
        use crate::testing::{listing, open_issue, show, there};

        let run = Scenario::new()
            .event(snapshot().with(|w| w.tree.local_issues = vec![open_issue("local", "/task")]))
            .send(Msg::EnvironmentOpened {
                environment: there(),
                name: "There".into(),
            })
            .event_from(
                there(),
                listing([session("a").cwd("/task")])
                    .with(|w| w.tree.local_issues = vec![open_issue("remote", "/task")]),
            )
            .send(show(Tab::Session(there(), "a".into())))
            .send(Msg::Focus(crate::content::Area::Console));
        let about = &run.state().details.shown.about;
        let task = about.iter().find(|fact| fact.label == "Task");
        assert_eq!(task.map(|fact| fact.value.as_str()), Some("remote"));
    }

    #[test]
    fn bot_details_follow_the_home_chat() {
        use crate::{details::Subject, tree::nav::Item};
        for running in [false, true] {
            let bot = "/projects/p/bots/reviewer";
            let mut listing = listed().found(bot, None);
            if running {
                listing = listing.session(session("chat").cwd(bot));
            }
            let run = Scenario::new()
                .event(
                    snapshot()
                        .with(|w| {
                            w.tree.projects = vec![
                                tsumugi_model::testing::project("p", "Shop")
                                    .bot("b", "Reviewer", bot)
                                    .build(),
                            ]
                        })
                        .listed(listing.build()),
                )
                .send(Msg::TreeSelect(Some(Item::Bot(
                    here(),
                    "p".into(),
                    "b".into(),
                ))));
            let shown = &run.state().details.shown;
            assert_eq!(
                shown.subject(),
                if running {
                    Subject::Session
                } else {
                    Subject::Bot
                }
            );
            assert_eq!(shown.worktree.as_deref(), Some(std::path::Path::new(bot)));
            assert_eq!(shown.session.as_deref(), running.then_some("chat"));
        }
    }
    #[test]
    fn sidebar_details_keep_the_subject_of_each_row() {
        use crate::{
            details::Subject,
            tree::nav::{Heading, Item, ProjectPart},
        };
        fn task() -> tsumugi_model::LocalIssue {
            tsumugi_model::LocalIssue {
                times: Default::default(),
                hidden: false,
                number: 42,
                members: Vec::new(),
                id: "t1".into(),
                dir: "/tasks/t1".into(),
                title: "Members".into(),
                body: String::new(),
                state: tsumugi_model::LocalIssueState::Running,
                record: None,
                session: None,
                error: None,
                schedule: None,
                attempts: Vec::new(),
                project: Some("p1".into()),
                priority: Default::default(),
                after: Vec::new(),
                bot: None,
                requester: None,
            }
        }
        let project = tsumugi_model::testing::project("p", "Shop")
            .folder("/projects/p")
            .build();
        for (item, expected) in [
            (
                Item::ProjectPart(here(), "p".into(), ProjectPart::Tasks),
                Subject::Project,
            ),
            (
                Item::Resource(here(), "p".into(), "r".into()),
                Subject::Project,
            ),
            (Item::Task(here(), "t1".into()), Subject::LocalIssue),
            (Item::Workspace(here(), "/other".into()), Subject::Session),
            (
                Item::Heading(here(), "/other".into(), Heading::Files),
                Subject::Session,
            ),
            (
                Item::Across(here(), "/other".into(), Heading::Files),
                Subject::Session,
            ),
            (
                Item::File {
                    environment: here(),
                    worktree: "/other".into(),
                    path: "/other/a".into(),
                    dir: false,
                },
                Subject::Session,
            ),
            (
                Item::LocalIssue(here(), "/other".into(), "t1".into()),
                Subject::LocalIssue,
            ),
            (
                Item::GitHubItem(
                    here(),
                    "/other".into(),
                    tsumugi_model::github::Listing::Issues,
                    1,
                ),
                Subject::Github,
            ),
            (Item::Session(here(), "a".into()), Subject::Session),
            (Item::Waiting(here(), "a".into()), Subject::Session),
            (Item::Terminal(here(), 7), Subject::Session),
        ] {
            let run = Scenario::new()
                .event(
                    snapshot()
                        .with(|w| {
                            w.tree.projects = vec![project.clone()];
                            w.tree.local_issues = vec![task()];
                        })
                        .listed(
                            listed()
                                .session(session("a").cwd("/other"))
                                .terminal(tsumugi_model::testing::shell(7, "/other")),
                        ),
                )
                .send(Msg::ShowSession(here(), "a".into()))
                .send(Msg::Focus(crate::content::Area::Sidebar))
                .send(Msg::TreeSelect(Some(item.clone())));
            assert_eq!(run.state().details.shown.subject(), expected, "{item:?}");
        }
    }
    #[test]
    fn details_keep_the_sidebar_selection_until_content_takes_focus() {
        use crate::{content::Area, details::Subject, tree::nav::Item};
        let bot = "/projects/p/bots/reviewer";
        for (row, subject) in [
            (Item::Project(here(), "p".into()), Subject::Project),
            (Item::Bot(here(), "p".into(), "b".into()), Subject::Bot),
        ] {
            let run = Scenario::new()
                .event(
                    snapshot()
                        .with(|w| {
                            w.tree.projects = vec![
                                tsumugi_model::testing::project("p", "Shop")
                                    .folder("/projects/p")
                                    .bot("b", "Reviewer", bot)
                                    .build(),
                            ]
                        })
                        .listed(listed().found(bot, None).session(session("a").cwd("/r"))),
                )
                .send(Msg::ShowSession(here(), "a".into()))
                .send(Msg::Focus(Area::Sidebar))
                .send(Msg::TreeSelect(Some(row)));
            assert_eq!(run.state().details.shown.subject(), subject);
            let run = run.send(Msg::Focus(Area::Details)).send(Msg::DetailsTab(0));
            assert_eq!(run.state().details.shown.subject(), subject);
            let run = run.send(Msg::Focus(Area::Console));
            assert_eq!(run.state().details.shown.subject(), Subject::Session);
            let run = run.send(Msg::Focus(Area::Details));
            assert_eq!(run.state().details.shown.subject(), Subject::Session);
        }
    }

    #[test]
    fn repository_rows_have_an_overview_without_sessions() {
        use crate::{details, testing::worktree, tree::nav::Item};
        for item in [
            Item::Workspace(here(), "/r".into()),
            Item::Worktree(here(), "/r".into()),
        ] {
            let run = Scenario::new()
                .event(
                    snapshot().listed(
                        listed()
                            .kept("/r")
                            .found("/r", Some(worktree("/r", "/r", "main"))),
                    ),
                )
                .send(Msg::TreeSelect(Some(item)));
            let state = run.state();
            let d = &state.details;
            assert!(d.shown.session.is_none());
            let surface = d.shown.surface();
            assert_eq!(
                surface
                    .tabs
                    .iter()
                    .map(|t| t.title.as_str())
                    .collect::<Vec<_>>(),
                ["Overview", "Code", "Status"]
            );
            let facts = details::worktree_facts(d, state.hosts.own_work(), None);
            for pair in [("Repository", "r"), ("Folder", "/r"), ("Branch", "main")] {
                assert!(
                    facts.iter().any(|f| (f.label, f.value.as_str()) == pair),
                    "{facts:?}"
                );
            }
            assert!(details::shows(d, details::Component::Change));
        }
    }

    #[test]
    fn a_project_s_own_rows_show_the_project_and_its_repositories_their_checkout() {
        use crate::{
            details::{self, Subject},
            testing::worktree,
            tree::nav::{Item, ProjectPart},
        };
        use std::path::Path;
        let project = |id: &str| {
            tsumugi_model::testing::project(id, "Shop")
                .repo("/r")
                .folder(format!("/projects/{id}"))
                .build()
        };
        let shown = |projects: &[tsumugi_model::project::Project], item: &Item| {
            Scenario::new()
                .event(
                    snapshot()
                        .with(|w| w.tree.projects = projects.to_vec())
                        .listed(
                            listed()
                                .session(session("a").cwd("/r"))
                                .found("/r", Some(worktree("/r", "/r", "main"))),
                        ),
                )
                .send(Msg::TreeSelect(Some(item.clone())))
        };
        let (one, two) = (vec![project("p")], vec![project("p"), project("q")]);
        for item in [
            Item::Project(here(), "p".into()),
            Item::ProjectPart(here(), "p".into(), ProjectPart::Repositories),
        ] {
            let run = shown(&one, &item);
            let subject = run.state().details.shown.subject();
            assert_eq!(subject, Subject::Project, "{item:?}");
        }
        let repository = Item::Workspace(here(), "/r".into());
        let again = Item::InProject("q".into(), Box::new(repository.clone()));
        for (projects, item, resources_of) in [
            (&one, repository.clone(), None),
            (&one, Item::Worktree(here(), "/r".into()), None),
            (&two, again, Some("/projects/q")),
        ] {
            let run = shown(projects, &item);
            let state = run.state();
            let d = &state.details;
            assert_eq!(d.shown.subject(), Subject::Session, "{item:?}");
            assert!(d.shown.session.is_none(), "{item:?}");
            assert_eq!(d.shown.worktree.as_deref(), Some(Path::new("/r")));
            assert_eq!(
                d.shown.resource_context.as_deref(),
                resources_of.map(Path::new),
                "{item:?}"
            );
            let facts = details::worktree_facts(d, state.hosts.own_work(), None);
            for pair in [("Repository", "r"), ("Folder", "/r"), ("Branch", "main")] {
                assert!(
                    facts.iter().any(|f| (f.label, f.value.as_str()) == pair),
                    "{item:?} {facts:?}"
                );
            }
        }
    }

    #[test]
    fn session_and_draft_tabs_follow_the_shown_usage_limits_of_their_profile() {
        let settings = r#"
profile = "claude-no-models"

[[profiles]]
id = "claude-no-models"
name = "Claude No Models"
agent = "claude"

[profiles.usage_limits]
models = false

[[profiles]]
id = "claude-no-session"
name = "Claude No Session"
agent = "claude"
home = "/Users/me/work"

[profiles.usage_limits]
session = false
"#;
        let agents = AgentsWork {
            agents: vec![AgentFacts {
                agent: Agent::Claude,
                program: "claude".into(),
                usage_url: None,
                usage_limits: true,
            }],
        };
        let work_session = session("s1")
            .cwd("/w")
            .profile("claude-no-session", Some("/Users/me/work"));
        let run = Scenario::new()
            .event(configured(settings))
            .event(
                snapshot()
                    .listed(listed().outside_git().session(work_session))
                    .with(|w| w.agents = agents),
            )
            .send(Msg::Show {
                thing: Tab::Session(here(), "s1".into()),
                place: Some(Place::at(&here(), "/w")),
                how: None,
            });
        assert_eq!(
            run.state().details.shown.usage_limits,
            ShownLimits {
                session: false,
                week: true,
                models: true,
            }
        );

        let draft = Tab::draft(here(), "/w");
        let run = run.send(Msg::Show {
            thing: draft,
            place: Some(Place::at(&here(), "/w")),
            how: None,
        });
        assert_eq!(
            run.state().details.shown.usage_limits,
            ShownLimits {
                session: true,
                week: true,
                models: false,
            }
        );
    }
}
