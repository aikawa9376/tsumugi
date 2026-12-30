use crate::testing::here;
use tsumugi_model::{Agent, Key};
use tsumugi_protocol::Request;

use super::*;
use crate::keymap::Chord;
use crate::scenario::Scenario;
use crate::testing::{SnapshotBuilder, listed, session, session_tab, shell, show, snapshot};

/// The session `a` listed, with the shell 7 in its worktree.
fn listing() -> SnapshotBuilder {
    snapshot().listed(listed().session(session("a")).terminal(shell(7, "/r/a")))
}

/// A window showing the session `a`, the keys in `area`.
fn showing(area: Area) -> Scenario {
    Scenario::new()
        .event(listing())
        .send(Msg::ShowSession(here(), "a".into()))
        .send(Msg::Focus(area))
}

fn perform(action: Action, key: Option<&str>, probe: Probe) -> Msg {
    Msg::Perform {
        action,
        key: key.map(Key::new),
        probe: Box::new(probe),
    }
}

fn with_pane() -> Probe {
    Probe {
        pane: true,
        rows: 30,
        ..Default::default()
    }
}

#[test]
fn the_scroll_actions_scroll_the_console_s_program_or_else_the_details() {
    // (area, a pane shown, action, effect)
    let cases = [
        (
            Area::Console,
            true,
            Action::ScrollDown,
            Effect::PaneWheel(-1),
        ),
        (Area::Console, true, Action::ScrollUp, Effect::PaneWheel(1)),
        (
            Area::Console,
            true,
            Action::ScrollHalfDown,
            Effect::PaneWheel(-15),
        ),
        (
            Area::Console,
            true,
            Action::ScrollHalfUp,
            Effect::PaneWheel(15),
        ),
        (
            Area::Console,
            true,
            Action::ScrollTop,
            Effect::PaneWheel(i32::MAX),
        ),
        (
            Area::Console,
            true,
            Action::ScrollBottom,
            Effect::PaneWheel(i32::MIN),
        ),
        (
            Area::Console,
            false,
            Action::ScrollDown,
            Effect::ScrollDetails(Scroll::Down),
        ),
        (
            Area::Details,
            true,
            Action::ScrollHalfDown,
            Effect::ScrollDetails(Scroll::HalfDown),
        ),
        (
            Area::Sidebar,
            true,
            Action::ScrollHalfUp,
            Effect::ScrollDetails(Scroll::HalfUp),
        ),
        (
            Area::Details,
            true,
            Action::ScrollTop,
            Effect::ScrollDetails(Scroll::Top),
        ),
    ];
    for (area, pane, action, effect) in cases {
        let probe = Probe {
            pane,
            ..with_pane()
        };
        let run = showing(area).send(perform(action.clone(), None, probe));
        assert_eq!(run.last_effects(), [effect], "{area:?} {pane} {action:?}");
    }
}

#[test]
fn a_key_sent_from_the_prompt_is_neovim_s_while_no_session_takes_it() {
    let send = Action::ConsoleSend(None);
    // (a pane shown, the effects)
    let cases = [
        (false, vec![Effect::PromptKey(Key::new("Down"))]),
        (true, vec![Effect::PaneKey(Key::new("Down"))]),
    ];
    for (pane, effects) in cases {
        let probe = Probe {
            pane,
            ..with_pane()
        };
        let run = showing(Area::Prompt)
            .send(Msg::PromptRuns(true))
            .send(perform(send.clone(), Some("Down"), probe));
        let got: Vec<_> = run
            .last_effects()
            .iter()
            .filter(|e| matches!(e, Effect::PromptKey(_) | Effect::PaneKey(_)))
            .cloned()
            .collect();
        assert_eq!(got, effects, "pane={pane}");
    }
}

#[test]
fn a_chord_sent_goes_to_the_pane_as_the_binding_names_it_and_needs_one() {
    let send = Action::ConsoleSend(Chord::parse("Escape").ok());
    let run = showing(Area::Console).send(perform(send.clone(), Some("Ctrl+c"), with_pane()));
    assert_eq!(run.last_effects()[0], Effect::PaneKey(Key::new("Escape")));
    let run = showing(Area::Console).send(perform(send, Some("Ctrl+c"), Probe::default()));
    assert!(run.last_effects().is_empty());
}

#[test]
fn the_prompt_s_actions_do_nothing_where_no_prompt_is_shown() {
    for action in [
        Action::PromptFocus,
        Action::PromptWrite,
        Action::PromptSend,
        Action::HistoryPrev,
    ] {
        let run = Scenario::new()
            .event(listing())
            .send(show(Tab::Terminal(here(), 7)))
            .send(Msg::Focus(Area::Console))
            .send(perform(action.clone(), Some("i"), with_pane()));
        assert!(run.last_effects().is_empty(), "{action:?}");
        assert_eq!(run.state().content.focus, Area::Console, "{action:?}");
    }
}

#[test]
fn writing_moves_to_the_prompt_and_starts_neovim_writing_unless_it_already_inserts() {
    let run = showing(Area::Console)
        .send(Msg::PromptRuns(true))
        .send(perform(Action::PromptWrite, Some("i"), with_pane()));
    assert_eq!(run.state().content.focus, Area::Prompt);
    assert!(
        run.last_effects()
            .contains(&Effect::PromptKey(Key::new("i")))
    );
    let inserting = Probe {
        inserting: true,
        ..with_pane()
    };
    let run = showing(Area::Console)
        .send(Msg::PromptRuns(true))
        .send(perform(Action::PromptWrite, Some("i"), inserting));
    assert!(
        !run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::PromptKey(_)))
    );
}

#[test]
fn stepping_through_the_prompts_sent_asks_the_host_and_starts_writing() {
    let run = showing(Area::Console)
        .send(Msg::PromptRuns(true))
        .send(perform(Action::HistoryPrev, Some("Up"), with_pane()));
    assert_eq!(run.state().content.focus, Area::Prompt);
    let effects = run.last_effects();
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::Host {
            request: Request::History {
                agent: Agent::Claude,
                ..
            },
            ..
        }
    )));
    assert_eq!(effects.last(), Some(&Effect::StartWriting));
    // Asked from the prompt's Neovim, with no key of the window's.
    let run = showing(Area::Prompt)
        .send(Msg::PromptRuns(true))
        .send(perform(Action::HistoryPrev, None, with_pane()));
    assert_eq!(run.last_effects().last(), Some(&Effect::StartWriting));
}

