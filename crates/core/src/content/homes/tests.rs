use std::path::{Path, PathBuf};
use std::time::Duration;

use tsumugi_model::testing::project;
use tsumugi_model::{LocalIssue, LocalIssueState};
use tsumugi_protocol::testing::SnapshotBuilder;

use crate::actions::Action;
use crate::content::{Area, Content, Tab};
use crate::effect::Effect;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{
    here, listed, session, session_tab, show, show_in, snapshot, there, worktree,
};
use crate::tree::nav::{Heading, Item, ProjectPart};

const FOLDER: &str = "/data/p1";
const BOT: &str = "/data/p1/bots/b1";
const TASK: &str = "/data/p1/tasks/t1";

fn task() -> LocalIssue {
    LocalIssue {
        id: "t1".into(),
        number: 1,
        dir: TASK.into(),
        title: "Add login".into(),
        body: String::new(),
        state: LocalIssueState::Running,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        project: Some("p1".into()),
        members: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        hidden: false,
        requester: None,
    }
}

/// What the host lists at `seq`: a project with the repository `/api`, a bot
/// and a task, and a repository no project names, with a session for each of
/// `sessions` in the directory beside it.
fn listing(seq: u64, sessions: &[(&str, &str)]) -> SnapshotBuilder {
    let api = format!("{TASK}/api");
    let mut list = listed()
        .outside_git()
        .found("/api", Some(worktree("/api", "/api", "main")))
        .found("/web", Some(worktree("/web", "/web", "main")))
        .found("/web-x", Some(worktree("/web-x", "/web", "x")))
        .found("/api-y", Some(worktree("/api-y", "/api", "y")))
        .found(api.as_str(), Some(worktree(api.as_str(), "/api", "t1")))
        .kept("/api")
        .kept("/web");
    for (id, cwd) in sessions {
        list = list.session(session(id).cwd(*cwd));
    }
    snapshot()
        .seq(seq)
        .with(|work| {
            work.tree.projects = vec![
                project("p1", "EC")
                    .repo("/api")
                    .bot("b1", "Reviewer", BOT)
                    .folder(FOLDER)
                    .build(),
            ];
            work.tree.local_issues = vec![task()];
        })
        .listed(list)
}

fn window(sessions: &[(&str, &str)]) -> Scenario {
    Scenario::new()
        .send(Msg::ContentOpened {
            kept: Content::<Tab>::default().kept(crate::content::kept_name),
            scratch: "/scratch".into(),
        })
        .event(listing(1, sessions))
}

fn bot_row() -> Item {
    Item::Bot(here(), "p1".into(), "b1".into())
}

fn project_row() -> Item {
    Item::Project(here(), "p1".into())
}

fn heading(path: &str) -> Item {
    Item::Heading(here(), path.into(), Heading::Browser)
}

fn page_row(tab: &Tab) -> Item {
    let Tab::Browser {
        environment,
        worktree,
        id,
    } = tab
    else {
        panic!("{tab:?}")
    };
    Item::Browser(environment.clone(), worktree.clone(), *id)
}

fn home(tab: &Tab) -> &Path {
    match tab {
        Tab::Browser { worktree, .. } => worktree,
        _ => panic!("{tab:?}"),
    }
}

/// The page opened from what is shown, with the keys there.
fn open_from_shown(run: Scenario) -> (Scenario, Tab) {
    opened(run.send(Msg::Focus(Area::Console)))
}

/// The page opened from the tree's row `row`.
fn open_from_row(run: Scenario, row: Item) -> (Scenario, Tab) {
    opened(
        run.send(Msg::Focus(Area::Sidebar))
            .send(Msg::TreeSelect(Some(row))),
    )
}

fn opened(run: Scenario) -> (Scenario, Tab) {
    let run = run.send(Msg::Window(Action::BrowserOpen));
    let page = run.state().content.active().cloned().unwrap();
    (run, page)
}

fn rows(run: &Scenario) -> &[Item] {
    run.state().tree.rows()
}

fn at(run: &Scenario, row: &Item) -> usize {
    rows(run)
        .iter()
        .position(|r| r == row)
        .unwrap_or_else(|| panic!("{row:?} is not among {:#?}", rows(run)))
}

/// `page` is listed below the Browser heading of its home, under `under`.
fn assert_under(run: &Scenario, page: &Tab, under: &Item) {
    let heading = heading(home(page).to_str().unwrap());
    assert_eq!(rows(run)[at(run, &page_row(page)) - 1], heading);
    let tree = &run.state().tree;
    assert_eq!(tree.parent(&heading).as_ref(), Some(under));
    assert_eq!(tree.parent(&page_row(page)), Some(heading));
}

