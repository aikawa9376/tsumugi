use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use tsumugi_model::files::Entry;
use tsumugi_model::github::{Listing, Repository};
use tsumugi_model::testing::{self, TreeBuilder};
use tsumugi_model::{EnvironmentId, Session, TerminalProgram, TerminalSession, Tree, Wait, inbox};

use super::*;
use crate::content::{BrowserId, Tab};
use crate::testing::here;
use crate::tree::Place;

#[test]
fn browser_pages_hang_under_the_browser_heading_of_the_worktree_they_were_opened_in() {
    let t = tree();
    let oauth = Page {
        worktree: OAUTH.into(),
        id: BrowserId::new(),
    };
    let web = Page {
        worktree: "/web".into(),
        id: BrowserId::new(),
    };
    let pages = [oauth.clone(), web.clone()];
    let rows = items_with_issues(
        &here(),
        &t,
        &Folds::default(),
        &|_| Vec::new(),
        &BTreeMap::new(),
        &[],
        &pages,
    );
    let heading = across("/api", Heading::Browser);
    let pos = rows.iter().position(|row| row == &heading).unwrap();
    assert_eq!(rows[pos - 1], gathered_session("o"));
    let page = Item::Browser(here(), OAUTH.into(), oauth.id);
    assert_eq!(rows[pos + 1], Item::Gathered(Box::new(page.clone())));
    assert!(holds(&heading));
    assert_eq!(depth(&t, &rows[pos + 1]), 2);
    let flat = Item::Heading(here(), "/web".into(), Heading::Browser);
    let pos = rows.iter().position(|row| row == &flat).unwrap();
    let flat_page = Item::Browser(here(), "/web".into(), web.id);
    assert_eq!(rows[pos + 1], flat_page);
    assert_eq!(depth(&t, &flat_page), 2);
    assert_eq!(place_of(&t, &page), Some(at(OAUTH)));
    assert_eq!(
        parent(&rows, |item| depth(&t, item), &flat_page),
        Some(flat)
    );
}

#[test]
fn a_heading_with_nothing_under_it_is_not_listed_but_files_always_is() {
    let t = repositories()
        .session(testing::session("a").cwd("/web"))
        .build();
    let got = rows(&t, &Folds::default());
    assert_eq!(
        got,
        [
            ws("/web"),
            files_of("/web"),
            sessions_of("/web"),
            session("a")
        ]
    );
    let t = repositories()
        .session(testing::session("a").cwd("/api"))
        .session(testing::session("o").cwd(OAUTH))
        .terminal(testing::shell(7, OAUTH))
        .build();
    let mut folds = Folds::default();
    folds.toggle(&worktree("/api"));
    let got = rows(&t, &folds);
    let main = [files_of("/api"), sessions_of("/api"), session("a")];
    assert_eq!(
        got,
        [
            &[ws("/api")][..],
            &gathered("/api", &["a", "o"], &[7]),
            &[worktree("/api")],
            &main,
            &[worktree(OAUTH)],
        ]
        .concat()
    );
}

#[test]
fn a_page_opens_its_own_tab_and_a_folded_browser_heading_hides_its_pages() {
    let t = tree();
    let id = BrowserId::new();
    let page = Item::Browser(EnvironmentId::new("remote"), "/remote".into(), id);
    let tab = Tab::Browser {
        environment: EnvironmentId::new("remote"),
        worktree: "/remote".into(),
        id,
    };
    assert_eq!(
        opens(&page, &t, &[], false),
        Opens::Shows(tab.clone(), None)
    );
    assert_eq!(stands_for(&page, &[]), [tab]);
    assert_eq!(stands_for(&Item::Gathered(Box::new(page)), &[]).len(), 1);
    let heading = across("/api", Heading::Browser);
    let mut folds = Folds::default();
    folds.set(&heading, false);
    let rows = items_with_issues(
        &here(),
        &t,
        &folds,
        &|_| Vec::new(),
        &BTreeMap::new(),
        &[],
        &[Page {
            worktree: OAUTH.into(),
            id,
        }],
    );
    assert!(rows.contains(&heading));
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row.own(), Item::Browser(..)))
    );
}

#[test]
fn the_same_path_in_two_environments_is_two_rows_folded_apart() {
    let here = Item::Worktree(EnvironmentId::new("here"), "/w".into());
    let away = Item::Worktree(EnvironmentId::new("away"), "/w".into());
    assert_ne!(here, away);
    let mut folds = Folds::default();
    folds.set(&here, true);
    assert!(folds.is_open(&here));
    assert!(!folds.is_open(&away));
}

#[test]
fn the_same_session_in_two_environments_is_two_rows() {
    let here = EnvironmentId::new("here");
    let away = EnvironmentId::new("away");
    assert_ne!(
        Item::Session(here.clone(), "s".into()),
        Item::Session(away.clone(), "s".into())
    );
    assert_ne!(Item::Terminal(here, 1), Item::Terminal(away, 1));
}

const OAUTH: &str = "/api/.claude/worktrees/oauth";

#[test]
fn local_issues_are_listed_by_priority_and_then_in_the_order_they_were_saved() {
    use tsumugi_model::{LocalIssue, LocalIssueState, Priority};
    let tree = tree();
    let issue = |id: &str, priority| LocalIssue {
        hidden: false,
        number: 0,
        members: Vec::new(),
        project: None,
        id: id.into(),
        dir: OAUTH.into(),
        title: id.into(),
        body: String::new(),
        state: LocalIssueState::Open,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority,
        after: Vec::new(),
        bot: None,
        requester: None,
    };
    let saved = [
        issue("later", Priority::Low),
        issue("first", Priority::Normal),
        issue("urgent", Priority::High),
        issue("second", Priority::Normal),
    ];
    let listed: Vec<_> = issues_in(&tree, Path::new("/api"), &saved)
        .into_iter()
        .map(|issue| issue.id.as_str())
        .collect();
    assert_eq!(listed, ["urgent", "first", "second", "later"]);
}

#[test]
fn local_issues_share_the_issues_toggle_at_the_same_depth_as_github_issues() {
    use tsumugi_model::{LocalIssue, LocalIssueState};
    let tree = tree();
    let issue = LocalIssue {
        hidden: false,
        number: 0,
        members: Vec::new(),
        project: None,
        id: "local-one".into(),
        dir: OAUTH.into(),
        title: "Compare Orca".into(),
        body: "Research findings".into(),
        state: LocalIssueState::Open,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    };
    let row = Item::LocalIssue(here(), issue.dir.clone(), issue.id.clone());
    let heading = on_github("/api", Listing::Issues);
    let mut folds = Folds::default();
    let closed = items_with_issues(
        &here(),
        &tree,
        &folds,
        &|_| vec![],
        &BTreeMap::new(),
        std::slice::from_ref(&issue),
        &[],
    );
    assert!(closed.contains(&heading));
    assert!(!closed.contains(&row));
    folds.set(&heading, true);
    let rows = items_with_issues(
        &here(),
        &tree,
        &folds,
        &|_| vec![],
        &BTreeMap::new(),
        &[issue],
        &[],
    );
    assert_eq!(
        parent(&rows, |item| depth(&tree, item), &row),
        Some(heading)
    );
    assert_eq!(depth(&tree, &row), 2);
    assert_eq!(place_of(&tree, &row), Some(at(OAUTH)));
    assert_eq!(rows.iter().filter(|item| **item == row).count(), 1);
    let mut github = github();
    github.get_mut(Path::new("/api")).unwrap().issues =
        Some(Ok(vec![tsumugi_model::github::Item {
            number: 42,
            title: "Remote issue".into(),
            ..Default::default()
        }]));
    let issues = [tsumugi_model::LocalIssue {
        hidden: false,
        number: 0,
        members: Vec::new(),
        project: None,
        id: "local-one".into(),
        dir: OAUTH.into(),
        title: "Compare Orca".into(),
        body: String::new(),
        state: LocalIssueState::Open,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    }];
    let rows = items_with_issues(&here(), &tree, &folds, &|_| vec![], &github, &issues, &[]);
    let remote = Item::GitHubItem(here(), "/api".into(), Listing::Issues, 42);
    assert_eq!(
        parent(&rows, |item| depth(&tree, item), &row),
        parent(&rows, |item| depth(&tree, item), &remote)
    );
    assert_eq!(
        opens(&row, &tree, &[], true),
        Opens::LocalIssue(at(OAUTH), "local-one".into())
    );
}

/// `api` is a repository with sessions in its main checkout and in a
/// worktree; `web` one with sessions only in its main checkout; `tmp` is
/// outside git.
fn tree() -> Tree {
    repositories()
        .found("/tmp", None)
        .session(testing::session("a").cwd("/api").working())
        .session(testing::session("b").cwd("/api").waiting(Wait::Permission))
        .session(testing::session("o").cwd(OAUTH))
        .session(testing::session("c").cwd("/web"))
        .session(testing::session("z").cwd("/tmp").waiting(Wait::Input))
        .build()
}

/// The main checkouts of `api` and `web`, and `api`'s `oauth` worktree.
fn repositories() -> TreeBuilder {
    testing::tree()
        .checkout("/api", "/api", "main")
        .checkout(OAUTH, "/api", "oauth")
        .checkout("/web", "/web", "main")
}

fn ws(root: &str) -> Item {
    Item::Workspace(here(), root.into())
}

fn worktree(path: &str) -> Item {
    Item::Worktree(here(), path.into())
}

fn session(id: &str) -> Item {
    Item::Session(here(), id.into())
}

fn sessions_of(path: &str) -> Item {
    Item::Heading(here(), path.into(), Heading::Sessions)
}

fn shells_of(path: &str) -> Item {
    Item::Heading(here(), path.into(), Heading::Terminals)
}

fn files_of(path: &str) -> Item {
    Item::Heading(here(), path.into(), Heading::Files)
}

fn across(root: &str, heading: Heading) -> Item {
    Item::Across(here(), root.into(), heading)
}

fn gathered_session(id: &str) -> Item {
    Item::Gathered(Box::new(session(id)))
}

/// A repository's headings over every worktree, with the rows under each;
/// a heading with no row is not listed.
fn gathered(root: &str, sessions: &[&str], shells: &[u128]) -> Vec<Item> {
    let sessions: Vec<Item> = sessions.iter().map(|id| gathered_session(id)).collect();
    let shells: Vec<Item> = shells
        .iter()
        .map(|&id| Item::Gathered(Box::new(Item::Terminal(here(), id))))
        .collect();
    headed_by(&[
        (across(root, Heading::Sessions), &sessions),
        (across(root, Heading::Terminals), &shells),
    ])
}

/// Each heading followed by its rows, left out where it has none.
fn headed_by(headings: &[(Item, &[Item])]) -> Vec<Item> {
    headings
        .iter()
        .filter(|(_, rows)| !rows.is_empty())
        .flat_map(|(heading, rows)| std::iter::once(heading.clone()).chain(rows.iter().cloned()))
        .collect()
}

#[test]
fn a_repository_s_worktrees_start_folded_and_unfold_to_their_own_headings() {
    let t = tree();
    let mut folds = Folds::default();
    folds.toggle(&worktree(OAUTH));
    let got = rows(&t, &folds);
    let at = got.iter().position(|i| *i == worktree(OAUTH)).unwrap();
    assert_eq!(got[at - 1], worktree("/api"));
    assert_eq!(got[at + 1..at + 4], group(OAUTH, &[session("o")], &[])[..]);
    assert_eq!(depth(&t, &across("/api", Heading::Sessions)), 1);
    assert_eq!(depth(&t, &gathered_session("o")), 2);
    assert_eq!(depth(&t, &sessions_of(OAUTH)), 2);
    assert_eq!(depth(&t, &session("o")), 3);
}

#[test]
fn the_row_of_a_shown_session_is_its_gathered_row_or_else_its_worktree_s() {
    let t = tree();
    let tab = Tab::Session(here(), "o".into());
    let row = |folds: &Folds| {
        let list = rows(&t, folds);
        row_of(&list, &t, &here(), Some(&tab), &at(OAUTH))
    };
    assert_eq!(row(&Folds::default()), Some(gathered_session("o")));
    let mut folds = closed(&[across("/api", Heading::Sessions)]);
    assert_eq!(row(&folds), Some(across("/api", Heading::Sessions)));
    folds.toggle(&worktree(OAUTH));
    assert_eq!(row(&folds), Some(session("o")));
}