#[test]
fn tab_in_the_prompt_is_handed_to_the_window_with_what_decides_where_it_goes() {
    let run = showing(Area::Prompt)
        .send(Msg::PromptRuns(true))
        .send(perform(Action::PromptTakeSuggestion, None, with_pane()));
    assert_eq!(
        run.last_effects(),
        [Effect::TakeSuggestion {
            key: Key::new("Tab"),
            session: true,
            hands_back: false,
            no_images: true,
            tab: Some(session_tab("a")),
        }]
    );
    let run = showing(Area::Prompt).send(perform(Action::PromptTakeSuggestion, None, with_pane()));
    assert!(run.last_effects().is_empty(), "no Neovim runs");
}

#[test]
fn closing_a_shell_s_row_selects_the_row_above_and_ends_the_shell() {
    // Ending a session on a shell's row ends that shell, not the session shown.
    for action in [Action::TerminalStop, Action::SessionStop] {
        let run = showing(Area::Sidebar).send(Msg::TreeSelect(Some(Item::Terminal(here(), 7))));
        let above = nav::row_above(run.state().tree.rows(), &Item::Terminal(here(), 7));
        let run = run.send(perform(action.clone(), None, Probe::default()));
        assert!(run.state().overlays.confirm.is_some());
        let run = run.send(Msg::ConfirmAnswer(true));
        assert_eq!(run.state().tree.selected, above, "{action:?}");
        assert_eq!(run.state().overlays.confirm, None, "{action:?}");
        assert_eq!(
            run.last_effects().last(),
            Some(&Effect::EndShell {
                environment: here(),
                id: 7,
            }),
            "{action:?}"
        );
    }
}

#[test]
fn the_window_s_own_actions_are_handed_to_it() {
    let cases = [
        (Action::SettingsOpen, Effect::OpenSettings(here())),
        (Action::WindowClose, Effect::CloseWindow),
        (Action::WindowOpen, Effect::OpenWindow),
    ];
    for (action, effect) in cases {
        let run = showing(Area::Sidebar).send(perform(action, None, Probe::default()));
        assert_eq!(run.last_effects(), [effect]);
    }
}

#[test]
fn copying_a_row_puts_its_path_on_the_clipboard() {
    let run = showing(Area::Sidebar)
        .send(Msg::TreeSelect(Some(Item::Terminal(here(), 7))))
        .send(perform(Action::CursorCopy, None, Probe::default()));
    assert!(matches!(
        run.last_effects(),
        [Effect::Copy { done, .. }] if done.starts_with("Copied the ")
    ));
}

#[test]
fn a_viewer_shown_takes_the_viewer_s_actions() {
    let run = Scenario::new()
        .send(show(Tab::Viewer(here(), "/r/a/shot.png".into())))
        .send(Msg::Focus(Area::Console))
        .send(perform(Action::ViewerZoomIn, None, Probe::default()));
    assert!(matches!(
        run.last_effects(),
        [Effect::Viewer {
            action: ViewerAction::ZoomIn,
            ..
        }]
    ));
}

#[test]
fn going_to_the_next_session_opens_it_in_a_tab_or_goes_to_the_one_showing_it() {
    // Both sessions run in one worktree, so they share its layout.
    let run = Scenario::new()
        .event(
            snapshot().listed(
                listed()
                    .session(session("a").cwd("/r"))
                    .session(session("b").cwd("/r")),
            ),
        )
        .send(Msg::ShowSession(here(), "a".into()))
        .send(Msg::Window(Action::SessionNext));
    let tabs = |run: &Scenario| run.state().content.windows.tabs().len();
    assert_eq!(tabs(&run), 2);
    assert_eq!(run.state().content.active(), Some(&session_tab("b")));
    let run = run.send(Msg::Window(Action::SessionNext));
    assert_eq!(tabs(&run), 2);
    assert_eq!(run.state().content.active(), Some(&session_tab("a")));
}

#[test]
fn going_to_the_next_session_of_another_worktree_keeps_the_workspace_tabs() {
    let run = Scenario::new()
        .event(snapshot().listed(listed().session(session("a")).session(session("b"))))
        .send(Msg::ShowSession(here(), "a".into()))
        .send(Msg::Window(Action::SessionNext));
    let tabs = |run: &Scenario| run.state().content.windows.tabs().len();
    assert_eq!(
        (tabs(&run), run.state().content.active()),
        (2, Some(&session_tab("b")))
    );
    let run = run.send(Msg::Window(Action::SessionNext));
    assert_eq!(
        (tabs(&run), run.state().content.active()),
        (2, Some(&session_tab("a")))
    );
}

#[test]
fn going_into_a_row_that_folds_unfolds_it_and_goes_to_its_first_row() {
    use crate::tree::nav::Heading;
    let heading = Item::Across(here(), "/r".into(), Heading::Sessions);
    let run = showing(Area::Sidebar)
        .send(Msg::TreeSelect(Some(heading.clone())))
        .send(perform(Action::FilerInto, None, Probe::default()));
    assert!(run.state().tree.folds.is_open(&heading));
    assert_eq!(
        run.state().tree.selected,
        Some(Item::Gathered(Box::new(Item::Session(here(), "a".into()))))
    );
}

