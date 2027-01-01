//! Arranging the tree from its rows: what the actions do, and what the rows
//! look like once they have.

use tsumugi_model::State;

use crate::actions::Action;
use crate::console::Probe;
use crate::content::Area;
use crate::effect::Effect;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{here, listed, session, session_tab, shell, show, snapshot, worktree};
use crate::tree::nav::Item;

use super::{Hide, Organize, Sort};

/// The repository `/r` whose worktrees `/r/b` (a done session), `/r/a` (a
/// working one) and `/r/c` (nothing) are listed in that order after the main
/// checkout, a shell running in `/r/d`.
fn repository() -> Scenario {
    repository_in(Vec::new())
}

/// [`repository`], with `projects` listed beside it.
fn repository_in(projects: Vec<tsumugi_model::project::Project>) -> Scenario {
    Scenario::new()
        .event(
            snapshot()
                .with(|work| work.tree.projects = projects)
                .listed(
                    listed()
                        .session(session("sb").cwd("/r/b").started_ms(100).state(State::Done))
                        .session(
                            session("sa")
                                .cwd("/r/a")
                                .started_ms(900)
                                .state(State::Working),
                        )
                        .terminal(shell(7, "/r/d"))
                        .found("/r/b", Some(worktree("/r/b", "/r", "b")))
                        .found("/r/a", Some(worktree("/r/a", "/r", "a")))
                        .found("/r/d", Some(worktree("/r/d", "/r", "d")))
                        .worktree(worktree("/r", "/r", "main"))
                        .worktree(worktree("/r/b", "/r", "b"))
                        .worktree(worktree("/r/a", "/r", "a"))
                        .worktree(worktree("/r/c", "/r", "c"))
                        .worktree(worktree("/r/d", "/r", "d")),
                ),
        )
        .send(Msg::Focus(Area::Sidebar))
}

pub(super) fn perform(action: Action) -> Msg {
    Msg::Perform {
        action,
        key: None,
        probe: Box::new(Probe::default()),
    }
}

fn on(run: Scenario, row: Item, action: Action) -> Scenario {
    run.send(Msg::TreeSelect(Some(row))).send(perform(action))
}

fn worktree_row(path: &str) -> Item {
    Item::Worktree(here(), path.into())
}