#[test]
fn a_workspace_where_nothing_runs_starts_folded_and_keeps_how_it_was_folded() {
    let t = repositories()
        .checkout("/idle", "/idle", "main")
        .kept("/idle")
        .session(testing::session("c").cwd("/web"))
        .build();
    let mut folds = Folds::default();
    folds.rest(&here(), &t);
    assert!(folds.is_open(&ws("/web")));
    assert!(!folds.is_open(&ws("/idle")));
    let got = rows(&t, &folds);
    assert!(got.contains(&ws("/idle")));
    assert!(!got.contains(&sessions_of("/idle")));
    assert!(got.contains(&sessions_of("/web")));

    folds.toggle(&ws("/idle"));
    folds.toggle(&ws("/web"));
    let busy = repositories()
        .checkout("/idle", "/idle", "main")
        .kept("/idle")
        .session(testing::session("i").cwd("/idle"))
        .build();
    folds.rest(&here(), &busy);
    assert!(folds.is_open(&ws("/idle")));
    let t = repositories()
        .checkout("/idle", "/idle", "main")
        .kept("/idle")
        .build();
    folds.rest(&here(), &t);
    assert!(folds.is_open(&ws("/idle")));
    assert!(!folds.is_open(&ws("/web")));
}

#[test]
fn a_workspace_comes_open_once_something_runs_in_it() {
    let idle = repositories()
        .checkout("/idle", "/idle", "main")
        .kept("/idle")
        .build();
    let busy = repositories()
        .checkout("/idle", "/idle", "main")
        .kept("/idle")
        .terminal(testing::shell(1, "/idle"))
        .build();
    let mut folds = Folds::default();
    folds.rest(&here(), &idle);
    assert!(!folds.is_open(&ws("/idle")));
    folds.rest(&here(), &busy);
    assert!(folds.is_open(&ws("/idle")));
}

#[test]
fn a_gathered_row_opens_and_copies_what_its_own_row_does() {
    let t = tree();
    let row = gathered_session("o");
    assert_eq!(
        opens(&row, &t, &[], true),
        opens(&session("o"), &t, &[], true)
    );
    assert_eq!(copied(&row, &t, &[]), copied(&session("o"), &t, &[]));
    assert_eq!(stands_for(&row, &[]), stands_for(&session("o"), &[]));
    assert_eq!(place_of(&t, &row), Some(at(OAUTH)));
    assert!(!holds(&row));
}

/// A worktree's headings with the rows under each, its files folded.
fn group(path: &str, sessions: &[Item], shells: &[Item]) -> Vec<Item> {
    [
        vec![files_of(path)],
        headed_by(&[(sessions_of(path), sessions), (shells_of(path), shells)]),
    ]
    .concat()
}

/// The rows of `tree` with no file anywhere.
fn rows(tree: &Tree, folds: &Folds) -> Vec<Item> {
    items(&here(), tree, folds, &|_| Vec::new(), &BTreeMap::new())
}

/// The rows of `tree` followed, as the tree view lists them, by those of
/// the sessions waiting on the user.
fn rows_and_waiting(tree: &Tree, folds: &Folds) -> Vec<Item> {
    let waiting = inbox(tree, None)
        .into_iter()
        .map(|i| Item::Waiting(here(), i.session.id));
    rows(tree, folds).into_iter().chain(waiting).collect()
}

fn file(worktree: &str, path: &str, dir: bool) -> Item {
    Item::File {
        environment: here(),
        worktree: worktree.into(),
        path: path.into(),
        dir,
    }
}

/// A worktree at `/web` holding `src/` with `main.rs` in it, and
/// `README.md`.
fn read_web(dir: &Path) -> Vec<Entry> {
    let entry = |path: &str, dir: bool| Entry {
        path: path.into(),
        dir,
    };
    match dir.to_str() {
        Some("/web") => vec![entry("/web/src", true), entry("/web/README.md", false)],
        Some("/web/src") => vec![entry("/web/src/main.rs", false)],
        _ => Vec::new(),
    }
}

fn on_github(root: &str, listing: Listing) -> Item {
    Item::GitHub(here(), root.into(), listing)
}

/// `/api` and `/web` on GitHub, `api`'s pull requests read and its
/// issues failed, `web` not read yet.
fn github() -> BTreeMap<PathBuf, Repository> {
    let item = |number: u64| tsumugi_model::github::Item {
        number,
        title: format!("#{number}"),
        url: format!("https://github.com/o/api/pull/{number}"),
        author: "me".into(),
        draft: false,
        ..Default::default()
    };
    let mut api = Repository::new("o/api");
    api.pulls = Some(Ok(vec![item(2), item(1)]));
    api.issues = Some(Err("gh is not logged in".into()));
    BTreeMap::from([
        ("/api".into(), api),
        ("/web".into(), Repository::new("o/web")),
    ])
}

#[test]
fn a_repository_on_github_lists_its_listings_folded_after_what_runs_before_its_worktrees() {
    let t = tree();
    let got = items(&here(), &t, &Folds::default(), &|_| Vec::new(), &github());
    let at = got
        .iter()
        .position(|i| *i == on_github("/api", Listing::Pulls))
        .unwrap();
    assert_eq!(got[at - 1], gathered_session("o"));
    assert_eq!(
        got[at + 1..at + 3],
        [on_github("/api", Listing::Issues), worktree("/api")]
    );
    assert_eq!(depth(&t, &on_github("/api", Listing::Pulls)), 1);
}

#[test]
fn a_flat_repository_lists_its_listings_after_its_checkout_s_headings() {
    let t = tree();
    let got = items(&here(), &t, &Folds::default(), &|_| Vec::new(), &github());
    let at = got
        .iter()
        .position(|i| *i == on_github("/web", Listing::Pulls))
        .unwrap();
    assert_eq!(got[at - 1], session("c"));
    assert_eq!(depth(&t, &on_github("/web", Listing::Pulls)), 1);
}

#[test]
fn a_repository_not_on_github_lists_no_listing() {
    let t = tree();
    let got = rows(&t, &Folds::default());
    assert!(!got.iter().any(|i| matches!(i, Item::GitHub(..))));
}