#[test]
fn a_draft_switches_its_profile_keeping_options_within_an_agent_and_resetting_them_across() {
    const PROFILES: &str = "profile = \"claude\"\n[[profiles]]\nid = \"claude\"\nagent = \"claude\"\n[[profiles]]\nid = \"work\"\nname = \"Work\"\nagent = \"claude\"\nhome = \"/w\"\n[[profiles]]\nid = \"old\"\nagent = \"claude\"\narchived = true\n[[profiles]]\nid = \"review\"\nname = \"Review\"\nagent = \"codex\"\n";
    let draft = Tab::draft(here(), "/r/a");
    let chosen = content::DraftOptions {
        model: Some("opus".into()),
        permissions: tsumugi_model::AgentPermissions::ReadOnly,
        ..Default::default()
    };
    let next = || perform(Action::SessionProfileNext, None, Probe::default());
    let run =
        Scenario::new()
            .event(listing().with(|w| {
                w.config.settings = Some(crate::config::testing::settings_file(PROFILES))
            }))
            .send(show(draft.clone()))
            .send(Msg::DraftOptions {
                tab: Some(draft.clone()),
                options: chosen.clone(),
            });
    let at = |run: &Scenario| {
        (
            content::profile_of(run.state(), Some(&draft)).to_string(),
            content::home_of(run.state(), Some(&draft)),
            content::agent_of(run.state(), Some(&draft)),
        )
    };
    assert_eq!(at(&run), ("claude".into(), None, Agent::Claude));

    let run = run.send(next());
    assert_eq!(at(&run), ("work".into(), Some("/w".into()), Agent::Claude));
    let options = run.state().content.drafts.options[&draft].clone();
    assert_eq!(options.model, chosen.model, "kept within an agent");
    assert_eq!(options.permissions, chosen.permissions);

    // A profile written archived is not there to pass to.
    let run = run.send(next());
    assert_eq!(at(&run), ("review".into(), None, Agent::Codex));
    let options = run.state().content.drafts.options[&draft].clone();
    assert_eq!(options.model, None);
    assert_eq!(
        options.permissions,
        tsumugi_model::AgentPermissions::default()
    );
    let told = run.state().chrome.status.line.clone().unwrap_or_default();
    assert!(told.contains("back to Review's defaults"), "{told}");

    let run = run.send(perform(Action::SessionProfilePrev, None, Probe::default()));
    assert_eq!(at(&run).0, "work");
    // A new draft starts from the profile last chosen.
    let other = Tab::draft(here(), "/r/b");
    let run = run.send(show(other.clone()));
    assert_eq!(
        content::profile_of(run.state(), Some(&other)).as_str(),
        "work"
    );
}

#[test]
fn only_a_draft_changes_its_profile() {
    let run = showing(Area::Console).send(perform(Action::SessionProfileNext, None, with_pane()));
    assert_eq!(
        run.state().chrome.status.line.as_deref(),
        Some("Only a session not started yet can change its profile")
    );
}

#[test]
fn in_the_details_panel_the_tree_s_ways_of_opening_open_the_row_the_same_ways() {
    // (action, the key it presses on the panel's list)
    let cases = [
        (Action::CursorGo, details::Key::Open),
        (
            Action::CursorSplit,
            details::Key::OpenIn(Opening::Split(Axis::Column)),
        ),
        (
            Action::CursorVsplit,
            details::Key::OpenIn(Opening::Split(Axis::Row)),
        ),
        (Action::CursorTab, details::Key::OpenIn(Opening::Tab)),
    ];
    for (action, want) in cases {
        assert_eq!(details_key(action.clone()), Some(want), "{action:?}");
    }
    assert_eq!(details_key(Action::CursorClose), None);
}

#[test]
fn a_drawn_image_s_window_takes_the_viewer_s_actions() {
    let drawn = Tab::Drawn {
        environment: here(),
        session: "a".into(),
        id: 7,
        width: 64,
        height: 32,
    };
    let run = showing(Area::Console).send(show(drawn)).send(perform(
        Action::ViewerZoomIn,
        None,
        Probe::default(),
    ));
    assert!(
        matches!(
            run.last_effects(),
            [Effect::Viewer {
                action: ViewerAction::ZoomIn,
                ..
            }]
        ),
        "{:?}",
        run.last_effects()
    );
}

#[test]
fn an_environment_no_longer_kept_drops_its_host_and_tabs_and_tells_the_window() {
    use crate::testing::{shows_there, there};

    let run = shows_there(showing(Area::Sidebar), [session("b")])
        .send(Msg::ShowSession(there(), "b".into()))
        .send(Msg::TreeSelect(Some(Item::Session(there(), "b".into()))))
        .send(Msg::EnvironmentRemoved(there()));
    assert!(run.state().hosts.get(&there()).is_none());
    assert!(
        run.state()
            .tree
            .selected
            .as_ref()
            .is_none_or(|row| row.environment() != &there())
    );
    assert!(
        run.state()
            .content
            .windows
            .shown()
            .iter()
            .all(|t| t.environment() != &there())
    );
    assert!(
        run.last_effects()
            .contains(&Effect::EnvironmentClosed(there()))
    );
    assert!(
        !run.last_effects().iter().any(|e| matches!(
            e,
            Effect::Host {
                request: Request::Stop { .. } | Request::Kill { .. },
                ..
            }
        )),
        "its sessions keep running"
    );
}

#[test]
fn this_computer_is_never_removed_from_the_window() {
    use crate::testing::{shows_there, there};

    let gone =
        shows_there(showing(Area::Sidebar), [session("b")]).send(Msg::EnvironmentRemoved(here()));
    assert!(gone.state().hosts.get(&here()).is_some());
    assert!(gone.state().hosts.get(&there()).is_some());
    assert!(gone.last_effects().is_empty());
}

#[test]
fn pairing_with_a_work_machine_opens_its_sheet_from_anywhere() {
    for area in [Area::Sidebar, Area::Console] {
        let run = showing(area).send(perform(Action::MachineAdd, None, Probe::default()));
        assert!(run.state().overlays.adding, "{area:?}");
        assert!(run.last_effects().is_empty(), "{area:?}");
    }
}

#[test]
fn a_new_project_s_sheet_opens_from_anywhere_whatever_row_is_selected() {
    let on_row =
        showing(Area::Sidebar).send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))));
    for run in [showing(Area::Console), on_row] {
        let run = run.send(perform(Action::ProjectNew, None, Probe::default()));
        let sheet = run
            .state()
            .overlays
            .project_sheet
            .as_ref()
            .expect("the sheet is open");
        assert_eq!(sheet.project, None);
        assert_eq!(sheet.seed, None);
    }
}