fn looks(run: &Scenario) -> Vec<(PathBuf, Duration)> {
    run.last_effects()
        .iter()
        .filter_map(|effect| match effect {
            Effect::LookForPageHome { path, after, .. } => Some((path.clone(), *after)),
            _ => None,
        })
        .collect()
}

fn answered(path: &str, there: Option<bool>) -> Msg {
    Msg::PageHomeLookedFor {
        environment: here(),
        path: path.into(),
        there,
    }
}

fn is_open(run: &Scenario, page: &Tab) -> bool {
    run.state().content.shows_in_any_layout(page)
}

#[test]
fn a_page_opened_from_a_bot_its_home_chat_or_its_start_screen_hangs_under_the_bot() {
    let chat = window(&[("chat", BOT)]).send(show_in(session_tab("chat"), BOT));
    let start = window(&[]).send(show(Tab::BotHome {
        environment: here(),
        project: "p1".into(),
        bot: "b1".into(),
    }));
    for (run, page) in [
        open_from_shown(chat),
        open_from_shown(start),
        open_from_row(window(&[("chat", BOT)]), bot_row()),
        open_from_row(window(&[]), bot_row()),
        open_from_row(window(&[("chat", BOT), ("other", BOT)]), bot_row()),
    ] {
        assert_eq!(home(&page), Path::new(BOT));
        assert_under(&run, &page, &bot_row());
        assert_eq!(
            rows(&run)
                .iter()
                .filter(|r| r.own() == &page_row(&page))
                .count(),
            1
        );
    }
}

#[test]
fn a_page_opened_from_a_project_s_row_hangs_under_the_project_and_no_other_worktree() {
    for row in [
        project_row(),
        Item::ProjectPart(here(), "p1".into(), ProjectPart::Tasks),
        Item::ProjectPart(here(), "p1".into(), ProjectPart::Bots),
    ] {
        // Shown beside it is a worktree the project has nothing to do with.
        let run = window(&[("w", "/web")]).send(show_in(session_tab("w"), "/web"));
        let (run, page) = open_from_row(run, row);
        assert_eq!(home(&page), Path::new(FOLDER));
        assert_under(&run, &page, &project_row());
    }
}

#[test]
fn a_page_opened_from_a_task_hangs_under_the_task_while_nothing_runs_there_too() {
    let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let row = Item::Task(here(), "t1".into());
    for sessions in [&[][..], &[("lead", TASK)]] {
        let (run, page) = open_from_row(window(sessions), row.clone());
        assert_eq!(home(&page), Path::new(TASK));
        let at = at(&run, &in_task(page_row(&page)));
        assert_eq!(rows(&run)[at - 1], in_task(heading(TASK)));
    }
}

#[test]
fn a_page_opened_from_nothing_listed_hangs_under_the_scratch_folder() {
    let (run, page) = opened(window(&[("w", "/web")]).send(Msg::TreeSelect(None)));
    assert_eq!(home(&page), Path::new("/scratch"));
    assert_under(&run, &page, &Item::Workspace(here(), "/scratch".into()));
}

#[test]
fn a_page_opened_from_another_page_hangs_beside_it() {
    let run = window(&[]).send(show(Tab::browser(here(), BOT)));
    let (_, page) = open_from_shown(run);
    assert_eq!(home(&page), Path::new(BOT));
}

#[test]
fn a_worktree_with_a_page_open_stays_listed_where_it_was_while_nothing_runs_in_it() {
    let api = format!("{TASK}/api");
    for path in ["/web-x", "/api-y", api.as_str()] {
        let run = window(&[("a", path)]).send(show_in(session_tab("a"), path));
        let (run, page) = open_from_shown(run);
        let own = |run: &Scenario| -> Vec<Item> {
            rows(run)
                .iter()
                .filter(|r| {
                    r.own() == &page_row(&page)
                        || matches!(r.own(), Item::Worktree(_, p) | Item::Workspace(_, p)
                            if p == Path::new(path))
                })
                .cloned()
                .collect()
        };
        let before = own(&run);
        assert!(before.len() >= 2, "{before:?}");
        let run = run.event(listing(2, &[]));
        assert_eq!(own(&run), before, "{path}");
    }
}