#[test]
fn a_listing_github_counts_empty_is_not_listed_unless_local_issues_fill_it() {
    let t = tree();
    let mut github = github();
    let web = github.get_mut(Path::new("/web")).unwrap();
    web.open = Some(tsumugi_model::github::Counts {
        pulls: 0,
        issues: 0,
    });
    let api = github.get_mut(Path::new("/api")).unwrap();
    api.open = Some(tsumugi_model::github::Counts {
        pulls: 0,
        issues: 0,
    });
    let listed = |issues: &[tsumugi_model::LocalIssue]| {
        let got = items_with_issues(
            &here(),
            &t,
            &Folds::default(),
            &|_| vec![],
            &github,
            issues,
            &[],
        );
        Listing::ALL
            .into_iter()
            .flat_map(|l| [("/api", l), ("/web", l)])
            .filter(|(root, l)| got.contains(&on_github(root, *l)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(&[]),
        [("/api", Listing::Pulls), ("/api", Listing::Issues)],
        "what was read, or failed to be, outweighs a count of none"
    );
    let issue = tsumugi_model::LocalIssue {
        hidden: false,
        number: 0,
        members: Vec::new(),
        project: None,
        id: "local-web".into(),
        dir: "/web".into(),
        title: "Hide empty headings".into(),
        body: String::new(),
        state: tsumugi_model::LocalIssueState::Open,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    };
    assert!(listed(std::slice::from_ref(&issue)).contains(&("/web", Listing::Issues)));
    assert!(!listed(std::slice::from_ref(&issue)).contains(&("/web", Listing::Pulls)));
}

#[test]
fn an_unfolded_listing_holds_what_was_read_or_one_row_saying_why_it_was_not() {
    let t = tree();
    let mut folds = Folds::default();
    for item in [
        on_github("/api", Listing::Pulls),
        on_github("/api", Listing::Issues),
        on_github("/web", Listing::Pulls),
    ] {
        folds.set(&item, true);
    }
    let got = items(&here(), &t, &folds, &|_| Vec::new(), &github());
    let api = got
        .iter()
        .position(|i| *i == on_github("/api", Listing::Pulls))
        .unwrap();
    let pull = |n| Item::GitHubItem(here(), "/api".into(), Listing::Pulls, n);
    assert_eq!(
        got[api + 1..api + 5],
        [
            pull(2),
            pull(1),
            on_github("/api", Listing::Issues),
            Item::GitHubFailed(here(), "/api".into(), Listing::Issues),
        ]
    );
    assert_eq!(depth(&t, &pull(2)), 2);
    let web = got
        .iter()
        .position(|i| *i == on_github("/web", Listing::Pulls))
        .unwrap();
    assert_eq!(
        got[web + 1],
        on_github("/web", Listing::Issues),
        "not read yet"
    );
    assert_eq!(place_of(&t, &pull(2)), Some(at("/api")));
    assert!(!holds(&pull(2)));
}

#[test]
fn a_worktree_s_files_are_listed_once_its_files_heading_is_unfolded() {
    let t = tree();
    let folded = items(&here(), &t, &Folds::default(), &read_web, &BTreeMap::new());
    assert!(!folded.iter().any(|i| matches!(i, Item::File { .. })));
    let mut folds = Folds::default();
    folds.toggle(&files_of("/web"));
    let open = items(&here(), &t, &folds, &read_web, &BTreeMap::new());
    let at = open.iter().position(|i| *i == files_of("/web")).unwrap();
    assert_eq!(
        open[at + 1..at + 3],
        [
            file("/web", "/web/src", true),
            file("/web", "/web/README.md", false)
        ]
    );
    assert_eq!(open[at + 3], sessions_of("/web"));
}

#[test]
fn an_unfolded_directory_lists_its_entries_beneath_it_one_level_deeper() {
    let t = tree();
    let mut folds = Folds::default();
    folds.toggle(&files_of("/web"));
    folds.toggle(&file("/web", "/web/src", true));
    let open = items(&here(), &t, &folds, &read_web, &BTreeMap::new());
    let at = open
        .iter()
        .position(|i| *i == file("/web", "/web/src", true))
        .unwrap();
    assert_eq!(open[at + 1], file("/web", "/web/src/main.rs", false));
    assert_eq!(depth(&t, &files_of("/web")), 1);
    assert_eq!(depth(&t, &file("/web", "/web/src", true)), 2);
    assert_eq!(depth(&t, &file("/web", "/web/src/main.rs", false)), 3);
}

#[test]
fn a_row_s_parent_is_the_nearest_row_above_it_one_level_up() {
    let t = tree();
    let mut folds = Folds::default();
    folds.toggle(&files_of("/web"));
    folds.toggle(&file("/web", "/web/src", true));
    let list = items(&here(), &t, &folds, &read_web, &BTreeMap::new());
    let main = file("/web", "/web/src/main.rs", false);
    assert_eq!(
        parent(&list, |i| depth(&t, i), &main),
        Some(file("/web", "/web/src", true))
    );
    let readme = file("/web", "/web/README.md", false);
    assert_eq!(
        parent(&list, |i| depth(&t, i), &readme),
        Some(files_of("/web"))
    );
    assert_eq!(
        parent(&list, |i| depth(&t, i), &files_of("/web")),
        Some(ws("/web"))
    );
    assert_eq!(parent(&list, |i| depth(&t, i), &ws("/web")), None);
}

fn opened(rows: &[Item]) -> Folds {
    let mut folds = Folds::default();
    for row in rows {
        folds.set(row, true);
    }
    folds
}

fn closed(rows: &[Item]) -> Folds {
    let mut folds = Folds::default();
    for row in rows {
        folds.set(row, false);
    }
    folds
}

fn at(path: &str) -> Place {
    Place::at(&here(), path)
}

#[test]
fn each_workspace_lists_its_worktrees_headings_and_rows() {
    let t = tree();
    let got = rows(&t, &Folds::default());
    let expected = [
        vec![ws("/api")],
        gathered("/api", &["a", "b", "o"], &[]),
        vec![worktree("/api"), worktree(OAUTH)],
        vec![ws("/tmp")],
        group("/tmp", &[session("z")], &[]),
        vec![ws("/web")],
        group("/web", &[session("c")], &[]),
    ]
    .concat();
    assert_eq!(got, expected);
}

/// `a` runs in the main checkout of `api` and opened `o`, which runs in
/// the `oauth` worktree, and `w`, which runs in `web`.
fn opening_tree(opener_listed: bool) -> Tree {
    let opener = tsumugi_model::SessionId::new();
    let opened = |id: &str, cwd: &str| {
        testing::session(id)
            .cwd(cwd)
            .working()
            .delegation(tsumugi_model::SessionId::new())
            .parent(opener)
    };
    let t = repositories()
        .session(opened("o", OAUTH))
        .session(opened("w", "/web"));
    let a = testing::session("a")
        .cwd("/api")
        .working()
        .delegation(opener);
    if opener_listed { t.session(a) } else { t }.build()
}

#[test]
fn an_opened_session_is_listed_where_it_runs_whether_the_one_that_opened_it_is_listed_or_not() {
    let web = [vec![ws("/web")], group("/web", &[session("w")], &[])].concat();
    assert_eq!(
        rows(&opening_tree(true), &Folds::default()),
        [
            vec![ws("/api")],
            gathered("/api", &["a", "o"], &[]),
            vec![worktree("/api"), worktree(OAUTH)],
            web.clone(),
        ]
        .concat()
    );
    assert_eq!(
        rows(&opening_tree(false), &Folds::default()),
        [
            vec![ws("/api")],
            gathered("/api", &["o"], &[]),
            vec![worktree(OAUTH)],
            web,
        ]
        .concat()
    );
}

#[test]
fn after_a_tab_closes_the_worktree_s_first_session_is_shown() {
    assert_eq!(
        tab_after_closing(&here(), &tree(), &at("/api"), &[7]),
        Some(Tab::Session(here(), "a".into()))
    );
}

#[test]
fn a_worktree_without_sessions_shows_another_shell_or_nothing() {
    assert_eq!(
        tab_after_closing(&here(), &tree(), &at("/nowhere"), &[7]),
        Some(Tab::Terminal(here(), 7))
    );
    assert_eq!(
        tab_after_closing(&here(), &tree(), &at("/nowhere"), &[]),
        None
    );
}

#[test]
fn the_selection_moves_to_the_new_tab_s_row_only_from_the_old_one_s() {
    let t = tree();
    let list = rows_and_waiting(&t, &Folds::default());
    let shell = Tab::Terminal(here(), 1);
    let a = Tab::Session(here(), "a".into());
    let row_a = Some(gathered_session("a"));
    let switch = |selected: Option<Item>, before: Option<&Tab>| {
        row_after_switch(&list, &t, selected.as_ref(), before, &a, &at("/api"))
    };
    // On the shell's row, its worktree's, it moves to the session's.
    assert_eq!(switch(Some(worktree("/api")), Some(&shell)), row_a);
    // So it does from nothing, or from the old session's inbox row.
    assert_eq!(switch(None, None), row_a);
    let b = Tab::Session(here(), "b".into());
    assert_eq!(
        switch(Some(Item::Waiting(here(), "b".into())), Some(&b)),
        row_a
    );
    // Moved elsewhere by hand, it stays.
    assert_eq!(switch(Some(ws("/web")), Some(&shell)), None);
    // On a row no longer listed, it moves too.
    let gone = Tab::Session(here(), "gone".into());
    assert_eq!(switch(Some(session("gone")), Some(&gone)), row_a);
}

#[test]
fn a_selected_row_that_leaves_gives_way_to_the_same_session_s_or_the_shown_tab_s() {
    let t = tree();
    let list = rows_and_waiting(&t, &Folds::default());
    let shown = Tab::Session(here(), "a".into());
    let kept = |row: Item| row_kept(&list, &t, Some(&row), Some(&shown), &at("/api"));
    // "a" no longer waits: its inbox row leaves for its own.
    assert_eq!(
        kept(Item::Waiting(here(), "a".into())),
        Some(gathered_session("a"))
    );
    // A row still listed stays.
    assert_eq!(kept(ws("/web")), None);
    // A session gone gives way to the shown tab's row.
    assert_eq!(kept(session("gone")), Some(gathered_session("a")));
}

#[test]
fn a_filter_keeps_the_sessions_whose_names_match_and_the_rows_above_them() {
    let t = tree();
    let list = rows(&narrowed(&t, "o"), &Folds::default());
    // The worktree oauth is named with an o, and keeps all it holds.
    assert_eq!(
        list,
        [
            vec![ws("/api")],
            gathered("/api", &["o"], &[]),
            vec![worktree(OAUTH)],
        ]
        .concat()
    );
}

#[test]
fn an_empty_filter_keeps_everything_and_one_matching_nothing_keeps_nothing() {
    let t = tree();
    assert_eq!(narrowed(&t, ""), t);
    assert_eq!(rows(&narrowed(&t, "nothing"), &Folds::default()), []);
}

#[test]
fn a_filter_naming_a_workspace_keeps_all_beneath_it() {
    let t = tree();
    let web = rows(&narrowed(&t, "web"), &Folds::default());
    assert_eq!(
        web,
        [vec![ws("/web")], group("/web", &[session("c")], &[])].concat()
    );
}

#[test]
fn a_session_is_gone_once_it_is_not_listed() {
    let t = tree();
    let sessions: Vec<Session> = t.sessions().map(|(_, s)| s.clone()).collect();
    assert!(!is_gone(&sessions, "a"));
    assert!(is_gone(&sessions, "nowhere"));
}

#[test]
fn a_session_tab_selects_the_session_s_row() {
    let t = tree();
    let list = rows_and_waiting(&t, &Folds::default());
    assert_eq!(
        row_of(
            &list,
            &t,
            &here(),
            Some(&Tab::Session(here(), "b".into())),
            &at("/api")
        ),
        Some(gathered_session("b"))
    );
}

#[test]
fn a_viewer_selects_its_file_s_row_or_while_folded_away_the_files_heading() {
    let t = tree();
    let viewer = Tab::Viewer(here(), "/web/README.md".into());
    let folded = items(&here(), &t, &Folds::default(), &read_web, &BTreeMap::new());
    assert_eq!(
        row_of(&folded, &t, &here(), Some(&viewer), &at("/web")),
        Some(files_of("/web"))
    );
    let mut folds = Folds::default();
    folds.toggle(&files_of("/web"));
    let open = items(&here(), &t, &folds, &read_web, &BTreeMap::new());
    assert_eq!(
        row_of(&open, &t, &here(), Some(&viewer), &at("/web")),
        Some(file("/web", "/web/README.md", false))
    );
}

#[test]
fn a_tab_without_a_session_selects_its_worktree() {
    let t = tree();
    let list = rows(&t, &Folds::default());
    assert_eq!(
        row_of(&list, &t, &here(), None, &at("/api")),
        Some(worktree("/api"))
    );
}

#[test]
fn a_session_folded_away_selects_the_nearest_row_still_shown() {
    let t = tree();
    for row in [across("/api", Heading::Sessions), ws("/api")] {
        let list = rows(&t, &closed(std::slice::from_ref(&row)));
        assert_eq!(
            row_of(
                &list,
                &t,
                &here(),
                Some(&Tab::Session(here(), "a".into())),
                &at("/api")
            ),
            Some(row)
        );
    }
}

#[test]
fn a_session_of_a_flat_workspace_folded_away_selects_the_workspace() {
    let t = tree();
    let collapsed = closed(&[ws("/tmp")]);
    let list = rows(&t, &collapsed);
    assert_eq!(
        row_of(
            &list,
            &t,
            &here(),
            Some(&Tab::Session(here(), "z".into())),
            &at("/tmp")
        ),
        Some(ws("/tmp"))
    );
}

#[test]
fn a_collapsed_node_hides_its_children() {
    let t = tree();
    let got = rows(&t, &opened(&[worktree(OAUTH)]));
    assert!(got.contains(&worktree("/api")));
    assert!(!got.contains(&session("a")));
    assert!(got.contains(&session("o")));
    let got = rows(&t, &closed(&[across("/api", Heading::Sessions)]));
    assert!(!got.contains(&gathered_session("a")));
}

#[test]
fn stepping_clamps_at_both_ends() {
    let list = vec![ws("/w"), session("x")];
    assert_eq!(step(&list, None, 1), Some(ws("/w")));
    assert_eq!(step(&list, Some(&ws("/w")), 1), Some(session("x")));
    assert_eq!(step(&list, Some(&session("x")), 1), Some(session("x")));
    assert_eq!(step(&list, Some(&ws("/w")), -1), Some(ws("/w")));
    assert_eq!(step(&[], None, 1), None);
}

/// Sessions of `here` in the tree's order, each with what it needs.
fn needing(list: &[(&str, Need)]) -> Vec<(EnvironmentId, String, Need)> {
    list.iter()
        .map(|(id, need)| (here(), (*id).to_owned(), *need))
        .collect()
}

#[test]
fn going_round_the_sessions_takes_those_waiting_then_those_unread_then_the_rest() {
    let all = needing(&[
        ("r1", Need::Nothing),
        ("u1", Need::Unread),
        ("w1", Need::Waiting),
        ("r2", Need::Nothing),
        ("u2", Need::Unread),
        ("w2", Need::Waiting),
    ]);
    let next = |current: Option<&str>, forward| {
        next_needing(&all, current.map(|id| (&all[0].0, id)), forward).map(|(_, id)| id)
    };
    let mut at = None;
    let mut went = Vec::new();
    for _ in 0..7 {
        at = next(at.as_deref(), true);
        went.extend(at.clone());
    }
    assert_eq!(went, ["w1", "w2", "u1", "u2", "r1", "r2", "w1"]);
    assert_eq!(next(Some("w1"), false).as_deref(), Some("r2"));
    assert_eq!(next(None, false).as_deref(), Some("r2"));
    assert_eq!(next_needing(&[], None, true), None);
}

#[test]
fn the_same_session_id_in_two_environments_is_two_stops() {
    let there = EnvironmentId::new("there");
    let all = vec![
        (here(), "z".to_owned(), Need::Waiting),
        (there.clone(), "z".to_owned(), Need::Waiting),
    ];
    assert_eq!(
        next_needing(&all, Some((&here(), "z")), true),
        Some((there.clone(), "z".into()))
    );
    assert_eq!(
        next_needing(&all, Some((&there, "z")), true),
        Some((here(), "z".into()))
    );
}

#[test]
fn the_next_session_goes_down_the_tree_and_wraps_around() {
    let t = tree();
    let shown = |id: &str| Some(Tab::Session(here(), id.into()));
    let next = |id: &str, forward| next_session(&t, shown(id).as_ref(), None, forward);
    for (from, forward, to) in [
        ("a", true, "b"),
        ("b", true, "o"),
        ("o", true, "z"),
        ("z", true, "c"),
        ("c", true, "a"),
        ("a", false, "c"),
        ("o", false, "b"),
    ] {
        assert_eq!(next(from, forward).as_deref(), Some(to), "{from} {forward}");
    }
}

#[test]
fn a_tab_without_a_session_stands_after_the_sessions_of_its_worktree() {
    let t = tree();
    let shell = Some(Tab::Terminal(here(), 1));
    let next = |path: &str, forward| next_session(&t, shell.as_ref(), Some(&at(path)), forward);
    assert_eq!(next("/api", true).as_deref(), Some("o"));
    assert_eq!(next("/api", false).as_deref(), Some("b"));
    assert_eq!(next(OAUTH, true).as_deref(), Some("z"));
    assert_eq!(next("/web", true).as_deref(), Some("a"));
    // A session gone stands where its tab is, as a shell's does.
    let gone = Some(Tab::Session(here(), "gone".into()));
    let after = next_session(&t, gone.as_ref(), Some(&at("/api")), true);
    assert_eq!(after.as_deref(), Some("o"));
}

#[test]
fn with_nothing_shown_the_next_session_is_the_first_and_the_previous_the_last() {
    let t = tree();
    assert_eq!(next_session(&t, None, None, true).as_deref(), Some("a"));
    assert_eq!(next_session(&t, None, None, false).as_deref(), Some("c"));
    // So it is from a place no session runs in.
    let nowhere = Some(at("/nowhere"));
    let draft = next_session(&t, None, nowhere.as_ref(), true);
    assert_eq!(draft.as_deref(), Some("a"));
    assert_eq!(next_session(&Tree::default(), None, None, true), None);
}

#[test]
fn the_next_workspace_opens_its_first_session_and_wraps_around() {
    let t = tree();
    let shown = |id: &str| Some(Tab::Session(here(), id.into()));
    let none = HashMap::new();
    let next = |id: &str, forward| next_workspace(&t, shown(id).as_ref(), None, &none, forward);
    for (from, forward, to) in [
        ("a", true, "z"),
        ("o", true, "z"),
        ("z", true, "c"),
        ("c", true, "a"),
        ("a", false, "c"),
        ("o", false, "c"),
        ("c", false, "z"),
    ] {
        assert_eq!(next(from, forward).as_deref(), Some(to), "{from} {forward}");
    }
}

#[test]
fn the_next_workspace_opens_the_session_last_shown_there() {
    let t = tree();
    let shown = Some(Tab::Session(here(), "c".into()));
    let last: HashMap<PathBuf, String> = [(PathBuf::from("/api"), "o".to_string())].into();
    let next = next_workspace(&t, shown.as_ref(), None, &last, true);
    assert_eq!(next.as_deref(), Some("o"));
    // A session last shown that has gone gives way to the first.
    let last: HashMap<PathBuf, String> = [(PathBuf::from("/api"), "gone".to_string())].into();
    let next = next_workspace(&t, shown.as_ref(), None, &last, true);
    assert_eq!(next.as_deref(), Some("a"));
}

#[test]
fn a_tab_without_a_session_goes_from_the_workspace_of_its_worktree() {
    let t = tree();
    let shell = Some(Tab::Terminal(here(), 1));
    let none = HashMap::new();
    let next =
        |path: &str, forward| next_workspace(&t, shell.as_ref(), Some(&at(path)), &none, forward);
    assert_eq!(next(OAUTH, true).as_deref(), Some("z"));
    assert_eq!(next("/web", true).as_deref(), Some("a"));
    assert_eq!(next("/web", false).as_deref(), Some("z"));
    // With nothing shown, the first workspace is next and the last before.
    assert_eq!(
        next_workspace(&t, None, None, &none, true).as_deref(),
        Some("a")
    );
    assert_eq!(
        next_workspace(&t, None, None, &none, false).as_deref(),
        Some("c")
    );
    let nowhere = Some(at("/nowhere"));
    let draft = next_workspace(&t, None, nowhere.as_ref(), &none, true);
    assert_eq!(draft.as_deref(), Some("a"));
    assert_eq!(
        next_workspace(&Tree::default(), None, None, &none, true),
        None
    );
}

#[test]
fn a_workspace_with_no_session_is_passed_over() {
    // `notes` holds only a shell.
    let t = shelled();
    let none = HashMap::new();
    let shell = Some(Tab::Terminal(here(), 5));
    let next = |forward| next_workspace(&t, shell.as_ref(), Some(&at("/notes")), &none, forward);
    assert_eq!(next(true).as_deref(), Some("z"));
    assert_eq!(next(false).as_deref(), Some("a"));
    let shown = Some(Tab::Session(here(), "a".into()));
    let after = next_workspace(&t, shown.as_ref(), None, &none, true);
    assert_eq!(after.as_deref(), Some("z"));
}

#[test]
fn with_one_workspace_the_next_is_the_session_last_shown_in_it() {
    let t = tree();
    let only = Tree {
        workspaces: vec![t.workspaces[0].clone()],
    };
    let shown = Some(Tab::Session(here(), "b".into()));
    let last: HashMap<PathBuf, String> = [(PathBuf::from("/api"), "b".to_string())].into();
    let next = next_workspace(&only, shown.as_ref(), None, &last, true);
    assert_eq!(next.as_deref(), Some("b"));
}

#[test]
fn a_session_opens_its_worktree_with_the_sessions_there_as_tabs() {
    let t = tree();
    let place = place_of(&t, &session("a")).unwrap();
    assert_eq!(place, at("/api"));
    let tabs: Vec<_> = sessions_in(&t, &place)
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(tabs, vec!["a", "b"]);
}

#[test]
fn a_workspace_works_in_its_main_checkout_or_its_own_directory() {
    let t = tree();
    assert_eq!(place_of(&t, &ws("/api")), Some(at("/api")));
    assert_eq!(place_of(&t, &ws("/tmp")), Some(at("/tmp")));
    let root = |item: Item| {
        let place = place_of(&t, &item)?;
        t.workspace_of(&place.worktree).map(|w| w.root.clone())
    };
    assert_eq!(root(session("o")), Some(PathBuf::from("/api")));
    assert_eq!(root(worktree(OAUTH)), Some(PathBuf::from("/api")));
}

#[test]
fn a_workspace_without_a_main_checkout_works_in_its_first_worktree() {
    // A bare repository, a submodule or a separate git directory is
    // named by its git directory, which no session should start in.
    let t = testing::tree()
        .checkout("/src/w1", "/src/api.git", "a")
        .session(testing::session("a").cwd("/src/w1"))
        .build();
    assert_eq!(place_of(&t, &ws("/src/api.git")), Some(at("/src/w1")));
}

const DEV: &str = "/api/.claude/worktrees/dev";

fn sh(id: u128, name: &str, dir: &str) -> TerminalSession {
    TerminalSession {
        name: name.into(),
        ..testing::shell(id, dir)
    }
}

/// `tree()` with terminals: one beside `api`'s sessions, two in a worktree
/// where no session runs, one in `tmp`, a workspace without a worktree
/// row, and one in `notes`, outside git, where nothing else runs.
fn shelled() -> Tree {
    repositories()
        .checkout(DEV, "/api", "dev")
        .found("/tmp", None)
        .found("/notes", None)
        .sessions(tree().sessions().map(|(_, s)| s.clone()))
        .terminal(sh(1, "shell", "/api"))
        .terminal(sh(2, "shell", DEV))
        .terminal(sh(3, "shell-2", DEV))
        .terminal(sh(4, "shell", "/tmp"))
        .terminal(sh(5, "logs", "/notes"))
        .build()
}

fn shell(id: u128) -> Item {
    Item::Terminal(here(), id)
}

fn gathered_shell(id: u128) -> Item {
    Item::Gathered(Box::new(shell(id)))
}

/// Every worktree of `shelled()` unfolded.
fn unfolded() -> Folds {
    opened(&[worktree("/api"), worktree(DEV), worktree(OAUTH)])
}

#[test]
fn each_shell_has_a_row_after_the_sessions_of_its_worktree() {
    let got = rows(&shelled(), &unfolded());
    assert_eq!(
        got,
        [
            vec![ws("/api")],
            gathered("/api", &["a", "b", "o"], &[1, 2, 3]),
            vec![worktree("/api")],
            group("/api", &[session("a"), session("b")], &[shell(1)]),
            vec![worktree(DEV)],
            group(DEV, &[], &[shell(2), shell(3)]),
            vec![worktree(OAUTH)],
            group(OAUTH, &[session("o")], &[]),
            vec![ws("/notes")],
            group("/notes", &[], &[shell(5)]),
            vec![ws("/tmp")],
            group("/tmp", &[session("z")], &[shell(4)]),
            vec![ws("/web")],
            group("/web", &[session("c")], &[]),
        ]
        .concat()
    );
}

#[test]
fn folding_a_worktree_or_a_workspace_hides_its_shells() {
    let t = shelled();
    let folded = |row: Item| {
        let collapsed = closed(&[row]);
        rows(&t, &collapsed)
    };
    let list = folded(worktree(DEV));
    assert!(list.contains(&worktree(DEV)) && !list.contains(&shell(2)));
    assert!(!folded(ws("/tmp")).contains(&shell(4)));
}

#[test]
fn a_filter_keeps_the_shells_whose_names_match_as_it_keeps_sessions() {
    let t = shelled();
    let list = rows(&narrowed(&t, "log"), &Folds::default());
    assert_eq!(
        list,
        [vec![ws("/notes")], group("/notes", &[], &[shell(5)])].concat()
    );
    // A worktree named by the filter keeps every shell in it.
    let dev = rows(&narrowed(&t, "dev"), &Folds::default());
    assert_eq!(
        dev,
        [
            vec![ws("/api")],
            gathered("/api", &[], &[2, 3]),
            vec![worktree(DEV)],
        ]
        .concat()
    );
    let named = rows(&narrowed(&t, "shell-2"), &Folds::default());
    assert_eq!(
        named,
        [
            vec![ws("/api")],
            gathered("/api", &[], &[3]),
            vec![worktree(DEV)],
        ]
        .concat()
    );
}

#[test]
fn a_shell_tab_selects_the_shell_s_row_or_the_nearest_one_shown() {
    let t = shelled();
    let tab = Tab::Terminal(here(), 2);
    let row = |folds: &Folds| {
        let list = rows(&t, folds);
        row_of(&list, &t, &here(), Some(&tab), &at(DEV))
    };
    assert_eq!(row(&Folds::default()), Some(gathered_shell(2)));
    let across_folded = closed(&[across("/api", Heading::Terminals)]);
    assert_eq!(
        row(&across_folded),
        Some(across("/api", Heading::Terminals))
    );
    let mut folds = unfolded();
    folds.set(&across("/api", Heading::Terminals), false);
    assert_eq!(row(&folds), Some(shell(2)));
    folds.set(&worktree(DEV), false);
    assert_eq!(row(&folds), Some(across("/api", Heading::Terminals)));
}

#[test]
fn the_selection_moves_between_a_session_s_row_and_a_shell_s_with_the_tab() {
    let t = shelled();
    let list = rows(&t, &Folds::default());
    let a = Tab::Session(here(), "a".into());
    let one = Tab::Terminal(here(), 1);
    let switch = |selected: Item, before: &Tab, now: &Tab| {
        row_after_switch(&list, &t, Some(&selected), Some(before), now, &at("/api"))
    };
    assert_eq!(
        switch(gathered_session("a"), &a, &one),
        Some(gathered_shell(1))
    );
    assert_eq!(
        switch(gathered_shell(1), &one, &a),
        Some(gathered_session("a"))
    );
    // A shell gone, its row with it, gives way to the tab shown next.
    assert_eq!(
        switch(shell(9), &Tab::Terminal(here(), 9), &a),
        Some(gathered_session("a"))
    );
    assert_eq!(switch(ws("/web"), &one, &a), None);
}

#[test]
fn a_selected_shell_that_ends_gives_way_to_the_shown_tab_s_row() {
    let t = shelled();
    let list = rows(&t, &Folds::default());
    let shown = Tab::Session(here(), "a".into());
    let kept = row_kept(&list, &t, Some(&shell(9)), Some(&shown), &at("/api"));
    assert_eq!(kept, Some(gathered_session("a")));
}

#[test]
fn a_shell_opens_the_directory_it_runs_in() {
    let t = shelled();
    assert_eq!(place_of(&t, &shell(2)), Some(at(DEV)));
    assert_eq!(place_of(&t, &shell(5)), Some(at("/notes")));
    assert_eq!(place_of(&t, &shell(9)), None);
}

#[test]
fn a_neovim_on_no_file_has_its_own_heading_and_one_on_a_file_has_no_row_of_its_own() {
    let mut nvim = sh(6, "nvim", DEV);
    nvim.program = TerminalProgram::Neovim;
    let on_file = TerminalSession {
        cwd: DEV.into(),
        ..editing(7, &format!("{DEV}/a.rs"))
    };
    let t = shelled().with_terminals(&[sh(2, "shell", DEV), nvim, on_file]);
    let w = t.worktrees().find(|w| w.worktree.path == Path::new(DEV));
    let w = w.unwrap();
    assert_eq!(under(&here(), w, Heading::Terminals, &[]), [shell(2)]);
    let editors = Heading::Neovim;
    assert_eq!(under(&here(), w, editors, &[]), [shell(6)]);
    let list = rows(&t, &unfolded());
    assert_eq!(
        row_above(&list, &shell(6)),
        Some(Item::Heading(here(), DEV.into(), editors))
    );
    assert!(!list.contains(&shell(7)));
    assert!(list.contains(&Item::Gathered(Box::new(shell(6)))));
    let mut folds = unfolded();
    folds.set(&across("/api", editors), false);
    folds.set(&Item::Heading(here(), DEV.into(), editors), false);
    let folded = rows(&t, &folds);
    assert!(!folded.contains(&shell(6)));
    assert!(folded.contains(&shell(2)));
    assert_eq!(
        row_of(
            &folded,
            &t,
            &here(),
            Some(&Tab::Terminal(here(), 6)),
            &at(DEV)
        ),
        Some(across("/api", editors))
    );
}

#[test]
fn a_neovim_on_a_file_selects_the_file_s_row_or_while_folded_away_the_files_heading() {
    let t = tree().with_terminals(&[TerminalSession {
        cwd: "/web".into(),
        ..editing(9, "/web/README.md")
    }]);
    let nvim = Tab::Terminal(here(), 9);
    let folded = items(&here(), &t, &Folds::default(), &read_web, &BTreeMap::new());
    assert_eq!(
        row_of(&folded, &t, &here(), Some(&nvim), &at("/web")),
        Some(files_of("/web"))
    );
    let mut folds = Folds::default();
    folds.toggle(&files_of("/web"));
    let open = items(&here(), &t, &folds, &read_web, &BTreeMap::new());
    assert_eq!(
        row_of(&open, &t, &here(), Some(&nvim), &at("/web")),
        Some(file("/web", "/web/README.md", false))
    );
}

#[test]
fn a_command_sits_under_shells_in_the_order_started() {
    let mut claude = sh(7, "claude", DEV);
    claude.program = TerminalProgram::Command;
    let t = shelled().with_terminals(&[sh(2, "shell", DEV), claude]);
    let w = t.worktrees().find(|w| w.worktree.path == Path::new(DEV));
    let w = w.unwrap();
    assert_eq!(
        under(&here(), w, Heading::Terminals, &[]),
        [shell(2), shell(7)]
    );
    let list = rows(&t, &unfolded());
    assert_eq!(row_above(&list, &shell(7)), Some(shell(2)));
}

#[test]
fn folding_a_heading_hides_its_rows_and_leaves_the_other_headings() {
    let mut folds = unfolded();
    folds.set(&shells_of(DEV), false);
    let list = rows(&shelled(), &folds);
    assert!(list.contains(&shells_of(DEV)) && list.contains(&files_of(DEV)));
    assert!(!list.contains(&shell(2)));
}

#[test]
fn a_fold_toggled_twice_is_open_again_and_a_row_that_does_not_fold_is_never_open() {
    let mut folds = Folds::default();
    assert!(folds.is_open(&sessions_of("/api")));
    folds.toggle(&sessions_of("/api"));
    assert!(!folds.is_open(&sessions_of("/api")));
    folds.toggle(&sessions_of("/api"));
    assert!(folds.is_open(&sessions_of("/api")));
    folds.set(&Item::Terminal(here(), 3), true);
    assert!(!folds.is_open(&Item::Terminal(here(), 3)));
}

#[test]
fn a_flat_workspace_holds_its_headings_one_level_higher_than_a_worktree_does() {
    let t = shelled();
    assert_eq!(depth(&t, &ws("/api")), 0);
    assert_eq!(depth(&t, &worktree(DEV)), 1);
    assert_eq!(depth(&t, &shells_of(DEV)), 2);
    assert_eq!(depth(&t, &shell(2)), 3);
    assert_eq!(depth(&t, &shells_of("/tmp")), 1);
    assert_eq!(depth(&t, &shell(4)), 2);
    assert_eq!(depth(&t, &session("z")), 2);
}

#[test]
fn an_opened_session_sits_as_deep_as_any_session_where_it_runs() {
    let t = opening_tree(true);
    assert_eq!(depth(&t, &session("a")), 3);
    assert_eq!(depth(&t, &session("o")), 3);
    assert_eq!(depth(&t, &session("w")), 2);
}

#[test]
fn a_closed_row_gives_way_to_the_one_above_it() {
    let list = rows(&shelled(), &unfolded());
    assert_eq!(
        row_above(&list, &gathered_shell(1)),
        Some(across("/api", Heading::Terminals))
    );
    assert_eq!(row_above(&list, &shell(3)), Some(shell(2)));
    assert_eq!(row_above(&list, &shell(2)), Some(shells_of(DEV)));
    assert_eq!(row_above(&list, &ws("/api")), None);
    assert_eq!(row_above(&list, &shell(9)), None);
}

#[test]
fn shells_are_passed_over_going_from_session_to_session() {
    let t = shelled();
    let shown = Some(Tab::Session(here(), "b".into()));
    let next = next_session(&t, shown.as_ref(), None, true);
    assert_eq!(next.as_deref(), Some("o"));
}

fn listed(id: &str, session_id: &str) -> Session {
    testing::session(id).session_id(session_id).build()
}

#[test]
fn tabs_kept_for_sessions_go_with_them() {
    let sessions = [listed("a08bbcf2", "a08bbcf2-2cbf"), listed("b", "b")];
    let kept: HashSet<Tab> = [
        Tab::Session(here(), "a08bbcf2".into()),
        Tab::Session(here(), "b".into()),
        Tab::Session(here(), "gone".into()),
        Tab::Terminal(here(), 1),
    ]
    .into();
    let expected: HashSet<Tab> = [
        Tab::Session(here(), "a08bbcf2".into()),
        Tab::Session(here(), "b".into()),
        Tab::Terminal(here(), 1),
    ]
    .into();
    assert_eq!(followed(&sessions, &kept), expected);
}
fn editing(id: u128, path: &str) -> TerminalSession {
    TerminalSession {
        program: TerminalProgram::Neovim,
        file: Some(path.into()),
        ..sh(id, "nvim", "/api")
    }
}

#[test]
fn a_session_s_row_opens_the_session_in_its_worktree() {
    let t = tree();
    assert_eq!(
        opens(&session("o"), &t, &[], true),
        Opens::Shows(Tab::Session(here(), "o".into()), Some(at(OAUTH)))
    );
    assert_eq!(
        opens(&Item::Waiting(here(), "b".into()), &t, &[], true),
        Opens::Shows(Tab::Session(here(), "b".into()), Some(at("/api")))
    );
}

#[test]
fn a_worktree_s_row_opens_its_first_session_or_else_a_new_one() {
    let t = tree();
    assert_eq!(
        opens(&worktree(OAUTH), &t, &[], true),
        Opens::Shows(Tab::Session(here(), "o".into()), Some(at(OAUTH)))
    );
    assert_eq!(
        opens(&worktree("/none"), &t, &[], true),
        Opens::Draft("/none".into())
    );
}

#[test]
fn a_file_opens_in_its_viewer_or_in_the_neovim_already_on_it_or_a_new_one() {
    let t = tree();
    let nvim = [editing(9, "/api/a.rs")];
    assert_eq!(
        opens(&file("/api", "/api/logo.png", false), &t, &nvim, true),
        Opens::Shows(
            Tab::Viewer(here(), "/api/logo.png".into()),
            Some(at("/api"))
        )
    );
    assert_eq!(
        opens(&file("/api", "/api/a.rs", false), &t, &nvim, true),
        Opens::Shows(Tab::Terminal(here(), 9), Some(at("/api")))
    );
    assert_eq!(
        opens(&file("/api", "/api/b.rs", false), &t, &nvim, true),
        Opens::Edit("/api".into(), "/api/b.rs".into())
    );
}

#[test]
fn a_document_opens_in_its_viewer_unless_a_neovim_on_it_runs() {
    let t = tree();
    let nvim = [editing(9, "/api/NOTES.md")];
    assert_eq!(
        opens(&file("/api", "/api/README.md", false), &t, &nvim, true),
        Opens::Shows(
            Tab::Viewer(here(), "/api/README.md".into()),
            Some(at("/api"))
        )
    );
    assert_eq!(
        opens(&file("/api", "/api/NOTES.md", false), &t, &nvim, true),
        Opens::Shows(Tab::Terminal(here(), 9), Some(at("/api")))
    );
    assert_eq!(
        opens(&file("/api", "/api/README.md", false), &t, &nvim, false),
        Opens::Edit("/api".into(), "/api/README.md".into())
    );
}

#[test]
fn a_work_machine_s_file_opens_in_neovim_when_it_is_text_and_nowhere_when_not() {
    let t = tree();
    let nvim = [editing(9, "/api/page.html")];
    assert_eq!(
        opens(&file("/api", "/api/page.html", false), &t, &nvim, false),
        Opens::Shows(Tab::Terminal(here(), 9), Some(at("/api")))
    );
    assert_eq!(
        opens(&file("/api", "/api/logo.svg", false), &t, &nvim, false),
        Opens::Edit("/api".into(), "/api/logo.svg".into())
    );
    for path in ["/api/logo.png", "/api/clip.mp4", "/api/paper.pdf"] {
        assert_eq!(
            opens(&file("/api", path, false), &t, &nvim, false),
            Opens::Unavailable,
            "{path}"
        );
    }
    assert_eq!(
        opens(&file("/api", "/api/logo.svg", false), &t, &nvim, true),
        Opens::Shows(
            Tab::Viewer(here(), "/api/logo.svg".into()),
            Some(at("/api"))
        )
    );
}

#[test]
fn a_workspace_a_heading_and_a_directory_fold_rather_than_open() {
    let t = tree();
    let dir = Item::File {
        environment: here(),
        worktree: "/api".into(),
        path: "/api/src".into(),
        dir: true,
    };
    for item in [ws("/api"), sessions_of("/api"), dir] {
        assert_eq!(opens(&item, &t, &[], true), Opens::Fold, "{item:?}");
    }
}

#[test]
fn a_folded_row_unfolds_before_it_opens_whatever_kind_it_is() {
    let folding = [
        ws("/api"),
        worktree(OAUTH),
        sessions_of("/api"),
        files_of("/api"),
        file("/api", "/api/src", true),
    ];
    let mut folds = Folds::default();
    for item in &folding {
        folds.set(item, false);
    }
    for item in &folding {
        assert!(unfolds(item, &folds), "{item:?}");
    }
}

#[test]
fn an_unfolded_row_or_one_that_does_not_fold_opens_as_it_always_does() {
    let mut folds = Folds::default();
    folds.set(&files_of("/api"), true);
    folds.set(&worktree(OAUTH), true);
    folds.set(&session("o"), false);
    for item in [
        ws("/api"),
        worktree(OAUTH),
        sessions_of("/api"),
        files_of("/api"),
        session("a"),
        session("o"),
        Item::Waiting(here(), "a".into()),
        Item::Terminal(here(), 3),
        file("/api", "/api/a.rs", false),
    ] {
        assert!(!unfolds(&item, &folds), "{item:?}");
    }
}

#[test]
fn a_session_has_no_rows_to_fold() {
    assert!(!holds(&session("a")));
    assert!(!holds(&Item::Waiting(here(), "a".into())));
    assert!(holds(&worktree(OAUTH)));
}

#[test]
fn a_row_stands_for_what_windows_show_of_it_a_file_for_its_viewer_and_its_neovim() {
    let nvim = [editing(9, "/api/a.rs"), editing(10, "/api/b.rs")];
    assert_eq!(
        stands_for(&file("/api", "/api/a.rs", false), &nvim),
        [
            Tab::Viewer(here(), "/api/a.rs".into()),
            Tab::Terminal(here(), 9)
        ]
    );
    assert_eq!(
        stands_for(&Item::Waiting(here(), "b".into()), &nvim),
        [Tab::Session(here(), "b".into())]
    );
    assert_eq!(
        stands_for(&Item::Terminal(here(), 3), &nvim),
        [Tab::Terminal(here(), 3)]
    );
    assert!(stands_for(&worktree("/api"), &nvim).is_empty());
}

#[test]
fn a_file_is_edited_while_a_neovim_started_on_it_runs_and_not_for_one_started_elsewhere() {
    let mut elsewhere = sh(3, "nvim", "/api");
    elsewhere.program = TerminalProgram::Neovim;
    let running = [editing(9, "/api/a.rs"), elsewhere];
    assert!(edited(&file("/api", "/api/a.rs", false), &running));
    assert!(!edited(&file("/api", "/api/b.rs", false), &running));
    assert!(!edited(&file("/api", "/api", true), &running));
    assert!(!edited(&Item::Terminal(here(), 9), &running));
}

#[test]
fn a_file_or_worktree_row_copies_its_path_and_what_runs_its_name() {
    let t = tree();
    let shells = [sh(3, "build", "/api")];
    assert_eq!(
        copied(&file("/api", "/api/a.rs", false), &t, &shells),
        Some(Copied::Path("/api/a.rs".into()))
    );
    assert_eq!(
        copied(&worktree(OAUTH), &t, &shells),
        Some(Copied::Path(OAUTH.into()))
    );
    assert_eq!(
        copied(&session("o"), &t, &shells),
        Some(Copied::Name("o".into()))
    );
    assert_eq!(
        copied(&Item::Terminal(here(), 3), &t, &shells),
        Some(Copied::Name("build".into()))
    );
    assert_eq!(copied(&sessions_of("/api"), &t, &shells), None);
}

#[test]
fn a_filter_matches_a_name_whose_letters_come_in_its_order_as_the_pickers_do() {
    let t = shelled();
    let logs = [vec![ws("/notes")], group("/notes", &[], &[shell(5)])].concat();
    assert_eq!(rows(&narrowed(&t, "lgs"), &Folds::default()), logs);
    // A lowercase filter ignores case; one with an uppercase letter keeps it.
    assert_eq!(rows(&narrowed(&t, "LOGS"), &Folds::default()), []);
}

fn said(
    worktree: &str,
    status: Option<tsumugi_model::WorktreeStatus>,
) -> tsumugi_model::Checkpoint {
    tsumugi_model::Checkpoint {
        worktree: worktree.into(),
        comment: String::new(),
        status,
        noted: String::new(),
        updated_ms: 0,
    }
}

#[test]
fn a_filter_naming_a_status_keeps_the_worktrees_in_it_with_all_they_hold() {
    use tsumugi_model::WorktreeStatus::{Completed, InReview};
    let t = tree();
    let checkpoints = [said(OAUTH, Some(InReview)), said("/web", Some(Completed))];
    let review = narrowed_by(&t, "status:in-review", &checkpoints);
    assert_eq!(
        rows(&review, &Folds::default()),
        [
            vec![ws("/api")],
            gathered("/api", &["o"], &[]),
            vec![worktree(OAUTH)],
        ]
        .concat()
    );
    // Either of two statuses, by the short forms too.
    let either = narrowed_by(&t, "status:review status:done", &checkpoints);
    assert_eq!(either.worktrees().count(), 2);
    // Nothing says it is in progress, and a worktree that says nothing is in none.
    assert_eq!(
        narrowed_by(&t, "status:in-progress", &checkpoints)
            .worktrees()
            .count(),
        0
    );
}

#[test]
fn the_rest_of_a_filter_with_a_status_narrows_the_names_as_it_does_alone() {
    use tsumugi_model::WorktreeStatus::InReview;
    let t = tree();
    let checkpoints = [said(OAUTH, Some(InReview)), said("/web", Some(InReview))];
    let both = narrowed_by(&t, "status:in-review web", &checkpoints);
    assert_eq!(both.worktrees().count(), 1);
    assert!(both.workspace_of("/web".as_ref()).is_some());
    // A status that is no status is words to match, as any others.
    assert_eq!(
        narrowed_by(&t, "status:later", &checkpoints),
        narrowed(&t, "status:later")
    );
    assert_eq!(narrowed_by(&t, "", &checkpoints), t);
}

#[test]
fn a_status_chip_adds_its_word_to_the_filter_and_the_same_chip_takes_it_away() {
    use tsumugi_model::WorktreeStatus::{InReview, Todo};
    assert_eq!(status_toggled("", InReview), "status:in-review");
    assert_eq!(status_toggled("app", InReview), "app status:in-review");
    assert_eq!(status_toggled("app status:in-review", InReview), "app");
    assert_eq!(
        status_toggled("status:todo", InReview),
        "status:todo status:in-review"
    );
    assert_eq!(status_toggled("status:review x", InReview), "x");
    assert_eq!(status_toggled("status:todo", Todo), "");
}

const TASK: &str = "/data/projects/p1/tasks/t1";

/// A project of `api` and `web` with one task, whose leader runs in the
/// task's folder and whose worktree of `api` is made inside it.
fn project_and_task() -> (
    Tree,
    tsumugi_model::project::Project,
    tsumugi_model::LocalIssue,
) {
    let tree = repositories()
        .checkout(&format!("{TASK}/api"), "/api", "tsumugi/t1")
        .found(TASK, None)
        .found("/notes", None)
        .session(testing::session("lead").cwd(TASK))
        .session(testing::session("work").cwd(format!("{TASK}/api")))
        .session(testing::session("c").cwd("/web"))
        .session(testing::session("n").cwd("/notes"))
        .build();
    let project = testing::project("p1", "EC")
        .repo("/api")
        .repo("/web")
        .build();
    let task = tsumugi_model::LocalIssue {
        hidden: false,
        number: 0,
        members: Vec::new(),
        id: "t1".into(),
        dir: TASK.into(),
        title: "Add member editing".into(),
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
    };
    (tree, project, task)
}

fn organized_of(
    tree: &Tree,
    folds: &Folds,
    projects: &[tsumugi_model::project::Project],
    issues: &[tsumugi_model::LocalIssue],
) -> Organized {
    organized_with_pages(tree, folds, projects, issues, &[])
}

fn organized_with_pages(
    tree: &Tree,
    folds: &Folds,
    projects: &[tsumugi_model::project::Project],
    issues: &[tsumugi_model::LocalIssue],
    pages: &[Page],
) -> Organized {
    let read = |_: &Path| Vec::new();
    let github = BTreeMap::new();
    let hidden = BTreeSet::new();
    let dirs: Vec<PathBuf> = listed_tasks(issues, projects)
        .into_iter()
        .map(|task| task.dir.clone())
        .collect();
    let repositories: Vec<PathBuf> = projects
        .iter()
        .filter(|p| !p.archived)
        .flat_map(|p| p.repositories.iter().map(|m| m.path.clone()))
        .collect();
    let tree = &apart(tree, &dirs, &repositories);
    let source = Source {
        environment: &here(),
        tree,
        read: &read,
        github: &github,
        issues,
        pages,
        hidden: &hidden,
    };
    organized(&[source], &here(), projects, &[], folds)
}

#[test]
fn worktrees_in_open_or_hidden_issues_stay_beside_the_repository() {
    let api = format!("{TASK}/api");
    let tree = repositories()
        .checkout(&api, "/api", "branch")
        .session(testing::session("worker").cwd(&api))
        .build();
    for hidden in [false, true] {
        let (_, project, mut task) = project_and_task();
        task.hidden = hidden;
        if !hidden {
            task.state = tsumugi_model::LocalIssueState::Open;
        }
        let listed = organized_of(&tree, &Folds::default(), &[project], &[task]);
        assert!(
            listed.rows.contains(&session("worker")),
            "{:?}",
            listed.rows
        );
    }
}

#[test]
fn a_task_groups_each_kind_in_the_folder_and_its_worktree() {
    let (_, project, task) = project_and_task();
    let api = format!("{TASK}/api");
    let sub = format!("{TASK}/sub");
    let mut editor = testing::shell(2, &sub);
    editor.program = TerminalProgram::Neovim;
    let mut work_editor = testing::shell(4, &api);
    work_editor.program = TerminalProgram::Neovim;
    let tree = repositories()
        .checkout(&api, "/api", "branch")
        .found(&sub, None)
        .terminal(testing::shell(1, &sub))
        .terminal(editor)
        .terminal(testing::shell(3, &api))
        .terminal(work_editor)
        .build();
    let pages = [
        Page {
            worktree: sub.clone().into(),
            id: BrowserId::new(),
        },
        Page {
            worktree: api.clone().into(),
            id: BrowserId::new(),
        },
    ];
    let wrap = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let mut folds = Folds::default();
    folds.set(&wrap(worktree(&api)), true);
    let listed = organized_with_pages(&tree, &folds, &[project], &[task], &pages);
    for (root, worktree, id, editor, page) in [
        (TASK, sub.as_str(), 1, 2, &pages[0]),
        (api.as_str(), api.as_str(), 3, 4, &pages[1]),
    ] {
        for (kind, row) in [
            (Heading::Terminals, Item::Terminal(here(), id)),
            (Heading::Neovim, Item::Terminal(here(), editor)),
            (
                Heading::Browser,
                Item::Browser(here(), worktree.into(), page.id),
            ),
        ] {
            assert_eq!(
                parent(&listed.rows, |i| listed.levels[i], &wrap(row)),
                Some(wrap(Item::Heading(here(), root.into(), kind)))
            );
        }
    }
}

fn project_rows_of(
    tree: &Tree,
    folds: &Folds,
    projects: &[tsumugi_model::project::Project],
    issues: &[tsumugi_model::LocalIssue],
) -> Vec<Item> {
    organized_of(tree, folds, projects, issues).rows
}

fn project(id: &str) -> Item {
    Item::Project(here(), id.into())
}

fn part(id: &str, part: ProjectPart) -> Item {
    Item::ProjectPart(here(), id.into(), part)
}

#[test]
fn a_project_lists_its_tasks_and_its_repositories_with_what_each_runs() {
    let (tree, project_, task) = project_and_task();
    let listed = organized_of(
        &tree,
        &Folds::default(),
        std::slice::from_ref(&project_),
        std::slice::from_ref(&task),
    );
    let rows = &listed.rows;
    let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let head = [
        project("p1"),
        part("p1", ProjectPart::Tasks),
        Item::Task(here(), "t1".into()),
        in_task(sessions_of(TASK)),
        in_task(session("lead")),
        in_task(worktree(&format!("{TASK}/api"))),
        part("p1", ProjectPart::Bots),
        part("p1", ProjectPart::Repositories),
        ws("/api"),
    ];
    assert_eq!(rows[..head.len()], head);
    let depth = |item: &Item| listed.levels[item];
    let depths: Vec<usize> = head.iter().map(depth).collect();
    assert_eq!(depths, [0, 1, 2, 3, 4, 3, 1, 1, 2]);
    assert_eq!(parent(rows, depth, &head[3]), Some(head[2].clone()));
    assert_eq!(
        parent(rows, depth, &ws("/web")),
        Some(part("p1", ProjectPart::Repositories))
    );
    assert_eq!(depth(&session("c")), depth(&ws("/web")) + 2);
    let resources = rows
        .iter()
        .position(|row| row == &part("p1", ProjectPart::Resources))
        .unwrap();
    assert!(rows.iter().position(|row| row == &ws("/web")).unwrap() < resources);
    assert_eq!(rows[resources + 1], part("p1", ProjectPart::Issues));
}

#[test]
fn what_no_project_names_is_listed_as_a_project_of_its_own() {
    let (tree, project_, task) = project_and_task();
    let listed = organized_of(&tree, &Folds::default(), &[project_], &[task]);
    let notes = listed
        .rows
        .iter()
        .position(|row| row == &ws("/notes"))
        .unwrap();
    assert_eq!(listed.levels[&ws("/notes")], 0);
    assert_eq!(listed.levels[&listed.rows[notes + 1]], 1);
    let issues = listed
        .rows
        .iter()
        .position(|row| row == &part("p1", ProjectPart::Issues))
        .unwrap();
    assert!(issues < notes);
}

#[test]
fn every_workspace_is_a_project_of_its_own_while_no_project_is_named() {
    let t = tree();
    let rows = project_rows_of(&t, &Folds::default(), &[], &[]);
    assert_eq!(rows[..], rows_of_workspaces(&t)[..]);
    let rows = project_rows_of(&Tree::default(), &Folds::default(), &[], &[]);
    assert!(rows.is_empty());
}

#[test]
fn a_task_saved_and_not_started_is_listed_under_issues_and_started_under_sessions() {
    let (tree, project_, started) = project_and_task();
    let mut saved = started.clone();
    saved.id = "t2".into();
    saved.dir = "/data/projects/p1/tasks/t2".into();
    saved.state = tsumugi_model::LocalIssueState::Open;
    let row = Item::LocalIssue(here(), saved.dir.clone(), saved.id.clone());
    let rows = project_rows_of(&tree, &Folds::default(), &[project_], &[started, saved]);
    let at = |item: &Item| rows.iter().position(|row| row == item).unwrap();
    let t1 = at(&Item::Task(here(), "t1".into()));
    let t2 = at(&row);
    assert!(at(&part("p1", ProjectPart::Tasks)) < t1);
    assert!(t1 < at(&part("p1", ProjectPart::Repositories)));
    assert_eq!(t2, at(&part("p1", ProjectPart::Issues)) + 1);
    assert_eq!(
        opens(&row, &tree, &[], true),
        Opens::LocalIssue(
            Place::at(&here(), "/data/projects/p1/tasks/t2"),
            "t2".into()
        )
    );
}

#[test]
fn a_task_closed_without_being_started_stays_under_issues() {
    let (tree, project_, mut task) = project_and_task();
    task.state = tsumugi_model::LocalIssueState::Closed;
    let row = Item::LocalIssue(here(), task.dir.clone(), task.id.clone());
    let rows = project_rows_of(&tree, &Folds::default(), &[project_], &[task]);
    let at = |item: &Item| rows.iter().position(|row| row == item).unwrap();
    assert_eq!(at(&row), at(&part("p1", ProjectPart::Issues)) + 1);
    assert!(!rows.contains(&Item::Task(here(), "t1".into())));
}

#[test]
fn a_task_closed_after_being_started_stays_under_tasks() {
    let (tree, project_, mut task) = project_and_task();
    task.state = tsumugi_model::LocalIssueState::Closed;
    task.record = Some(tsumugi_model::SessionId::new());
    let row = Item::Task(here(), task.id.clone());
    let rows = project_rows_of(&tree, &Folds::default(), &[project_], &[task]);
    let at = |item: &Item| rows.iter().position(|row| row == item).unwrap();
    assert!(at(&part("p1", ProjectPart::Tasks)) < at(&row));
    assert!(at(&row) < at(&part("p1", ProjectPart::Repositories)));
    assert!(!rows.iter().any(|r| matches!(r, Item::LocalIssue(..))));
}

#[test]
fn an_issue_taken_off_is_listed_under_no_heading_and_the_rest_stay_whatever_their_state() {
    use tsumugi_model::LocalIssueState as S;
    let (tree, project_, base) = project_and_task();
    let task = |id: &str, state: S, was_started: bool, hidden: bool| tsumugi_model::LocalIssue {
        id: id.into(),
        dir: format!("/data/projects/p1/tasks/{id}").into(),
        state,
        record: was_started.then(tsumugi_model::SessionId::new),
        hidden,
        ..base.clone()
    };
    let issues = [
        task("done", S::Done, true, false),
        task("closed", S::Closed, true, false),
        task("failed", S::Failed, true, false),
        task("cancelled", S::Cancelled, false, false),
        task("saved", S::Open, false, false),
        task("gone-done", S::Done, true, true),
        task("gone-saved", S::Open, false, true),
    ];
    let rows = project_rows_of(&tree, &Folds::default(), &[project_], &issues);
    let task_row = |id: &str| Item::Task(here(), id.into());
    let issue_row = |id: &str| {
        Item::LocalIssue(
            here(),
            format!("/data/projects/p1/tasks/{id}").into(),
            id.into(),
        )
    };
    for id in ["done", "closed", "failed"] {
        assert!(rows.contains(&task_row(id)), "{id} is under Tasks");
    }
    for id in ["cancelled", "saved"] {
        assert!(rows.contains(&issue_row(id)), "{id} is under Issues");
    }
    for id in ["gone-done", "gone-saved"] {
        assert!(!rows.contains(&task_row(id)), "{id} is off");
        assert!(!rows.contains(&issue_row(id)), "{id} is off");
    }
}

#[test]
fn an_issue_taken_off_is_not_listed_among_a_repository_s_issues() {
    use tsumugi_model::{LocalIssue, LocalIssueState};
    let tree = tree();
    let issue = |id: &str, hidden: bool| LocalIssue {
        hidden,
        number: 0,
        members: Vec::new(),
        project: None,
        id: id.into(),
        dir: "/api".into(),
        title: id.into(),
        body: String::new(),
        state: LocalIssueState::Done,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    };
    let saved = [issue("on", false), issue("off", true)];
    let listed: Vec<_> = issues_in(&tree, Path::new("/api"), &saved)
        .into_iter()
        .map(|issue| issue.id.as_str())
        .collect();
    assert_eq!(listed, ["on"]);
}

#[test]
fn project_issues_use_the_keepers_issues_and_open_on_that_machine() {
    let (tree, project, mut task) = project_and_task();
    let remote = EnvironmentId::new("remote");
    task.state = tsumugi_model::LocalIssueState::Open;
    let mut other = task.clone();
    other.id = "other".into();
    other.project = Some("another".into());
    let remote_issues = [task.clone(), other];
    let local_issues = [task.clone()];
    let read = |_: &Path| Vec::new();
    let github = BTreeMap::new();
    let hidden = BTreeSet::new();
    let source = |environment, issues| Source {
        environment,
        tree: &tree,
        read: &read,
        github: &github,
        issues,
        pages: &[],
        hidden: &hidden,
    };
    let local = here();
    let rows = organized(
        &[
            source(&local, &local_issues),
            source(&remote, &remote_issues),
        ],
        &remote,
        &[project],
        &[],
        &Folds::default(),
    )
    .rows;
    let row = Item::LocalIssue(remote.clone(), task.dir.clone(), task.id.clone());
    assert!(rows.contains(&row));
    assert!(
        !rows
            .iter()
            .any(|item| matches!(item, Item::LocalIssue(_, _, id) if id == "other"))
    );
    assert_eq!(
        opens(&row, &tree, &[], false),
        Opens::LocalIssue(Place::at(&remote, task.dir), task.id)
    );
}

#[test]
fn a_project_lists_its_own_resources_under_its_resources_heading() {
    let (tree, mut project_, _) = project_and_task();
    project_.folder = "/data/projects/p1".into();
    let kept = |id: &str, project: &str| tsumugi_model::Resource {
        id: id.into(),
        project: project.into(),
        target: "https://a.dev".into(),
        label: None,
        note: None,
    };
    let resources = [kept("r1", "/data/projects/p1"), kept("r2", "/api")];
    let read = |_: &Path| Vec::new();
    let github = BTreeMap::new();
    let hidden = BTreeSet::new();
    let source = Source {
        environment: &here(),
        tree: &tree,
        read: &read,
        github: &github,
        issues: &[],
        pages: &[],
        hidden: &hidden,
    };
    let listed = organized(
        &[source],
        &here(),
        &[project_],
        &resources,
        &Folds::default(),
    );
    let row = Item::Resource(here(), "p1".into(), "r1".into());
    let at = |item: &Item| listed.rows.iter().position(|r| r == item).unwrap();
    assert_eq!(at(&row), at(&part("p1", ProjectPart::Resources)) + 1);
    assert_eq!(listed.levels[&row], 2);
    assert!(
        !listed
            .rows
            .contains(&Item::Resource(here(), "p1".into(), "r2".into())),
        "a repository's own resource is not the project's"
    );
}

const BOT: &str = "/data/projects/p1/bots/b1";

#[test]
fn a_bot_s_only_home_chat_folds_into_its_row() {
    let (_, project_, task) = project_and_task();
    let tree = repositories()
        .found(BOT, None)
        .session(testing::session("home").cwd(BOT))
        .build();
    let project_ = tsumugi_model::project::Project {
        bots: testing::project("p1", "EC")
            .bot("b1", "Reviewer", BOT)
            .build()
            .bots,
        ..project_
    };
    let listed = organized_of(&tree, &Folds::default(), &[project_], &[task]);
    let rows = &listed.rows;
    let bot = Item::Bot(here(), "p1".into(), "b1".into());
    let at = |item: &Item| rows.iter().position(|row| row == item).unwrap();
    assert_eq!(rows[at(&part("p1", ProjectPart::Bots)) + 1], bot);
    assert_eq!(listed.levels[&bot], 2);
    assert!(
        !rows.contains(&session("home")),
        "its one Home Chat has no row under it: the bot's row stands for it"
    );
    assert!(
        !rows.contains(&ws(BOT)),
        "a bot's home is no project of its own"
    );
}

#[test]
fn a_task_a_bot_queued_is_one_row_under_tasks_and_not_listed_again_under_the_bot() {
    let (_, project_, mut task) = project_and_task();
    task.bot = Some("b1".into());
    task.requester = Some(tsumugi_model::Requester {
        session: tsumugi_model::SessionId::new(),
        bot: Some("b1".into()),
        name: "Reviewer".into(),
        holder: None,
    });
    let tree = repositories()
        .found(BOT, None)
        .session(testing::session("home").cwd(BOT))
        .session(testing::session("again").cwd(BOT))
        .checkout(&format!("{TASK}/api"), "/api", "tsumugi/t1")
        .found(TASK, None)
        .session(testing::session("lead").cwd(TASK))
        .build();
    let bots = testing::project("p1", "EC")
        .bot("b1", "Reviewer", BOT)
        .build()
        .bots;
    let project_ = tsumugi_model::project::Project { bots, ..project_ };
    let listed = organized_of(&tree, &Folds::default(), &[project_], &[task]);
    let rows = &listed.rows;
    let row = Item::Task(here(), "t1".into());
    assert_eq!(rows.iter().filter(|r| **r == row).count(), 1);
    let at = |item: &Item| rows.iter().position(|r| r == item).unwrap();
    let bot = Item::Bot(here(), "p1".into(), "b1".into());
    assert!(at(&part("p1", ProjectPart::Tasks)) < at(&row));
    assert!(
        at(&row) < at(&part("p1", ProjectPart::Bots)),
        "it is listed with the tasks, before the bots"
    );
    assert!(
        at(&bot) < at(&session("again")),
        "the bot lists its Home Chats"
    );
}

#[test]
fn a_bot_with_several_home_chats_lists_each_under_its_row() {
    let (_, project_, _) = project_and_task();
    let tree = repositories()
        .found(BOT, None)
        .session(testing::session("home").cwd(BOT))
        .session(testing::session("again").cwd(BOT))
        .build();
    let bots = testing::project("p1", "EC")
        .bot("b1", "Reviewer", BOT)
        .build()
        .bots;
    let project_ = tsumugi_model::project::Project { bots, ..project_ };
    let mut folds = Folds::default();
    let listed = organized_of(&tree, &folds, std::slice::from_ref(&project_), &[]);
    let bot = Item::Bot(here(), "p1".into(), "b1".into());
    let at = |item: &Item| listed.rows.iter().position(|row| row == item).unwrap();
    assert_eq!(listed.rows[at(&bot) + 1], session("home"));
    assert_eq!(listed.rows[at(&bot) + 2], session("again"));
    assert_eq!(listed.levels[&session("home")], 3);
    assert_eq!(
        listed
            .rows
            .iter()
            .filter(|row| **row == session("home"))
            .count(),
        1
    );
    folds.set(&bot, false);
    let listed = organized_of(&tree, &folds, &[project_], &[]);
    assert!(listed.rows.contains(&bot) && !listed.rows.contains(&session("home")));
}

#[test]
fn a_bot_without_a_home_chat_stands_alone() {
    let (tree, project_, _) = project_and_task();
    let bots = testing::project("p1", "EC")
        .bot("b1", "Reviewer", BOT)
        .build()
        .bots;
    let project_ = tsumugi_model::project::Project { bots, ..project_ };
    let listed = organized_of(
        &tree,
        &Folds::default(),
        std::slice::from_ref(&project_),
        &[],
    );
    let bot = Item::Bot(here(), "p1".into(), "b1".into());
    let at = listed.rows.iter().position(|row| *row == bot).unwrap();
    assert!(
        listed
            .rows
            .get(at + 1)
            .is_none_or(|next| listed.levels[next] < 3)
    );
    assert!(super::sole_home_chat(&tree, &project_.bots[0]).is_none());
}

#[test]
fn a_project_s_repositories_fold_under_their_heading() {
    let (tree, project_, _) = project_and_task();
    let mut folds = Folds::default();
    folds.set(&part("p1", ProjectPart::Repositories), false);
    let rows = project_rows_of(&tree, &folds, &[project_], &[]);
    assert!(rows.contains(&part("p1", ProjectPart::Repositories)));
    assert!(!rows.contains(&ws("/api")));
    assert!(!rows.contains(&ws("/web")));
}

#[test]
fn rows_of_two_environments_are_listed_under_the_project_that_names_them() {
    let here_tree = repositories().build();
    let there_tree = testing::tree()
        .session(testing::session("far").cwd("/far"))
        .checkout("/far", "/far", "main")
        .build();
    let project_ = testing::project("p1", "EC")
        .repo("/api")
        .repo_in("/far", "there")
        .build();
    let read = |_: &Path| Vec::new();
    let github = BTreeMap::new();
    let hidden = BTreeSet::new();
    let there = EnvironmentId::new("there");
    let source = |environment, tree| Source {
        environment,
        tree,
        read: &read,
        github: &github,
        issues: &[],
        pages: &[],
        hidden: &hidden,
    };
    let listed = organized(
        &[source(&here(), &here_tree), source(&there, &there_tree)],
        &here(),
        &[project_],
        &[],
        &Folds::default(),
    );
    let far = Item::Workspace(there.clone(), "/far".into());
    let at = |item: &Item| listed.rows.iter().position(|row| row == item).unwrap();
    assert!(at(&far) < at(&part("p1", ProjectPart::Resources)));
    assert_eq!(listed.levels[&far], 2);
    assert_eq!(
        listed.rows.iter().filter(|row| **row == far).count(),
        1,
        "listed under its project alone"
    );
}

fn rows_of_workspaces(tree: &Tree) -> Vec<Item> {
    items(
        &here(),
        tree,
        &Folds::default(),
        &|_| Vec::new(),
        &BTreeMap::new(),
    )
}

#[test]
fn a_project_without_repositories_lists_no_repositories_heading_until_it_has_one() {
    let headings = |project: tsumugi_model::project::Project| {
        project_rows_of(&Tree::default(), &Folds::default(), &[project], &[])
    };
    let bare = testing::project("p1", "Home").build();
    assert_eq!(
        headings(bare),
        [
            project("p1"),
            part("p1", ProjectPart::Tasks),
            part("p1", ProjectPart::Bots),
            part("p1", ProjectPart::Resources),
            part("p1", ProjectPart::Issues),
        ]
    );
    // One whose repository is not listed yet, as on a machine that cannot be
    // reached, has it all the same.
    let with_one = testing::project("p1", "Home").repo("/api").build();
    assert!(headings(with_one).contains(&part("p1", ProjectPart::Repositories)));
}

#[test]
fn a_repository_in_two_projects_is_listed_under_both_with_what_runs_in_it() {
    let (tree, first, _) = project_and_task();
    let second = testing::project("p2", "Admin").repo("/web").build();
    let mut folds = Folds::default();
    let listed = organized_of(&tree, &folds, &[first, second.clone()], &[]);
    let rows = &listed.rows;
    let again = |item: Item| Item::InProject("p2".into(), Box::new(item));
    let at = rows.iter().position(|row| row == &project("p2")).unwrap();
    assert_eq!(rows[at + 3], part("p2", ProjectPart::Repositories));
    assert_eq!(rows[at + 4], again(ws("/web")));
    assert_eq!(rows[at + 5], again(files_of("/web")));
    assert_eq!(rows[at + 6], again(sessions_of("/web")));
    assert_eq!(rows[at + 7], again(session("c")));
    assert_eq!(rows[at + 4].own(), &ws("/web"));
    assert_eq!(listed.levels[&rows[at + 7]], listed.levels[&session("c")]);
    assert!(
        rows.contains(&ws("/web")),
        "its first project lists it as its own"
    );
    folds.set(&again(ws("/web")), false);
    let rows = project_rows_of(&tree, &folds, &[project_and_task().1, second], &[]);
    assert!(!rows.contains(&again(session("c"))));
    assert!(
        rows.contains(&session("c")),
        "folded apart from its own row"
    );
}

#[test]
fn a_task_s_folder_and_its_worktrees_are_listed_under_the_task_alone() {
    let (tree, project, task) = project_and_task();
    let rows = project_rows_of(&tree, &Folds::default(), &[project], &[task]);
    let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let api = format!("{TASK}/api");
    assert!(!rows.contains(&ws(TASK)));
    assert!(rows.contains(&in_task(worktree(&api))));
    assert!(!rows.contains(&in_task(session("work"))));
    assert!(!rows.contains(&worktree(&api)), "not in its repository");
    assert!(!rows.contains(&session("work")));
    assert!(!rows.contains(&gathered_session("work")));
    let at = rows.iter().position(|row| row == &ws("/api")).unwrap();
    assert_eq!(
        rows[at + 1],
        files_of("/api"),
        "the repository shows its own checkout's files"
    );
    assert!(rows.contains(&ws("/web")));
}

#[test]
fn a_task_s_parallel_worktree_is_listed_under_the_task() {
    let (_, project, task) = project_and_task();
    let parallel = format!("{TASK}/api-extra");
    let tree = repositories()
        .checkout(&format!("{TASK}/api"), "/api", "tsumugi/t1")
        .checkout(&parallel, "/api", "tsumugi/t1-extra")
        .session(testing::session("extra").cwd(&parallel))
        .build();
    let rows = project_rows_of(&tree, &Folds::default(), &[project], &[task]);
    let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
    assert!(rows.contains(&in_task(worktree(&parallel))));
    assert!(
        !rows.contains(&worktree(&parallel)),
        "not in its repository"
    );
}

#[test]
fn a_project_s_repository_stands_for_its_main_checkout_and_lists_its_worktrees_beside_it() {
    let (_, project, task) = project_and_task();
    let tree = repositories()
        .checkout(&format!("{TASK}/api"), "/api", "tsumugi/t1")
        .session(testing::session("main").cwd("/api"))
        .session(testing::session("mine").cwd(OAUTH))
        .session(testing::session("work").cwd(format!("{TASK}/api")))
        .build();
    let listed = organized_of(&tree, &Folds::default(), &[project], &[task]);
    let rows = &listed.rows;
    let at = |item: &Item| rows.iter().position(|row| row == item).unwrap();
    assert_eq!(rows[at(&ws("/api")) + 1], files_of("/api"));
    assert!(at(&session("main")) < at(&ws(OAUTH)));
    assert!(at(&ws(OAUTH)) < at(&session("mine")));
    assert_eq!(listed.levels[&ws(OAUTH)], listed.levels[&ws("/api")]);
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row, Item::Worktree(..) | Item::Gathered(_)))
    );
    assert!(!rows.contains(&ws(&format!("{TASK}/api"))));
    let repositories = [PathBuf::from("/api")];
    let apart = apart(&tree, &[TASK.into()], &repositories);
    let api = apart.workspace_of(Path::new("/api")).unwrap();
    assert_eq!(api.branch.as_deref(), Some("main"));
    assert_eq!(api.sessions().count(), 1, "the main checkout's work alone");
}