#[test]
fn the_settings_open_for_the_environment_of_the_selected_row_or_else_of_the_tab_shown() {
    use crate::testing::{shows_there, there};

    let opened = |run: Scenario| {
        run.send(perform(Action::SettingsOpen, None, Probe::default()))
            .last_effects()
            .to_vec()
    };
    let showing_there = || {
        shows_there(showing(Area::Sidebar), [session("b")])
            .send(Msg::ShowSession(there(), "b".into()))
    };
    // (where the keys are, the row selected, the environment)
    let cases = [
        (Area::Console, None, there()),
        (
            Area::Sidebar,
            Some(Item::Session(here(), "a".into())),
            here(),
        ),
        (
            Area::Sidebar,
            Some(Item::Session(there(), "b".into())),
            there(),
        ),
    ];
    for (area, row, environment) in cases {
        let run = showing_there()
            .send(Msg::TreeSelect(row.clone()))
            .send(Msg::Focus(area));
        assert_eq!(
            opened(run),
            [Effect::OpenSettings(environment.clone())],
            "{area:?} {row:?}"
        );
    }
}

#[test]
fn the_daemon_restart_is_asked_for_the_environment_of_the_selected_row_or_else_of_the_tab_shown() {
    use crate::overlay::confirm::Ask;
    use crate::testing::{shows_there, there};

    let showing_there = || {
        shows_there(showing(Area::Sidebar), [session("b")])
            .send(Msg::ShowSession(there(), "b".into()))
    };
    // (where the keys are, the row selected, the environment)
    let cases = [
        (Area::Console, None, there()),
        (
            Area::Sidebar,
            Some(Item::Session(here(), "a".into())),
            here(),
        ),
        (
            Area::Sidebar,
            Some(Item::Session(there(), "b".into())),
            there(),
        ),
    ];
    for (area, row, environment) in cases {
        let run = showing_there()
            .send(Msg::TreeSelect(row.clone()))
            .send(Msg::Focus(area))
            .send(perform(Action::DaemonRestart, None, Probe::default()));
        assert_eq!(
            run.state().overlays.confirm,
            Some(Ask::RestartDaemon(environment.clone())),
            "{area:?} {row:?}"
        );
    }
}

#[test]
fn an_environment_no_longer_kept_takes_its_daemon_s_banner_away() {
    use crate::testing::{shows_there, there};

    let run = shows_there(showing(Area::Sidebar), [session("b")])
        .send(Msg::DaemonStanding {
            environment: there(),
            note: Some("old".into()),
        })
        .send(Msg::EnvironmentRemoved(there()));
    assert_eq!(run.state().overlays.banner.shown(), None);
}

#[test]
fn retrying_and_pairing_again_go_to_the_machine_of_the_selected_row_or_else_of_the_tab_shown() {
    use crate::testing::{shows_there, there};

    let showing_there = || {
        shows_there(showing(Area::Sidebar), [session("b")])
            .send(Msg::ShowSession(there(), "b".into()))
    };
    let on_here = |run: Scenario| {
        run.send(Msg::TreeSelect(Some(Item::Session(here(), "a".into()))))
            .send(Msg::Focus(Area::Sidebar))
    };
    let from_console = |run: Scenario| run.send(Msg::Focus(Area::Console));
    let ran = |run: Scenario, action| {
        run.send(perform(action, None, Probe::default()))
            .last_effects()
            .to_vec()
    };
    assert_eq!(
        ran(on_here(showing_there()), Action::MachineRetry),
        [Effect::RetryEnvironment(here())]
    );
    assert_eq!(
        ran(from_console(showing_there()), Action::MachineRetry),
        [Effect::RetryEnvironment(there())]
    );
    assert_eq!(
        ran(on_here(showing_there()), Action::MachinePair),
        [Effect::PairAgain(here())]
    );
    assert_eq!(
        ran(from_console(showing_there()), Action::MachinePair),
        [Effect::PairAgain(there())]
    );
    assert_eq!(
        ran(on_here(showing_there()), Action::MachineEditor),
        [Effect::OpenRemoteEditor(here())]
    );
    assert_eq!(
        ran(from_console(showing_there()), Action::MachineEditor),
        [Effect::OpenRemoteEditor(there())]
    );
}

/// The workspace row of the repository the session `a` and the shell 7 run
/// in.
fn workspace_row(run: &Scenario) -> Item {
    let tree = tree::listed(run.state().hosts.work(&here()));
    Item::Workspace(here(), tree.workspaces[0].root.clone())
}

#[test]
fn removing_a_workspace_asks_first_naming_what_ends_and_then_ends_it_all() {
    use crate::overlay::confirm::Ask;

    let run = showing(Area::Sidebar);
    let row = workspace_row(&run);
    let asked = run.send(Msg::TreeSelect(Some(row))).send(perform(
        Action::WorkspaceRemove,
        None,
        Probe::default(),
    ));
    let Some(Ask::RemoveWorkspace {
        environment,
        sessions,
        terminals,
        ..
    }) = asked.state().overlays.confirm.clone()
    else {
        panic!("{:?}", asked.state().overlays.confirm);
    };
    assert_eq!(environment, here());
    assert_eq!(
        sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["a"]
    );
    assert_eq!(terminals, [7]);
    assert!(asked.last_effects().is_empty());

    let answered = asked.send(Msg::ConfirmAnswer(true));
    assert!(
        matches!(
            answered.last_effects(),
            [
                Effect::Host {
                    request: Request::Stop { session },
                    ..
                },
                Effect::EndShell { id: 7, .. },
                Effect::Host {
                    request: Request::DropWorkspace { root, project: None },
                    ..
                },
            ] if session.id == "a" && root == std::path::Path::new("/r")
        ),
        "{:?}",
        answered.last_effects()
    );
}

#[test]
fn a_workspace_where_nothing_runs_is_removed_without_asking() {
    let run = Scenario::new()
        .event(snapshot().listed(listed().kept("/notes")))
        .send(Msg::Focus(Area::Sidebar));
    let row = workspace_row(&run);
    let removed = run.send(Msg::TreeSelect(Some(row))).send(perform(
        Action::WorkspaceRemove,
        None,
        Probe::default(),
    ));
    assert_eq!(removed.state().overlays.confirm, None);
    assert_eq!(
        removed.last_effects(),
        [Effect::Host {
            environment: here(),
            request: Request::DropWorkspace {
                root: "/notes".into(),
                project: None,
            },
        }]
    );
}