/// The worktrees' rows, top to bottom, by directory name.
fn worktree_rows(run: &Scenario) -> Vec<String> {
    run.state()
        .tree
        .rows()
        .iter()
        .filter_map(|row| match row {
            Item::Worktree(_, path) => path.file_name().map(|f| f.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

fn kept(run: &Scenario) -> Option<Organize> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::KeepOrganize(organize) => Some(organize.clone()),
        _ => None,
    })
}

#[test]
fn pinning_a_worktree_puts_its_row_first_among_its_workspaces_and_keeps_the_arrangement() {
    let before = worktree_rows(&repository());
    assert_ne!(before[0], "c", "{before:?}");

    let run = on(repository(), worktree_row("/r/c"), Action::WorkspacePin);

    assert_eq!(worktree_rows(&run)[0], "c");
    let written = kept(&run).expect("kept for the next run");
    assert!(written.is_pinned(&here(), std::path::Path::new("/r/c")));
}

#[test]
fn pinning_again_unpins_and_the_row_goes_back() {
    let run = on(repository(), worktree_row("/r/c"), Action::WorkspacePin);
    let run = on(run, worktree_row("/r/c"), Action::WorkspacePin);

    assert_ne!(worktree_rows(&run)[0], "c");
    assert!(
        !kept(&run)
            .unwrap()
            .is_pinned(&here(), std::path::Path::new("/r/c"))
    );
}

#[test]
fn a_workspace_is_pinned_from_its_own_row() {
    let run = on(
        repository(),
        Item::Workspace(here(), "/r".into()),
        Action::WorkspacePin,
    );

    assert!(
        kept(&run)
            .unwrap()
            .is_pinned(&here(), std::path::Path::new("/r"))
    );
}

#[test]
fn a_row_that_cannot_be_pinned_does_nothing() {
    let run = on(
        repository(),
        Item::Session(here(), "sa".into()),
        Action::WorkspacePin,
    );

    assert!(kept(&run).is_none());
}

#[test]
fn the_sort_steps_through_the_orders_and_says_which_it_is() {
    let run = repository().send(perform(Action::TreeSort));

    assert_eq!(run.state().tree.organize.sort, Sort::Activity);
    assert_eq!(kept(&run).unwrap().sort, Sort::Activity);
    assert!(
        run.state()
            .chrome
            .status
            .line
            .as_deref()
            .is_some_and(|l| l.contains("activity"))
    );
    let run = run.send(perform(Action::TreeSort));
    assert_eq!(run.state().tree.organize.sort, Sort::Name);
    assert_eq!(&worktree_rows(&run)[..3], ["a", "b", "c"]);
}

#[test]
fn by_activity_the_worktree_written_to_last_is_first() {
    let run = repository().send(perform(Action::TreeSort));

    let rows = worktree_rows(&run);
    let at = |name: &str| rows.iter().position(|r| r == name).unwrap();
    assert!(at("a") < at("b"), "{rows:?}");
}

#[test]
fn hiding_idle_leaves_out_the_worktrees_where_nothing_runs_but_keeps_their_sessions_listed() {
    let run = repository().send(perform(Action::TreeHideIdle));

    let rows = worktree_rows(&run);
    assert!(rows.contains(&"a".to_string()), "{rows:?}");
    assert!(rows.contains(&"d".to_string()), "a terminal runs there");
    assert!(!rows.contains(&"b".to_string()), "{rows:?}");
    assert!(!rows.contains(&"c".to_string()), "{rows:?}");
    assert!(
        run.state()
            .tree
            .rows()
            .iter()
            .any(|r| matches!(r, Item::Gathered(g) if **g == Item::Session(here(), "sb".into()))),
        "the workspace still lists every session of all its worktrees"
    );
    assert!(kept(&run).unwrap().hide.idle);
}

#[test]
fn each_hide_filter_toggles_on_and_off_by_itself() {
    let mut run = repository();
    for (action, on) in [
        (
            Action::TreeHideSleeping,
            (|h: Hide| h.sleeping) as fn(Hide) -> bool,
        ),
        (Action::TreeHideIdle, |h: Hide| h.idle),
        (Action::TreeHideMain, |h: Hide| h.main),
    ] {
        run = run.send(perform(action.clone()));
        assert!(on(run.state().tree.organize.hide), "{action:?} on");
        run = run.send(perform(action.clone()));
        assert!(!on(run.state().tree.organize.hide), "{action:?} off");
    }
}

#[test]
fn what_was_kept_comes_back_without_undoing_what_was_arranged_since() {
    let mut earlier = Organize::default();
    earlier.toggle_pin(&here(), std::path::Path::new("/r/c"));
    earlier.sort = Sort::Name;
    let run = on(repository(), worktree_row("/r/a"), Action::WorkspacePin)
        .send(Msg::OrganizeRestored(earlier));

    let organize = &run.state().tree.organize;
    assert!(organize.is_pinned(&here(), std::path::Path::new("/r/c")));
    assert!(organize.is_pinned(&here(), std::path::Path::new("/r/a")));
    assert_eq!(organize.sort, Sort::Name);
}

#[test]
fn revealing_the_current_session_selects_its_row_unfolding_the_way_to_it() {
    let run = repository()
        .send(show(session_tab("sa")))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));

    assert_eq!(
        run.state().tree.selected,
        Some(Item::Session(here(), "sa".into()))
    );
    assert!(
        run.state()
            .tree
            .rows()
            .contains(&Item::Session(here(), "sa".into()))
    );
}

/// [`repository`] with `/r` a repository of the projects `p1` and `p2`.
fn in_two_projects() -> Scenario {
    let projects = vec![
        tsumugi_model::testing::project("p1", "EC")
            .repo("/r")
            .build(),
        tsumugi_model::testing::project("p2", "Admin")
            .repo("/r")
            .build(),
    ];
    repository_in(projects)
}

