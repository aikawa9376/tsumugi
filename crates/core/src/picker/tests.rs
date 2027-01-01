use crate::testing::here;
use std::collections::BTreeSet;
use std::path::PathBuf;

use tsumugi_model::files::Entry;
use tsumugi_model::{Key, TerminalProgram};
use tsumugi_protocol::{Offers, PickChange, PickSight, Request, TreeChange};

use super::*;
use crate::content::{Area, Tab};
use crate::effect::Effect;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{listing, session, session_tab, show_in, shows_there, there};
use tsumugi_model::EnvironmentId;

const HOME: &str = "/Users/me";

fn window() -> Scenario {
    Scenario::new().send(Msg::Opened {
        environment: here(),
        home: HOME.into(),
    })
}

fn dirs(dir: &str, children: &[&str]) -> TreeChange {
    TreeChange::Entries {
        dir: dir.into(),
        entries: children
            .iter()
            .map(|c| Entry {
                path: PathBuf::from(dir).join(c),
                dir: true,
            })
            .chain([Entry {
                path: PathBuf::from(dir).join("a-file"),
                dir: false,
            }])
            .collect(),
    }
}

fn offers(recent: &[&str], ghq: &[&str], roots: &[&str]) -> PickChange {
    let paths = |ps: &[&str]| ps.iter().map(PathBuf::from).collect();
    PickChange::Offers {
        offers: Offers {
            recent: paths(recent),
            clones: false,
            ghq: paths(ghq),
            listed: Vec::new(),
            roots: paths(roots),
        },
    }
}

fn key(name: &str) -> Msg {
    Msg::PickerKey(Key::new(name))
}

fn ctrl(name: &str) -> Msg {
    Msg::PickerKey(Key::new(name).ctrl())
}

/// The key that turns the picker between its list and its tree.
fn tree_key() -> Msg {
    Msg::PickerKey(Key::new("F").ctrl().shift())
}

/// A window with a session `a` running in `/r/a`, the picker open on it.
fn picking() -> Scenario {
    window()
        .event(listing([session("a")]))
        .send(Msg::PickerOpen)
}

fn picker(run: &Scenario) -> &GoPicker {
    match &run.state().picker.open {
        Some(Picking::Go(p)) => p,
        other => panic!("the picker is not open: {other:?}"),
    }
}

/// The rows the picker lists, as drawn.
fn picker_lines(run: &Scenario) -> Vec<Line> {
    go_lines(picker(run), run.state())
}

fn names(run: &Scenario) -> Vec<String> {
    picker_lines(run).into_iter().map(|l| l.name).collect()
}

fn asked(run: &Scenario) -> Option<Option<PickSight>> {
    run.effects()
        .iter()
        .filter_map(|e| match e {
            Effect::Host {
                request: Request::Watch(sight),
                ..
            } => Some(sight.pick.clone()),
            _ => None,
        })
        .next_back()
}

fn listed(dirs: &[&str]) -> Option<Option<PickSight>> {
    Some(Some(PickSight {
        listed: dirs.iter().map(PathBuf::from).collect::<BTreeSet<_>>(),
        ..PickSight::default()
    }))
}

#[test]
fn opening_the_picker_asks_the_host_for_the_offers_and_the_home_directory() {
    let run = picking();
    assert_eq!(asked(&run), listed(&[HOME]));
    assert_eq!(
        names(&run),
        ["New scratch session", "a-name", "/r/a"],
        "the sessions and where they run are offered at once"
    );
}

#[test]
fn closing_the_picker_stops_the_host_listing_for_it() {
    for close in [key("Escape"), ctrl("c"), Msg::PickerClose] {
        let run = picking().send(close.clone());
        assert_eq!(asked(&run), Some(None), "{close:?}");
        assert_eq!(run.state().picker.open, None, "{close:?}");
    }
}

#[test]
fn the_offers_follow_the_running_directories_each_once() {
    let run = picking().tell(offers(&["/r/a", "/Users/me/src/x"], &["/g/y"], &["/g"]));
    assert_eq!(
        names(&run),
        ["New scratch session", "a-name", "/r/a", "~/src/x", "/g/y"]
    );
}

#[test]
fn the_cursor_stays_on_its_row_as_the_offers_come() {
    let run = picking().send(Msg::PickerQuery("a".into()));
    let last = names(&run).len() - 1;
    let run = run.send_all(std::iter::repeat_n(key("ArrowDown"), last));
    let on = names(&run)[picker(&run).list.cursor].clone();
    assert_eq!(on, "/r/a");
    let run = run.tell(offers(&["/a", "/Users/me/a"], &[], &[]));
    assert_eq!(names(&run).len(), last + 3);
    assert_eq!(names(&run)[picker(&run).list.cursor], on);
}

#[test]
fn the_list_s_keys_move_round_its_rows() {
    // (keys, cursor)
    let cases = [
        (vec![key("ArrowDown")], 1),
        (vec![key("Tab")], 1),
        (vec![ctrl("n")], 1),
        (vec![ctrl("j")], 1),
        (vec![key("ArrowUp")], 2),
        (vec![ctrl("p")], 2),
        (vec![ctrl("k")], 2),
        (vec![Msg::PickerKey(Key::new("Tab").shift())], 2),
        (
            vec![key("ArrowDown"), key("ArrowDown"), key("ArrowDown")],
            0,
        ),
    ];
    for (keys, want) in cases {
        let run = picking().send_all(keys.clone());
        assert_eq!(picker(&run).list.cursor, want, "{keys:?}");
    }
}

#[test]
fn typing_narrows_the_list_and_puts_the_cursor_back_on_the_first_row() {
    let run = picking()
        .send(key("ArrowDown"))
        .send(Msg::PickerQuery("r/a".into()));
    assert_eq!(names(&run), ["/r/a"]);
    assert_eq!(picker(&run).list.cursor, 0);
}

#[test]
fn choosing_a_directory_or_the_scratch_row_starts_a_draft_there_to_write_in() {
    let scratch = |run: Scenario| {
        run.send(Msg::ContentOpened {
            kept: Default::default(),
            scratch: "/scratch".into(),
        })
    };
    // (rows passed over, where the draft is)
    let cases = [(0, "/scratch"), (2, "/r/a")];
    for (down, want) in cases {
        let run = scratch(picking())
            .send_all(std::iter::repeat_n(key("ArrowDown"), down))
            .send(key("Enter"));
        assert_eq!(run.state().picker.open, None, "{want}");
        assert!(
            matches!(
                &run.state().content.showing().tab,
                Some(Tab::Draft { worktree, .. }) if worktree == &PathBuf::from(want)
            ),
            "{want}"
        );
        assert_eq!(run.state().content.focus, Area::Prompt, "{want}");
        assert!(
            !run.last_effects().contains(&Effect::StartWriting),
            "{want}"
        );
    }
}

#[test]
fn choosing_a_session_shows_it() {
    let run = picking().send(Msg::PickerChoose(1));
    assert_eq!(run.state().picker.open, None);
    assert_eq!(run.state().content.showing().tab, Some(session_tab("a")));
}

#[test]
fn a_row_past_the_list_chooses_nothing() {
    let run = picking().send(Msg::PickerChoose(9));
    assert!(run.state().picker.open.is_some());
    assert!(run.last_effects().is_empty());
}

#[test]
fn ctrl_shift_f_turns_to_the_directory_tree_and_back() {
    let run = picking().send(tree_key());
    assert_eq!(picker(&run).mode, Mode::Tree);
    let run = run.send(tree_key());
    assert_eq!(picker(&run).mode, Mode::List);
}

#[test]
fn ctrl_f_without_shift_does_not_turn_the_picker() {
    // A keyboard integration rewrites Ctrl+f, so the two keys are not alike.
    let run = picking().send(ctrl("f"));
    assert_eq!(picker(&run).mode, Mode::List);
    let run = picking().send(tree_key()).send(ctrl("f"));
    assert_eq!(picker(&run).mode, Mode::Tree);
}

/// The picker on its tree, the home directory listed.
fn in_tree() -> Scenario {
    let run = picking().send(tree_key());
    run.tell(dirs(HOME, &["src", ".config", "docs"]))
}

fn cursor(run: &Scenario) -> Option<PathBuf> {
    picker(run).filer.cursor().map(|r| r.path.clone())
}

#[test]
fn the_tree_starts_inside_the_home_directory_once_it_is_listed() {
    let run = picking().send(tree_key());
    assert_eq!(cursor(&run), Some(HOME.into()));
    let run = run.tell(dirs(HOME, &["src", "docs"]));
    assert_eq!(cursor(&run), Some("/Users/me/docs".into()));
    let rows: Vec<_> = tree_rows(picker(&run), run.state().hosts.own().work.as_ref())
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert_eq!(
        rows,
        [HOME, "/Users/me/docs", "/Users/me/src"].map(PathBuf::from)
    );
}

#[test]
fn opening_a_directory_asks_for_it_and_moves_into_it_once_it_is_listed() {
    let run = in_tree().send(key("j")).send(key("l"));
    assert_eq!(cursor(&run), Some("/Users/me/src".into()));
    assert_eq!(asked(&run), listed(&[HOME, "/Users/me/src"]));
    let run = run.tell(dirs("/Users/me/src", &["tsumugi"]));
    assert_eq!(cursor(&run), Some("/Users/me/src/tsumugi".into()));
}

#[test]
fn a_directory_listed_after_the_cursor_left_it_does_not_take_the_cursor() {
    let run = in_tree().send(key("j")).send(key("l")).send(key("k"));
    let run = run.tell(dirs("/Users/me/src", &["tsumugi"]));
    assert_eq!(cursor(&run), Some("/Users/me/docs".into()));
}