#[test]
fn removing_a_repository_of_a_named_project_takes_it_out_of_the_project_alone() {
    let run = Scenario::new()
        .event(
            snapshot()
                .with(|work| {
                    work.tree.projects = vec![
                        tsumugi_model::testing::project("p1", "EC")
                            .repo("/r")
                            .build(),
                    ]
                })
                .listed(listed().session(session("a").cwd("/r"))),
        )
        .send(Msg::Focus(Area::Sidebar));
    let removed = run
        .send(Msg::TreeSelect(Some(Item::Workspace(here(), "/r".into()))))
        .send(perform(Action::WorkspaceRemove, None, Probe::default()));
    assert_eq!(removed.state().overlays.confirm, None, "nothing ends");
    assert_eq!(
        removed.last_effects(),
        [Effect::Host {
            environment: here(),
            request: Request::DropWorkspace {
                root: "/r".into(),
                project: Some("p1".into()),
            },
        }]
    );
}

#[test]
fn removing_a_workspace_from_anywhere_but_its_row_asks_nothing() {
    let run = showing(Area::Console).send(perform(Action::WorkspaceRemove, None, Probe::default()));
    assert_eq!(run.state().overlays.confirm, None);
    assert!(run.last_effects().is_empty());
}

/// The worktree row the session `a` and the shell 7 run in.
fn worktree_row(run: &Scenario) -> Item {
    let tree = tree::listed(run.state().hosts.work(&here()));
    Item::Worktree(
        here(),
        tree.worktrees().next().unwrap().worktree.path.clone(),
    )
}

#[test]
fn closing_a_worktree_asks_first_naming_what_ends_and_then_ends_it_all() {
    use crate::overlay::confirm::Ask;

    let run = showing(Area::Sidebar);
    let row = worktree_row(&run);
    let asked = run.send(Msg::TreeSelect(Some(row.clone()))).send(perform(
        Action::WorktreeClose,
        None,
        Probe::default(),
    ));
    let Some(Ask::CloseWorktree {
        environment,
        sessions,
        terminals,
        ..
    }) = asked.state().overlays.confirm.clone()
    else {
        panic!("{:?}", asked.state().overlays.confirm);
    };
    assert_eq!(environment, here());
    assert_eq!(
        sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["a"]
    );
    assert_eq!(terminals, [7]);
    assert!(asked.last_effects().is_empty());

    let answered = asked.send(Msg::ConfirmAnswer(true));
    assert!(
        matches!(
            answered.last_effects(),
            [
                Effect::Host {
                    request: Request::Stop { session },
                    ..
                },
                Effect::EndShell { id: 7, .. },
            ] if session.id == "a"
        ),
        "{:?}",
        answered.last_effects()
    );
}

/// The task `t1` in `state`, led in its folder by the session `lead`, with
/// the session `work` and the shell 9 in its worktree of api, beside the
/// session `c` of another repository.
fn task_scenario(state: tsumugi_model::LocalIssueState) -> Scenario {
    const TASK: &str = "/projects/p1/tasks/t1";
    let task = tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 0,
        members: Vec::new(),
        id: "t1".into(),
        dir: TASK.into(),
        title: "Add member editing".into(),
        body: String::new(),
        state,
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
    let api = format!("{TASK}/api");
    let built = snapshot().listed(
        listed()
            .found(TASK, None)
            .found(
                &api,
                Some(crate::testing::worktree(&api, "/api", "tsumugi/t1")),
            )
            .session(session("lead").cwd(TASK))
            .session(session("work").cwd(&api))
            .session(session("c").cwd("/web"))
            .terminal(shell(9, &api)),
    );
    let mut work = built.build();
    work.tree.local_issues = vec![task];
    Scenario::new()
        .event(snapshot().tree(work.tree))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Task(here(), "t1".into()))))
}

#[test]
fn stopping_a_task_asks_first_and_then_ends_what_runs_in_its_folder_and_worktrees() {
    use crate::overlay::confirm::Ask;

    let asked = task_scenario(tsumugi_model::LocalIssueState::Running).send(perform(
        Action::TaskStop,
        None,
        Probe::default(),
    ));
    let Some(Ask::StopTask {
        name,
        sessions,
        terminals,
        ..
    }) = asked.state().overlays.confirm.clone()
    else {
        panic!("{:?}", asked.state().overlays.confirm);
    };
    assert_eq!(name, "Add member editing");
    let mut ids: Vec<_> = sessions.iter().map(|s| s.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["lead", "work"]);
    assert_eq!(terminals, [9]);
    assert!(asked.last_effects().is_empty());
    let answered = asked.send(Msg::ConfirmAnswer(true));
    let stopped = answered
        .last_effects()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Effect::Host {
                    request: Request::Stop { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(stopped, 2, "{:?}", answered.last_effects());
    assert!(
        answered
            .last_effects()
            .iter()
            .any(|e| matches!(e, Effect::EndShell { id: 9, .. }))
    );
}

#[test]
fn a_task_is_taken_off_the_lists_only_once_nothing_works_on_it() {
    let ended = task_scenario(tsumugi_model::LocalIssueState::Failed).send(perform(
        Action::TaskHide,
        None,
        Probe::default(),
    ));
    assert_eq!(
        ended.last_effects(),
        [Effect::ChangeProject {
            environment: here(),
            ask: tsumugi_protocol::Ask::HideLocalIssue {
                id: "t1".into(),
                hidden: true,
            },
        }]
    );
    let running = task_scenario(tsumugi_model::LocalIssueState::Running).send(perform(
        Action::TaskHide,
        None,
        Probe::default(),
    ));
    assert!(
        running
            .last_effects()
            .iter()
            .all(|e| !matches!(e, Effect::ChangeProject { .. }))
    );
    assert!(running.state().chrome.status.line.is_some());
}

#[test]
fn closing_a_worktree_where_nothing_runs_or_from_anywhere_but_its_row_does_nothing() {
    let vacant = Scenario::new()
        .event(snapshot().listed(listed().kept("/notes")))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Worktree(
            here(),
            "/notes".into(),
        ))))
        .send(perform(Action::WorktreeClose, None, Probe::default()));
    let elsewhere =
        showing(Area::Console).send(perform(Action::WorktreeClose, None, Probe::default()));
    for run in [vacant, elsewhere] {
        assert_eq!(run.state().overlays.confirm, None);
        assert!(run.last_effects().is_empty());
    }
}