#[test]
fn a_repository_whose_main_checkout_alone_runs_beside_a_task_shows_it_straight_under_it() {
    let (_, project, task) = project_and_task();
    let tree = repositories()
        .checkout(&format!("{TASK}/api"), "/api", "tsumugi/t1")
        .session(testing::session("main").cwd("/api"))
        .session(testing::session("work").cwd(format!("{TASK}/api")))
        .build();
    let apart = apart(&tree, &[TASK.into()], &[]);
    let api = apart.workspace_of(Path::new("/api")).unwrap();
    assert!(api.flat());
    assert_eq!(api.worktrees[0].worktree.branch.as_deref(), Some("main"));
    let rows = project_rows_of(&tree, &Folds::default(), &[project], &[task]);
    assert!(!rows.contains(&worktree("/api")));
    assert!(rows.contains(&session("main")));
    assert!(!rows.contains(&session("work")));
}

#[test]
fn a_task_of_an_archived_project_leaves_its_worktrees_in_their_repository() {
    let (tree, mut project, task) = project_and_task();
    project.archived = true;
    let rows = project_rows_of(&tree, &Folds::default(), &[project], &[task]);
    assert!(rows.contains(&worktree(&format!("{TASK}/api"))));
}

#[test]
fn an_archived_project_is_not_listed_and_its_repositories_are_listed_as_projects_of_their_own() {
    let (tree, mut project_, _) = project_and_task();
    project_.archived = true;
    let listed = organized_of(&tree, &Folds::default(), &[project_], &[]);
    assert!(!listed.rows.contains(&project("p1")));
    assert_eq!(listed.levels[&ws("/api")], 0);
}