#[test]
fn a_session_in_two_projects_is_revealed_under_the_one_the_cursor_is_in_or_else_the_first() {
    let own = Item::Session(here(), "sa".into());
    let again = Item::InProject("p2".into(), Box::new(own.clone()));
    let cases = [
        (None, own.clone()),
        (Some(Item::Project(here(), "p1".into())), own.clone()),
        (Some(Item::Project(here(), "p2".into())), again.clone()),
    ];
    for (cursor, want) in cases {
        let run = in_two_projects()
            .send(show(session_tab("sa")))
            .send(Msg::TreeSelect(cursor.clone()))
            .send(perform(Action::TreeRevealCurrent));
        assert_eq!(run.state().tree.selected, Some(want.clone()), "{cursor:?}");
        assert!(run.state().tree.rows().contains(&want), "{cursor:?}");
    }
}

#[test]
fn revealing_a_worktree_a_filter_leaves_out_shows_it_again() {
    let run = repository()
        .send(perform(Action::TreeHideIdle))
        .send(show(session_tab("sb")))
        .send(perform(Action::TreeRevealCurrent));

    assert!(
        worktree_rows(&run).contains(&"b".to_string()),
        "{:?}",
        worktree_rows(&run)
    );
    assert_eq!(
        run.state().tree.selected,
        Some(Item::Session(here(), "sb".into()))
    );
}

#[test]
fn with_nothing_shown_there_is_nothing_to_reveal_and_it_says_so() {
    let run = repository().send(perform(Action::TreeRevealCurrent));

    assert!(
        run.state()
            .chrome
            .status
            .line
            .as_deref()
            .is_some_and(|l| l.contains("Nothing"))
    );
}

const BOT: &str = "/data/projects/p1/bots/b1";

/// The project `p1` with the bot `b1`, whose Home Chat `chat` runs in its
/// home when `chatting` says so.
pub(super) fn a_bot(chatting: bool) -> Scenario {
    a_bot_chatting(if chatting { &["chat"] } else { &[] })
}

/// The same bot with a Home Chat for each of `chats`.
pub(super) fn a_bot_chatting(chats: &[&str]) -> Scenario {
    Scenario::new().event(bot_listing(chats))
}

/// What the work host lists of the same bot with a Home Chat for each of
/// `chats`.
pub(super) fn bot_listing(chats: &[&str]) -> tsumugi_protocol::testing::SnapshotBuilder {
    let mut listed = listed().found(BOT, None);
    for chat in chats {
        listed = listed.session(session(chat).cwd(BOT));
    }
    snapshot()
        .with(|work| {
            work.tree.projects = vec![
                tsumugi_model::testing::project("p1", "EC")
                    .bot("b1", "Reviewer", BOT)
                    .build(),
            ];
        })
        .listed(listed.build())
}

pub(super) fn bot_row() -> Item {
    Item::Bot(here(), "p1".into(), "b1".into())
}