#[test]
fn reading_the_console_starts_from_its_window_or_the_prompt_below_whatever_it_shows() {
    // (what the console shows, where the keys are, a pane shown) -> reading starts
    let shell = show(Tab::Terminal(here(), 7));
    let cases = [
        (None, Area::Console, true, true),
        (Some(shell.clone()), Area::Console, true, true),
        (None, Area::Prompt, true, true),
        (None, Area::Sidebar, true, false),
        (Some(shell), Area::Console, false, false),
    ];
    for (shown, area, pane, want) in cases {
        let run = showing(area);
        let run = match shown {
            Some(msg) => run.send(msg).send(Msg::Focus(area)),
            None => run,
        };
        let probe = Probe {
            pane,
            ..with_pane()
        };
        let run = run.send(perform(Action::ConsoleRead, Some("["), probe));
        assert_eq!(
            run.last_effects()
                .contains(&Effect::ReadConsole(Vec::new())),
            want,
            "{area:?} {pane}: {:?}",
            run.last_effects()
        );
        if want {
            assert_eq!(run.state().content.focus, Area::Console, "{area:?}");
        }
    }
}

/// The keys in the tree on item `number` of `listing` of `/r`, which is on
/// GitHub with pull request 7 and issue 8 read.
fn on_github_item(listing: tsumugi_model::github::Listing, number: u64) -> Scenario {
    use tsumugi_model::github::{Item as GitHubItem, Repository};
    use tsumugi_protocol::TreeChange;

    let item = |number: u64, title: &str, kind: &str| GitHubItem {
        number,
        title: title.into(),
        url: format!("https://github.com/o/r/{kind}/{number}"),
        author: "me".into(),
        draft: false,
        ..Default::default()
    };
    let mut repository = Repository::new("o/r");
    repository.pulls = Some(Ok(vec![item(7, "Fix the login", "pull")]));
    repository.issues = Some(Ok(vec![item(8, "Login fails", "issues")]));
    showing(Area::Sidebar)
        .event(crate::testing::patch(2).change(TreeChange::GitHub {
            repository: "/r".into(),
            github: Some(Box::new(repository)),
        }))
        .send(Msg::TreeSelect(Some(Item::GitHubItem(
            here(),
            "/r".into(),
            listing,
            number,
        ))))
}

#[test]
fn a_new_session_on_an_issue_is_a_draft_in_its_repository_its_prompt_naming_the_issue() {
    use tsumugi_model::github::Listing;

    let run = on_github_item(Listing::Issues, 8).send(perform(
        Action::SessionNew,
        None,
        Probe::default(),
    ));
    let active = run.state().content.active().cloned();
    assert!(
        matches!(&active, Some(Tab::Draft { worktree, .. }) if worktree.starts_with("/r")),
        "{active:?}"
    );
    assert!(run.last_effects().contains(&Effect::PromptRestore {
        tab: active,
        text: "Issue #8: Login fails\nhttps://github.com/o/r/issues/8\n".into(),
        images: Vec::new(),
    }));
}

#[test]
fn browsing_a_pull_request_or_an_issue_opens_its_page_on_github() {
    use tsumugi_model::github::Listing;

    let run = on_github_item(Listing::Pulls, 7).send(perform(
        Action::CursorBrowse,
        None,
        Probe::default(),
    ));
    assert_eq!(
        run.last_effects(),
        [Effect::Open {
            environment: here(),
            target: "https://github.com/o/r/pull/7".into(),
        }]
    );
}

#[test]
fn browsing_in_the_console_opens_the_pull_request_its_tab_shows() {
    use tsumugi_model::github::Listing;

    let run = on_github_item(Listing::Issues, 8)
        .send(Msg::OpenRow {
            item: Item::GitHubItem(here(), "/r".into(), Listing::Pulls, 7),
            how: None,
            take_keys: true,
        })
        .send(perform(Action::CursorBrowse, None, Probe::default()));
    assert_eq!(
        run.last_effects(),
        [Effect::Open {
            environment: here(),
            target: "https://github.com/o/r/pull/7".into(),
        }]
    );
}

#[test]
fn reading_the_work_again_reads_again_the_pull_request_shown() {
    use tsumugi_model::github::Listing;

    let run = on_github_item(Listing::Pulls, 7)
        .send(Msg::OpenRow {
            item: Item::GitHubItem(here(), "/r".into(), Listing::Pulls, 7),
            how: None,
            take_keys: true,
        })
        .send(perform(Action::Refresh, None, Probe::default()));
    assert!(matches!(
        run.last_effects().first(),
        Some(Effect::Viewer {
            action: crate::viewers::ViewerAction::Reload,
            ..
        })
    ));
}

#[test]
fn browsing_a_row_not_on_github_does_nothing() {
    let run = showing(Area::Sidebar).send(perform(Action::CursorBrowse, None, Probe::default()));
    assert_eq!(run.last_effects(), []);
}

#[test]
fn a_new_session_on_a_pull_request_asks_for_a_worktree_at_its_head_first() {
    use tsumugi_model::github::Listing;

    let run =
        on_github_item(Listing::Pulls, 7).send(perform(Action::SessionNew, None, Probe::default()));
    assert_eq!(
        run.last_effects(),
        [Effect::PullWorktree {
            environment: here(),
            repository: "/r".into(),
            number: 7,
            prompt: "Pull request #7: Fix the login\nhttps://github.com/o/r/pull/7\n".into(),
        }]
    );
    let made = run.send(Msg::DraftWritten {
        environment: here(),
        worktree: "/r-wt/pr-7".into(),
        prompt: "Pull request #7".into(),
    });
    let active = made.state().content.active().cloned();
    assert!(
        matches!(&active, Some(Tab::Draft { worktree, .. }) if worktree.as_path() == std::path::Path::new("/r-wt/pr-7")),
        "{active:?}"
    );
    assert_eq!(made.state().content.focus, Area::Prompt);
    assert!(made.last_effects().contains(&Effect::PromptRestore {
        tab: active,
        text: "Pull request #7".into(),
        images: Vec::new(),
    }));
}

#[test]
fn marking_unread_acts_on_the_session_the_console_shows_and_needs_one() {
    let run =
        showing(Area::Console).send(perform(Action::SessionMarkUnread, None, Probe::default()));
    let state = run.state();
    let tree = state.hosts.own().work.as_ref().unwrap().tree.tree();
    let (_, _, a) = tree.find("a").unwrap();
    assert!(state.tree.completions.on(&crate::testing::here()).unread(a));
    let run = Scenario::new().event(listing()).send(perform(
        Action::SessionMarkUnread,
        None,
        Probe::default(),
    ));
    assert_eq!(run.state().tree.completions.unread_count(), 0);
}

