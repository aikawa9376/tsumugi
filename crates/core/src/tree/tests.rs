use crate::testing::here;
use tsumugi_model::{Session, Wait};
use tsumugi_protocol::{Event, Sight, TreeChange};

use super::*;
use crate::actions::Action;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{self, listing, patch, session, session_tab, shell, show_in};

fn rows(run: &Scenario) -> Vec<Item> {
    run.state().tree.rows().to_vec()
}

fn selected(run: &Scenario) -> Option<Item> {
    run.state().tree.selected.clone()
}

fn sights(run: &Scenario) -> Vec<TreeSight> {
    run.effects()
        .iter()
        .filter_map(|e| match e {
            Effect::Host {
                request: Request::Watch(sight),
                ..
            } => Some(sight.tree.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_tree_menu_is_requested_for_the_row_under_the_cursor() {
    use crate::content::Area;
    let row = Item::Workspace(here(), "/r".into());
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(row.clone())))
        .send(perform(Action::TreeMenu));
    assert_eq!(run.last_effects(), &[Effect::OpenTreeMenu(row)]);
    let away = run
        .send(Msg::Focus(Area::Details))
        .send(perform(Action::TreeMenu));
    assert!(away.last_effects().is_empty());
    let empty = Scenario::new()
        .send(Msg::Focus(Area::Sidebar))
        .send(perform(Action::TreeMenu));
    assert!(empty.last_effects().is_empty());
}

#[test]
fn leaving_the_sidebar_or_opening_a_menu_stops_typing_into_the_filter() {
    use crate::content::Area;
    use crate::overlay::context_menu::Target;
    let typing = || {
        Scenario::new()
            .send(Msg::Focus(Area::Sidebar))
            .send(Msg::TreeFiltering(true))
            .send(Msg::TreeFilter("a".into()))
    };
    let run = typing();
    assert!(run.state().tree.filtering);
    assert!(!run.effects().contains(&Effect::FilterFocus(false)));
    let left = [
        Msg::Focus(Area::Console),
        Msg::Focus(Area::Details),
        Msg::MenuOpen {
            x: 0.0,
            y: 0.0,
            target: Target::Row(Item::Session(here(), "a".into())),
            reach: crate::overlay::context_menu::Reach::Here,
        },
    ];
    for msg in left {
        let run = typing().send(msg.clone());
        assert!(!run.state().tree.filtering, "{msg:?}");
        assert_eq!(run.state().tree.filter, "a", "{msg:?}");
        assert!(
            run.last_effects().contains(&Effect::FilterFocus(false)),
            "{msg:?}"
        );
    }
}

#[test]
fn a_finished_session_is_seen_once_shown_while_the_user_is_in_the_window() {
    let done = |id: &str| session(id).cwd("/r").state(State::Done);
    let unread = |run: &Scenario, id: &str| -> bool {
        let tree = listed(run.state().hosts.own().work.as_ref()).clone();
        let (_, s) = nav::find(&tree, id).unwrap();
        run.state()
            .tree
            .completions
            .on(&crate::testing::here())
            .unread(s)
    };
    let listed_done = Scenario::new().event(testing::replying(
        listing([done("a"), done("b")]),
        &["a", "b"],
    ));
    assert!(unread(&listed_done, "a"));
    let shown = listed_done.send(show_in(session_tab("a"), "/r"));
    assert!(!unread(&shown, "a"));
    assert!(unread(&shown, "b"));
    // Seen once, it stays seen when another is shown.
    let other = shown.send(show_in(session_tab("b"), "/r"));
    assert!(!unread(&other, "a"));
    // Shown while the window is in the back, it is not seen yet.
    let away = Scenario::new()
        .send(Msg::WindowFocused(false))
        .event(testing::replying(listing([done("a")]), &["a"]))
        .send(show_in(session_tab("a"), "/r"));
    assert!(unread(&away, "a"));
    let back = away.send(Msg::WindowFocused(true));
    assert!(!unread(&back, "a"));
}

#[test]
fn the_rows_are_built_from_what_the_host_lists() {
    let run = Scenario::new().event(listing([
        session("a").cwd("/r"),
        session("b").cwd("/r/w").waiting(Wait::Permission),
    ]));
    let got = rows(&run);
    assert!(got.contains(&Item::Workspace(here(), "/r".into())));
    assert!(got.contains(&Item::Gathered(Box::new(Item::Session(here(), "a".into())))));
    assert_eq!(got.last(), Some(&Item::Waiting(here(), "b".into())));
    assert_eq!(run.state().tree.waiting().len(), 1);
}

#[test]
fn nothing_is_listed_before_the_host_lists_anything() {
    let run = Scenario::new().send(Msg::TreeFilter(String::new()));
    assert_eq!(rows(&run), []);
    assert_eq!(
        listed(run.state().hosts.own().work.as_ref()),
        &Tree::default()
    );
}

#[test]
fn the_filter_narrows_the_rows_and_the_waiting_ones() {
    let run = Scenario::new()
        .event(listing([
            session("apple").cwd("/r"),
            session("berry").cwd("/r").waiting(Wait::Permission),
        ]))
        .send(Msg::TreeFilter("app".into()));
    let got = rows(&run);
    assert!(got.contains(&Item::Session(here(), "apple".into())));
    assert!(!got.contains(&Item::Session(here(), "berry".into())));
    assert!(run.state().tree.narrowed_waiting().is_empty());
    assert_eq!(run.state().tree.waiting().len(), 1);
}

#[test]
fn a_folded_workspace_hides_its_rows_until_unfolded() {
    let ws = Item::Workspace(here(), "/r".into());
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::TreeFold {
            row: ws.clone(),
            open: false,
        });
    assert_eq!(rows(&run), std::slice::from_ref(&ws));
    let unfolded = run.send(Msg::TreeFoldToggle(ws));
    assert!(rows(&unfolded).contains(&Item::Session(here(), "a".into())));
}

#[test]
fn a_workspace_where_nothing_runs_is_listed_folded() {
    let notes = Item::Workspace(here(), "/notes".into());
    let run = Scenario::new().event(
        testing::snapshot().listed(
            testing::listed()
                .session(session("a").cwd("/r"))
                .kept("/notes"),
        ),
    );
    let after = |run: &Scenario| {
        let got = rows(run);
        let at = got.iter().position(|r| *r == notes).unwrap();
        got.get(at + 1).cloned()
    };
    assert_eq!(after(&run), Some(Item::Workspace(here(), "/r".into())));
    assert!(rows(&run).contains(&Item::Session(here(), "a".into())));
    let unfolded = run.send(Msg::TreeFoldToggle(notes.clone()));
    assert_ne!(after(&unfolded), Some(Item::Workspace(here(), "/r".into())));
}

#[test]
fn moving_the_tree_cursor_shows_the_session_tab_without_taking_the_keys() {
    use crate::content::Area;

    let mut run = Scenario::new()
        .event(listing([session("a").cwd("/r"), session("b").cwd("/r")]))
        .send(show_in(session_tab("b"), "/r"))
        .send(show_in(session_tab("a"), "/r"))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))));
    let tabs = run.state().content.windows.tabs().len();
    for (key, id) in [(Key::Down, "b"), (Key::Up, "a"), (Key::Down, "b")] {
        run = run.send(Msg::TreeKey(key));
        assert_eq!(
            selected(&run),
            Some(Item::Session(here(), id.into())),
            "{key:?}; rows: {:?}",
            rows(&run)
        );
        assert_eq!(
            run.state().content.active(),
            Some(&session_tab(id)),
            "{key:?}"
        );
        assert_eq!(run.state().content.focus, Area::Sidebar);
        assert_eq!(run.state().content.windows.tabs().len(), tabs);
        assert_eq!(run.state().details.shown.session.as_deref(), Some(id));
        assert_eq!(
            run.state().details.shown.worktree.as_deref(),
            Some(Path::new("/r"))
        );
    }
    let run = run
        .send(Msg::TreeKey(Key::Last))
        .send(Msg::TreeKey(Key::First));
    assert_eq!(run.state().content.active(), Some(&session_tab("b")));
    assert_eq!(run.state().content.focus, Area::Sidebar);
}