#[test]
fn bot_terminals_share_headings_across_subfolders_and_reveal_even_file_editors() {
    use crate::content::Tab;
    use crate::tree::nav::Heading;
    use tsumugi_model::TerminalProgram;

    let memory = format!("{BOT}/memory");
    let mut command = shell(2, BOT);
    command.program = TerminalProgram::Command;
    let mut editor = shell(3, BOT);
    editor.program = TerminalProgram::Neovim;
    let mut file = shell(4, memory.clone());
    file.program = TerminalProgram::Neovim;
    file.file = Some(format!("{BOT}/MEMORY.md").into());
    let listing =
        listed()
            .outside_git()
            .terminals([shell(1, BOT), command, editor, file, shell(5, memory)]);
    let mut run = Scenario::new().event(bot_listing(&[]).listed(listing.build()));
    let heading = |kind| Item::Heading(here(), BOT.into(), kind);
    for id in [1, 4, 5, 2, 3] {
        let kind = if matches!(id, 3 | 4) {
            Heading::Neovim
        } else {
            Heading::Terminals
        };
        run = run
            .send(show(Tab::Terminal(here(), id)))
            .send(Msg::TreeSelect(None))
            .send(perform(Action::TreeRevealCurrent));
        let tree = &run.state().tree;
        let row = Item::Terminal(here(), id);
        assert_eq!(tree.selected.as_ref(), Some(&row));
        let rows = tree.rows();
        assert_eq!(rows.iter().filter(|r| **r == row).count(), 1);
        let at = rows.iter().position(|r| r == &row).unwrap();
        let parent = rows[..at]
            .iter()
            .rev()
            .find(|r| matches!(r, Item::Heading(..)));
        assert_eq!(parent, Some(&heading(kind)));
    }
    let rows = run.state().tree.rows();
    let at = rows.iter().position(|r| r == &bot_row()).unwrap();
    assert_eq!(rows[at + 1], heading(Heading::Terminals));
    assert_eq!(rows[at + 5], heading(Heading::Neovim));
    let run = run.send(Msg::TreeActiveOnly);
    assert!(run.state().tree.rows().contains(&bot_row()));
    assert!(run.state().tree.rows().contains(&Item::Terminal(here(), 3)));
}

#[test]
fn a_folded_bot_terminal_stands_at_its_nearest_visible_ancestor_until_revealed() {
    use crate::content::Tab;
    use crate::tree::nav::Heading;

    let listing = listed()
        .outside_git()
        .terminal(shell(7, format!("{BOT}/memory")));
    let tab = Tab::Terminal(here(), 7);
    let mut run = Scenario::new()
        .event(bot_listing(&[]).listed(listing.build()))
        .send(show(tab.clone()))
        .send(perform(Action::TreeRevealCurrent));
    for row in [
        Item::Heading(here(), BOT.into(), Heading::Terminals),
        bot_row(),
    ] {
        run = run.send(Msg::TreeFold {
            row: row.clone(),
            open: false,
        });
        let state = run.state();
        assert_eq!(
            crate::tree::standing_row(&state.tree, state.hosts.work(&here()), &tab),
            Some(row)
        );
    }
    let run = run.send(perform(Action::TreeRevealCurrent));
    assert!(run.state().tree.rows().contains(&Item::Terminal(here(), 7)));
    assert_eq!(run.state().tree.selected, Some(Item::Terminal(here(), 7)));
}

#[test]
fn bot_terminal_headings_are_absent_when_empty() {
    let run = a_bot(false).send(Msg::TreeFold {
        row: bot_row(),
        open: true,
    });
    assert!(
        !run.state().tree.rows().iter().any(
            |row| matches!(row, Item::Heading(_, path, _) if path == std::path::Path::new(BOT))
        )
    );
}

#[test]
fn a_bot_s_only_home_chat_is_revealed_as_its_bot_s_row() {
    let run = a_bot(true)
        .send(show(session_tab("chat")))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));
    assert_eq!(run.state().tree.selected, Some(bot_row()));
    assert!(
        !run.state()
            .tree
            .rows()
            .contains(&Item::Session(here(), "chat".into()))
    );
}

#[test]
fn a_bot_s_row_stops_its_only_home_chat() {
    let on_bot = || {
        a_bot(true)
            .send(Msg::TreeSelect(Some(bot_row())))
            .send(Msg::Focus(Area::Sidebar))
    };
    let run = on_bot().send(perform(Action::SessionStop));
    assert!(
        matches!(&run.state().overlays.confirm,Some(crate::overlay::confirm::Ask::Stop(_,s)) if s.id=="chat")
    );
    let run = run.send(Msg::ConfirmAnswer(true));
    assert!(
        matches!(run.last_effects(),[Effect::Host{request:tsumugi_protocol::Request::Stop{session},..}] if session.id=="chat")
    );
}