#[test]
fn a_folded_project_lists_nothing_under_it() {
    let (tree, project_, task) = project_and_task();
    let mut folds = Folds::default();
    folds.set(&project("p1"), false);
    let rows = project_rows_of(&tree, &folds, &[project_], &[task]);
    assert_eq!(rows[0], project("p1"));
    assert!(!matches!(rows[1], Item::ProjectPart(..)));
}

#[test]
fn a_project_whose_name_matches_the_filter_keeps_all_it_holds() {
    let (tree, project_, _) = project_and_task();
    let projects = [project_];
    let kept = narrowed_with_projects(&tree, "EC", &[], &projects, &here(), &here());
    assert!(kept.workspace_of(Path::new("/api")).is_some());
    assert!(kept.workspace_of(Path::new("/web")).is_some());
    assert!(kept.workspace_of(Path::new("/notes")).is_none());
    let narrowed = narrowed_with_projects(&tree, "zzz", &[], &projects, &here(), &here());
    assert!(narrowed.workspaces.is_empty());
}

#[test]
fn a_row_under_a_task_stands_for_what_it_lists() {
    let row = Item::InTask("t1".into(), Box::new(session("work")));
    assert_eq!(stands_for(&row, &[]), [Tab::Session(here(), "work".into())]);
}

#[test]
fn a_task_s_worktree_holds_its_files() {
    let (tree, project, task) = project_and_task();
    let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let api = format!("{TASK}/api");
    let mut folds = Folds::default();
    folds.set(&in_task(worktree(&api)), true);
    let listed = organized_of(&tree, &folds, &[project], &[task]);
    let files = in_task(files_of(&api));
    assert!(listed.rows.contains(&files));
    assert_eq!(
        listed.levels[&files],
        listed.levels[&in_task(worktree(&api))] + 1
    );
}