#[test]
fn the_details_follow_a_cursor_that_stands_on_no_window_and_come_back_with_the_keys() {
    use crate::content::Area;
    use crate::details::Subject;

    let run = Scenario::new()
        .event(listing([
            session("a").cwd("/r"),
            session("b").cwd("/other"),
        ]))
        .send(show_in(session_tab("a"), "/r"))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))));
    let shown = |run: &Scenario| {
        let shown = &run.state().details.shown;
        (
            shown.session.clone(),
            shown.worktree.clone(),
            shown.subject(),
        )
    };
    assert_eq!(
        shown(&run),
        (Some("a".into()), Some("/r".into()), Subject::Session)
    );

    // A workspace holds no window: the panel tells of its worktree alone.
    let run = run.send(Msg::TreeSelect(Some(Item::Workspace(
        here(),
        "/other".into(),
    ))));
    assert_eq!(shown(&run), (None, Some("/other".into()), Subject::Session));

    // A project has nothing to tell of a session or a worktree.
    let run = run.send(Msg::TreeSelect(Some(Item::Project(here(), "p".into()))));
    assert_eq!(shown(&run), (None, None, Subject::Environment));

    // Back on a session, its window and the panel are its.
    let run = run.send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))));
    assert_eq!(
        shown(&run),
        (Some("a".into()), Some("/r".into()), Subject::Session)
    );

    // The keys leaving the sidebar leave the cursor's row behind.
    let run = run
        .send(Msg::TreeSelect(Some(Item::Project(here(), "p".into()))))
        .send(Msg::Focus(Area::Console));
    assert_eq!(
        shown(&run),
        (Some("a".into()), Some("/r".into()), Subject::Session)
    );
}

#[test]
fn entering_the_sessions_heading_shows_its_first_session_without_taking_the_keys() {
    use crate::content::Area;

    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Heading(
            here(),
            "/r".into(),
            Heading::Sessions,
        ))))
        .send(Msg::TreeKey(Key::Into));
    assert_eq!(run.state().content.active(), Some(&session_tab("a")));
    assert_eq!(run.state().content.focus, Area::Sidebar);
}

#[test]
fn moving_the_tree_cursor_to_a_terminal_shows_it_without_taking_the_keys() {
    use crate::content::Area;

    let run = Scenario::new()
        .event(testing::snapshot().listed(testing::listed().terminals([shell(7, "/r")])))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Heading(
            here(),
            "/r".into(),
            Heading::Terminals,
        ))))
        .send(Msg::TreeKey(Key::Into));
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Terminal(here(), 7))
    );
    assert_eq!(run.state().content.focus, Area::Sidebar);
    assert_eq!(run.state().details.shown.session, None);
    assert_eq!(
        run.state().details.shown.worktree.as_deref(),
        Some(Path::new("/r"))
    );
}

#[test]
fn moving_through_files_reveals_open_tabs_and_never_starts_an_editor() {
    use crate::content::Area;

    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::TreeFold {
            row: Item::Heading(here(), "/r".into(), Heading::Files),
            open: true,
        })
        .event(patch(2).change(TreeChange::Entries {
            dir: "/r".into(),
            entries: vec![
                Entry {
                    path: "/r/a.md".into(),
                    dir: false,
                },
                Entry {
                    path: "/r/b.rs".into(),
                    dir: false,
                },
            ],
        }))
        .send(testing::show(Tab::Viewer(here(), "/r/a.md".into())))
        .send(testing::show(session_tab("a")))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Heading(
            here(),
            "/r".into(),
            Heading::Files,
        ))))
        .send(Msg::TreeKey(Key::Down));
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Viewer(here(), "/r/a.md".into()))
    );
    let run = run.send(Msg::TreeKey(Key::Down));
    assert_eq!(
        selected(&run),
        Some(Item::File {
            environment: here(),
            worktree: "/r".into(),
            path: "/r/b.rs".into(),
            dir: false,
        })
    );
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Viewer(here(), "/r/a.md".into()))
    );
    assert_eq!(run.state().content.focus, Area::Sidebar);
    assert!(
        !run.effects()
            .iter()
            .any(|effect| matches!(effect, Effect::StartTerminal(_)))
    );
}

#[test]
fn the_keys_move_the_selection_through_the_rows() {
    let base = || {
        Scenario::new()
            .event(listing([session("a").cwd("/r"), session("b").cwd("/r")]))
            .send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))))
    };
    let all = rows(&base());
    let first = all.first().cloned();
    let last = all.last().cloned();
    let at = all
        .iter()
        .position(|r| *r == Item::Session(here(), "a".into()))
        .unwrap();
    // (key, row selected after)
    let cases = [
        (Key::First, first.clone()),
        (Key::Last, last),
        (Key::Up, all.get(at - 1).cloned()),
        (Key::Down, all.get((at + 1) % all.len()).cloned()),
    ];
    for (key, want) in cases {
        let run = base().send(Msg::TreeKey(key));
        assert_eq!(selected(&run), want, "{key:?}");
    }
}

#[test]
fn the_fold_key_folds_an_open_node_or_else_the_one_it_sits_under() {
    let heading = Item::Heading(here(), "/r".into(), Heading::Sessions);
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))))
        .send(Msg::TreeKey(Key::Fold));
    assert_eq!(selected(&run), Some(heading.clone()));
    assert!(!run.state().tree.folds.is_open(&heading));
}

/// The worktree `/r` with its Files heading open, listing `/r/src`, a
/// directory, as the host read it.
fn with_src() -> (Scenario, Item) {
    let files = Item::Heading(here(), "/r".into(), Heading::Files);
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::TreeFold {
            row: files,
            open: true,
        })
        .event(patch(2).change(TreeChange::Entries {
            dir: "/r".into(),
            entries: vec![Entry {
                path: "/r/src".into(),
                dir: true,
            }],
        }));
    let src = Item::File {
        environment: here(),
        worktree: "/r".into(),
        path: "/r/src".into(),
        dir: true,
    };
    (run, src)
}