#[test]
fn the_tree_s_keys_move_close_and_show_the_hidden() {
    // (keys, the cursor after)
    let cases = [
        (vec![key("k")], HOME),
        (vec![key("ArrowDown")], "/Users/me/src"),
        (vec![key("h")], HOME),
        (vec![key("ArrowLeft")], HOME),
        (vec![key("!"), key("k")], "/Users/me/.config"),
    ];
    for (keys, want) in cases {
        let run = in_tree().send_all(keys.clone());
        assert_eq!(cursor(&run), Some(want.into()), "{keys:?}");
    }
    let shown = in_tree().send(key("!"));
    let rows = tree_rows(picker(&shown), shown.state().hosts.own().work.as_ref());
    assert!(rows.iter().any(|r| r.path.ends_with(".config")));
}

#[test]
fn the_offers_add_their_roots_to_the_tree() {
    let run = in_tree().tell(offers(&[], &[], &["/g", "/l"]));
    assert_eq!(
        picker(&run).filer.roots(),
        [HOME, "/g", "/l"].map(PathBuf::from)
    );
    assert_eq!(cursor(&run), Some("/Users/me/docs".into()));
}

#[test]
fn enter_in_the_tree_starts_a_draft_in_the_directory_under_the_cursor() {
    let run = in_tree().send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert!(matches!(
        &run.state().content.showing().tab,
        Some(Tab::Draft { worktree, .. }) if worktree == &PathBuf::from("/Users/me/docs")
    ));
}

#[test]
fn a_directory_clicked_in_the_tree_starts_a_draft_there() {
    let run = in_tree().send(Msg::PickerDir("/Users/me/src".into()));
    assert_eq!(run.state().picker.open, None);
    assert!(!run.last_effects().contains(&Effect::StartWriting));
}

/// The terminal `run` last asked to start, by where and what it runs.
fn started(run: &Scenario) -> Option<(PathBuf, TerminalProgram)> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::StartTerminal(ask) => Some((ask.place.worktree.clone(), ask.runs)),
        _ => None,
    })
}

/// The directory `run` last asked the host to keep in the tree.
fn kept(run: &Scenario) -> Option<PathBuf> {
    kept_into(run).map(|(dir, _)| dir)
}

/// The directory `run` last asked the host to keep in the tree, with the
/// project it asked to add it to.
fn kept_into(run: &Scenario) -> Option<(PathBuf, Option<String>)> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::Host {
            request: Request::KeepWorkspace { dir, project },
            ..
        } => Some((dir.clone(), project.clone())),
        _ => None,
    })
}

fn on_row(run: Scenario, at: usize) -> Scenario {
    run.send_all(std::iter::repeat_n(key("ArrowDown"), at))
}

#[test]
fn ctrl_s_and_ctrl_e_open_a_shell_and_neovim_where_the_row_works() {
    let with_scratch = || {
        picking().send(Msg::ContentOpened {
            kept: Default::default(),
            scratch: "/scratch".into(),
        })
    };
    // (row, key, where it starts, what it runs)
    let cases = [
        (0, "s", "/scratch", TerminalProgram::Shell),
        (1, "e", "/r/a", TerminalProgram::Neovim),
        (2, "s", "/r/a", TerminalProgram::Shell),
        (2, "e", "/r/a", TerminalProgram::Neovim),
    ];
    for (at, k, dir, runs) in cases {
        let run = on_row(with_scratch(), at).send(ctrl(k));
        assert_eq!(run.state().picker.open, None, "{at} {k}");
        assert_eq!(started(&run), Some((dir.into(), runs)), "{at} {k}");
    }
}

#[test]
fn ctrl_shift_e_opens_neovim_where_the_row_works() {
    let shifted = || Msg::PickerKey(Key::new("E").ctrl().shift());
    let run = on_row(picking(), 1).send(shifted());
    assert_eq!(run.state().picker.open, None);
    assert_eq!(
        started(&run),
        Some(("/r/a".into(), TerminalProgram::Neovim))
    );
    let run = in_tree().send(shifted());
    assert_eq!(
        started(&run),
        Some(("/Users/me/docs".into(), TerminalProgram::Neovim))
    );
}

#[test]
fn ctrl_t_keeps_the_row_s_directory_in_the_tree() {
    let run = on_row(picking(), 2).send(ctrl("t"));
    assert_eq!(run.state().picker.open, None);
    assert_eq!(kept(&run), Some("/r/a".into()));
    assert_eq!(started(&run), None);
}

#[test]
fn the_tree_s_directory_under_the_cursor_takes_the_same_keys() {
    let run = in_tree().send(ctrl("e"));
    assert_eq!(
        started(&run),
        Some(("/Users/me/docs".into(), TerminalProgram::Neovim))
    );
    let run = in_tree().send(ctrl("t"));
    assert_eq!(kept(&run), Some("/Users/me/docs".into()));
}

/// The picker open to add a directory to the tree.
fn adding() -> Scenario {
    picking().send(Msg::PickerClose).send(Msg::PickerAddOpen)
}

#[test]
fn the_picker_adding_a_repository_lists_only_directories_and_pairing() {
    assert_eq!(names(&adding()), ["/r/a", PAIR]);
    assert_eq!(picker(&adding()).purpose, Purpose::Add);
}

#[test]
fn choosing_a_directory_to_add_keeps_it_in_the_tree_and_starts_nothing() {
    for (run, want) in [
        (adding().send(key("Enter")), "/r/a"),
        (
            adding()
                .send(tree_key())
                .tell(dirs(HOME, &["src"]))
                .send(key("Enter")),
            "/Users/me/src",
        ),
        (
            adding().send(Msg::PickerDir("/Users/me/src".into())),
            "/Users/me/src",
        ),
    ] {
        assert_eq!(run.state().picker.open, None, "{want}");
        assert_eq!(kept(&run), Some(want.into()), "{want}");
        assert!(
            !run.last_effects().contains(&Effect::StartWriting),
            "{want}"
        );
    }
}

#[test]
fn adding_to_the_tree_from_a_named_project_adds_a_repository_to_it() {
    use crate::tree::nav::Item;
    let listed = || {
        window().event(listing([session("a")]).with(|work| {
            work.tree.projects = vec![
                tsumugi_model::testing::project("p1", "EC")
                    .repo("/r")
                    .build(),
            ]
        }))
    };
    for (row, into) in [
        (Item::Project(here(), "p1".into()), Some("p1")),
        (Item::Workspace(here(), "/r".into()), Some("p1")),
    ] {
        let run = listed()
            .send(Msg::TreeSelect(Some(row.clone())))
            .send(Msg::PickerAddOpen)
            .send(Msg::PickerDir("/Users/me/src".into()));
        assert_eq!(
            kept_into(&run),
            Some(("/Users/me/src".into(), into.map(Into::into))),
            "{row:?}"
        );
    }
}

#[test]
fn a_shell_from_a_named_project_is_picked_among_its_repositories() {
    use crate::tree::nav::Item;
    let row = Item::Project(here(), "p1".into());
    {
        let run = window()
            .event(listing([session("a")]).with(|work| {
                work.tree.projects = vec![
                    tsumugi_model::testing::project("p1", "EC")
                        .repo("/r")
                        .build(),
                ]
            }))
            .send(Msg::Focus(crate::content::Area::Sidebar))
            .send(Msg::TreeSelect(Some(row.clone())))
            .send(Msg::Perform {
                action: crate::actions::Action::ShellOpen,
                key: None,
                probe: Box::default(),
            })
            .tell(offers(&["/w/repo"], &[], &[]));
        let mut names = names(&run);
        names.sort();
        assert_eq!(names, ["/r/a"], "{row:?}");
    }
}

#[test]
fn opening_one_picker_closes_the_other() {
    let run = picking().send(Msg::ResumeOpen);
    assert!(matches!(run.state().picker.open, Some(Picking::Resume(_))));
    assert_eq!(asked(&run), Some(None));
    let run = run.send(Msg::PickerOpen);
    assert!(matches!(run.state().picker.open, Some(Picking::Go(_))));
}

/// A window with `a` running in its own environment and `b` in `there()`,
/// the picker open on both.
fn picking_in_two() -> Scenario {
    let run = window().event(listing([session("a")]));
    shows_there(run, [session("b")]).send(Msg::PickerOpen)
}

/// The rows the picker lists, as drawn: each name with where it is.
fn lines_of(run: &Scenario) -> Vec<(String, Option<String>)> {
    picker_lines(run)
        .into_iter()
        .map(|l| (l.name, l.place))
        .collect()
}

fn asked_of(run: &Scenario, environment: &EnvironmentId) -> Option<Option<PickSight>> {
    run.effects()
        .iter()
        .filter_map(|e| match e {
            Effect::Host {
                environment: to,
                request: Request::Watch(sight),
            } if to == environment => Some(sight.pick.clone()),
            _ => None,
        })
        .next_back()
}

#[test]
fn with_one_environment_the_rows_name_no_environment() {
    let run = picking().tell(offers(&["/h"], &[], &[]));
    let session = lines_of(&run)
        .into_iter()
        .find(|(name, _)| name == "a-name");
    assert!(
        session
            .as_ref()
            .is_some_and(|(_, place)| place.as_ref().is_some_and(|p| !p.contains(" · "))),
        "{session:?}"
    );
    assert!(
        lines_of(&run)
            .iter()
            .filter(|(name, _)| name.starts_with('/'))
            .all(|(_, place)| place.is_none())
    );
}

#[test]
fn with_a_work_machine_the_picker_offers_its_places_marked_with_it_and_this_computer_s_unmarked() {
    let run = picking_in_two()
        .tell(offers(&["/h"], &[], &[]))
        .tell_from(there(), offers(&["/t"], &[], &[]));
    assert_eq!(asked_of(&run, &there()), Some(Some(PickSight::default())));
    let lines = lines_of(&run);
    let place_of = |name: &str| {
        lines
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} is not offered: {lines:?}"))
            .1
            .clone()
    };
    assert_eq!(place_of("/h"), None);
    assert_eq!(place_of("/t"), Some("There".into()));
    assert_eq!(place_of("/r/a"), None);
    assert_eq!(place_of("/r/b"), Some("There".into()));
    assert!(place_of("b-name").is_some_and(|p| p.starts_with("There · ")));
    assert!(place_of("a-name").is_some_and(|p| !p.contains(" · ")));
}