#[test]
fn a_bot_s_home_chat_is_revealed_under_its_bot_while_it_has_several() {
    let run = a_bot_chatting(&["chat", "other"])
        .send(show(session_tab("chat")))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));
    let want = Item::Session(here(), "chat".into());
    assert_eq!(run.state().tree.selected, Some(want.clone()));
    let rows = run.state().tree.rows();
    let at = rows.iter().position(|row| *row == want).unwrap();
    assert_eq!(rows[at - 1], bot_row());
}

#[test]
fn a_bot_is_made_from_its_project_and_changed_reset_or_deleted_from_its_row() {
    let made = a_bot(false)
        .send(Msg::TreeSelect(Some(Item::Project(here(), "p1".into()))))
        .send(perform(Action::BotAdd));
    let sheet = made.state().overlays.bot_sheet.clone().unwrap();
    assert_eq!((sheet.project.as_str(), sheet.bot), ("p1", None));
    let on_bot = || a_bot(true).send(Msg::TreeSelect(Some(bot_row())));
    let edited = on_bot().send(perform(Action::BotEdit));
    let sheet = edited.state().overlays.bot_sheet.clone().unwrap();
    assert_eq!(sheet.bot.as_deref(), Some("b1"));
    let reset = on_bot().send(perform(Action::BotReset));
    assert_eq!(
        reset.last_effects(),
        [Effect::NewBotChat {
            environment: here(),
            id: "b1".into(),
            name: "Reviewer".into(),
            force: false,
        }]
    );
    let tidying = on_bot().send(perform(Action::BotTidy));
    assert_eq!(
        tidying.last_effects(),
        [Effect::ChangeProject {
            environment: here(),
            ask: tsumugi_protocol::Ask::TidyBot {
                id: "b1".into(),
                end_chat: false
            },
        }]
    );
    let ending = on_bot().send(perform(Action::BotTidyEnd));
    assert_eq!(
        ending.last_effects(),
        [Effect::ChangeProject {
            environment: here(),
            ask: tsumugi_protocol::Ask::TidyBot {
                id: "b1".into(),
                end_chat: true
            },
        }]
    );
    assert!(
        a_bot(false)
            .send(Msg::TreeSelect(Some(bot_row())))
            .send(perform(Action::BotTidyEnd))
            .last_effects()
            .is_empty()
    );
    let from_palette = on_bot()
        .send(Msg::PickerOpen)
        .send(Msg::PickerQuery(">bot.tidy_end".into()))
        .send(Msg::PickerChoose(0));
    assert!(
        from_palette
            .last_effects()
            .contains(&ending.last_effects()[0])
    );
    let deleting = on_bot().send(perform(Action::BotDelete));
    assert!(matches!(
        deleting.state().overlays.confirm.as_ref(),
        Some(crate::overlay::confirm::Ask::DeleteBot { name, .. }) if name == "Reviewer"
    ));
}

#[test]
fn a_new_home_chat_that_waits_for_the_user_is_asked_about_and_ended_only_on_yes() {
    let waiting = crate::overlay::confirm::Ask::NewBotChat {
        environment: here(),
        id: "b1".into(),
        name: "Reviewer".into(),
        what: "a permission".into(),
    };
    let (_, title, text, _) = waiting.dialog();
    let asking = || a_bot(true).send(Msg::Confirm(Box::new(waiting.clone())));
    assert!(title.contains("Reviewer"), "{title}");
    assert!(
        text.contains("a permission"),
        "it names what it waits for: {text}"
    );
    let yes = asking().send(Msg::ConfirmAnswer(true));
    assert_eq!(
        yes.last_effects(),
        [Effect::NewBotChat {
            environment: here(),
            id: "b1".into(),
            name: "Reviewer".into(),
            force: true,
        }]
    );
    let no = asking().send(Msg::ConfirmAnswer(false));
    assert!(
        no.last_effects().is_empty(),
        "no leaves the Home Chat as it is"
    );
}