#[test]
fn going_into_a_directory_unfolds_it_and_selects_its_first_entry_once_read() {
    let (run, src) = with_src();
    let into = run
        .send(Msg::TreeSelect(Some(src.clone())))
        .send(Msg::TreeKey(Key::Into));
    assert!(into.state().tree.folds.is_open(&src));
    assert_eq!(selected(&into), Some(src.clone()));
    let read = into.event(patch(3).change(TreeChange::Entries {
        dir: "/r/src".into(),
        entries: vec![
            Entry {
                path: "/r/src/lib.rs".into(),
                dir: false,
            },
            Entry {
                path: "/r/src/main.rs".into(),
                dir: false,
            },
        ],
    }));
    let lib = Item::File {
        environment: here(),
        worktree: "/r".into(),
        path: "/r/src/lib.rs".into(),
        dir: false,
    };
    assert_eq!(selected(&read), Some(lib.clone()));
    // Back out, it folds the directory it was in.
    let out = read.send(Msg::TreeKey(Key::Fold));
    assert_eq!(selected(&out), Some(src.clone()));
    assert!(!out.state().tree.folds.is_open(&src));
    // Into it again, its entries are known already.
    let again = out.send(Msg::TreeKey(Key::Into));
    assert_eq!(selected(&again), Some(lib));
}

fn pressed(name: &str) -> Msg {
    Msg::Key {
        key: tsumugi_model::Key::new(name),
        probe: Box::new(crate::console::Probe::default()),
    }
}

#[test]
fn a_file_s_row_takes_the_filer_s_keys_before_the_tree_s() {
    // What `key` resolves to with the row `at` selected and the keys in
    // the tree.
    let on = |at: Option<Item>, key: &str| {
        let (run, src) = with_src();
        let run = run
            .send(Msg::Focus(crate::content::Area::Sidebar))
            .send(Msg::TreeSelect(at.or(Some(src))))
            .send(pressed(key));
        match run.last_effects() {
            [Effect::PerformKey(action, _)] => Some(action.clone()),
            _ => None,
        }
    };
    assert_eq!(on(None, "l"), Some(Action::FilerInto));
    assert_eq!(on(None, "!"), Some(Action::FilerHidden));
    // Off the files, the tree's own `!` lists every worktree.
    let session = Some(Item::Session(here(), "a".into()));
    assert_eq!(on(session, "!"), Some(Action::WorktreesToggle));
}

#[test]
fn hidden_files_are_listed_until_hidden() {
    let (run, _) = with_src();
    let run = run.event(patch(3).change(TreeChange::Entries {
        dir: "/r".into(),
        entries: vec![
            Entry {
                path: "/r/.env".into(),
                dir: false,
            },
            Entry {
                path: "/r/src".into(),
                dir: true,
            },
        ],
    }));
    let env = Item::File {
        environment: here(),
        worktree: "/r".into(),
        path: "/r/.env".into(),
        dir: false,
    };
    assert!(rows(&run).contains(&env));
    let hidden = run.send(Msg::TreeKey(Key::Hidden));
    assert!(!rows(&hidden).contains(&env));
    let shown = hidden.send(Msg::TreeKey(Key::Hidden));
    assert!(rows(&shown).contains(&env));
}

#[test]
fn going_into_an_open_node_selects_its_first_row_and_keeps_it_open() {
    let heading = Item::Heading(here(), "/r".into(), Heading::Sessions);
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::TreeSelect(Some(heading.clone())))
        .send(Msg::TreeKey(Key::Into));
    assert!(run.state().tree.folds.is_open(&heading));
    assert_eq!(selected(&run), Some(Item::Session(here(), "a".into())));
}

#[test]
fn moving_away_before_a_directory_is_read_stays_where_it_went() {
    let (run, src) = with_src();
    let moved = run
        .send(Msg::TreeSelect(Some(src)))
        .send(Msg::TreeKey(Key::Into))
        .send(Msg::TreeKey(Key::Up));
    let at = selected(&moved);
    let read = moved.event(patch(3).change(TreeChange::Entries {
        dir: "/r/src".into(),
        entries: vec![Entry {
            path: "/r/src/lib.rs".into(),
            dir: false,
        }],
    }));
    assert_eq!(selected(&read), at);
}

#[test]
fn a_selected_row_that_leaves_gives_way_to_its_other_row() {
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r").waiting(Wait::Permission)]))
        .send(show_in(session_tab("a"), "/r"))
        .send(Msg::TreeSelect(Some(Item::Waiting(here(), "a".into()))))
        .event(patch(2).listed(testing::listed().sessions([session("a").cwd("/r")])));
    assert_eq!(selected(&run), Some(Item::Session(here(), "a".into())));
}

#[test]
fn a_row_selected_ahead_of_being_listed_stays_until_it_is() {
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(show_in(session_tab("a"), "/r"))
        .send(Msg::TreeSelect(Some(Item::Session(here(), "new".into()))));
    assert_eq!(selected(&run), Some(Item::Session(here(), "new".into())));
    let listed = run
        .event(patch(2).listed(
            testing::listed().sessions([session("a").cwd("/r"), session("new").cwd("/r")]),
        ));
    assert_eq!(selected(&listed), Some(Item::Session(here(), "new".into())));
}

#[test]
fn the_selection_follows_the_window_unless_moved_by_hand() {
    let sessions = vec![session("a").cwd("/r"), session("b").cwd("/r")];
    // (selection before the switch, selection after it)
    let cases = [
        (None, Some(Item::Session(here(), "b".into()))),
        (
            Some(Item::Session(here(), "a".into())),
            Some(Item::Session(here(), "b".into())),
        ),
        (
            Some(Item::Workspace(here(), "/r".into())),
            Some(Item::Workspace(here(), "/r".into())),
        ),
    ];
    for (before, after) in cases {
        let run = Scenario::new()
            .event(listing(sessions.clone()))
            .send(show_in(session_tab("a"), "/r"))
            .send(Msg::Focus(crate::content::Area::Console))
            .send(Msg::TreeSelect(before.clone()))
            .send(show_in(session_tab("b"), "/r"));
        assert_eq!(selected(&run), after, "{before:?}");
    }
}

#[test]
fn the_rows_are_the_work_of_the_window_s_environment() {
    let here = EnvironmentId::new("here");
    let run = Scenario::new()
        .send(Msg::Opened {
            home: Default::default(),
            environment: here.clone(),
        })
        .event(listing([session("a").cwd("/r")]));
    assert!(!rows(&run).is_empty());
    assert!(rows(&run).iter().all(|row| row.environment() == &here));
}

#[test]
fn the_host_keeps_read_the_files_the_rows_list() {
    let files = Item::Heading(here(), "/r".into(), Heading::Files);
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(Msg::TreeFold {
            row: files.clone(),
            open: true,
        });
    let last = sights(&run).last().cloned().unwrap();
    assert_eq!(last.marked, BTreeSet::from(["/r".into()]));
    assert_eq!(last.listed, BTreeSet::from(["/r".into()]));
    let src = Entry {
        path: "/r/src".into(),
        dir: true,
    };
    let read = run.event(patch(2).change(TreeChange::Entries {
        dir: "/r".into(),
        entries: vec![src],
    }));
    let dir = Item::File {
        environment: here(),
        worktree: "/r".into(),
        path: "/r/src".into(),
        dir: true,
    };
    assert!(rows(&read).contains(&dir));
    let opened = read.send(Msg::TreeFold {
        row: dir,
        open: true,
    });
    let last = sights(&opened).last().cloned().unwrap();
    assert_eq!(last.listed, BTreeSet::from(["/r".into(), "/r/src".into()]));
    let folded = opened.send(Msg::TreeFold {
        row: files,
        open: false,
    });
    assert_eq!(
        sights(&folded).last().cloned().unwrap(),
        TreeSight::default()
    );
}