#[test]
fn a_task_groups_folder_work_and_hides_worktree_contents_until_opened() {
    let (_, project, task) = project_and_task();
    let api = format!("{TASK}/api");
    let sub = format!("{TASK}/notes");
    let tree = repositories()
        .checkout(&api, "/api", "tsumugi/t1")
        .found(TASK, None)
        .found(&sub, None)
        .session(testing::session("lead").cwd(TASK))
        .session(testing::session("notes").cwd(&sub))
        .session(testing::session("work").cwd(&api))
        .build();
    let wrap = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let heading = wrap(sessions_of(TASK));
    let worktree = wrap(worktree(&api));
    let listed = organized_of(
        &tree,
        &Folds::default(),
        std::slice::from_ref(&project),
        std::slice::from_ref(&task),
    );
    assert_eq!(listed.rows.iter().filter(|row| **row == heading).count(), 1);
    assert_eq!(
        parent(&listed.rows, |i| listed.levels[i], &wrap(session("notes"))),
        Some(heading.clone())
    );
    assert!(!listed.rows.contains(&wrap(session("work"))));
    let mut folds = Folds::default();
    folds.set(&worktree, true);
    folds.set(&heading, false);
    let listed = organized_of(&tree, &folds, &[project], &[task]);
    assert!(!listed.rows.contains(&wrap(session("lead"))));
    assert_eq!(
        row_of(
            &listed.rows,
            &tree,
            &here(),
            Some(&Tab::Session(here(), "notes".into())),
            &at(&sub)
        ),
        Some(heading)
    );
    let work_heading = wrap(sessions_of(&api));
    assert_eq!(
        parent(&listed.rows, |i| listed.levels[i], &work_heading),
        Some(worktree)
    );
    assert_eq!(
        parent(&listed.rows, |i| listed.levels[i], &wrap(session("work"))),
        Some(work_heading)
    );
}