/// [`picking`] with the projects `p1`, named EC and holding `/r`, and `p2`,
/// archived, kept by this computer's host.
fn picking_with_projects() -> Scenario {
    window()
        .event(listing([session("a")]).with(|work| {
            work.tree.projects = vec![
                tsumugi_model::testing::project("p1", "EC")
                    .repo("/r")
                    .build(),
                tsumugi_model::testing::project("p2", "Old")
                    .archived()
                    .build(),
            ]
        }))
        .send(Msg::PickerOpen)
}

#[test]
fn the_picker_lists_the_named_projects_between_the_sessions_and_the_directories() {
    let run = picking_with_projects().tell(offers(&["/h"], &[], &[]));
    let names = names(&run);
    let at = |name: &str| {
        names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{name} is not offered: {names:?}"))
    };
    assert!(at("a-name") < at("EC"));
    assert!(at("EC") < at("/h"));
    assert!(
        !names.iter().any(|n| n == "Old"),
        "an archived project is not offered"
    );
}

#[test]
fn ctrl_enter_on_a_named_project_opens_its_new_task() {
    let run = picking_with_projects();
    let at = names(&run)
        .iter()
        .position(|n| n == "EC")
        .expect("EC is offered");
    let run = on_row(run, at).send(ctrl("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert_eq!(
        run.state().overlays.new_task,
        Some(crate::overlay::NewTask {
            environment: here(),
            project: "p1".into(),
            start: true,
            attached: Vec::new(),
        })
    );
}

#[test]
fn the_picker_adding_a_repository_lists_the_directories_of_every_machine_reached() {
    let run = picking_in_two()
        .send(Msg::PickerClose)
        .send(Msg::PickerAddOpen)
        .tell(offers(&["/h"], &[], &[]))
        .tell_from(there(), offers(&["/t"], &[], &[]));
    let lines = lines_of(&run);
    assert!(lines.contains(&("/h".into(), None)), "{lines:?}");
    assert!(
        lines.contains(&("/t".into(), Some("There".into()))),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|(name, _)| name.ends_with("-name")),
        "no session: {lines:?}"
    );
}

#[test]
fn a_directory_of_a_work_machine_chosen_to_add_is_added_on_that_machine() {
    let run = picking_in_two()
        .send(Msg::PickerClose)
        .send(Msg::PickerAddOpen)
        .tell_from(there(), offers(&["/t"], &[], &[]));
    let at = lines_of(&run)
        .iter()
        .position(|(name, _)| name == "/t")
        .expect("/t is offered");
    let run = run.send(Msg::PickerChoose(at));
    assert!(
        run.last_effects().iter().any(|e| matches!(
            e,
            Effect::Host { environment, request: Request::KeepWorkspace { dir, .. } }
                if *environment == there() && dir == &PathBuf::from("/t")
        )),
        "{:?}",
        run.last_effects()
    );
}

#[test]
fn the_picker_adding_a_repository_ends_with_pairing_with_a_work_machine() {
    let run = picking()
        .send(Msg::PickerClose)
        .send(Msg::PickerAddOpen)
        .tell(offers(&["/h"], &[], &[]));
    let names = names(&run);
    assert_eq!(names.last().map(String::as_str), Some(PAIR), "{names:?}");
    let run = run.send(Msg::PickerChoose(names.len() - 1));
    assert_eq!(run.state().picker.open, None);
    assert!(run.state().overlays.adding);
}

#[test]
fn pairing_from_the_picker_adding_a_repository_opens_it_again_once_paired() {
    let run = adding().tell(offers(&["/h"], &[], &[]));
    let pair = names(&run).len() - 1;
    let paired = run.send(Msg::PickerChoose(pair)).send(Msg::AddingPaired);
    assert!(!paired.state().overlays.adding);
    assert_eq!(picker(&paired).purpose, Purpose::Add);
    let given_up = adding()
        .tell(offers(&["/h"], &[], &[]))
        .send(Msg::PickerChoose(pair))
        .send(Msg::AddingClose)
        .send(Msg::AddingOpen)
        .send(Msg::AddingPaired);
    assert_eq!(
        given_up.state().picker.open,
        None,
        "the pairing given up asks no more"
    );
}

#[test]
fn pairing_from_anywhere_else_opens_no_picker_once_paired() {
    let run = picking()
        .send(Msg::PickerClose)
        .send(Msg::AddingOpen)
        .send(Msg::AddingPaired);
    assert!(!run.state().overlays.adding);
    assert_eq!(run.state().picker.open, None);
}

#[test]
fn the_picker_going_to_a_session_offers_no_pairing() {
    let run = picking().tell(offers(&["/h"], &[], &[]));
    assert!(!names(&run).iter().any(|n| n == PAIR));
}

#[test]
fn a_place_chosen_from_another_environment_starts_its_draft_there() {
    let run = picking_in_two().tell_from(there(), offers(&["/t"], &[], &[]));
    let at = lines_of(&run)
        .iter()
        .position(|(name, _)| name == "/t")
        .expect("/t is offered");
    let run = run.send(Msg::PickerChoose(at));
    assert!(
        matches!(
            &run.state().content.showing().tab,
            Some(Tab::Draft { environment, worktree, .. })
                if *environment == there() && worktree == &PathBuf::from("/t")
        ),
        "{:?}",
        run.state().content.showing().tab
    );
    assert_eq!(
        run.state().content.place.as_ref().map(|p| &p.environment),
        Some(&there())
    );
}

#[test]
fn a_session_chosen_from_another_environment_is_shown_from_there() {
    let run = picking_in_two();
    let at = lines_of(&run)
        .iter()
        .position(|(name, _)| name == "b-name")
        .expect("b is offered");
    let run = run.send(Msg::PickerChoose(at));
    assert_eq!(
        run.state().content.showing().tab,
        Some(Tab::Session(there(), "b".into()))
    );
}

/// A window with `a` running in its own environment and `b`, in a scratch
/// directory of its own, in `there()`, showing `b`, the picker opened.
fn picking_from_there() -> Scenario {
    let run = window()
        .event(listing([session("a")]))
        .send(Msg::ContentOpened {
            kept: Default::default(),
            scratch: "/scratch".into(),
        })
        .send(Msg::EnvironmentOpened {
            environment: there(),
            name: "There".into(),
        })
        .event_from(
            there(),
            listing([session("b")]).with(|w| {
                w.config.configured = Some(tsumugi_protocol::Configured {
                    scratch: "/there/scratch".into(),
                    home: "/home/there".into(),
                    ..Default::default()
                })
            }),
        )
        .send(Msg::ShowSession(there(), "b".into()))
        .send(Msg::Focus(Area::Console));
    run.send(Msg::PickerOpen)
}

#[test]
fn the_directory_tree_browses_the_environment_of_the_tab_shown() {
    let run = picking_from_there();
    assert_eq!(picker(&run).environment, there());
    let sight = |environment: &EnvironmentId| run.state().picker.sight_in(environment);
    assert_ne!(sight(&there()), Some(PickSight::default()));
    assert_eq!(sight(&here()), Some(PickSight::default()));
}

#[test]
fn the_directory_tree_starts_in_the_home_of_the_host_it_browses() {
    let run = picking_from_there();
    assert_eq!(picker(&run).filer.roots(), [PathBuf::from("/home/there")]);
    assert_eq!(picker(&run).home, PathBuf::from("/home/there"));
}

#[test]
fn the_directory_tree_starts_in_the_window_s_home_while_the_host_has_not_said_its_own() {
    let run = picking();
    assert_eq!(picker(&run).filer.roots(), [PathBuf::from(HOME)]);
    assert_eq!(picker(&run).home, PathBuf::from(HOME));
}

#[test]
fn the_scratch_row_starts_a_draft_in_the_scratch_directory_of_the_tree_s_environment() {
    let run = picking_from_there().send(Msg::PickerChoose(0));
    assert!(
        matches!(
            &run.state().content.showing().tab,
            Some(Tab::Draft { environment, worktree, .. })
                if *environment == there() && worktree == &PathBuf::from("/there/scratch")
        ),
        "{:?}",
        run.state().content.showing().tab
    );
}

/// The rows the picker lists, as drawn: each name with its badge.
fn badges(run: &Scenario) -> Vec<(String, String)> {
    picker_lines(run)
        .into_iter()
        .map(|l| (l.name, l.badge))
        .collect()
}

#[test]
fn a_turn_waiting_for_a_reply_stands_waiting_and_one_that_reported_idle_in_the_picker_as_in_the_tree()
 {
    let done = |id: &str| session(id).state(tsumugi_model::State::Done);
    let run = window()
        .event(crate::testing::replying(
            listing([done("a"), done("b")]),
            &["a"],
        ))
        .send(show_in(
            session_tab("a"),
            &format!("{}/a", crate::testing::REPO),
        ))
        .send(Msg::PickerOpen);
    let mut sessions: Vec<_> = badges(&run)
        .into_iter()
        .filter(|(name, _)| name.ends_with("-name"))
        .collect();
    sessions.sort();
    assert_eq!(
        sessions,
        [
            ("a-name".to_string(), "waiting".to_string()),
            ("b-name".to_string(), "idle".to_string()),
        ]
    );
    assert_eq!(names(&run.send(Msg::PickerQuery("@w".into()))), ["a-name"]);
}

/// The sessions the picker lists, by id, as they stand now.
fn session_ids(run: &Scenario) -> Vec<String> {
    go_rows(picker(run), run.state())
        .into_iter()
        .filter_map(|c| match c {
            Choice::Session(s) => Some(s.id),
            _ => None,
        })
        .collect()
}

/// The host listing the sessions `ids` in the states beside them, as its
/// patch `seq`.
fn standing(ids: &[(&str, tsumugi_model::State)], seq: u64) -> crate::testing::PatchBuilder {
    crate::testing::patch(seq).listed(
        crate::testing::listed().sessions(
            ids.iter()
                .map(|(id, state)| session(id).state(state.clone())),
        ),
    )
}