/// `/r` on GitHub as `o/r`, with pull request 7 read.
fn on_github() -> TreeChange {
    let mut repository = Repository::new("o/r");
    repository.pulls = Some(Ok(vec![tsumugi_model::github::Item {
        number: 7,
        title: "Fix it".into(),
        url: "https://github.com/o/r/pull/7".into(),
        author: "me".into(),
        draft: false,
        ..Default::default()
    }]));
    TreeChange::GitHub {
        repository: "/r".into(),
        github: Some(Box::new(repository)),
    }
}

#[test]
fn the_host_keeps_read_the_listings_on_github_the_rows_hold_open() {
    let pulls = Item::GitHub(here(), "/r".into(), Listing::Pulls);
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .event(patch(2).change(on_github()));
    assert!(rows(&run).contains(&pulls));
    assert!(sights(&run).last().is_none_or(|s| s.github.is_empty()));
    let opened = run.send(Msg::TreeFold {
        row: pulls.clone(),
        open: true,
    });
    assert_eq!(
        sights(&opened).last().unwrap().github,
        BTreeSet::from([("/r".into(), Listing::Pulls)])
    );
    let folded = opened.send(Msg::TreeFold {
        row: pulls,
        open: false,
    });
    assert!(sights(&folded).last().unwrap().github.is_empty());
}

#[test]
fn opening_a_pull_request_or_an_issue_shows_it_in_a_tab_of_its_own_in_its_repository() {
    let pull = Item::GitHubItem(here(), "/r".into(), Listing::Pulls, 7);
    for remote in [false, true] {
        let mut run = Scenario::new()
            .event(listing([session("a").cwd("/r")]))
            .event(patch(2).change(on_github()));
        if remote {
            run = run.send(Msg::OnWorkMachine(here()));
        }
        let run = run.send(Msg::OpenRow {
            item: pull.clone(),
            how: None,
            take_keys: true,
        });
        let content = &run.state().content;
        assert_eq!(
            content.active(),
            Some(&Tab::GitHub {
                environment: here(),
                repository: "/r".into(),
                listing: Listing::Pulls,
                number: 7,
            })
        );
        assert_eq!(
            content.place.as_ref().map(|p| p.worktree.clone()),
            Some("/r".into())
        );
        assert_eq!(content.focus, crate::content::Area::Console);
        assert_eq!(selected(&run), Some(pull.clone()));
    }
}

#[test]
fn a_pull_request_s_tab_is_named_by_its_title_where_the_window_shows_it() {
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .event(patch(2).change(on_github()))
        .send(Msg::OpenRow {
            item: Item::GitHubItem(here(), "/r".into(), Listing::Pulls, 7),
            how: None,
            take_keys: true,
        });
    let showing = run.state().content.showing();
    let crumbs = crumbs(
        &Default::default(),
        &showing,
        run.state().hosts.work(&here()),
        &[],
    )
    .unwrap();
    assert_eq!(crumbs.target, "Fix it");
}

#[test]
fn listing_every_worktree_is_asked_of_the_host_and_said() {
    let run = Scenario::new().send(Msg::TreeEveryWorktree);
    assert!(run.last_effects().contains(&Effect::Host {
        environment: crate::testing::here(),
        request: Request::Relist,
    }));
    assert!(run.last_effects().contains(&Effect::Notice(
        "Every worktree is listed, those without sessions too".into()
    )));
    assert!(sights(&run).last().is_some_and(|s| s.every_worktree));
    let back = run.send(Msg::TreeEveryWorktree);
    assert!(back.last_effects().contains(&Effect::Notice(
        "Only the worktrees with sessions are listed".into()
    )));
}

#[test]
fn the_status_line_says_why_the_sessions_cannot_be_listed_while_they_cannot() {
    let failing = |error: Option<&str>| TreeChange::Failing {
        error: error.map(Into::into),
    };
    let run = Scenario::new()
        .event(listing(Vec::<Session>::new()))
        .event(patch(2).change(failing(Some("no daemon"))));
    assert_eq!(run.state().chrome.status.line.as_deref(), Some("no daemon"));
    let read = run.event(patch(3).change(failing(None)));
    assert_eq!(read.state().chrome.status.line, None);
}

#[test]
fn a_task_s_folder_is_named_by_the_task_s_title() {
    let task = tsumugi_model::LocalIssue {
        title: "Members".into(),
        state: tsumugi_model::LocalIssueState::Running,
        project: Some("p1".into()),
        ..crate::testing::open_issue("29cf7517", "/tasks/29cf7517")
    };
    let tasks = [task];
    let named = |path: &str| task_named(Path::new(path), &tasks);
    assert_eq!(named("/tasks/29cf7517").as_deref(), Some("Members"));
    assert_eq!(named("/tasks/29cf7517/api").as_deref(), Some("Members/api"));
    assert_eq!(named("/r"), None);
}

#[test]
fn a_session_started_for_an_issue_is_named_on_its_tab_by_the_issue_s_title() {
    let issue = |id: &str, title: &str, session: Option<&str>| tsumugi_model::LocalIssue {
        title: title.into(),
        state: tsumugi_model::LocalIssueState::Running,
        session: session.map(Into::into),
        ..crate::testing::open_issue(id, "/r")
    };
    let issues = [
        issue("i1", "Fix the login", Some("a")),
        issue("i2", "Not started", None),
    ];
    let title = |id: &str| issue_title(&issues, &session_tab(id));
    assert_eq!(title("a").as_deref(), Some("Fix the login"));
    assert_eq!(title("b"), None);
    assert_eq!(issue_title(&issues, &Tab::Board(here())), None);
}

#[test]
fn the_header_names_a_bot_home_by_its_project_and_bot() {
    let run = Scenario::new()
        .event(listing([session("a").cwd("/p/bots/b1")]).with(|work| {
            work.tree.projects = vec![
                tsumugi_model::testing::project("p1", "tsumugi")
                    .bot("b1", "Lead", "/p/bots/b1")
                    .build(),
            ];
        }))
        .send(show_in(session_tab("a"), "/p/bots/b1"));
    let got = crumbs(
        &Default::default(),
        &run.state().content.showing(),
        run.state().hosts.own().work.as_ref(),
        &[],
    )
    .unwrap();
    assert_eq!(got.workspace, Some(("tsumugi".into(), false)));
    assert_eq!(got.named.as_deref(), Some("Lead"));
    assert!(got.bot);
}