#[test]
fn opening_a_page_unfolds_the_way_to_it_and_leaves_the_cursor() {
    let folded = |row| Msg::TreeFold { row, open: false };
    let bots = Item::ProjectPart(here(), "p1".into(), ProjectPart::Bots);
    let page = Tab::browser(here(), BOT);
    let run = window(&[("chat", BOT)])
        .send(folded(bot_row()))
        .send(folded(bots))
        .send(folded(project_row()))
        .send(Msg::TreeSelect(Some(project_row())))
        .send(Msg::OpenBehind(page.clone()));
    assert_under(&run, &page, &bot_row());
    assert_eq!(run.state().tree.selected, Some(project_row()));
    // Folded away again, it stays so.
    let run = run.send(folded(bot_row())).event(listing(2, &[]));
    assert!(!rows(&run).contains(&page_row(&page)));

    // A repository where nothing runs starts folded.
    let page = Tab::browser(here(), "/web");
    let run = window(&[]);
    assert_eq!(
        rows(&run).iter().filter(|r| **r == heading("/web")).count(),
        0
    );
    let run = run.send(Msg::OpenBehind(page.clone()));
    assert_under(&run, &page, &Item::Workspace(here(), "/web".into()));
}

#[test]
fn the_cursor_follows_a_page_shown_to_its_row_wherever_it_hangs() {
    let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
    let api = format!("{TASK}/api");
    for (path, wrap) in [
        (BOT, false),
        (FOLDER, false),
        ("/api", false),
        ("/api-y", false),
        ("/web", false),
        (TASK, true),
        (api.as_str(), true),
    ] {
        let page = Tab::browser(here(), path);
        let row = match wrap {
            true => in_task(page_row(&page)),
            false => page_row(&page),
        };
        let sessions = [("w", "/web"), ("y", "/api-y"), ("t", api.as_str())];
        let run = window(&sessions)
            .send(show_in(session_tab("w"), "/web"))
            .send(Msg::OpenBehind(page.clone()))
            .send(Msg::TreeSelect(Some(Item::Session(here(), "w".into()))))
            .send(show(page.clone()));
        assert_eq!(run.state().tree.selected, Some(row.clone()), "{path}");
        // Its row opens its tab.
        let run = run
            .send(show_in(session_tab("w"), "/web"))
            .send(Msg::RowClicked(row.clone()));
        assert_eq!(run.state().content.active(), Some(&page), "{path}");
        // The keys coming into the tree go to it, folded away or not.
        let run = run
            .send(Msg::Focus(Area::Console))
            .send(Msg::TreeFold {
                row: match wrap {
                    true => in_task(heading(path)),
                    false => heading(path),
                },
                open: false,
            })
            .send(Msg::TreeSelect(None))
            .send(Msg::Window(Action::WindowTop));
        assert_eq!(run.state().tree.selected, Some(row), "{path}");
    }
}

#[test]
fn the_cursor_goes_to_the_bot_s_or_the_project_s_row_while_the_page_s_is_folded_away() {
    for (path, holder) in [(BOT, bot_row()), (FOLDER, project_row())] {
        let page = Tab::browser(here(), path);
        let run = window(&[("w", "/web")])
            .send(show_in(session_tab("w"), "/web"))
            .send(Msg::OpenBehind(page.clone()))
            .send(Msg::TreeFold {
                row: holder.clone(),
                open: false,
            })
            .send(Msg::TreeSelect(None))
            .send(show(page));
        assert_eq!(run.state().tree.selected, Some(holder));
    }
}

#[test]
fn a_page_whose_worktree_leaves_the_listing_stays_until_the_host_says_it_is_gone() {
    let page = Tab::browser(here(), "/web-x");
    let run = window(&[("x", "/web-x")]).send(Msg::OpenBehind(page.clone()));
    assert_eq!(looks(&run), []);
    let run = run.event(listing(2, &[]));
    assert_eq!(looks(&run), [("/web-x".into(), Duration::ZERO)]);
    assert!(is_open(&run, &page));
    // Asked once at a time.
    let run = run.event(listing(3, &[]));
    assert_eq!(looks(&run), []);
    for there in [Some(true), None] {
        let run = window(&[("x", "/web-x")])
            .send(Msg::OpenBehind(page.clone()))
            .event(listing(2, &[]))
            .send(answered("/web-x", there));
        assert!(is_open(&run, &page));
        let again = looks(&run);
        assert_eq!(again.len(), 1);
        assert!(again[0].1 > Duration::ZERO, "not asked in a tight loop");
    }
    let run = run.send(answered("/web-x", Some(false)));
    assert!(!is_open(&run, &page));
    assert!(run.state().content.pages().is_empty(), "its view is freed");
    assert_eq!(looks(&run), []);
    assert_eq!(
        run.state().chrome.status.line.as_deref(),
        Some("web-x is gone; closed its browser pages")
    );
    assert!(
        !rows(&run)
            .iter()
            .any(|r| matches!(r.own(), Item::Worktree(_, p) if p == Path::new("/web-x")))
    );
}

#[test]
fn an_answer_that_comes_after_the_worktree_is_listed_again_closes_nothing() {
    let page = Tab::browser(here(), "/web-x");
    let run = window(&[("x", "/web-x")])
        .send(Msg::OpenBehind(page.clone()))
        .event(listing(2, &[]))
        .event(listing(3, &[("again", "/web-x")]))
        .send(answered("/web-x", Some(false)));
    assert!(is_open(&run, &page));
}