#[test]
fn of_the_sessions_standing_alike_the_one_the_window_last_saw_change_comes_first() {
    use tsumugi_model::State::{Idle, Working};
    let run = window()
        .event(listing([
            session("a").state(Idle),
            session("b").state(Idle),
            session("c").state(Idle),
        ]))
        .send(Msg::PickerOpen);
    assert_eq!(
        session_ids(&run),
        ["a", "b", "c"],
        "none seen to change yet"
    );
    let run = run
        .event(standing(&[("a", Idle), ("b", Working), ("c", Idle)], 2))
        .event(standing(&[("a", Idle), ("b", Idle), ("c", Working)], 3))
        .event(standing(&[("a", Idle), ("b", Working), ("c", Working)], 4));
    assert_eq!(session_ids(&run), ["b", "c", "a"]);
}

#[test]
fn the_cursor_stays_on_its_session_while_a_change_of_state_moves_it() {
    use tsumugi_model::State::{Idle, Waiting, Working};
    let done = Waiting(tsumugi_model::Wait::Input);
    let run = window()
        .event(listing([
            session("a").state(Working),
            session("b").state(Idle),
        ]))
        .send(Msg::PickerOpen)
        .send(ctrl("n"))
        .send(ctrl("n"));
    let on = |run: &Scenario| {
        go_rows(picker(run), run.state())
            .into_iter()
            .nth(picker(run).list.cursor)
    };
    let Some(Choice::Session(was)) = on(&run) else {
        panic!("the cursor is not on a session: {:?}", on(&run));
    };
    assert_eq!(was.id, "b");
    // `b` coming to wait on the user moves it above `a`.
    let run = run.event(standing(&[("a", Working), ("b", done)], 2));
    assert_eq!(session_ids(&run), ["b", "a"]);
    let Some(Choice::Session(now)) = on(&run) else {
        panic!("the cursor is not on a session: {:?}", on(&run));
    };
    assert_eq!(now.id, "b");
    // Typing still starts again from the best row.
    let run = run.send(Msg::PickerQuery("@".into()));
    assert_eq!(picker(&run).list.cursor, 0);
}

/// The picker open with a host that clones with ghq, `github.com/o/r` typed.
fn typing_a_repository() -> Scenario {
    picking()
        .tell(PickChange::Offers {
            offers: Offers {
                clones: true,
                ..Offers::default()
            },
        })
        .send(Msg::PickerQuery("github.com/o/r".into()))
}

/// What `run` last asked to clone, and what it is taken for once cloned.
fn cloning(run: &Scenario) -> Option<(String, Then)> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::Clone { target, then, .. } => Some((target.path.clone(), *then)),
        _ => None,
    })
}

fn last_row(run: Scenario) -> Scenario {
    let rows = names(&run).len();
    on_row(run, rows - 1)
}

#[test]
fn a_repository_typed_is_offered_to_clone_after_every_directory_that_matches() {
    let run = typing_a_repository();
    assert_eq!(
        names(&run).last().map(String::as_str),
        Some("github.com/o/r")
    );
    assert_eq!(
        names(&picking().send(Msg::PickerQuery("github.com/o/r".into()))),
        Vec::<String>::new(),
        "a host that does not clone offers no clone"
    );
}

#[test]
fn choosing_the_clone_row_closes_the_picker_and_clones_the_repository_to_start_in() {
    let run = last_row(typing_a_repository()).send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert_eq!(cloning(&run), Some(("github.com/o/r".into(), Then::Start)));
}

#[test]
fn ctrl_s_ctrl_e_and_ctrl_t_on_the_clone_row_clone_it_for_a_shell_neovim_or_the_tree() {
    for (k, then) in [("s", Then::Shell), ("e", Then::Neovim), ("t", Then::Keep)] {
        let run = last_row(typing_a_repository()).send(ctrl(k));
        assert_eq!(run.state().picker.open, None, "{k}");
        assert_eq!(cloning(&run), Some(("github.com/o/r".into(), then)), "{k}");
        assert_eq!(started(&run), None, "{k}");
    }
}

#[test]
fn the_picker_adding_to_the_tree_clones_a_repository_to_keep_it() {
    let run = adding()
        .tell(PickChange::Offers {
            offers: Offers {
                clones: true,
                ..Offers::default()
            },
        })
        .send(Msg::PickerQuery("github.com/o/r".into()));
    assert_eq!(names(&run), ["github.com/o/r", PAIR]);
    let run = run.send(key("Enter"));
    assert_eq!(cloning(&run), Some(("github.com/o/r".into(), Then::Keep)));
}

/// The picker open with a host that clones with ghq and keeps
/// `aikawa9376/tsumugi`, `query` typed.
fn asking_github(query: &str) -> Scenario {
    picking()
        .tell(PickChange::Offers {
            offers: Offers {
                clones: true,
                ghq: vec!["/g/github.com/aikawa9376/tsumugi".into()],
                ..Offers::default()
            },
        })
        .send(Msg::PickerQuery(query.into()))
}

fn asked_github(run: &Scenario) -> Option<(Vec<String>, bool)> {
    let sight = run.state().picker.sight_in(&here())?;
    Some((sight.owners.into_iter().collect(), sight.accounts))
}

#[test]
fn the_help_row_shows_how_to_clone_from_github_where_ghq_clones_and_choosing_it_types_the_prefix() {
    for typed in ["", "git", "github"] {
        let run = asking_github(typed);
        assert_eq!(
            names(&run).last().map(String::as_str),
            Some(GITHUB_HELP),
            "{typed:?}"
        );
    }
    assert!(!names(&asking_github("a")).contains(&GITHUB_HELP.to_string()));
    assert!(!names(&picking()).contains(&GITHUB_HELP.to_string()));
    let run = last_row(asking_github("")).send(key("Enter"));
    assert_eq!(picker(&run).list.query, "github:");
}

#[test]
fn github_and_a_colon_ask_for_the_owners_gh_logs_in_as_and_offer_them_alone() {
    let run = asking_github("github:");
    assert_eq!(asked_github(&run), Some((Vec::new(), true)));
    assert_eq!(names(&run), Vec::<String>::new());
    let run = run
        .tell(PickChange::Accounts {
            owners: vec!["me".into(), "aikawa9376".into()],
        })
        .send(Msg::PickerQuery("github:aik".into()));
    assert_eq!(names(&run), ["aikawa9376"]);
    assert_eq!(
        asked_github(&picking().send(Msg::PickerQuery("github:".into()))),
        Some((Vec::new(), false)),
        "a host that does not clone is asked nothing of GitHub"
    );
}

#[test]
fn choosing_an_owner_types_it_to_look_through_its_repositories() {
    let run = asking_github("github:")
        .tell(PickChange::Accounts {
            owners: vec!["aikawa9376".into()],
        })
        .send(key("Enter"));
    assert_eq!(picker(&run).list.query, "github:aikawa9376/");
    assert_eq!(
        asked_github(&run),
        Some((vec!["aikawa9376".to_string()], false))
    );
}

#[test]
fn an_owners_repositories_ghq_does_not_keep_are_offered_narrowed_by_what_follows_the_slash() {
    let owned = PickChange::Owned {
        owner: "aikawa9376".into(),
        repositories: vec!["tsumugi".into(), "tsumugi-docs".into(), "vim-x".into()],
    };
    let run = asking_github("github:aikawa9376/").tell(owned);
    assert_eq!(
        names(&run),
        [
            "github.com/aikawa9376/tsumugi-docs",
            "github.com/aikawa9376/vim-x"
        ]
    );
    let run = run.send(Msg::PickerQuery("github:aikawa9376/doc".into()));
    assert_eq!(names(&run), ["github.com/aikawa9376/tsumugi-docs"]);
    let run = run.send(key("Enter"));
    assert_eq!(
        cloning(&run),
        Some(("github.com/aikawa9376/tsumugi-docs".into(), Then::Start))
    );
}

#[test]
fn a_repository_typed_in_full_is_offered_while_its_owners_are_not_listed() {
    assert_eq!(names(&asking_github("github:o/r")), ["github.com/o/r"]);
    let listed = asking_github("github:o/r").tell(PickChange::Owned {
        owner: "o".into(),
        repositories: vec!["xyz".into()],
    });
    assert_eq!(names(&listed), Vec::<String>::new());
    assert_eq!(
        names(&picking().send(Msg::PickerQuery("github:o/r".into()))),
        Vec::<String>::new(),
        "a host that does not clone offers no clone"
    );
}