#[test]
fn the_header_names_where_the_focused_window_is() {
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r")]))
        .send(show_in(session_tab("a"), "/r"));
    let got = crumbs(
        &Default::default(),
        &run.state().content.showing(),
        run.state().hosts.own().work.as_ref(),
        &[],
    );
    assert_eq!(
        got,
        Some(Crumbs {
            workspace: Some(("r".into(), false)),
            worktree: "/r".into(),
            named: None,
            bot: false,
            target: "a-name".into(),
        })
    );
    let nothing = run.send(Msg::Window(crate::actions::Action::TabClose));
    assert_eq!(
        crumbs(
            &Default::default(),
            &nothing.state().content.showing(),
            nothing.state().hosts.own().work.as_ref(),
            &[]
        ),
        None
    );
}

#[test]
fn a_tab_is_placed_in_the_worktree_its_thing_is_in() {
    let tree = tsumugi_model::testing::tree()
        .session(session("a").cwd("/r/w"))
        .checkout("/r/w", "/r", "b")
        .build();
    let shell = shell(7, "/r/w/src");
    let place = |w: &str| Some(Place::at(&here(), w));
    // (tab, its place)
    let cases = [
        (Tab::Session(here(), "a".into()), place("/r/w")),
        (Tab::Session(here(), "gone".into()), None),
        (Tab::Terminal(here(), 7), place("/r/w/src")),
        (Tab::draft(here(), PathBuf::from("/x")), place("/x")),
        (Tab::Viewer(here(), "/r/w/src/a.rs".into()), place("/r/w")),
        (Tab::Viewer(here(), "/elsewhere/a.rs".into()), None),
        (
            Tab::Drawn {
                environment: here(),
                session: "a".into(),
                id: 1,
                width: 2,
                height: 2,
            },
            place("/r/w"),
        ),
    ];
    for (tab, want) in cases {
        assert_eq!(
            place_of_tab(&tree, std::slice::from_ref(&shell), &tab),
            want,
            "{tab:?}"
        );
    }
}

#[test]
fn the_sight_starts_empty() {
    assert_eq!(
        sight(&TreeView::default(), &EnvironmentId::unbound()),
        Sight::default().tree
    );
}

#[test]
fn linked_pull_demand_follows_the_visible_task_rows_and_issue_sheet() {
    use tsumugi_model::github::{LinkedPull, PullKey, PullStage};

    let issue = |id: &str, hidden| tsumugi_model::LocalIssue {
        project: Some("p".into()),
        state: tsumugi_model::LocalIssueState::Running,
        hidden,
        ..crate::testing::open_issue(id, &format!("/tasks/{id}"))
    };
    let link = |number| LinkedPull {
        key: PullKey {
            repository: "org/repo".into(),
            number,
        },
        title: "Work".into(),
        url: format!("https://github.com/org/repo/pull/{number}"),
        stage: Some(PullStage::Draft),
        stale: false,
    };
    let shown = link(7);
    let hidden = link(8);
    let group = Item::ProjectPart(here(), "p".into(), nav::ProjectPart::Tasks);
    let opened = Scenario::new()
        .event(Event::Welcome {
            version: tsumugi_protocol::PULL_REQUEST_HANDOFF,
        })
        .event(listing(Vec::<Session>::new()).with(|work| {
            work.tree.projects = vec![tsumugi_model::testing::project("p", "Project").build()];
            work.tree.local_issues = vec![issue("shown", false), issue("hidden", true)];
            work.tree.linked_pulls = BTreeMap::from([
                ("shown".into(), vec![shown.clone()]),
                ("hidden".into(), vec![hidden]),
            ]);
        }))
        .send(Msg::TreeFold {
            row: group.clone(),
            open: true,
        });
    let requested = |run: &Scenario| {
        crate::settle::sight(run.state(), &here())
            .linked_pulls
            .pulls
    };
    assert_eq!(requested(&opened), BTreeSet::from([shown.key.clone()]));
    let closed = opened.send(Msg::TreeFold {
        row: group,
        open: false,
    });
    assert!(requested(&closed).is_empty());
    let sheet = closed.send(Msg::LocalIssueShow(here(), "shown".into()));
    assert_eq!(requested(&sheet), BTreeSet::from([shown.key]));
    assert!(requested(&sheet.send(Msg::LocalIssuesClose)).is_empty());
}

#[test]
fn a_pull_link_opens_its_tab_after_the_task_worktree_goes() {
    use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
    let pull = LinkedPull {
        key: PullKey {
            repository: "org/repo".into(),
            number: 7,
        },
        title: "Handoff".into(),
        url: "https://github.com/org/repo/pull/7".into(),
        stage: Some(PullStage::Merged),
        stale: false,
    };
    let mut work = WorkSnapshot::default();
    work.tree.github.insert(
        "/main/repo".into(),
        Repository {
            slug: "org/repo".into(),
            ..Repository::default()
        },
    );
    work.tree
        .linked_pulls
        .insert("task".into(), vec![pull.clone()]);
    let tab = linked_pull_tab(Some(&work), &here(), &pull).unwrap();
    assert_eq!(
        tab,
        Tab::GitHub {
            environment: here(),
            repository: "/main/repo".into(),
            listing: Listing::Pulls,
            number: 7,
        }
    );
    assert_eq!(github_title(Some(&work), &tab).as_deref(), Some("Handoff"));
}

#[test]
fn a_parallel_worktree_does_not_show_the_task_members_pull_request() {
    use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
    use tsumugi_model::{WorkspaceNode, Worktree, WorktreeNode};
    use tsumugi_protocol::Listed;

    let task: tsumugi_model::LocalIssue = serde_json::from_value(serde_json::json!({
        "id": "task", "dir": "/tasks/task", "title": "Work", "body": "",
        "state": "running",
        "members": [{
            "alias": "repo", "path": "/tasks/task/repo", "branch": "task", "ready": true
        }]
    }))
    .unwrap();
    let member = task.members[0].path.clone();
    let parallel: PathBuf = "/tasks/task/parallel".into();
    let worktree = |path: &Path| WorktreeNode {
        worktree: Worktree {
            path: path.into(),
            repo: "/main/repo".into(),
            branch: None,
        },
        sessions: Vec::new(),
        terminals: Vec::new(),
    };
    let links = vec![LinkedPull {
        key: PullKey {
            repository: "org/repo".into(),
            number: 7,
        },
        title: "Handoff".into(),
        url: "https://github.com/org/repo/pull/7".into(),
        stage: Some(PullStage::Draft),
        stale: false,
    }];
    let row = |path| Item::InTask(task.id.clone(), Box::new(Item::Worktree(here(), path)));
    let member_row = row(member.clone());
    let parallel_row = row(parallel.clone());
    let mut work = WorkSnapshot::default();
    work.tree.github.insert(
        "/main/repo".into(),
        Repository {
            slug: "org/repo".into(),
            ..Repository::default()
        },
    );
    work.tree
        .linked_pulls
        .insert(task.id.clone(), links.clone());
    work.tree.local_issues.push(task);
    work.tree.listed = Some(Box::new(Listed {
        tree: Tree {
            workspaces: vec![WorkspaceNode {
                root: "/main/repo".into(),
                name: "repo".into(),
                git: true,
                scratch: false,
                branch: None,
                worktrees: vec![worktree(&member), worktree(&parallel)],
            }],
        },
        ..Listed::default()
    }));
    assert_eq!(
        row_pulls(Some(&work), &member_row),
        links.iter().collect::<Vec<_>>()
    );
    assert!(row_pulls(Some(&work), &parallel_row).is_empty());
}