#[test]
fn muting_silences_the_worktree_of_the_session_shown_and_again_lets_it_be_told() {
    let run =
        showing(Area::Console).send(perform(Action::NotificationsMute, None, Probe::default()));
    let silenced = |run: &Scenario| {
        let state = run.state();
        let tree = state.hosts.own().work.as_ref().unwrap().tree.tree();
        state.notices.mutes.silences(&here(), tree, &[], "a")
    };
    assert!(silenced(&run));
    let run = run.send(perform(Action::NotificationsMute, None, Probe::default()));
    assert!(!silenced(&run));
}

#[test]
fn muting_on_a_project_s_row_silences_its_folder_and_no_other_project() {
    let on_row = |run: Scenario, id: &str| {
        run.send(Msg::TreeSelect(Some(Item::Project(here(), id.into()))))
            .send(Msg::Focus(Area::Sidebar))
            .send(perform(Action::NotificationsMute, None, Probe::default()))
    };
    let listed = || {
        Scenario::new().event(listing().with(|work| {
            work.tree.projects = vec![
                tsumugi_model::testing::project("p1", "One")
                    .folder("/proj/p1")
                    .build(),
                tsumugi_model::testing::project("p2", "Two")
                    .folder("/proj/p2")
                    .build(),
            ];
        }))
    };
    let muted = |run: &Scenario, folder: &str| {
        run.state()
            .notices
            .mutes
            .is_muted(&here(), std::path::Path::new(folder))
    };
    let run = on_row(listed(), "p1");
    assert!(muted(&run, "/proj/p1"));
    assert!(!muted(&run, "/proj/p2"));
    assert!(matches!(run.last_effects(), [Effect::KeepMutes(_)]));
    let run = on_row(run, "p1");
    assert!(!muted(&run, "/proj/p1"));
    // A project without a folder, or one not listed, has nothing to mute.
    let run = on_row(listed(), "gone");
    assert!(run.last_effects().is_empty());
}

#[test]
fn muting_with_nothing_shown_does_nothing() {
    let run = Scenario::new().event(listing()).send(perform(
        Action::NotificationsMute,
        None,
        Probe::default(),
    ));
    assert!(run.last_effects().is_empty());
}

fn exited_listing() -> SnapshotBuilder {
    snapshot().listed(
        listed()
            .session(session("a").rest(tsumugi_model::Rest::Exited))
            .session(session("b")),
    )
}

#[test]
fn restarting_asks_the_host_to_bring_back_the_session_that_exited_and_no_other() {
    let run = Scenario::new()
        .event(exited_listing())
        .send(Msg::ShowSession(here(), "a".into()))
        .send(Msg::Focus(Area::Console))
        .send(perform(Action::SessionRestart, None, Probe::default()));
    assert!(run.last_effects().contains(&Effect::BringBack {
        environment: here(),
        ids: vec!["a".into()],
    }));

    let running = Scenario::new()
        .event(exited_listing())
        .send(Msg::ShowSession(here(), "b".into()))
        .send(Msg::Focus(Area::Console))
        .send(perform(Action::SessionRestart, None, Probe::default()));
    assert!(
        !running
            .last_effects()
            .iter()
            .any(|e| matches!(e, Effect::BringBack { .. }))
    );
}

#[test]
fn ending_from_tree_or_console_asks_unless_the_command_has_exited() {
    use tsumugi_model::TerminalProgram::*;
    for (program, exit) in [
        (Shell, None),
        (Neovim, None),
        (Command, None),
        (Command, Some(1)),
    ] {
        for area in [Area::Sidebar, Area::Console] {
            let mut terminal = shell(7, "/r");
            terminal.program = program;
            terminal.exit = exit;
            let run = Scenario::new()
                .event(snapshot().listed(listed().terminal(terminal)))
                .send(show(Tab::Terminal(here(), 7)))
                .send(Msg::TreeSelect(Some(Item::Terminal(here(), 7))))
                .send(Msg::Focus(area))
                .send(perform(Action::SessionStop, None, Probe::default()));
            if exit.is_none() {
                assert!(
                    run.state().overlays.confirm.is_some(),
                    "{program:?} {area:?}"
                );
                let run = run.send(Msg::ConfirmAnswer(false));
                assert!(run.last_effects().is_empty());
                assert_eq!(
                    run.state().content.active(),
                    Some(&Tab::Terminal(here(), 7))
                );
            } else {
                assert_eq!(
                    run.last_effects().last(),
                    Some(&Effect::EndShell {
                        environment: here(),
                        id: 7
                    })
                );
            }
        }
    }
}

#[test]
fn neither_key_on_an_unrelated_row_targets_the_visible_session() {
    for row in [
        Item::Worktree(here(), "/r".into()),
        Item::Task(here(), "t".into()),
        Item::Project(here(), "p".into()),
        Item::LocalIssue(here(), "/r".into(), "i".into()),
        Item::Resource(here(), "p".into(), "r".into()),
        Item::Heading(here(), "/r".into(), nav::Heading::Files),
        Item::Heading(here(), "/r".into(), nav::Heading::Browser),
    ] {
        for action in [Action::CursorClose, Action::SessionStop] {
            let run = showing(Area::Sidebar)
                .send(Msg::TreeSelect(Some(row.clone())))
                .send(perform(action, None, Probe::default()));
            assert_eq!(run.state().overlays.confirm, None, "{row:?}");
            assert_eq!(run.state().content.active(), Some(&session_tab("a")));
            assert!(run.last_effects().is_empty());
        }
    }
}

#[test]
fn ending_pages_counts_only_the_pages_present_when_asked() {
    let page = || Tab::Browser {
        environment: here(),
        worktree: "/r".into(),
        id: Default::default(),
    };
    let first = page();
    let later = page();
    let run = showing(Area::Sidebar)
        .send(show(first))
        .send(show(page()))
        .send(Msg::TreeSelect(Some(Item::Heading(
            here(),
            "/r".into(),
            nav::Heading::Browser,
        ))))
        .send(Msg::Focus(Area::Sidebar))
        .send(perform(Action::CursorClose, None, Probe::default()));
    assert_eq!(run.state().content.pages().len(), 2);
    let run = run.send(perform(Action::SessionStop, None, Probe::default()));
    assert!(
        run.state()
            .overlays
            .confirm
            .as_ref()
            .unwrap()
            .dialog()
            .1
            .contains('2')
    );
    let run = run.send(show(later.clone())).send(Msg::ConfirmAnswer(true));
    assert_eq!(run.state().content.pages().len(), 1);
    assert_eq!(run.state().content.active(), Some(&later));
}