#[test]
fn a_repository_once_cloned_is_kept_in_the_tree_and_taken_as_its_row_was_chosen() {
    let cloned = |then| Msg::Cloned {
        environment: here(),
        dir: "/g/github.com/o/r".into(),
        then,
    };
    let run = window().send(cloned(Then::Start));
    assert_eq!(kept(&run), Some("/g/github.com/o/r".into()));
    assert!(matches!(
        &run.state().content.showing().tab,
        Some(Tab::Draft { worktree, .. }) if worktree == &PathBuf::from("/g/github.com/o/r")
    ));
    let run = run.send(cloned(Then::Keep));
    let keeps = run
        .last_effects()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Effect::Host {
                    request: Request::KeepWorkspace { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(keeps, 1, "kept once");
    let run = run.send(cloned(Then::Shell));
    assert_eq!(kept(&run), Some("/g/github.com/o/r".into()));
    assert_eq!(
        started(&run),
        Some(("/g/github.com/o/r".into(), TerminalProgram::Shell))
    );
}

/// A window with session `a` in `/r/a`, the settings as `settings` says,
/// that shows the session, the picker open.
fn scoped(settings: &str) -> Scenario {
    window()
        .event(listing([session("a")]).with(|w| {
            w.config.settings = Some(crate::config::testing::settings_file(settings));
        }))
        .send(show_in(session_tab("a"), "/r/a"))
        .send(Msg::PickerOpen)
}

fn scope_name(run: &Scenario) -> String {
    let p = picker(run);
    p.scopes[p.scope].name.clone()
}

#[test]
fn the_picker_opens_on_the_first_scope_and_ctrl_g_steps_through_the_rest_and_round() {
    let mut run = scoped("");
    let mut seen = vec![scope_name(&run)];
    for _ in 0..9 {
        run = run.send(ctrl("g"));
        seen.push(scope_name(&run));
    }
    assert_eq!(
        seen,
        [
            "Go",
            "Actions",
            "Files",
            "Resources",
            "Worktrees",
            "Branches",
            "Conversations",
            "Project",
            "Bots",
            "Go"
        ]
    );
}

#[test]
fn stepping_to_another_scope_puts_the_cursor_back_on_the_first_row_and_keeps_what_is_typed() {
    let run = scoped("")
        .send(Msg::PickerQuery("tree".into()))
        .send(key("ArrowDown"))
        .send(ctrl("g"));
    assert_eq!(picker(&run).list.cursor, 0);
    assert_eq!(picker(&run).list.query, "tree");
    assert!(
        names(&run).contains(&"Toggle Tree".to_string()),
        "{:?}",
        names(&run)
    );
}

#[test]
fn a_prefix_typed_first_enters_its_scope_and_what_follows_it_is_what_is_searched() {
    let run = scoped("").send(Msg::PickerQuery(">toggle tree".into()));
    assert_eq!(names(&run).first().map(String::as_str), Some("Toggle Tree"));
    assert!(!names(&run).contains(&"a-name".to_string()));
    let run = scoped("").send(Msg::PickerQuery("toggle tree".into()));
    assert!(
        !names(&run).contains(&"Toggle Tree".to_string()),
        "without a prefix the actions are not searched"
    );
}

#[test]
fn a_prefix_wins_over_the_scope_stepped_to() {
    let run = scoped("")
        .send(ctrl("g"))
        .send(ctrl("g"))
        .send(Msg::PickerQuery(">toggle".into()));
    assert!(names(&run).contains(&"Toggle Tree".to_string()));
}

#[test]
fn choosing_an_action_closes_the_picker_and_runs_it() {
    let run = scoped("").send(Msg::PickerQuery(">toggle tree".into()));
    assert!(run.state().chrome.panels.layout.show_sidebar);
    let run = run.send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert!(!run.state().chrome.panels.layout.show_sidebar);
}

#[test]
fn the_actions_are_listed_under_their_name_and_leave_out_those_that_need_a_number() {
    let run = scoped("").send(Msg::PickerQuery(">".into()));
    let lines = picker_lines(&run);
    assert!(lines.iter().all(|l| l.mark == Mark::Action));
    assert_eq!(lines[0].heading, Some("Actions"));
    let all = |q: &str| names(&run.send(Msg::PickerQuery(q.into())));
    assert!(names(&scoped("").send(Msg::PickerQuery(">bot.tidy_end".into()))).is_empty());
    assert!(all(">tab.go").iter().all(|n| !n.ends_with("tab.go")));
}

#[test]
fn worktrees_are_listed_by_their_branch_and_choosing_one_selects_its_row() {
    let run = scoped("").send(Msg::PickerQuery(":".into()));
    assert_eq!(names(&run), ["main"], "{:?}", names(&run));
    let run = run.send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert!(matches!(
        &run.state().tree.selected,
        Some(crate::tree::nav::Item::Worktree(_, w)) if w == &PathBuf::from("/r/a")
    ));
}

fn resources(items: &[(&str, &str, Option<&str>)]) -> TreeChange {
    TreeChange::Resources {
        resources: items
            .iter()
            .enumerate()
            .map(|(i, (project, target, label))| tsumugi_model::Resource {
                id: format!("r{i}"),
                project: (*project).into(),
                target: (*target).into(),
                label: label.map(Into::into),
                note: None,
            })
            .collect(),
    }
}

#[test]
fn resources_are_listed_by_their_title_those_of_the_project_shown_first() {
    let run = scoped("")
        .tell(resources(&[
            ("/other", "https://other.example/docs", None),
            ("/r", "/r/a/docs/design.md", None),
            ("/r", "https://example.com/conf", Some("Conf link")),
        ]))
        .send(Msg::PickerQuery("*".into()));
    assert_eq!(
        names(&run),
        ["design.md", "Conf link", "other.example/docs"],
        "{:?}",
        names(&run)
    );
    let run = run.send(Msg::PickerQuery("*conf".into()));
    assert_eq!(names(&run), ["Conf link"]);
}

#[test]
fn choosing_a_resource_opens_it_as_the_details_panel_does() {
    let run = scoped("")
        .tell(resources(&[("/r", "/r/a/docs/design.md", None)]))
        .send(Msg::PickerQuery("*design".into()))
        .send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert!(
        run.last_effects().iter().any(|e| matches!(
            e,
            Effect::OpenFile { path, .. } if path == &PathBuf::from("/r/a/docs/design.md")
        )),
        "{:?}",
        run.last_effects()
    );
}

fn files_of(worktree: &str, names: &[&str]) -> PickChange {
    PickChange::Files {
        worktree: worktree.into(),
        files: names.iter().map(|n| n.to_string()).collect(),
    }
}

#[test]
fn attachment_picker_searches_files_and_switches_to_resources_over_a_form() {
    let run = scoped("")
        .with_state(|state| {
            state.overlays.new_task = Some(crate::overlay::NewTask {
                environment: here(),
                project: "p1".into(),
                start: true,
                attached: Vec::new(),
            });
        })
        .send(Msg::Perform {
            action: crate::actions::Action::AttachFile,
            key: None,
            probe: Box::default(),
        });
    assert_eq!(
        crate::overlay::holder(run.state()),
        Some(crate::overlay::Holder::Picker)
    );
    assert_eq!(
        picker(&run)
            .scopes
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["Files", "Resources"]
    );
    assert_eq!(
        asked(&run).flatten().map(|s| s.files),
        Some(BTreeSet::from([PathBuf::from("/r/a")]))
    );
    let run = run
        .tell(files_of("/r/a", &["src/picker.rs", "README.md"]))
        .tell(resources(&[(
            "/r",
            "https://example.com/picker",
            Some("picker resource"),
        )]))
        .send(Msg::PickerQuery("pick".into()));
    assert_eq!(names(&run), ["picker.rs"]);
    let run = run.send(ctrl("g"));
    assert_eq!(names(&run), ["picker resource"]);
    assert_eq!(picker(&run).list.query, "pick");
    let run = run.send(Msg::PickerKey(Key::new("G").ctrl().shift()));
    assert_eq!(names(&run), ["picker.rs"]);
    let run = run.send(Msg::PickerScope(1));
    assert_eq!(names(&run), ["picker resource"]);
    let run = run.send(Msg::PickerChoose(0));
    assert_eq!(
        run.state().overlays.new_task.as_ref().unwrap().attached,
        [PathBuf::from("https://example.com/picker")]
    );
}

#[test]
fn attachment_picker_attaches_a_searched_file_with_enter() {
    let run = scoped("")
        .with_state(|state| {
            state.overlays.new_task = Some(crate::overlay::NewTask {
                environment: here(),
                project: "p1".into(),
                start: true,
                attached: Vec::new(),
            });
        })
        .send(Msg::Perform {
            action: crate::actions::Action::AttachFile,
            key: None,
            probe: Box::default(),
        })
        .tell(files_of("/r/a", &["src/picker.rs"]))
        .send(Msg::PickerQuery("pick".into()))
        .send(key("Enter"));
    assert_eq!(
        run.state().overlays.new_task.as_ref().unwrap().attached,
        [PathBuf::from("/r/a/src/picker.rs")]
    );
}

#[test]
fn the_files_of_the_project_shown_are_asked_of_the_host_only_while_a_scope_searches_them() {
    let run = scoped("");
    assert_eq!(
        asked(&run).flatten().map(|s| s.files),
        Some(BTreeSet::new())
    );
    let run = run.send(Msg::PickerQuery(";".into()));
    assert_eq!(
        asked(&run).flatten().map(|s| s.files),
        Some(BTreeSet::from([PathBuf::from("/r/a")]))
    );
    let run = run.send(Msg::PickerQuery("".into()));
    assert_eq!(
        asked(&run).flatten().map(|s| s.files),
        Some(BTreeSet::new())
    );
}

#[test]
fn files_are_ranked_by_the_fuzzy_match_on_their_path_and_choosing_one_opens_it() {
    let run = scoped("")
        .tell(files_of(
            "/r/a",
            &["src/main.rs", "README.md", "src/picker.rs"],
        ))
        .send(Msg::PickerQuery(";pick".into()));
    assert_eq!(names(&run), ["picker.rs"]);
    let run = run.send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert!(
        run.last_effects().iter().any(|e| matches!(
            e,
            Effect::OpenFile { path, .. } if path == &PathBuf::from("/r/a/src/picker.rs")
        )),
        "{:?}",
        run.last_effects()
    );
}

/// The task `t1`, led in its folder `/tasks/t1` outside git by the session
/// `lead`, with the sessions `api` and `web` in its worktrees of `/api` and
/// `/web`, beside the session `a` in `/r/a`.
fn task_listing() -> tsumugi_protocol::testing::SnapshotBuilder {
    let task = tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 0,
        members: Vec::new(),
        id: "t1".into(),
        dir: "/tasks/t1".into(),
        title: "Task".into(),
        body: String::new(),
        state: tsumugi_model::LocalIssueState::Running,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        project: None,
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    };
    let worktree = tsumugi_model::testing::worktree;
    let mut work = tsumugi_protocol::testing::snapshot()
        .listed(
            tsumugi_protocol::testing::listed()
                .found("/tasks/t1", None)
                .found(
                    "/tasks/t1/api",
                    Some(worktree("/tasks/t1/api", "/api", "tsumugi/t1")),
                )
                .found(
                    "/tasks/t1/web",
                    Some(worktree("/tasks/t1/web", "/web", "tsumugi/t1")),
                )
                .session(session("lead").cwd("/tasks/t1"))
                .session(session("api").cwd("/tasks/t1/api"))
                .session(session("web").cwd("/tasks/t1/web"))
                .session(session("a")),
        )
        .build();
    work.tree.local_issues = vec![task];
    tsumugi_protocol::testing::snapshot().tree(work.tree)
}

fn searched(run: &Scenario) -> Option<BTreeSet<PathBuf>> {
    asked(run).flatten().map(|s| s.files)
}

#[test]
fn the_files_of_a_directory_outside_git_are_those_of_the_worktrees_the_tree_lists_in_it() {
    let run = window()
        .event(task_listing())
        .send(show_in(session_tab("lead"), "/tasks/t1"))
        .send(Msg::PickerOpen)
        .send(Msg::PickerQuery(";".into()));
    assert_eq!(
        searched(&run),
        Some(BTreeSet::from([
            PathBuf::from("/tasks/t1"),
            PathBuf::from("/tasks/t1/api"),
            PathBuf::from("/tasks/t1/web"),
        ]))
    );
    let run = run
        .tell(files_of("/tasks/t1/api", &["src/main.rs"]))
        .tell(files_of("/tasks/t1/web", &["src/main.ts", "README.md"]))
        .send(Msg::PickerQuery(";main".into()));
    let lines = picker_lines(&run);
    let shown: Vec<_> = lines
        .iter()
        .map(|l| (l.name.as_str(), l.place.as_deref()))
        .collect();
    assert_eq!(
        shown,
        [("main.rs", Some("api/src")), ("main.ts", Some("web/src"))]
    );
    let run = run.send(Msg::PickerQuery(";web main".into()));
    assert_eq!(names(&run), ["main.ts"]);
    let run = run.send(key("Enter"));
    assert!(
        run.last_effects().iter().any(|e| matches!(
            e,
            Effect::OpenFile { path, .. } if path == &PathBuf::from("/tasks/t1/web/src/main.ts")
        )),
        "{:?}",
        run.last_effects()
    );
}

#[test]
fn the_files_searched_are_those_of_the_row_under_the_tree_cursor() {
    use crate::tree::nav::Item;
    let open_on = |row: Item| opened_on(row).send(Msg::PickerQuery(";".into()));
    let all = |paths: &[&str]| Some(paths.iter().map(PathBuf::from).collect::<BTreeSet<_>>());
    assert_eq!(
        searched(&open_on(Item::Worktree(here(), "/tasks/t1/web".into()))),
        all(&["/tasks/t1/web"])
    );
    assert_eq!(
        searched(&open_on(Item::Session(here(), "lead".into()))),
        all(&["/tasks/t1", "/tasks/t1/api", "/tasks/t1/web"])
    );
    assert_eq!(
        searched(&open_on(Item::Task(here(), "t1".into()))),
        all(&["/tasks/t1", "/tasks/t1/api", "/tasks/t1/web"])
    );
}

#[test]
fn the_files_of_the_worktree_shown_are_searched_with_nothing_under_the_tree_cursor() {
    let run = window()
        .event(task_listing())
        .send(show_in(session_tab("a"), "/r/a"))
        .send(Msg::TreeSelect(None))
        .send(Msg::PickerOpen)
        .send(Msg::PickerQuery(";".into()));
    assert_eq!(
        searched(&run),
        Some(BTreeSet::from([PathBuf::from("/r/a")]))
    );
}

#[test]
fn a_scope_mixing_sources_lists_their_rows_in_the_order_it_names_them() {
    let run = scoped("")
        .tell(resources(&[(
            "/r",
            "https://example.com/conf",
            Some("a conf"),
        )]))
        .tell(files_of("/r/a", &["a.rs"]))
        .send(Msg::PickerQuery("&a".into()));
    let lines = picker_lines(&run);
    let headings: Vec<_> = lines.iter().filter_map(|l| l.heading).collect();
    assert_eq!(headings, ["Sessions", "Worktrees", "Resources", "Files"]);
}

#[test]
fn scopes_the_settings_write_replace_those_the_picker_starts_with() {
    let run = scoped(
        "[[picker.scopes]]\nname = \"Everything\"\nsources = [\"sessions\", \"actions\"]\n\n\
         [[picker.scopes]]\nname = \"Docs\"\nprefix = \"d \"\nsources = [\"resources\"]\n",
    )
    .tell(resources(&[("/r", "/r/a/docs/design.md", None)]));
    let run = run.send(Msg::PickerQuery("tree".into()));
    assert!(names(&run).contains(&"Toggle Tree".to_string()));
    let run = run.send(Msg::PickerQuery("d design".into()));
    assert_eq!(names(&run), ["design.md"]);
    let run = run.send(Msg::PickerQuery(">tree".into()));
    assert!(
        !names(&run).contains(&"Toggle Tree".to_string()),
        "the prefixes the picker starts with are gone"
    );
}

#[test]
fn the_picker_adding_to_the_tree_keeps_to_directories_whatever_the_scopes_say() {
    let run = adding().send(Msg::PickerQuery(">tree".into()));
    assert!(!names(&run).contains(&"Toggle Tree".to_string()));
    let run = run.send(ctrl("g"));
    assert_eq!(picker(&run).scope, 0);
}

fn branches_of(worktree: &str, listed: &[(&str, Option<&str>)]) -> PickChange {
    PickChange::Branches {
        worktree: worktree.into(),
        branches: listed
            .iter()
            .map(|(name, at)| tsumugi_model::StartChoice {
                point: match name.split_once('/') {
                    Some((remote, branch)) => tsumugi_model::StartPoint::Remote {
                        remote: remote.into(),
                        branch: branch.into(),
                    },
                    None => tsumugi_model::StartPoint::Local {
                        branch: (*name).into(),
                    },
                },
                subject: format!("{name} work"),
                checked_out: at.map(PathBuf::from),
            })
            .collect(),
    }
}

/// The repository of the project shown has `main` checked out in its
/// worktree, `topic` nowhere, and a remote with both and `feat`.
fn branching() -> Scenario {
    scoped("").tell(branches_of(
        "/r/a",
        &[
            ("main", Some("/r/a")),
            ("topic", None),
            ("origin/main", None),
            ("origin/feat", None),
        ],
    ))
}

#[test]
fn the_branches_of_the_project_shown_are_asked_of_the_host_only_while_a_scope_offers_them() {
    let run = scoped("");
    assert_eq!(
        asked(&run).flatten().map(|s| s.branches),
        Some(BTreeSet::new())
    );
    let run = run.send(Msg::PickerQuery("!".into()));
    assert_eq!(
        asked(&run).flatten().map(|s| s.branches),
        Some(BTreeSet::from([PathBuf::from("/r/a")]))
    );
}

#[test]
fn branches_say_where_they_are_checked_out_and_a_remote_one_is_left_out_beside_its_local_namesake()
{
    let run = branching().send(Msg::PickerQuery("!".into()));
    assert_eq!(names(&run), ["main", "topic", "origin/feat"]);
    let lines = picker_lines(&run);
    assert_eq!(lines[0].heading, Some("Branches"));
    assert!(lines.iter().all(|l| l.mark == Mark::Branch));
    assert_eq!(lines[0].badge, "checked out");
    assert_eq!(lines[1].badge, "");
    let run = run.send(Msg::PickerQuery("!fea".into()));
    assert_eq!(names(&run), ["origin/feat"]);
}

#[test]
fn choosing_a_branch_checked_out_goes_to_its_worktree() {
    let run = branching()
        .send(Msg::PickerQuery("!main".into()))
        .send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert!(matches!(
        &run.state().tree.selected,
        Some(crate::tree::nav::Item::Worktree(_, w)) if w == &PathBuf::from("/r/a")
    ));
    assert!(run.state().tree.making.is_empty());
}

#[test]
fn choosing_a_branch_checked_out_nowhere_makes_a_worktree_that_checks_it_out() {
    let run = branching()
        .send(Msg::PickerQuery("!origin/feat".into()))
        .send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    let making = &run.state().tree.making;
    assert_eq!(making.len(), 1, "{making:?}");
    let new = &making[0].new;
    assert!(new.checkout);
    assert_eq!(new.name, "feat");
    assert_eq!(
        new.start,
        tsumugi_model::StartPoint::Remote {
            remote: "origin".into(),
            branch: "feat".into()
        }
    );
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::WorktreeCreate { new, .. } if new.checkout)),
        "{:?}",
        run.last_effects()
    );
}

