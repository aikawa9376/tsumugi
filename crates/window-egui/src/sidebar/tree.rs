use super::{
    row::{Row, Target},
    summary,
};
use crate::{client::State, pictures::Portrait};
use std::collections::HashSet;
use tsumugi_core::{
    content::{BrowserId, Tab, file_name},
    icons::Icon,
    standing::{self, Tone},
    tree::{
        self,
        nav::{self, Item},
    },
};
use tsumugi_model::{LocalIssue, LocalIssueState};
use tsumugi_protocol::WorkSnapshot;
use tsumugi_window_shared::{
    bot_picture,
    browser::{address, retention},
    summary::{heading_total, session_meta},
};

fn issue_mark(issue: &LocalIssue, work: Option<&WorkSnapshot>) -> (Icon, Tone) {
    let status = tsumugi_core::tone::issue_status(issue, work);
    if status.idle() {
        return (Icon::Circle, Tone::Idle);
    }
    let icon = match status.state {
        LocalIssueState::Open => Icon::Circle,
        LocalIssueState::Queued => Icon::Clock,
        LocalIssueState::Starting | LocalIssueState::Running if status.behind => Icon::Dots,
        LocalIssueState::Starting | LocalIssueState::Running => Icon::Loader,
        LocalIssueState::Waiting => Icon::Bell,
        LocalIssueState::Done => Icon::Check,
        LocalIssueState::Failed => Icon::AlertTriangle,
        LocalIssueState::Closed | LocalIssueState::Cancelled => Icon::PlayerStop,
    };
    (icon, status.tone)
}