#[test]
fn each_process_heading_ends_only_its_kind_and_keeps_later_arrivals() {
    use nav::Heading::*;
    let snapshot_of = |extra| {
        let mut editor = shell(8, "/r");
        editor.program = tsumugi_model::TerminalProgram::Neovim;
        let mut work = listed()
            .repo("/r")
            .session(session("a").cwd("/r"))
            .terminal(shell(7, "/r"))
            .terminal(editor);
        if extra {
            work = work
                .terminal(shell(9, "/r"))
                .session(session("later").cwd("/r"));
        }
        snapshot().listed(work).with(|work| {
            work.tree
                .shell_busy
                .insert(tsumugi_model::daemon::hex(7), false);
        })
    };
    for heading in [Sessions, Terminals, Neovim] {
        for across in [false, true] {
            let row = if across {
                Item::Across(here(), "/r".into(), heading)
            } else {
                Item::Heading(here(), "/r".into(), heading)
            };
            let run = Scenario::new()
                .event(snapshot_of(false))
                .send(Msg::TreeSelect(Some(row)))
                .send(Msg::Focus(Area::Sidebar))
                .send(perform(Action::SessionStop, None, Probe::default()));
            assert!(
                run.state()
                    .overlays
                    .confirm
                    .as_ref()
                    .unwrap()
                    .dialog()
                    .1
                    .contains('1')
            );
            let run = run.event(snapshot_of(true)).send(Msg::ConfirmAnswer(true));
            match heading {
                Sessions => assert!(
                    matches!(run.last_effects(),[Effect::Host{request:Request::Stop{session},..}] if session.id=="a")
                ),
                _ => assert_eq!(
                    run.last_effects(),
                    [Effect::EndShell {
                        environment: here(),
                        id: if heading == Neovim { 8 } else { 7 }
                    }]
                ),
            }
        }
    }
}

#[test]
fn both_keys_close_a_page_or_reference_without_stopping_any_process() {
    let id = content::BrowserId::new();
    let listing = tsumugi_model::github::Listing::Pulls;
    for (row, tab) in [
        (
            Item::Browser(here(), "/r".into(), id),
            Tab::Browser {
                environment: here(),
                worktree: "/r".into(),
                id,
            },
        ),
        (
            Item::GitHubItem(here(), "/r".into(), listing, 1),
            Tab::GitHub {
                environment: here(),
                repository: "/r".into(),
                listing,
                number: 1,
            },
        ),
        (
            Item::File {
                environment: here(),
                worktree: "/r".into(),
                path: "/r/f".into(),
                dir: false,
            },
            Tab::Viewer(here(), "/r/f".into()),
        ),
    ] {
        for action in [Action::CursorClose, Action::SessionStop] {
            let run = showing(Area::Sidebar)
                .send(show(tab.clone()))
                .send(Msg::TreeSelect(Some(row.clone())))
                .send(Msg::Focus(Area::Sidebar))
                .send(perform(action, None, Probe::default()));
            assert!(!run.state().content.windows.shows_anywhere(&tab), "{row:?}");
            assert!(run.state().overlays.confirm.is_none());
            assert!(!run.last_effects().iter().any(|effect| matches!(
                effect,
                Effect::EndShell { .. }
                    | Effect::Host {
                        request: Request::Stop { .. },
                        ..
                    }
            )));
        }
    }
}

#[test]
fn closing_terminal_tabs_keeps_shells_commands_and_neovim_running() {
    use tsumugi_model::TerminalProgram::*;
    for program in [Shell, Command, Neovim] {
        let mut terminal = shell(7, "/r");
        terminal.program = program;
        let tab = Tab::Terminal(here(), 7);
        let run = Scenario::new()
            .event(snapshot().listed(listed().terminal(terminal)))
            .send(show(tab.clone()))
            .send(Msg::TreeSelect(Some(Item::Terminal(here(), 7))))
            .send(Msg::Focus(Area::Sidebar))
            .send(perform(Action::CursorClose, None, Probe::default()));
        assert!(!run.state().content.windows.shows_anywhere(&tab));
        assert!(run.state().overlays.confirm.is_none());
        assert!(
            !run.last_effects()
                .iter()
                .any(|effect| matches!(effect, Effect::EndShell { .. }))
        );
    }
}

#[test]
fn ending_a_diff_in_the_console_closes_only_the_review() {
    use tsumugi_model::repository::{Rev, Spot};
    let diff = Tab::Diff {
        environment: here(),
        worktree: "/r".into(),
        spot: Box::new(Spot::Files(Rev::WorkingCopy)),
    };
    let run = showing(Area::Sidebar)
        .send(show(diff.clone()))
        .send(Msg::Focus(Area::Console))
        .send(perform(Action::SessionStop, None, Probe::default()));
    assert!(!run.state().content.windows.shows_anywhere(&diff));
    assert!(run.state().overlays.confirm.is_none());
}

#[test]
fn only_a_known_idle_shell_can_request_an_immediate_guarded_end() {
    for busy in [None, Some(true), Some(false)] {
        let run = Scenario::new()
            .event(listing().with(|work| {
                if let Some(value) = busy {
                    work.tree
                        .shell_busy
                        .insert(tsumugi_model::daemon::hex(7), value);
                }
            }))
            .send(Msg::TreeSelect(Some(Item::Terminal(here(), 7))))
            .send(Msg::Focus(Area::Sidebar))
            .send(perform(Action::SessionStop, None, Probe::default()));
        assert_eq!(run.state().overlays.confirm.is_none(), busy == Some(false));
        if busy == Some(false) {
            assert!(matches!(
                run.last_effects().last(),
                Some(Effect::Host {
                    request: Request::EndIdleShell { id: 7 },
                    ..
                })
            ));
        }
    }
}