#[test]
fn opening_a_bot_shows_its_home_chat_running_or_asks_the_work_host_for_one() {
    let open = || Msg::OpenRow {
        item: bot_row(),
        how: None,
        take_keys: true,
    };
    let run = a_bot(false).send(open());
    // The panel also reads what the bot's home keeps, which asks the host
    // to watch it.
    assert_eq!(
        run.last_effects()
            .iter()
            .filter(|e| !matches!(e, Effect::Host { .. }))
            .collect::<Vec<_>>(),
        [&Effect::ChangeProject {
            environment: here(),
            ask: tsumugi_protocol::Ask::OpenBotChat {
                id: "b1".into(),
                fresh: false,
                force: false
            },
        }]
    );
    let run = a_bot(true).send(open());
    assert_eq!(
        run.state().content.active(),
        Some(&session_tab("chat")),
        "the one running is shown"
    );
}

/// The bot's Home Chat appears, the user having asked for it with another
/// session shown and done `then` since.
fn chat_appears_after(then: Option<Msg>) -> Scenario {
    let chats = |chats: &[&str]| {
        let mut all = listed()
            .found(BOT, None)
            .session(session("other").cwd("/r"));
        for chat in chats {
            all = all.session(session(chat).cwd(BOT).show());
        }
        all.build()
    };
    a_bot(false)
        .event(tsumugi_protocol::testing::patch(1).listed(chats(&[])))
        .send(show(session_tab("other")))
        .send(Msg::OpenRow {
            item: bot_row(),
            how: None,
            take_keys: true,
        })
        .send_all(then)
        .event(tsumugi_protocol::testing::patch(2).listed(chats(&["chat"])))
}

#[test]
fn a_home_chat_asked_for_comes_to_the_front_unless_the_user_went_elsewhere() {
    let run = chat_appears_after(None);
    assert_eq!(run.state().content.active(), Some(&session_tab("chat")));
    assert_eq!(run.state().content.focus, Area::Prompt);
    let away = chat_appears_after(Some(Msg::Focus(Area::Details)));
    assert_eq!(away.state().content.active(), Some(&session_tab("other")));
    assert!(
        away.state()
            .content
            .windows
            .shows_anywhere(&session_tab("chat"))
    );
}

/// `/r` a repository of the project `p1`, whose task `t1` works in its
/// worktree `/tasks/t1/r`, synced into `/r` when `synced` says so.
fn a_task_at_work(synced: bool) -> Scenario {
    let task = tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 0,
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
    };
    let sync = tsumugi_model::project::Sync {
        repository: "/r".into(),
        task: "t1".into(),
        alias: "r".into(),
        worktree: "/tasks/t1/r".into(),
        before: tsumugi_model::project::SyncBefore {
            branch: Some("main".into()),
            head: "abc".into(),
        },
        tree: None,
        error: None,
    };
    Scenario::new().event(
        snapshot()
            .with(|work| {
                work.tree.projects = vec![
                    tsumugi_model::testing::project("p1", "EC")
                        .repo("/r")
                        .build(),
                ];
                work.tree.local_issues = vec![task];
                if synced {
                    work.tree.syncs = vec![sync];
                }
            })
            .listed(
                listed()
                    .session(session("work").cwd("/tasks/t1/r"))
                    .session(session("lead").cwd("/tasks/t1"))
                    .session(session("sub").cwd("/tasks/t1/notes"))
                    .session(session("other").cwd("/tasks/t1/other"))
                    .terminal(shell(7, "/tasks/t1/r"))
                    .terminal(tsumugi_model::TerminalSession {
                        program: tsumugi_model::TerminalProgram::Neovim,
                        ..shell(8, "/tasks/t1/r")
                    })
                    .found("/tasks/t1", None)
                    .found("/tasks/t1/notes", None)
                    .found(
                        "/tasks/t1/other",
                        Some(worktree("/tasks/t1/other", "/other", "branch")),
                    )
                    .found(
                        "/tasks/t1/r",
                        Some(worktree("/tasks/t1/r", "/r", "tsumugi/t1")),
                    )
                    .found("/r", Some(worktree("/r", "/r", "main"))),
            ),
    )
}