/// An environment other than the window's own.
fn there() -> EnvironmentId {
    EnvironmentId::new("there")
}

/// A window showing its own environment and `there`, each with a
/// session in a directory of the same path.
fn two_environments() -> Scenario {
    Scenario::new()
        .send(Msg::EnvironmentOpened {
            environment: there(),
            name: "Work machine".into(),
        })
        .event_from(here(), listing([session("a").cwd("/r")]))
        .event_from(there(), listing([session("b").cwd("/r")]))
}

fn at(rows: &[Item], item: &Item) -> usize {
    rows.iter()
        .position(|r| r == item)
        .unwrap_or_else(|| panic!("{item:?} is not among {rows:?}"))
}

#[test]
fn a_workspace_no_project_names_heads_the_tree_and_no_row_stands_for_its_machine() {
    let run = Scenario::new().event(listing([session("a").cwd("/r")]));
    let got = rows(&run);
    let ws = Item::Workspace(here(), "/r".into());
    assert_eq!(got[0], ws);
    assert!(got.iter().all(|row| row.own() != &ws || row == &ws));
    let view = &run.state().tree;
    assert_eq!(view.depth(&ws), 0);
    assert_eq!(view.parent(&ws), None);
}

#[test]
fn the_work_of_every_machine_is_listed_alike() {
    let run = two_environments();
    let got = rows(&run);
    let far = Item::Workspace(there(), "/r".into());
    assert!(at(&got, &Item::Session(here(), "a".into())) < at(&got, &far));
    assert!(at(&got, &far) < at(&got, &Item::Session(there(), "b".into())));
    let view = &run.state().tree;
    assert_eq!(view.depth(&far), 0);
    assert_eq!(view.parent(&far), None);
}

#[test]
fn a_repository_of_another_environment_is_listed_under_the_project_naming_it() {
    let run = Scenario::new()
        .send(Msg::EnvironmentOpened {
            environment: there(),
            name: "Work machine".into(),
        })
        .event_from(
            here(),
            listing([session("a").cwd("/r")]).with(|work| {
                work.tree.projects = vec![
                    tsumugi_model::testing::project("p1", "EC")
                        .repo("/r")
                        .repo_in("/r", "there")
                        .build(),
                ]
            }),
        )
        .event_from(there(), listing([session("b").cwd("/r")]));
    let got = rows(&run);
    let far = Item::Workspace(there(), "/r".into());
    let project = Item::Project(here(), "p1".into());
    assert!(at(&got, &project) < at(&got, &far));
    let view = &run.state().tree;
    assert_eq!(view.depth(&far), 2);
    assert_eq!(view.project_of(&far), Some(&project));
}

#[test]
fn the_same_directory_in_two_environments_is_two_rows() {
    let got = rows(&two_environments());
    let workspaces: Vec<_> = got
        .iter()
        .filter(|r| matches!(r, Item::Workspace(_, root) if root == Path::new("/r")))
        .collect();
    assert_eq!(
        workspaces,
        [
            &Item::Workspace(here(), "/r".into()),
            &Item::Workspace(there(), "/r".into())
        ]
    );
}

#[test]
fn an_environment_heading_is_named_by_the_name_it_was_opened_with_or_else_its_id() {
    let run = two_environments().event_from(
        EnvironmentId::new("elsewhere"),
        listing(Vec::<Session>::new()),
    );
    let hosts = &run.state().hosts;
    assert_eq!(hosts.name(&there()), "Work machine");
    assert_eq!(hosts.name(&EnvironmentId::new("elsewhere")), "elsewhere");
    assert!(!hosts.name(&here()).is_empty());
}

fn both_waiting() -> Scenario {
    Scenario::new()
        .event_from(
            here(),
            listing([session("a").cwd("/r").waiting(Wait::Permission)]),
        )
        .event_from(
            there(),
            listing([session("b").cwd("/r").waiting(Wait::Permission)]),
        )
}

#[test]
fn what_waits_on_the_user_is_gathered_from_every_environment() {
    let run = both_waiting();
    let waiting: Vec<_> = run
        .state()
        .tree
        .waiting()
        .iter()
        .map(|(environment, it)| (environment.clone(), it.session.id.clone()))
        .collect();
    assert_eq!(
        waiting,
        [(here(), "a".to_string()), (there(), "b".to_string())]
    );
    let got = rows(&run);
    assert_eq!(
        got[got.len() - 2..],
        [
            Item::Waiting(here(), "a".into()),
            Item::Waiting(there(), "b".into())
        ]
    );
}

#[test]
fn the_sessions_waiting_on_the_user_are_counted_by_environment() {
    let run = both_waiting().event_from(
        there(),
        patch(2).listed(testing::listed().sessions([
            session("b").cwd("/r").waiting(Wait::Permission),
            session("c").cwd("/r").waiting(Wait::Permission),
        ])),
    );
    let view = &run.state().tree;
    assert_eq!(view.waiting_in(&here()), 1);
    assert_eq!(view.waiting_in(&there()), 2);
    assert_eq!(view.waiting_in(&EnvironmentId::new("elsewhere")), 0);
}

fn go_round(run: Scenario, action: Action) -> Scenario {
    use crate::console::Probe;
    run.send(Msg::Perform {
        action,
        key: None,
        probe: Box::new(Probe::default()),
    })
}

#[test]
fn going_round_moves_the_tree_cursor_to_a_session_of_any_environment_keeping_the_keys_there() {
    use crate::content::Area;
    let run = both_waiting()
        .send(Msg::Focus(Area::Console))
        .send(Msg::TreeSelect(Some(Item::Waiting(here(), "a".into()))));
    let run = go_round(run, Action::WaitingNext);
    assert_eq!(selected(&run), Some(Item::Session(there(), "b".into())));
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(there(), "b".into()))
    );
    assert_eq!(run.state().content.focus, Area::Sidebar);
    assert_eq!(run.state().sidebar.panel, crate::sidebar::Panel::Tree);
    let back = go_round(run, Action::WaitingPrev);
    assert_eq!(selected(&back), Some(Item::Session(here(), "a".into())));
}

#[test]
fn going_round_takes_the_sessions_waiting_then_those_unread_then_the_rest() {
    let marked = |id: &str| Msg::SessionMarkUnread {
        environment: here(),
        id: id.into(),
    };
    let run = Scenario::new()
        .event(listing([
            session("r").cwd("/r").started_ms(100),
            session("u1").cwd("/r").started_ms(200).state(State::Done),
            session("w").cwd("/r").started_ms(300).waiting(Wait::Input),
            session("u2").cwd("/r").started_ms(400).state(State::Done),
        ]))
        .send(marked("u1"))
        .send(marked("u2"));
    let tree_order: Vec<String> = rows(&run)
        .into_iter()
        .filter_map(|row| match row {
            Item::Session(_, id) => Some(id),
            _ => None,
        })
        .collect();
    let unread: Vec<&str> = tree_order
        .iter()
        .map(String::as_str)
        .filter(|id| id.starts_with('u'))
        .collect();
    let mut run = run;
    let mut went = Vec::new();
    for _ in 0..4 {
        run = go_round(run, Action::WaitingNext);
        match selected(&run) {
            Some(Item::Session(_, id)) => went.push(id),
            other => panic!("{other:?}"),
        }
    }
    // Each unread one is seen once shown, and still keeps its turn.
    assert_eq!(went, ["w", unread[0], unread[1], "r"]);
}