pub fn row(state: &State, item: &Item, freed: &HashSet<BrowserId>) -> Row {
    let view = &state.view;
    let env = item.environment();
    let work = view.hosts.work(env);
    let listed = tree::listed(work);
    let marks = view.tree.completions.on(env);
    let mut row = Row::new(
        Target::Tree(item.clone()),
        String::new(),
        view.tree.depth(item),
    );
    let open = view.tree.is_open(item);
    let arrow = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let folder = if open { Icon::FolderOpen } else { Icon::Folder };
    let chat = tree::folded_chat(&view.hosts, item);
    let (name, icon) = match item.own() {
        Item::Project(_, id) => {
            row.heading = true;
            (
                tree::listed_projects(work)
                    .iter()
                    .find(|p| p.id == *id)
                    .map_or_else(|| id.clone(), |p| p.name.clone()),
                arrow,
            )
        }
        Item::ProjectPart(_, _, part) => (part.name().into(), arrow),
        Item::Workspace(_, root) => {
            let ws = view
                .tree
                .narrowed(env)
                .workspaces
                .iter()
                .find(|ws| ws.root == *root);
            let mut name = listed
                .workspace_of(root)
                .or(ws)
                .map_or_else(|| file_name(root), |w| w.name.clone());
            if let Some(w) = ws.filter(|w| nav::taken_apart(w)) {
                name.push_str(" · ");
                name.push_str(&w.branch.clone().unwrap_or_else(|| file_name(root)));
            }
            // A repository stands for its main checkout, by its branch.
            if let Some(w) = ws.filter(|w| !nav::taken_apart(w))
                && matches!(view.tree.project_of(item), Some(Item::Project(..)))
            {
                row.tail = w.branch.clone().unwrap_or_default();
            }
            // Work on another machine says which, and how it is reached, on its
            // workspace's row.
            if *env != view.hosts.environment {
                row.remote = Some((state.name(env), state.standing(env)));
            }
            (name, folder)
        }
        Item::Worktree(_, path) => {
            let branch = listed
                .workspaces
                .iter()
                .flat_map(|ws| &ws.worktrees)
                .find(|w| w.worktree.path == *path)
                .and_then(|w| w.worktree.branch.clone());
            (branch.unwrap_or_else(|| file_name(path)), Icon::GitBranch)
        }
        Item::Across(_, _, h) | Item::Heading(_, _, h) => (h.name().into(), arrow),
        Item::Session(_, id) | Item::Waiting(_, id) => (
            nav::find(listed, id).map_or_else(|| id.clone(), |(_, s)| s.name.clone()),
            Icon::Message,
        ),
        Item::Terminal(_, id) => {
            let terminal = tree::terminals(work).iter().find(|s| s.id == *id);
            row.status = terminal
                .and_then(|s| marks.terminal_state(s))
                .map(standing::of_state);
            (
                terminal.map_or_else(
                    || "Terminal".into(),
                    |s| view.content.terminal_signals.name(env, s),
                ),
                Icon::Terminal2,
            )
        }
        Item::File { path, dir, .. } => (file_name(path), if *dir { folder } else { Icon::File }),
        Item::Bot(_, project, id) => {
            let bot = tree::listed_bot(work, project, id);
            row.portrait = bot.map(|b| Portrait::new(env, b));
            (
                bot.map_or_else(|| id.clone(), |b| b.name.clone()),
                Icon::Message,
            )
        }
        Item::Browser(env, worktree, id) => {
            let page = Tab::Browser {
                environment: env.clone(),
                worktree: worktree.clone(),
                id: *id,
            };
            let name = crate::browser::title(&page)
                .or_else(|| retention::saved(*id).map(|saved| address::name_of(&saved.address)))
                .unwrap_or_else(|| "New page".into());
            if freed.contains(id) {
                row.dim = true;
                row.tail = "Freed".into();
            }
            (name, Icon::World)
        }
        Item::GitHub(_, _, listing) => (listing.name().into(), arrow),
        Item::GitHubItem(_, root, listing, n) => {
            let title = tree::github(work, root)
                .and_then(|r| r.item(*listing, *n))
                .map_or_else(|| format!("#{n}"), |it| format!("#{n} {}", it.title));
            (title, Icon::Message)
        }
        Item::GitHubFailed(..) => ("GitHub unavailable".into(), Icon::AlertTriangle),
        Item::LocalIssue(_, _, id) | Item::Task(_, id) => {
            let issue = tree::listed_issues(work).iter().find(|i| i.id == *id);
            row.tag = issue.and_then(LocalIssue::tag);
            row.mark = issue.map(|i| issue_mark(i, work));
            (issue.map_or_else(|| id.clone(), |i| i.title.clone()), arrow)
        }
        Item::Pending(_, root, _) => (file_name(root), Icon::Loader),
        Item::Resource(_, _, id) => (
            tree::listed_resources(work)
                .iter()
                .find(|r| r.id == *id)
                .map_or_else(|| id.clone(), |r| r.title()),
            Icon::Link,
        ),
        Item::InTask(..) | Item::InProject(..) | Item::Gathered(..) => unreachable!(),
    };
    row.group = matches!(
        item.own(),
        Item::ProjectPart(..) | Item::Heading(..) | Item::Across(..) | Item::GitHub(..)
    );
    row.empty = view.tree.is_empty_heading(item);
    let windows = &view.content.windows;
    let mut chips = Vec::new();
    let mut track = |tab: Tab| {
        row.shown |= windows.focused() == Some(&tab);
        row.drafted |= view.prompt.drafted.contains(&tab) || state.editors.has_draft(&tab);
        chips.extend(windows.tabs_showing(&tab));
    };
    match chat.as_ref().unwrap_or(item.own()) {
        Item::Session(env, id) => track(Tab::Session(env.clone(), id.clone())),
        Item::Terminal(env, id) => track(Tab::Terminal(env.clone(), *id)),
        Item::Browser(env, worktree, id) => track(Tab::Browser {
            environment: env.clone(),
            worktree: worktree.clone(),
            id: *id,
        }),
        Item::File {
            environment,
            path,
            dir: false,
            ..
        } => {
            track(Tab::Viewer(environment.clone(), path.clone()));
            for t in tree::terminals(work)
                .iter()
                .filter(|t| t.file.as_ref() == Some(path))
            {
                track(Tab::Terminal(environment.clone(), t.id));
            }
        }
        _ => {}
    }
    chips.sort_unstable();
    chips.dedup();
    row.chips = chips
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    row.name = name;
    row.icon = icon;
    if let Item::Session(_, id) | Item::Waiting(_, id) = chat.as_ref().unwrap_or(item.own())
        && let Some((_, s)) = nav::find(listed, id)
    {
        let standing = standing::of(s, tree::replies(work));
        if standing.needs_watching() || matches!(item, Item::Waiting(..)) {
            row.meta = Some(session_meta(listed, s, view.tree.active_only()));
        } else if let Some(code) = &s.code {
            row.tail = code.to_string();
        }
        row.since = s.working_since_ms;
        row.agent = Some(s.agent);
        row.status = Some(standing);
        row.unread = marks.unread(s);
        row.portrait = bot_picture::of_session(work, s).map(|b| Portrait::new(env, b));
    }
    row.counts = summary::heading(view, item);
    row.total = heading_total(view.hosts.own().work.as_ref(), work, item.own());
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tsumugi_model::EnvironmentId;

    #[test]
    fn projects_have_a_disclosure_arrow() {
        let state = State::default();
        let item = Item::Project(EnvironmentId::new("local"), "demo".into());
        let project = row(&state, &item, &HashSet::new());
        assert!(matches!(
            project.icon,
            Icon::ChevronDown | Icon::ChevronRight
        ));
        assert_eq!(project.height(), 36.);
    }

    #[test]
    fn freed_browser_row_is_dimmed_and_marked_freed() {
        let state = State::default();
        let id = BrowserId::new();
        let item = Item::Browser(EnvironmentId::new("local"), PathBuf::from("/repo"), id);
        let live = row(&state, &item, &HashSet::new());
        assert!(!live.dim);
        assert!(live.tail.is_empty());

        let mut freed = HashSet::new();
        freed.insert(id);
        let rested = row(&state, &item, &freed);
        assert!(rested.dim);
        assert_eq!(rested.tail, "Freed");
    }
}