#[test]
fn ctrl_o_switches_the_worktree_shown_to_the_branch_instead() {
    let run = branching()
        .send(Msg::PickerQuery("!topic".into()))
        .send(ctrl("o"));
    assert_eq!(run.state().picker.open, None);
    assert!(
        run.last_effects().iter().any(|e| matches!(
            e,
            Effect::SwitchBranch { worktree, to, .. }
                if worktree == &PathBuf::from("/r/a")
                    && to == &tsumugi_model::StartPoint::Local { branch: "topic".into() }
        )),
        "{:?}",
        run.last_effects()
    );
}

#[test]
fn ctrl_o_on_a_row_that_is_no_branch_does_nothing() {
    let run = branching().send(ctrl("o"));
    assert!(run.state().picker.open.is_some());
    assert!(
        !run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::SwitchBranch { .. }))
    );
}

#[test]
fn the_tree_opens_the_picker_on_the_branches_of_the_row_selected() {
    let run = scoped("").send(Msg::PickerClose).send(Msg::Perform {
        action: crate::actions::Action::WorktreeBranch,
        key: None,
        probe: Box::default(),
    });
    let p = picker(&run);
    assert_eq!(p.scopes[p.scope].sources, [PickerSource::Branches]);
}

#[test]
fn a_name_no_worktree_has_is_offered_as_a_worktree_to_create_after_the_matches() {
    let run = scoped("").send(Msg::PickerQuery(":ma".into()));
    assert_eq!(
        names(&run),
        ["main", "Create worktree ma"],
        "the matches stay first, so Enter still goes to one"
    );
    let run = scoped("").send(Msg::PickerQuery(":main".into()));
    assert_eq!(
        names(&run),
        ["main"],
        "a worktree of that name stands for it"
    );
    let run = scoped("").send(Msg::PickerQuery(":".into()));
    assert_eq!(
        names(&run),
        ["main"],
        "nothing typed offers nothing to create"
    );
}