#[test]
fn going_round_unfolds_the_way_to_the_session_and_clears_the_filter() {
    let ws = Item::Workspace(there(), "/r".into());
    let run = both_waiting()
        .send(Msg::TreeFold {
            row: ws,
            open: false,
        })
        .send(Msg::TreeFilter("zzz".into()))
        .send(Msg::TreeSelect(Some(Item::Waiting(here(), "a".into()))));
    let run = go_round(run, Action::WaitingNext);
    assert_eq!(run.state().tree.filter, "");
    assert!(rows(&run).contains(&Item::Session(there(), "b".into())));
}

#[test]
fn relisting_is_asked_of_every_environment_s_host() {
    for msg in [Msg::Relist, Msg::TreeEveryWorktree] {
        let run = two_environments().send(msg.clone());
        for environment in [here(), there()] {
            assert!(
                run.last_effects().contains(&Effect::Host {
                    environment: environment.clone(),
                    request: Request::Relist,
                }),
                "{msg:?} {environment}"
            );
        }
    }
}

#[test]
fn each_environment_s_host_keeps_read_the_files_of_its_own_rows() {
    let watched = |run: &Scenario, environment: EnvironmentId| {
        run.effects()
            .iter()
            .filter_map(|e| match e {
                Effect::Host {
                    environment: to,
                    request: Request::Watch(sight),
                } if *to == environment => Some(sight.tree.clone()),
                _ => None,
            })
            .next_back()
    };
    let run = two_environments().send(Msg::TreeFold {
        row: Item::Heading(there(), "/r".into(), Heading::Files),
        open: true,
    });
    let there_sight = watched(&run, there()).unwrap();
    assert_eq!(there_sight.marked, BTreeSet::from(["/r".into()]));
    assert!(watched(&run, here()).is_none_or(|s| s.marked.is_empty()));
}

#[test]
fn the_host_of_the_machine_the_tree_is_at_keeps_the_details_read() {
    let details = |run: &Scenario, environment: EnvironmentId| {
        run.effects()
            .iter()
            .filter_map(|e| match e {
                Effect::Host {
                    environment: to,
                    request: Request::Watch(sight),
                } if *to == environment => Some(sight.details),
                _ => None,
            })
            .next_back()
            .unwrap_or(false)
    };
    let run = two_environments();
    let run = if run.state().details.shown.open {
        run
    } else {
        run.send(Msg::PanelToggle(
            crate::chrome::panels::layout::Side::Details,
        ))
    };
    assert!(run.state().details.shown.open);
    let within = run.send(Msg::TreeSelect(Some(Item::Workspace(there(), "/r".into()))));
    assert!(details(&within, there()));
    let away = within.send(Msg::TreeSelect(Some(Item::Workspace(here(), "/r".into()))));
    assert!(!details(&away, there()));
}

#[test]
fn only_the_host_of_the_machine_described_lists_its_agents_while_they_are_in_sight() {
    let agents = |run: &Scenario, environment: EnvironmentId| {
        crate::settle::sight(run.state(), &environment).agents
    };
    let run = two_environments();
    let run = if run.state().details.shown.open {
        run
    } else {
        run.send(Msg::PanelToggle(
            crate::chrome::panels::layout::Side::Details,
        ))
    };
    // With nothing shown the panel describes the environment in Status,
    // which lists the profiles.
    assert!(agents(&run, here()));
    assert!(!agents(&run, there()));
    let session = run.send(Msg::Show {
        thing: crate::content::Tab::Session(here(), "a".into()),
        place: None,
        how: None,
    });
    assert!(!agents(&session, here()), "the profiles are not in sight");
    let status = session.state().details.shown.surface().tabs.len() - 1;
    let status = session.send(Msg::DetailsTab(status));
    assert!(agents(&status, here()));
    let closed = status.send(Msg::PanelToggle(
        crate::chrome::panels::layout::Side::Details,
    ));
    assert!(!closed.state().details.shown.open);
    assert!(!agents(&closed, here()));
}

#[test]
fn the_machine_at_hand_is_the_selected_row_s_or_else_the_one_shown() {
    let run = two_environments();
    assert_eq!(run.state().tree.environment_at(&here()), here());
    let selected = run.send(Msg::TreeSelect(Some(Item::Workspace(there(), "/r".into()))));
    assert_eq!(selected.state().tree.environment_at(&here()), there());
}

fn perform(action: Action) -> Msg {
    Msg::Perform {
        action,
        key: None,
        probe: Box::new(crate::console::Probe::default()),
    }
}

/// `with_src` with `/r/src` selected, a new entry of `action` being
/// named in it.
fn naming_in_src(action: Action) -> (Scenario, Item) {
    let (run, src) = with_src();
    let run = run
        .send(Msg::Focus(crate::content::Area::Sidebar))
        .send(Msg::TreeSelect(Some(src.clone())))
        .send(perform(action));
    (run, src)
}

#[test]
fn a_new_file_is_named_under_the_directory_selected_which_opens_for_it() {
    use crate::overlay::naming::Kind;
    let (run, src) = naming_in_src(Action::FileNew);
    let naming = run.state().overlays.naming.clone().expect("a name asked");
    assert_eq!(naming.dir, PathBuf::from("/r/src"));
    assert_eq!(naming.kind, Kind::File);
    assert!(run.state().tree.folds.is_open(&src));
    let (run, _) = naming_in_src(Action::DirectoryNew);
    let naming = run.state().overlays.naming.clone().expect("a name asked");
    assert_eq!(naming.kind, Kind::Directory);
}

#[test]
fn off_the_files_no_name_is_asked() {
    let (run, _) = with_src();
    let run = run
        .send(Msg::Focus(crate::content::Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))))
        .send(perform(Action::FileNew));
    assert_eq!(run.state().overlays.naming, None);
}

#[test]
fn the_name_typed_asks_the_host_to_make_it() {
    let (run, _) = naming_in_src(Action::FileNew);
    let run = run
        .send(Msg::NamingText("a/b.rs".into()))
        .send(Msg::NamingEnd { commit: true });
    assert_eq!(run.state().overlays.naming, None);
    assert_eq!(
        run.last_effects(),
        [Effect::MakeEntry {
            environment: here(),
            worktree: "/r".into(),
            path: "/r/src/a/b.rs".into(),
            dir: false,
        }]
    );
}

#[test]
fn a_name_given_up_or_empty_makes_nothing() {
    for (text, commit) in [("a.rs", false), ("  ", true)] {
        let (run, _) = naming_in_src(Action::FileNew);
        let run = run
            .send(Msg::NamingText(text.into()))
            .send(Msg::NamingEnd { commit });
        assert_eq!(run.state().overlays.naming, None, "{text}");
        assert!(
            !run.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::MakeEntry { .. })),
            "{text}"
        );
    }
}

