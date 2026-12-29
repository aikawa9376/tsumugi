//! Each component of the details panel, drawn where the tab or the foot
//! places it.

use std::path::PathBuf;

use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_model::{Agent, Process, Session};

use super::changes::Worktree;
use super::log::LogRows;
use super::overview::{ChangeLine, GroupedRows, LinkMenu, SessionHead, selected_row};
use super::timeline::TimelineRows;
use super::usage::{AgentUsage, HostProcesses, MachineUsage};
use crate::bridge::AppCtx;
use crate::components::{Button, CopyValue, Fact, Facts, LinkButton, ListRow, Section};
use crate::connection::{
    EnvironmentAgents, EnvironmentButton, EnvironmentCard, EnvironmentPress, EnvironmentWaiting,
};
use crate::details::{
    Component, Entry, Listing, Part, branch_pull, machine_gauges, shown_session, usage,
    working_copy,
};
use crate::icons::{Icon, IconView};
use crate::shell::overlays::menu_opener;
use tsumugi_core::overlay::context_menu::Target;
use tsumugi_core::tree::nav::Item;

/// The lines of a run of `runs`: the machine's meters or the agent's gauges
/// drawn together, or else the one line, its components beside each other.
#[component]
pub(super) fn RunView(
    run: Vec<Vec<Part>>,
    worktree: Option<PathBuf>,
    kind: Worktree,
    live_input_ms: Option<u64>,
    agent: Agent,
    now_ms: u64,
    on_kill: EventHandler<(Session, Process)>,
    on_menu: EventHandler<LinkMenu>,
) -> Element {
    let app = use_context::<AppCtx>();
    let all = |f: fn(Component) -> bool| run.iter().flatten().all(|p| f(p.placed.component));
    if all(|c| c.meter().is_some()) {
        let lines = run
            .iter()
            .map(|line| {
                line.iter()
                    .filter_map(|p| p.placed.component.meter())
                    .flat_map(|meter| machine_gauges(&app, &app.shown_environment(), &meter))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        return rsx! { MachineUsage { lines } };
    }
    if all(|c| c.gauge().is_some()) {
        let details = app.details.read().clone();
        let hosts = app.hosts.read();
        let readings = app.readings.read();
        let work = hosts.joined(&app.shown_environment(), &readings);
        let gauges = usage(&details, work, now_ms);
        let lines = run
            .iter()
            .map(|line| {
                line.iter()
                    .filter_map(|p| p.placed.component.gauge())
                    .flat_map(|k| gauges.iter().filter(move |g| g.kind == k).cloned())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        return rsx! { AgentUsage { lines } };
    }
    rsx! {
        for line in run {
            if line.len() == 1 {
                PartView {
                    key: "{line[0].place}-{line[0].placed.component.name()}",
                    part: line[0].clone(),
                    worktree: worktree.clone(),
                    kind,
                    live_input_ms,
                    agent,
                    now_ms,
                    on_kill,
                    on_menu,
                }
            } else {
                // Only a line of several is wrapped, so the panel's rules on
                // what follows what still hold between lines of one.
                div {
                    key: "{line[0].place}-{line[0].placed.component.name()}",
                    class: "details-line beside",
                    style: "--beside:{line.len()}",
                    for part in line.iter().cloned() {
                        PartView {
                            key: "{part.place}-{part.placed.component.name()}",
                            part,
                            worktree: worktree.clone(),
                            kind,
                            live_input_ms,
                            agent,
                            now_ms,
                            on_kill,
                            on_menu,
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn PartView(
    part: Part,
    /// The worktree the details describe, while a window shows something.
    worktree: Option<PathBuf>,
    kind: Worktree,
    live_input_ms: Option<u64>,
    agent: Agent,
    now_ms: u64,
    on_kill: EventHandler<(Session, Process)>,
    on_menu: EventHandler<LinkMenu>,
) -> Element {
    let app = use_context::<AppCtx>();
    let selected = selected_row(&app);
    let base = part.at;
    let rows = part.rows.clone();
    // The environment a row of the tree is of, or else the one shown.
    let selected_item = app.details.read().shown.selected.clone();
    let environment = match &selected_item {
        Some(Item::Project(e, _) | Item::GitHubItem(e, ..)) => e.clone(),
        _ => app.shown_environment(),
    };
    match part.placed.component {
        Component::Bot => rsx! { BotHead {} },
        Component::Project => rsx! {ProjectHead{}},
        Component::Session => rsx! { SessionHead { live_input_ms, now_ms } },
        Component::Readiness => rsx! { super::readiness::ReadinessView {} },
        Component::Change => rsx! { ChangeLine {} },
        Component::Timeline => {
            let has_session = {
                let details = app.details.read();
                let hosts = app.hosts.read();
                shown_session(&details, hosts.work(&app.shown_environment())).is_some()
            };
            let rows: Vec<(usize, Entry)> = rows
                .into_iter()
                .enumerate()
                .map(|(i, e)| (base + i, e))
                .collect();
            rsx! {
                if !rows.is_empty() {
                    TimelineRows { rows, selected, now_ms }
                } else if has_session {
                    div { class: "details-block timeline-empty",
                        "No timeline yet. A session's agent records the plan and progress of its work here as it goes."
                    }
                }
            }
        }
        Component::TurnSnapshots => {
            let details = app.details.read();
            let hosts = app.hosts.read();
            let readings = app.readings.read();
            let work = hosts.joined(&environment, &readings);
            let Some((session, read)) =
                shown_session(&details, work.map(|w| w.work())).and_then(|session| {
                    let read = work?
                        .details
                        .sessions
                        .get(&session.id)?
                        .turn_snapshots
                        .as_ref()?;
                    (worktree.as_ref() == Some(&read.worktree)).then_some((session, read))
                })
            else {
                return rsx! {};
            };
            let key = format!("{}-{}", session.id, read.worktree.display());
            rsx! {
                super::turn_snapshots::SnapshotList {
                    key: "{key}",
                    session: session.clone(),
                    read: read.clone(),
                    environment,
                    now_ms,
                    selected: selected == Some(base),
                    on_open: move |_| app.dispatch(Msg::DetailsClick(base)),
                }
            }
        }
        Component::Changes => {
            rsx! { Changed { rows, said: part.said.clone(), base, selected, worktree, kind } }
        }
        Component::Log => {
            let commits = rows
                .iter()
                .filter_map(|e| match e {
                    Entry::Commit(c) => Some(c.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let first = base
                + rows
                    .iter()
                    .position(|e| matches!(e, Entry::Commit(_)))
                    .unwrap_or(0);
            let heading = rows
                .first()
                .filter(|e| matches!(e, Entry::Heading { .. }))
                .cloned();
            rsx! {
                if let Some(heading) = heading {
                    GroupedRows { rows: vec![heading], said: part.said.clone(), base, paths_from: PathBuf::new(), now_ms, on_kill, on_menu }
                }
                match (kind, commits.is_empty()) {
                    (Worktree::None, _) => rsx! { ListRow { kind: "dim", "Open a worktree to see it here" } },
                    // The changes beside it say so already.
                    (Worktree::OutsideGit, _) if tsumugi_core::details::shows(&app.details.read(), Component::Changes) => rsx! {},
                    (Worktree::OutsideGit, _) => rsx! { ListRow { kind: "dim", "Not a Git repository" } },
                    (_, true) => rsx! {},
                    (_, false) => rsx! {
                        div { class: "list-rows details-git",
                            LogRows { commits, selected: selected.and_then(|s| s.checked_sub(first)), base: Some(first) }
                        }
                    },
                }
            }
        }
        // A meter or a gauge on a line with other components is drawn on
        // its own there, as its run would draw it.
        c if c.meter().is_some() => {
            let meter = c
                .meter()
                .unwrap_or(tsumugi_model::config::UsageSettings::NONE);
            let lines = vec![machine_gauges(&app, &app.shown_environment(), &meter)];
            rsx! { MachineUsage { lines } }
        }
        c if c.gauge().is_some() => {
            let details = app.details.read().clone();
            let hosts = app.hosts.read();
            let readings = app.readings.read();
            let work = hosts.joined(&app.shown_environment(), &readings);
            let kind = c.gauge();
            let lines = vec![
                usage(&details, work, now_ms)
                    .into_iter()
                    .filter(|g| Some(g.kind) == kind)
                    .collect::<Vec<_>>(),
            ];
            rsx! { AgentUsage { lines } }
        }
        Component::HostProcesses => {
            let environment = app.details.read().shown.environment.clone();
            rsx! { HostProcesses { environment } }
        }
        Component::Environment => rsx! { EnvironmentCard { environment } },
        Component::EnvironmentRetry => {
            rsx! { EnvironmentButton { press: EnvironmentPress::Retry, placed: part.placed.clone(), environment } }
        }
        Component::EnvironmentPair => {
            rsx! { EnvironmentButton { press: EnvironmentPress::Pair, placed: part.placed.clone(), environment } }
        }
        Component::EnvironmentSettings => {
            rsx! { EnvironmentButton { press: EnvironmentPress::Settings, placed: part.placed.clone(), environment } }
        }
        Component::EnvironmentWaiting => rsx! { EnvironmentWaiting { environment } },
        Component::Profiles => {
            let Some(Entry::Heading { count, folded, .. }) = rows.first().cloned() else {
                return rsx! {};
            };
            rsx! {
                GroupedRows { rows, said: Some(format!("Profiles · {count} {}", if count == 1 { "agent" } else { "agents" })), base, paths_from: PathBuf::new(), now_ms, on_kill, on_menu }
                if !folded {
                    EnvironmentAgents { environment }
                }
            }
        }
        Component::Section => {
            let title = part.placed.title.clone().unwrap_or_default();
            rsx! { div { class: "details-section", span { class: "details-label", "{title}" } } }
        }
        c @ (Component::Github
        | Component::GithubShow
        | Component::GithubOpen
        | Component::GithubStart
        | Component::GithubConversation
        | Component::GithubFiles
        | Component::GithubChecks) => {
            use super::github::{
                GitHubButton, GitHubCard, GitHubChecks, GitHubConversation, GitHubFiles, Press,
            };
            use tsumugi_model::github::Listing as L;
            // The pull request or issue selected in the tree, or else the
            // pull request of the branch shown; placed among others, a branch
            // with none says nothing rather than that it has none.
            let target = match selected_item {
                Some(Item::GitHubItem(environment, root, listing, number)) => {
                    Some((environment, root, listing, number))
                }
                _ => {
                    let details = app.details.read();
                    let hosts = app.hosts.read();
                    branch_pull(&details, hosts.work(&environment))
                        .map(|(root, number)| (environment.clone(), root, L::Pulls, number))
                }
            };
            let Some((environment, root, listing, number)) = target else {
                return rsx! {};
            };
            match c {
                Component::GithubShow => {
                    rsx! { GitHubButton { press: Press::Show, placed: part.placed.clone(), environment, root, listing, number } }
                }
                Component::GithubOpen => {
                    rsx! { GitHubButton { press: Press::Open, placed: part.placed.clone(), environment, root, listing, number } }
                }
                Component::GithubStart => {
                    rsx! { GitHubButton { press: Press::Start, placed: part.placed.clone(), environment, root, listing, number } }
                }
                Component::GithubConversation => {
                    rsx! { GitHubConversation { environment, root, listing, number } }
                }
                Component::GithubFiles => {
                    rsx! { GitHubFiles { environment, root, listing, number } }
                }
                Component::GithubChecks => {
                    rsx! { GitHubChecks { environment, root, listing, number } }
                }
                _ => rsx! { GitHubCard { environment, root, listing, number } },
            }
        }
        _ => {
            let paths_from = worktree
                .clone()
                .or_else(|| {
                    let details = app.details.read();
                    let hosts = app.hosts.read();
                    shown_session(&details, hosts.work(&app.shown_environment()))
                        .map(|s| s.cwd.clone())
                })
                .unwrap_or_default();
            rsx! { GroupedRows { rows, said: part.said.clone(), base, paths_from, now_ms, on_kill, on_menu } }
        }
    }
}

/// The current change's description and the files it changes.
#[component]
fn Changed(
    rows: Vec<Entry>,
    said: Option<String>,
    base: usize,
    selected: Option<usize>,
    worktree: Option<PathBuf>,
    kind: Worktree,
) -> Element {
    let app = use_context::<AppCtx>();
    let view = {
        let details = app.details.read();
        let hosts = app.hosts.read();
        let readings = app.readings.read();
        working_copy(&details, hosts.joined(&app.shown_environment(), &readings))
            .filter(|v| worktree.as_ref() == Some(&v.worktree))
    };
    let revision = view.as_ref().and_then(|v| v.revision.clone());
    let listing = view.map(|v| v.listing);
    // Drawn among the rows when they are listed, so it can sit under the
    // branch; above whatever is said in their place otherwise.
    let among_rows = kind == Worktree::Repository
        && matches!(&listing, Some(l) if !matches!(l, Listing::Error(_)));
    rsx! {
        div { class: "list-rows details-git",
            if !among_rows {
                if let Some(revision) = &revision {
                    Description { revision: revision.clone() }
                }
            }
            match (kind, listing) {
                (Worktree::None, _) => rsx! { ListRow { kind: "dim", "Open a worktree to see it here" } },
                (Worktree::OutsideGit, _) => rsx! { ListRow { kind: "dim", "Not a Git repository" } },
                (_, None) => rsx! { ListRow { kind: "dim", "Reading…" } },
                (_, Some(Listing::Error(e))) => rsx! { div { class: "git-error", "{e}" } },
                (_, Some(listing)) => {
                    let nothing = matches!(&listing, Listing::Files(files) if files.is_empty())
                        .then(|| nothing_changed_at(&rows));
                    let count = rows.len();
                    let described = described_at(&rows);
                    rsx! {
                    for (i , entry) in rows.into_iter().enumerate() {
                        if i == described {
                            if let Some(revision) = &revision {
                                Description { key: "description-{base}", revision: revision.clone() }
                            }
                        }
                        if nothing == Some(i) {
                            ListRow { key: "nothing-changed-{base}", kind: "dim", "No changes" }
                        }
                        {
                            let at = base + i;
                            match entry {
                                Entry::Changed(f) => rsx! {
                                    ListRow { key: "{f.path}",
                                        kind: "mono",
                                        selected: selected == Some(at),
                                        onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
                                        oncontextmenu: menu_opener(app, Target::Change { at }),
                                        super::changes::FileStatus { status: f.status.clone(), conflicted: f.is_conflicted() }
                                        span { class: "list-row-name", "{f.shown()}" }
                                    }
                                },
                                Entry::Compared(c) => rsx! {
                                    ListRow { key: "{c.change.path}-branch",
                                        kind: "mono",
                                        selected: selected == Some(at),
                                        onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
                                        oncontextmenu: menu_opener(app, Target::Change { at }),
                                        super::changes::FileStatus { status: c.change.status.clone(), conflicted: false }
                                        span { class: "list-row-name", "{c.change.shown()}" }
                                    }
                                },
                                Entry::Branch(card) => rsx! {
                                    ListRow { key: "branch-{at}",
                                        kind: "dim",
                                        selected: selected == Some(at),
                                        onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
                                        span { class: "list-row-name", title: "{card.head}",
                                            "{card.head}"
                                            if let Some(base) = &card.base { " → {base}" }
                                        }
                                        if card.note.is_none() {
                                            span { class: "details-link-tag", "↑{card.ahead} ↓{card.behind}" }
                                            span { class: "details-link-tag", "+{card.added} −{card.removed}" }
                                        }
                                    }
                                    if let Some(note) = &card.note {
                                        div { class: "git-error", "{note}" }
                                    }
                                },
                                Entry::Operation(card) => rsx! {
                                    div { class: "git-error operation-card", key: "operation-{at}",
                                        span { class: "list-row-name",
                                            {format!("{} in progress", card.operation.name())}
                                            if card.conflicts > 0 {
                                                {format!(" · {} in conflict", card.conflicts)}
                                            }
                                        }
                                        div { class: "review-actions",
                                            button { onclick: move |_| app.dispatch(Msg::DetailsKey(tsumugi_core::details::Key::Resume)), "Continue" }
                                            button { onclick: move |_| app.dispatch(Msg::DetailsKey(tsumugi_core::details::Key::Abort)), "Abort" }
                                            if card.conflicts > 0 {
                                                button { onclick: move |_| app.dispatch(Msg::DetailsKey(tsumugi_core::details::Key::Resolve)), "Resolve with agent" }
                                            }
                                        }
                                    }
                                },
                                Entry::Heading { group, folded, count } => rsx! {
                                    ListRow { key: "heading-{at}",
                                        kind: "details-link-heading",
                                        selected: selected == Some(at),
                                        onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
                                        crate::icons::IconView { icon: if folded { crate::icons::Icon::ChevronRight } else { crate::icons::Icon::ChevronDown }, size: 12 }
                                        span { class: "list-row-name details-summary",
                                            if group == tsumugi_core::details::Group::Branch {
                                                {format!("{} · {count} changed", group.title())}
                                            } else {
                                                {said.clone().unwrap_or_else(|| format!("{count} changed"))}
                                            }
                                        }
                                    }
                                },
                                Entry::More { hidden, .. } => rsx! {
                                    ListRow { key: "more-{at}",
                                        kind: "details-link details-more",
                                        selected: selected == Some(at),
                                        onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
                                        crate::icons::IconView { icon: crate::icons::Icon::Dots, size: 13 }
                                        span { class: "list-row-name", "Show all" }
                                        span { class: "details-link-tag", "{hidden} more" }
                                    }
                                },
                                _ => rsx! {},
                            }
                        }
                    }
                    if described == count {
                        if let Some(revision) = &revision {
                            Description { key: "description-{base}", revision: revision.clone() }
                        }
                    }
                    if nothing == Some(count) {
                        ListRow { key: "nothing-changed-{base}", kind: "dim", "No changes" }
                    }
                    }
                }
            }
        }
    }
}

/// The current change's description, folded to its first line; the rest
/// shows once it is unfolded.
#[component]
fn Description(revision: tsumugi_model::repository::Revision) -> Element {
    let mut unfolded = use_signal(|| false);
    let (first, rest) = summed_up(&revision.description);
    let rest = rest.map(str::to_owned);
    rsx! {
        div { class: "revision-description",
            div { class: "revision-heading",
                span { class: "details-label", "Description" }
                span { class: "commit-hash", title: "{revision.id}", "{revision.short}" }
            }
            if revision.description.is_empty() {
                div { class: "commit-none", "(no description)" }
            } else if let Some(rest) = rest {
                div { class: "revision-summary folds",
                    title: if unfolded() { "Fold the description" } else { "Show the whole description" },
                    onclick: move |_| unfolded.toggle(),
                    crate::icons::IconView { icon: if unfolded() { crate::icons::Icon::ChevronDown } else { crate::icons::Icon::ChevronRight }, size: 12 }
                    span { "{first}" }
                }
                if unfolded() {
                    pre { "{rest}" }
                }
            } else {
                div { class: "revision-summary", span { "{first}" } }
            }
        }
    }
}

/// A description's first line, and what follows it past the blank lines,
/// when anything does.
fn summed_up(description: &str) -> (&str, Option<&str>) {
    let (first, rest) = description.split_once('\n').unwrap_or((description, ""));
    let rest = rest.trim();
    (first, (!rest.is_empty()).then_some(rest))
}

/// Where Changes draws the description: under how the branch stands, which
/// matters most, and above all else.
fn described_at(rows: &[Entry]) -> usize {
    rows.iter()
        .take_while(|e| matches!(e, Entry::Branch(_)))
        .count()
}

/// Where Changes says the working copy has nothing changed: after how the
/// branch stands and what Git has not finished, and before what the branch
/// committed, which stays listed when nothing is left uncommitted.
fn nothing_changed_at(rows: &[Entry]) -> usize {
    rows.iter()
        .take_while(|e| matches!(e, Entry::Branch(_) | Entry::Operation(_)))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::details::{BranchCard, Compared};
    use tsumugi_model::repository::Change;

    fn card() -> Entry {
        Entry::Branch(BranchCard {
            head: "topic".into(),
            detached: false,
            base: Some("main".into()),
            ahead: 1,
            behind: 0,
            added: 2,
            removed: 0,
            note: None,
        })
    }

    #[test]
    fn nothing_changed_is_said_under_the_branch_and_above_what_it_committed() {
        let change = Change {
            status: "M".into(),
            path: "a".into(),
            from: None,
        };
        let committed = Entry::Compared(Compared::new("m".into(), change));
        assert_eq!(nothing_changed_at(&[card(), committed.clone()]), 1);
        assert_eq!(nothing_changed_at(&[card()]), 1);
        assert_eq!(nothing_changed_at(&[committed]), 0);
        assert_eq!(nothing_changed_at(&[]), 0);
    }

    #[test]
    fn the_description_is_drawn_under_how_the_branch_stands() {
        let operation = Entry::Operation(tsumugi_core::details::OperationCard {
            operation: tsumugi_model::repository::Operation::Merge,
            conflicts: 0,
        });
        assert_eq!(described_at(&[card(), operation.clone()]), 1);
        assert_eq!(described_at(&[operation]), 0);
        assert_eq!(described_at(&[]), 0);
    }

    #[test]
    fn a_description_folds_to_its_first_line() {
        assert_eq!(
            summed_up("fix: a\n\nwhy it is\nneeded\n"),
            ("fix: a", Some("why it is\nneeded"))
        );
        assert_eq!(summed_up("fix: a\n"), ("fix: a", None));
        assert_eq!(summed_up("fix: a\n\n  \n"), ("fix: a", None));
    }
}

#[component]
fn ProjectHead() -> Element {
    let app = use_context::<AppCtx>();
    let details = app.details.read();
    let environment = details.shown.environment.clone();
    let hosts = app.hosts.read();
    let Some(p) = hosts
        .work(&environment)
        .and_then(|w| details.shown.project(w))
    else {
        return rsx! {};
    };
    let id = p.id.clone();
    let (status, tone) = if p.archived {
        ("Archived", "idle")
    } else {
        ("Active", "done")
    };
    let folder = p.folder.display().to_string();
    let home = hosts.is_local(&environment).then(crate::paths::home);
    let label = tsumugi_core::details::directory_drawn(&p.folder, home.as_deref());
    rsx! {
        Section { label: "{p.name}",
            Facts {
                Fact { label: "Status",
                    span { class: "details-facts-value", span { class: "state-badge {tone}", "{status}" } }
                }
                if !p.description.trim().is_empty() {
                    Fact { label: "Description", span { class: "details-facts-value", "{p.description}" } }
                }
                if !folder.is_empty() {
                    Fact { label: "Folder",
                        span { class: "details-facts-value", title: "{folder}", "{label}" CopyValue { text: folder.clone() } }
                    }
                }
            }
            div { class: "details-actions",
                Button { onclick: move |_| app.dispatch(Msg::EditProject(environment.clone(), id.clone())),
                    IconView { icon: Icon::Settings, size: 13 } "Edit Project"
                }
            }
        }
    }
}

#[component]
pub(super) fn BotActions(
    environment: tsumugi_model::EnvironmentId,
    bot: tsumugi_model::bot::Bot,
    running: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let item = Item::Bot(environment.clone(), bot.project.clone(), bot.id.clone());
    let edit_in = environment.clone();
    let open = move |path: PathBuf| {
        let env = environment.clone();
        move |_| app.dispatch(Msg::OpenFile(env.clone(), path.clone()))
    };
    let soul = bot.soul();
    let memory = bot.memory();
    rsx! {
        div { class: "details-actions",
            if !running {
                Button { kind: "primary", onclick: move |_| app.dispatch(Msg::OpenRow {
                    item: item.clone(), how: None, take_keys: true,
                }),
                    IconView { icon: Icon::MessagePlus, size: 13 } "Start Home Chat"
                }
            }
            Button { onclick: move |_| app.dispatch(Msg::EditBot(edit_in.clone(), bot.project.clone(), bot.id.clone())),
                IconView { icon: Icon::Settings, size: 13 } "Edit Bot"
            }
            if running {
                LinkButton { icon: Icon::FileText, onclick: open(soul), "SOUL.md" }
                LinkButton { icon: Icon::FileText, onclick: open(memory), "MEMORY.md" }
            }
        }
    }
}

#[component]
fn BotHead() -> Element {
    let app = use_context::<AppCtx>();
    let details = app.details.read();
    let environment = details.shown.environment.clone();
    let hosts = app.hosts.read();
    let Some(work) = hosts.work(&environment) else {
        return rsx! {};
    };
    let Some(bot) = details.shown.bot(work) else {
        return rsx! {};
    };
    let project = work
        .tree
        .projects
        .iter()
        .find(|p| p.id == bot.project)
        .map_or(&bot.project, |p| &p.name);
    rsx! {
        Section { label: "{bot.name}",
            Facts {
                Fact { label: "Picture", {crate::bot_picture::picture(&environment, bot, crate::bot_picture::DETAIL)} }
                if let Some(role)=&bot.role { Fact { label: "Role", span { class: "details-facts-value", "{role}" } } }
                if !bot.description.trim().is_empty() { Fact { label: "Description", span { class: "details-facts-value", "{bot.description}" } } }
                Fact { label: "Project", span { class: "details-facts-value", "{project}" } }
                Fact { label: "Home Chat",
                    span { class: "details-facts-value", span { class: "state-badge idle", "Not started" } }
                }
            }
            BotActions { environment: environment.clone(), bot: bot.clone(), running: false }
        }
        super::history::Previous {
            environment, project: bot.project.clone(), bot: bot.id.clone(),
        }
    }
}