#[test]
fn choosing_the_row_creating_a_worktree_opens_the_dialog_for_the_project_shown_with_the_name() {
    let run = scoped("")
        .send(Msg::PickerQuery(":feature".into()))
        .send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    let composer = run
        .state()
        .overlays
        .composer
        .as_ref()
        .expect("the dialog is open");
    assert_eq!(composer.name, "feature");
    assert_eq!(composer.project, "r");
}

#[test]
fn clicking_a_scope_searches_it_and_takes_off_the_prefix_that_named_another() {
    let run = scoped("")
        .send(Msg::PickerQuery(">tree".into()))
        .send(Msg::PickerScope(0));
    assert_eq!(picker(&run).list.query, "tree");
    assert_eq!(scope_name(&run), "Go");
    let run = run.send(Msg::PickerScope(99));
    assert_eq!(scope_name(&run), "Go", "no such scope");
}

#[test]
fn ctrl_shift_g_steps_back_round_to_the_last_scope() {
    let run = scoped("").send(Msg::PickerKey(Key::new("G").ctrl().shift()));
    assert_eq!(scope_name(&run), "Bots");
    let run = run.send(Msg::PickerKey(Key::new("G").ctrl().shift()));
    assert_eq!(scope_name(&run), "Project");
}

fn conversations_asked(run: &Scenario) -> Option<String> {
    run.state().picker.sight_in(&here())?.conversations
}

#[test]
fn the_conversations_are_searched_on_the_host_for_what_is_typed_only_while_a_scope_offers_them() {
    let run = scoped("").send(Msg::PickerQuery("login".into()));
    assert_eq!(conversations_asked(&run), None);
    let run = run.send(Msg::PickerQuery("#  the login ".into()));
    assert_eq!(conversations_asked(&run).as_deref(), Some("the login"));
    let run = run.send(Msg::PickerQuery("# ".into()));
    assert_eq!(conversations_asked(&run), None);
}

fn found(id: &str, said: &str, turns: usize) -> tsumugi_model::Found {
    tsumugi_model::Found {
        past: tsumugi_model::Past {
            agent: tsumugi_model::Agent::Claude,
            id: id.into(),
            cwd: format!("{HOME}/src").into(),
            title: format!("{id} title"),
            ..Default::default()
        },
        turn: tsumugi_model::Turn {
            speaker: tsumugi_model::Speaker::Agent,
            text: said.into(),
        },
        turns,
    }
}

/// The picker searching the conversations for `login`, which the host
/// found in `conv-a`, the conversation of session `a`, and in `conv-b`.
fn searching() -> Scenario {
    window()
        .event(listing([session("a").session_id("conv-a")]))
        .send(Msg::PickerOpen)
        .send(Msg::PickerQuery("#login".into()))
        .tell(PickChange::Conversations {
            words: "login".into(),
            found: vec![
                found("conv-b", "the login is fixed", 3),
                found("conv-a", "fix the login", 1),
            ],
        })
}

#[test]
fn the_conversations_found_are_listed_as_the_host_found_them_with_what_was_said() {
    let run = searching();
    assert_eq!(names(&run), ["the login is fixed", "fix the login"]);
    let lines = picker_lines(&run);
    assert_eq!(lines[0].heading, Some("Conversations"));
    assert!(lines.iter().all(|l| l.mark == Mark::Conversation));
    assert_eq!(lines[0].place.as_deref(), Some("conv-b title · ~/src"));
    assert_eq!(lines[0].badge, "Claude Code · 3 turns");
    assert_eq!(lines[1].badge, "Claude Code");
    let run = run.send(Msg::PickerQuery("#logout".into()));
    assert!(names(&run).is_empty(), "not searched for yet");
}

#[test]
fn choosing_a_conversation_found_resumes_it_unless_a_session_holds_it() {
    let run = searching().send(Msg::PickerChoose(0));
    assert_eq!(run.state().picker.open, None);
    assert!(run.last_effects().contains(&Effect::Resume {
        environment: here(),
        past: found("conv-b", "", 0).past,
    }));
    let run = searching().send(Msg::PickerChoose(1));
    assert!(
        !run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Resume { .. }))
    );
    assert_eq!(run.state().content.showing().tab, Some(session_tab("a")));
}

/// The named project `p1` of the repository `/r`, checked out at `/r` and
/// in the task worktree `/tasks/t1/r`, with the tree's cursor on its row.
fn on_a_project_of_two_worktrees(open: Msg) -> Scenario {
    use crate::tree::nav::Item;
    let worktree = tsumugi_model::testing::worktree;
    window()
        .event(
            tsumugi_protocol::testing::snapshot()
                .listed(
                    tsumugi_protocol::testing::listed()
                        .worktree(worktree("/r", "/r", "main"))
                        .worktree(worktree("/tasks/t1/r", "/r", "tsumugi/t1"))
                        .session(session("a").cwd("/r"))
                        .session(session("b").cwd("/tasks/t1/r")),
                )
                .with(|work| {
                    work.tree.projects = vec![
                        tsumugi_model::testing::project("p1", "EC")
                            .repo("/r")
                            .build(),
                    ]
                }),
        )
        .send(show_in(session_tab("a"), "/r"))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Project(here(), "p1".into()))))
        .send(open)
}

#[test]
fn a_shell_from_a_named_project_lists_each_of_its_directories_once() {
    let run = on_a_project_of_two_worktrees(Msg::Perform {
        action: crate::actions::Action::ShellOpen,
        key: None,
        probe: Box::default(),
    });
    assert_eq!(
        picker(&run).within,
        [PathBuf::from("/r"), PathBuf::from("/tasks/t1/r")]
    );
}

#[test]
fn the_files_searched_from_a_named_project_are_those_of_its_main_checkouts() {
    let run = on_a_project_of_two_worktrees(Msg::PickerOpen);
    let files: Vec<_> = picker(&run)
        .files
        .iter()
        .map(|s| (s.place.worktree.clone(), s.within.as_str()))
        .collect();
    assert_eq!(files, [(PathBuf::from("/r"), "r")]);
}

/// The picker opened with the tree's cursor on `row` of [`task_listing`],
/// the session `a` shown in `/r/a`.
fn opened_on(row: crate::tree::nav::Item) -> Scenario {
    window()
        .event(task_listing())
        .send(show_in(session_tab("a"), "/r/a"))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(row)))
        .send(Msg::PickerOpen)
}

#[test]
fn the_branches_listed_are_those_of_the_row_under_the_tree_cursor() {
    use crate::tree::nav::Item;
    let branches = |row: Item| {
        let run = opened_on(row).send(Msg::PickerQuery("!".into()));
        asked(&run).flatten().map(|s| s.branches)
    };
    let one = |path: &str| Some(BTreeSet::from([PathBuf::from(path)]));
    assert_eq!(
        branches(Item::Worktree(here(), "/tasks/t1/web".into())),
        one("/tasks/t1/web")
    );
    assert_eq!(
        branches(Item::Task(here(), "t1".into())),
        one("/tasks/t1/api"),
        "a folder outside git lists those of the first worktree in it"
    );
    let run = window()
        .event(task_listing())
        .send(show_in(session_tab("a"), "/r/a"))
        .send(Msg::TreeSelect(None))
        .send(Msg::PickerOpen)
        .send(Msg::PickerQuery("!".into()));
    assert_eq!(
        asked(&run).flatten().map(|s| s.branches),
        one("/r/a"),
        "with nothing under the cursor, those of the worktree shown"
    );
}

#[test]
fn the_resources_of_the_project_under_the_tree_cursor_come_first() {
    let run = opened_on(crate::tree::nav::Item::Worktree(
        here(),
        "/tasks/t1/web".into(),
    ))
    .tell(resources(&[
        ("/r", "https://r.example/docs", None),
        ("/web", "https://web.example/docs", None),
    ]))
    .send(Msg::PickerQuery("*".into()));
    assert_eq!(names(&run), ["web.example/docs", "r.example/docs"]);
}

const BOT_HOME: &str = "/data/projects/p1/bots/b1";

/// [`scoped`] with the project `EC` keeping the bot `Reviewer`.
fn with_a_bot() -> Scenario {
    window()
        .event(listing([session("a")]).with(|w| {
            w.config.settings = Some(crate::config::testing::settings_file(""));
            w.tree.projects = vec![
                tsumugi_model::testing::project("p1", "EC")
                    .bot("b1", "Reviewer", BOT_HOME)
                    .build(),
            ];
        }))
        .send(show_in(session_tab("a"), "/r/a"))
        .send(Msg::PickerOpen)
}

#[test]
fn the_picker_lists_a_projects_bots_and_their_soul_and_memory_once_typed() {
    let run = with_a_bot();
    assert!(
        names(&run).contains(&"Reviewer".to_string()),
        "{:?}",
        names(&run)
    );
    let run = run.send(Msg::PickerQuery("%".into()));
    assert_eq!(names(&run), ["Reviewer"], "only the Home Chat untyped");
    let run = run.send(Msg::PickerQuery("%rev".into()));
    let mut listed = names(&run);
    listed.sort();
    assert_eq!(listed, ["MEMORY.md", "Reviewer", "SOUL.md"]);
    let run = run.send(Msg::PickerQuery("%soul".into()));
    assert_eq!(names(&run), ["SOUL.md"]);
}