#[test]
fn a_name_reaching_outside_its_directory_is_told_and_makes_nothing() {
    let (run, _) = naming_in_src(Action::FileNew);
    let run = run
        .send(Msg::NamingText("../x".into()))
        .send(Msg::NamingEnd { commit: true });
    assert_eq!(run.state().overlays.naming, None);
    assert!(
        !run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::MakeEntry { .. }))
    );
    assert!(
        run.state()
            .chrome
            .status
            .line
            .as_deref()
            .is_some_and(|t| t.contains("../x"))
    );
}

#[test]
fn the_field_goes_when_its_directory_is_no_longer_listed() {
    let (run, src) = naming_in_src(Action::FileNew);
    let run = run.send(Msg::TreeFold {
        row: Item::Heading(here(), "/r".into(), Heading::Files),
        open: false,
    });
    assert!(!run.state().tree.rows().contains(&src));
    assert_eq!(run.state().overlays.naming, None);
}

#[test]
fn what_is_made_is_selected_once_listed_its_directories_open() {
    let (run, src) = with_src();
    let a = Item::File {
        environment: here(),
        worktree: "/r".into(),
        path: "/r/src/a".into(),
        dir: true,
    };
    let b = Item::File {
        environment: here(),
        worktree: "/r".into(),
        path: "/r/src/a/b.rs".into(),
        dir: false,
    };
    let run = run
        .send(Msg::TreeSelect(Some(src.clone())))
        .send(Msg::EntryMade {
            environment: here(),
            worktree: "/r".into(),
            path: "/r/src/a/b.rs".into(),
            dir: false,
        });
    assert!(run.state().tree.folds.is_open(&src));
    assert!(run.state().tree.folds.is_open(&a));
    assert_eq!(selected(&run), Some(src.clone()));
    let run = run
        .event(patch(3).change(TreeChange::Entries {
            dir: "/r/src".into(),
            entries: vec![Entry {
                path: "/r/src/a".into(),
                dir: true,
            }],
        }))
        .event(patch(4).change(TreeChange::Entries {
            dir: "/r/src/a".into(),
            entries: vec![Entry {
                path: "/r/src/a/b.rs".into(),
                dir: false,
            }],
        }));
    assert_eq!(selected(&run), Some(b));
}

#[test]
fn what_is_made_is_not_selected_once_the_selection_has_moved_on() {
    let (run, src) = with_src();
    let run = run
        .send(Msg::TreeSelect(Some(src.clone())))
        .send(Msg::EntryMade {
            environment: here(),
            worktree: "/r".into(),
            path: "/r/src/lib.rs".into(),
            dir: false,
        })
        .send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))))
        .event(patch(3).change(TreeChange::Entries {
            dir: "/r/src".into(),
            entries: vec![Entry {
                path: "/r/src/lib.rs".into(),
                dir: false,
            }],
        }));
    assert_eq!(selected(&run), Some(Item::Session(here(), "a".into())));
}

#[test]
fn closing_workers_in_a_row_keeps_the_next_sibling_across_a_tab_switch_in_both_trees() {
    use tsumugi_model::State;
    let worker = |id: &str| session(id).cwd("/r").state(State::Working);
    let other = || session("other").cwd("/elsewhere").state(State::Working);
    for active in [false, true] {
        let mut run =
            Scenario::new().event(listing([worker("a"), worker("b"), worker("c"), other()]));
        if active {
            run = run.send(Msg::TreeActiveOnly);
        }
        // Where a repository has several folders, its sessions are gathered.
        let session_of = |row: &Item| match row.own() {
            Item::Session(_, id) => Some(id.clone()),
            _ => None,
        };
        let workers: Vec<_> = rows(&run)
            .into_iter()
            .filter(|row| session_of(row).is_some_and(|id| id != "other"))
            .collect();
        let ids: Vec<_> = workers.iter().filter_map(session_of).collect();
        assert_eq!(ids.len(), 3);
        run = run
            .send(show_in(session_tab("other"), "/elsewhere"))
            .send(show_in(session_tab(&ids[0]), "/r"))
            .send(Msg::TreeSelect(Some(workers[0].clone())));
        for i in 1..3 {
            run = run.event(listing(
                ids[i..].iter().map(|id| worker(id)).chain([other()]),
            ));
            assert_eq!(selected(&run).as_ref(), Some(&workers[i]), "{active}");
        }
    }
}

#[test]
fn closing_the_last_terminal_of_three_keeps_the_previous_sibling() {
    let terminal = |id| Item::Terminal(here(), id);
    let list = |ids: &[u128]| {
        testing::snapshot().listed(ids.iter().fold(
            testing::listed().session(session("a").cwd("/r")),
            |list, id| list.terminal(shell(*id, "/r")),
        ))
    };
    let run = Scenario::new().event(list(&[1, 2, 3]));
    let ids: Vec<_> = rows(&run)
        .into_iter()
        .filter_map(|row| match row {
            Item::Terminal(_, id) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 3);
    let run = run
        .send(Msg::TreeSelect(Some(terminal(ids[2]))))
        .event(list(&ids[..2]));
    assert_eq!(selected(&run), Some(terminal(ids[1])));
}

#[test]
fn switching_tabs_while_the_sidebar_has_the_keys_keeps_the_selected_session() {
    let row = Item::Session(here(), "a".into());
    let run = Scenario::new()
        .event(listing([session("a").cwd("/r"), session("b").cwd("/r")]))
        .send(show_in(session_tab("a"), "/r"))
        .send(Msg::Focus(crate::content::Area::Sidebar))
        .send(Msg::TreeSelect(Some(row.clone())))
        .send(show_in(session_tab("b"), "/r"));
    assert_eq!(selected(&run), Some(row));
}

#[test]
fn the_top_level_rows_fold_together_and_the_cursor_stays_under_its_own() {
    use tsumugi_model::testing::project;
    let run = Scenario::new()
        .event(
            listing([session("sa").cwd("/a"), session("sb").cwd("/b")]).with(|w| {
                w.tree.projects = vec![
                    project("a", "Alpha").repo("/a").build(),
                    project("b", "Beta").repo("/b").build(),
                ];
            }),
        )
        .send(Msg::Focus(crate::content::Area::Sidebar));
    let top = |id: &str| Item::Project(here(), id.into());
    let below = {
        let rows = run.state().tree.rows();
        let at = rows.iter().position(|row| *row == top("b")).unwrap();
        rows[at + 1].clone()
    };
    let run = run.send(Msg::TreeSelect(Some(below.clone())));

    let run = run.send(perform(Action::TreeFoldOthers));
    let tree = &run.state().tree;
    assert!(!tree.is_open(&top("a")));
    assert!(tree.is_open(&top("b")));
    assert_eq!(tree.selected, Some(below));

    let run = run.send(perform(Action::TreeFoldAll));
    let tree = &run.state().tree;
    assert!(!tree.is_open(&top("a")) && !tree.is_open(&top("b")));
    assert_eq!(tree.selected, Some(top("b")));

    let run = run.send(perform(Action::TreeUnfoldAll));
    let tree = &run.state().tree;
    assert!(tree.is_open(&top("a")) && tree.is_open(&top("b")));
    assert_eq!(tree.selected, Some(top("b")));
}