#[test]
fn clicking_one_task_worktree_folds_it_without_affecting_its_sibling_or_folder() {
    let wrap = |item| Item::InTask("t1".into(), Box::new(item));
    let first = wrap(Item::Worktree(here(), "/tasks/t1/r".into()));
    let second = wrap(Item::Worktree(here(), "/tasks/t1/other".into()));
    let run = a_task_at_work(false)
        .send(Msg::RowClicked(first.clone()))
        .send(Msg::RowClicked(second.clone()));
    let rows = run.state().tree.rows();
    assert!(rows.contains(&wrap(Item::Session(here(), "lead".into()))));
    assert!(rows.contains(&wrap(Item::Session(here(), "work".into()))));
    assert!(rows.contains(&wrap(Item::Terminal(here(), 7))));
    assert!(rows.contains(&wrap(Item::Session(here(), "other".into()))));
    let folded = run.send(Msg::RowClicked(first.clone()));
    let rows = folded.state().tree.rows();
    assert!(!rows.contains(&wrap(Item::Session(here(), "work".into()))));
    assert!(!rows.contains(&wrap(Item::Terminal(here(), 7))));
    assert!(!rows.contains(&wrap(Item::Heading(
        here(),
        "/tasks/t1/r".into(),
        crate::tree::nav::Heading::Sessions,
    ))));
    assert!(!rows.contains(&wrap(Item::Heading(
        here(),
        "/tasks/t1/r".into(),
        crate::tree::nav::Heading::Terminals,
    ))));
    assert!(!rows.contains(&wrap(Item::Heading(
        here(),
        "/tasks/t1/r".into(),
        crate::tree::nav::Heading::Files
    ))));
    assert!(rows.contains(&wrap(Item::Session(here(), "lead".into()))));
    assert!(rows.contains(&wrap(Item::Session(here(), "other".into()))));
    assert!(folded.state().tree.folds.is_open(&second));
    let reopened = folded.send(Msg::RowClicked(first));
    assert!(
        reopened
            .state()
            .tree
            .rows()
            .contains(&wrap(Item::Session(here(), "work".into())))
    );
}

#[test]
fn a_task_s_worktree_is_not_the_repository_s_even_while_synced() {
    for synced in [false, true] {
        let run = a_task_at_work(synced).send(Msg::TreeFold {
            row: Item::InTask(
                "t1".into(),
                Box::new(Item::Worktree(here(), "/tasks/t1/r".into())),
            ),
            open: true,
        });
        let view = &run.state().tree;
        let r = view
            .narrowed(&here())
            .workspace_of(std::path::Path::new("/r"))
            .unwrap();
        assert!(r.flat(), "synced: {synced}");
        assert_eq!(r.worktrees[0].worktree.path, std::path::Path::new("/r"));
        assert!(r.sessions().next().is_none(), "synced: {synced}");
        assert!(r.worktrees[0].terminals.is_empty(), "synced: {synced}");
        let in_task = |item: Item| Item::InTask("t1".into(), Box::new(item));
        let rows = view.rows();
        assert!(rows.contains(&in_task(Item::Session(here(), "work".into()))));
        assert!(rows.contains(&in_task(Item::Terminal(here(), 7))));
        assert!(!rows.contains(&Item::Session(here(), "work".into())));
        assert!(!rows.iter().any(|row| matches!(row, Item::Gathered(_))));
    }
}

#[test]
fn a_session_in_a_task_s_worktree_is_revealed_under_its_task() {
    let run = a_task_at_work(false)
        .send(show(session_tab("work")))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));
    let want = Item::InTask("t1".into(), Box::new(Item::Session(here(), "work".into())));
    assert_eq!(run.state().tree.selected, Some(want.clone()));
    assert!(run.state().tree.rows().contains(&want));
}