#[test]
fn a_page_of_a_directory_never_seen_is_not_closed_for_its_absence() {
    let page = Tab::browser(here(), "/never");
    let run = window(&[])
        .send(Msg::OpenBehind(page.clone()))
        .send(answered("/never", Some(false)));
    assert!(is_open(&run, &page));
    assert_under(&run, &page, &Item::Workspace(here(), "/never".into()));
}

#[test]
fn the_pages_of_a_deleted_worktree_close_in_the_layout_shown_and_in_those_put_away() {
    let sessions = [("x", "/web-x"), ("a", "/api")];
    let (away, shown) = (
        Tab::browser(here(), "/web-x"),
        Tab::browser(here(), "/web-x"),
    );
    let other = Tab::browser(here(), "/web");
    let elsewhere = Tab::browser(there(), "/web-x");
    let open = || {
        window(&sessions)
            .send(show_in(away.clone(), "/web-x"))
            .send(show_in(session_tab("a"), "/api"))
            .send(Msg::OpenBehind(shown.clone()))
            .send(Msg::OpenBehind(other.clone()))
            .send(Msg::OpenBehind(elsewhere.clone()))
    };
    let run = open();
    assert!(!run.state().content.windows.shows_anywhere(&away));
    assert!(run.state().content.windows.shows_anywhere(&shown));
    let by_this_window = open().send(Msg::WorktreeDeleted {
        environment: here(),
        path: "/web-x".into(),
        result: Ok(Default::default()),
    });
    let by_another = run
        .event(listing(2, &[("a", "/api")]))
        .send(answered("/web-x", Some(false)));
    for run in [by_this_window, by_another] {
        assert!(!is_open(&run, &away) && !is_open(&run, &shown));
        assert!(is_open(&run, &other) && is_open(&run, &elsewhere));
    }
    let refused = open().send(Msg::WorktreeDeleted {
        environment: here(),
        path: "/web-x".into(),
        result: Err("it is locked".into()),
    });
    assert!(is_open(&refused, &away) && is_open(&refused, &shown));
}

#[test]
fn the_pages_of_a_task_s_folder_and_worktree_close_once_the_task_s_folder_goes() {
    let api = format!("{TASK}/api");
    let pages = [Tab::browser(here(), TASK), Tab::browser(here(), &api)];
    let run = window(&[("lead", TASK), ("work", &api)])
        .send(Msg::OpenBehind(pages[0].clone()))
        .send(Msg::OpenBehind(pages[1].clone()))
        .event(listing(2, &[]));
    assert_eq!(looks(&run).len(), 2);
    let run = run.send(answered(TASK, Some(false)));
    assert!(pages.iter().all(|page| !is_open(&run, page)));
    assert_eq!(
        run.state().chrome.status.line.as_deref(),
        Some("Add login is gone; closed its browser pages")
    );
}

#[test]
fn a_page_stays_while_its_host_is_silent_fails_to_list_or_has_listed_nothing_yet() {
    let page = Tab::browser(here(), "/web-x");
    // The host came back and has not listed anything yet.
    let run = window(&[("x", "/web-x")])
        .send(Msg::OpenBehind(page.clone()))
        .event(snapshot().seq(2));
    assert_eq!(looks(&run), []);
    assert!(is_open(&run, &page));
    // It cannot list the sessions.
    let run = window(&[("x", "/web-x")])
        .send(Msg::OpenBehind(page.clone()))
        .tell(tsumugi_protocol::TreeChange::Failing {
            error: Some("no terminal host".into()),
        });
    assert_eq!(looks(&run), []);
    assert!(is_open(&run, &page));
    // It lists nothing, and does not answer.
    let run = window(&[("x", "/web-x")])
        .send(Msg::OpenBehind(page.clone()))
        .event(snapshot().seq(2).listed(listed()))
        .send(answered("/web-x", None))
        .event(snapshot().seq(3).listed(listed()));
    assert!(is_open(&run, &page));
}

#[test]
fn a_bot_s_page_stays_when_its_home_chat_is_switched() {
    let (run, page) =
        open_from_shown(window(&[("chat", BOT)]).send(show_in(session_tab("chat"), BOT)));
    // Between the two chats nothing runs in the bot's home.
    let run = run.event(listing(2, &[]));
    assert_eq!(looks(&run), []);
    assert_under(&run, &page, &bot_row());
    let run = run
        .send(answered(BOT, Some(false)))
        .event(listing(3, &[("fresh", BOT)]));
    assert!(is_open(&run, &page));
    assert_under(&run, &page, &bot_row());
}