#[test]
fn choosing_a_bot_opens_its_home_chat_and_its_soul_or_memory_as_a_file() {
    let run = with_a_bot()
        .send(Msg::PickerQuery("%".into()))
        .send(key("Enter"));
    assert_eq!(run.state().picker.open, None);
    assert_eq!(
        run.last_effects()[0],
        Effect::ChangeProject {
            environment: here(),
            ask: tsumugi_protocol::Ask::OpenBotChat {
                id: "b1".into(),
                fresh: false,
                force: false,
            },
        }
    );
    let run = with_a_bot()
        .send(Msg::PickerQuery("%memory".into()))
        .send(key("Enter"));
    assert_eq!(
        run.last_effects()[0],
        Effect::OpenFile {
            environment: here(),
            path: PathBuf::from(BOT_HOME).join("MEMORY.md"),
            how: crate::content::Opening::Existing,
        }
    );
}

#[test]
fn pages_move_ten_and_stop_at_the_ends() {
    let run = scoped("")
        .send(Msg::PickerQuery(">".into()))
        .send(key("PageDown"));
    assert_eq!(picker(&run).list.cursor, 10);
    let run = run.send(key("PageUp")).send(key("PageUp"));
    assert_eq!(picker(&run).list.cursor, 0);
    let run = picking().send(key("PageDown"));
    assert_eq!(picker(&run).list.cursor, names(&run).len() - 1);
}

fn two_projects() -> Scenario {
    use tsumugi_model::testing::{project, worktree};
    window()
        .event(
            tsumugi_protocol::testing::snapshot()
                .listed(
                    tsumugi_protocol::testing::listed()
                        .found("/one", Some(worktree("/one", "/one", "first")))
                        .found("/two", Some(worktree("/two", "/two", "second")))
                        .worktree(worktree("/two-extra", "/two", "other"))
                        .session(session("a").cwd("/one"))
                        .session(session("b").cwd("/two")),
                )
                .with(|w| {
                    w.tree.projects = vec![
                        project("p1", "Alpha")
                            .repo("/one")
                            .folder("/alpha")
                            .bot("x", "Reviewer", BOT_HOME)
                            .build(),
                        project("p2", "Beta")
                            .repo("/two")
                            .folder("/beta")
                            .bot("y", "Writer", "/bots/y")
                            .build(),
                    ]
                }),
        )
        .send(show_in(session_tab("a"), "/one"))
        .send(Msg::PickerOpen)
}

#[test]
fn choosing_a_project_or_its_worktree_reveals_the_project_and_changes_tabs() {
    let project = nav::Item::Project(here(), "p2".into());
    for (query, row) in [
        ("Beta", project.clone()),
        // The project's own checkout is its repository's row.
        (":second", nav::Item::Workspace(here(), "/two".into())),
    ] {
        let run = two_projects()
            .send(Msg::PickerClose)
            .send(show_in(session_tab("b"), "/two"))
            .send(show_in(session_tab("a"), "/one"))
            .send(Msg::PickerOpen)
            .with_state(|state| state.tree.folds.set(&project, false))
            .send(Msg::PickerQuery(query.into()));
        let at = names(&run)
            .iter()
            .position(|n| n == query.trim_start_matches(':'))
            .unwrap();
        let run = on_row(run, at).send(key("Enter"));
        assert!(run.state().picker.open.is_none());
        assert!(run.state().overlays.new_task.is_none());
        assert_eq!(run.state().tree.selected.as_ref(), Some(&row));
        assert_eq!(run.state().content.focus, Area::Sidebar);
        if query == "Beta" {
            assert_eq!(run.state().details.shown.project.as_deref(), Some("p2"));
        }
        assert!(run.state().tree.folds.is_open(&project));
        assert!(
            run.state()
                .content
                .windows
                .shows_anywhere(&session_tab("b"))
        );
        assert!(
            !run.state()
                .content
                .windows
                .shows_anywhere(&session_tab("a"))
        );
    }
}

#[test]
fn project_scope_keeps_only_the_five_sources_of_the_current_project() {
    let run = two_projects()
        .tell(resources(&[
            ("/alpha", "https://one", Some("Own")),
            ("/beta", "https://two", Some("Other")),
        ]))
        .tell(files_of("/one", &["a.rs"]))
        .tell(files_of("/two", &["b.rs"]))
        .send(Msg::PickerQuery("&".into()));
    let rows = go_rows(picker(&run), run.state());
    let [
        Choice::Session(s),
        Choice::Bot(b),
        Choice::Worktree(w),
        Choice::Resource(r),
        Choice::File(f),
    ] = rows.as_slice()
    else {
        panic!("unexpected project rows {rows:?}");
    };
    assert_eq!(s.id, "a");
    assert_eq!(b.project, "Alpha");
    assert_eq!(w.name, "first");
    assert_eq!(r.resource.project, PathBuf::from("/alpha"));
    assert_eq!(f.path, "a.rs");
}

#[test]
fn clicking_a_folder_selects_or_toggles_it_without_choosing_it() {
    let run = in_tree();
    let row = tree_rows(picker(&run), run.state().hosts.work(&here()))
        .into_iter()
        .find(|r| r.path.ends_with("src"))
        .unwrap();
    let click = |toggle| Msg::PickerFolder {
        row: row.clone(),
        toggle,
    };
    let run = run.send(click(false));
    assert_eq!(picker(&run).filer.cursor(), Some(&row));
    assert!(!picker(&run).filer.is_expanded(&row));
    let run = run.send(click(true));
    assert!(picker(&run).filer.is_expanded(&row));
    let run = run.send(click(true));
    assert!(!picker(&run).filer.is_expanded(&row));
    assert_eq!(picker(&run).filer.cursor(), Some(&row));
}

#[test]
fn project_file_watch_includes_other_checkouts_but_not_other_projects() {
    let run = on_a_project_of_two_worktrees(Msg::PickerOpen).send(Msg::PickerQuery("&".into()));
    assert_eq!(
        asked(&run).flatten().unwrap().files,
        BTreeSet::from([PathBuf::from("/r"), PathBuf::from("/tasks/t1/r")])
    );
    let run = two_projects().send(Msg::PickerQuery("&".into()));
    assert_eq!(
        asked(&run).flatten().unwrap().files,
        BTreeSet::from([PathBuf::from("/one")])
    );
}

#[test]
fn a_project_scope_outside_named_projects_stays_in_the_workspace() {
    let run = scoped("")
        .tell(resources(&[
            ("/r", "https://own", Some("Own")),
            ("/else", "https://else", Some("Other")),
        ]))
        .send(Msg::PickerQuery("&".into()));
    assert_eq!(names(&run), ["a-name", "main", "Own"]);
}

#[test]
fn osc133_actions_from_the_picker_reach_the_window() {
    for action in [
        Action::ConsolePrevPrompt,
        Action::ConsoleNextPrompt,
        Action::ConsoleCopyLastOutput,
        Action::ConsoleReadLastOutput,
    ] {
        let run = scoped("")
            .send(Msg::PickerQuery(format!(">{action}")))
            .send(key("Enter"));
        assert!(run.state().picker.open.is_none());
        assert!(run.last_effects().contains(&Effect::Perform(action)));
    }
}

#[test]
fn terminal_choices_follow_live_titles_and_focus_the_right_surface() {
    use crate::testing::{listed, shell, snapshot};
    let floating = tsumugi_model::TerminalSession {
        floating: true,
        ..shell(8, "/tmp/tools")
    };
    let ended = tsumugi_model::TerminalSession {
        exit: Some(0),
        ..shell(9, "/tmp")
    };
    let open = || {
        window()
            .event(
                snapshot().listed(
                    listed()
                        .session(session("a"))
                        .terminal(shell(7, "/r/a"))
                        .terminal(floating.clone())
                        .terminal(ended.clone()),
                ),
            )
            .send(Msg::ShowSession(here(), "a".into()))
            .send(Msg::TerminalSignal {
                tab: Tab::Terminal(here(), 7),
                title: Some("compiler".into()),
                cwd: None,
                machine: None,
                attention: false,
            })
            .send(Msg::PickerOpen)
    };
    let run = open();
    assert_eq!(
        picker_lines(&run)
            .iter()
            .filter(|l| l.mark == Mark::Terminal)
            .count(),
        2
    );
    let run = run.send(Msg::PickerQuery("compiler".into()));
    assert_eq!(under_cursor(run.state()), Some((here(), "/r/a".into())));
    let run = run.send(key("Enter"));
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Terminal(here(), 7))
    );
    assert_eq!(run.state().content.focus, Area::Console);
    assert!(!run.state().floating.open);

    let run = open().send(Msg::PickerQuery("floating".into()));
    assert_eq!(picker_lines(&run)[0].badge, "floating");
    let run = run.send(key("Enter"));
    assert!(run.state().floating.open && run.state().floating.focused);
    assert_eq!(
        crate::floating::shown(run.state()),
        Some(Tab::Terminal(here(), 8))
    );
    assert_eq!(run.state().content.active(), Some(&session_tab("a")));
}

#[test]
fn directory_pickers_never_offer_a_running_terminal() {
    let run = window()
        .event(
            crate::testing::snapshot().listed(
                crate::testing::listed()
                    .session(session("a"))
                    .terminal(crate::testing::shell(7, "/r/a")),
            ),
        )
        .send(Msg::PickerOpen);
    let mut p = picker(&run).clone();
    for purpose in [Purpose::Shell, Purpose::Add, Purpose::Neovim] {
        p.purpose = purpose;
        assert!(
            !go_rows(&p, run.state())
                .iter()
                .any(|r| matches!(r, Choice::Terminal(_)))
        );
    }
}

#[test]
fn filer_window_keys_keep_the_picker_defaults() {
    let map = crate::keymap::Keymap::with_user("[filer]\nArrowRight = 'window.right'").unwrap();
    let key = Key::new("ArrowRight");
    assert_eq!(
        map.resolve(&[Context::Filer], &[], &key),
        Step::Run(Action::WindowRight)
    );
    assert_eq!(picker_action(&map, true, &key), Some(Action::FilerInto));
}