#[test]
fn revealing_task_work_opens_only_its_ancestors() {
    let wrap = |item| Item::InTask("t1".into(), Box::new(item));
    let heading = |path: &str| {
        wrap(Item::Heading(
            here(),
            path.into(),
            crate::tree::nav::Heading::Sessions,
        ))
    };
    let folder = heading("/tasks/t1");
    let first = wrap(Item::Worktree(here(), "/tasks/t1/r".into()));
    let second = wrap(Item::Worktree(here(), "/tasks/t1/other".into()));
    let sibling_heading = heading("/tasks/t1/other");
    let run = a_task_at_work(false)
        .send(Msg::TreeFold {
            row: folder.clone(),
            open: false,
        })
        .send(Msg::TreeFold {
            row: sibling_heading.clone(),
            open: false,
        })
        .send(show(session_tab("work")))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));
    assert!(run.state().tree.folds.is_open(&first));
    assert!(!run.state().tree.folds.is_open(&folder));
    assert!(!run.state().tree.folds.is_open(&sibling_heading));
    assert!(!run.state().tree.folds.is_open(&second));
    assert!(
        run.state()
            .tree
            .rows()
            .contains(&wrap(Item::Session(here(), "work".into())))
    );
    let run = run
        .send(Msg::TreeFold {
            row: first.clone(),
            open: false,
        })
        .send(show(session_tab("sub")))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));
    assert!(run.state().tree.folds.is_open(&folder));
    assert!(!run.state().tree.folds.is_open(&first));
    assert!(!run.state().tree.folds.is_open(&second));
    assert!(!run.state().tree.folds.is_open(&sibling_heading));
    assert!(
        run.state()
            .tree
            .rows()
            .contains(&wrap(Item::Session(here(), "sub".into())))
    );
}

#[test]
fn revealing_a_task_neovim_opens_its_heading_without_opening_terminals() {
    let wrap = |item| Item::InTask("t1".into(), Box::new(item));
    let heading = |kind| wrap(Item::Heading(here(), "/tasks/t1/r".into(), kind));
    let nvim = heading(crate::tree::nav::Heading::Neovim);
    let terminals = heading(crate::tree::nav::Heading::Terminals);
    let run = a_task_at_work(false)
        .send(Msg::TreeFold {
            row: nvim.clone(),
            open: false,
        })
        .send(Msg::TreeFold {
            row: terminals.clone(),
            open: false,
        })
        .send(show(crate::content::Tab::Terminal(here(), 8)))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::TreeRevealCurrent));
    assert!(run.state().tree.folds.is_open(&nvim));
    assert!(!run.state().tree.folds.is_open(&terminals));
    assert!(
        run.state()
            .tree
            .rows()
            .contains(&wrap(Item::Terminal(here(), 8)))
    );
}

#[test]
fn the_project_cursor_shows_resources_without_a_worktree() {
    let run = repository_in(vec![
        tsumugi_model::testing::project("p", "Shop")
            .repo("/r")
            .folder("/projects/p")
            .build(),
    ])
    .send(Msg::TreeSelect(Some(Item::Project(here(), "p".into()))));
    assert_eq!(run.state().details.shown.project.as_deref(), Some("p"));
}

#[test]
fn closing_a_bot_hides_its_chat_and_a_bot_without_one_has_nothing_to_end() {
    for chatting in [true, false] {
        let run = a_bot(chatting)
            .send(show(session_tab("chat")))
            .send(Msg::TreeSelect(Some(bot_row())))
            .send(Msg::Focus(Area::Sidebar))
            .send(perform(Action::CursorClose));
        assert_eq!(run.state().content.active().is_none(), chatting);
        assert!(!run.last_effects().iter().any(|effect| matches!(
            effect,
            Effect::Host {
                request: tsumugi_protocol::Request::Stop { .. },
                ..
            } | Effect::ChangeProject { .. }
                | Effect::EndShell { .. }
        )));
        if !chatting {
            let run = run.send(perform(Action::SessionStop));
            assert!(run.state().overlays.confirm.is_none());
            assert!(!run.last_effects().iter().any(|effect| matches!(
                effect,
                Effect::Host {
                    request: tsumugi_protocol::Request::Stop { .. },
                    ..
                } | Effect::ChangeProject { .. }
                    | Effect::EndShell { .. }
            )));
        }
    }
}
