use super::*;
use crate::testing::here;

fn grouped(target: Target, s: Option<&Session>) -> Vec<Vec<Action>> {
    groups(&target, s, Reach::Here, false)
        .into_iter()
        .map(|g| g.into_iter().map(|(a, _)| a).collect())
        .collect()
}

#[test]
fn every_entry_of_every_menu_shows_an_icon_and_has_a_row_in_the_table() {
    let own = session();
    let targets = [
        Target::Agent(here(), "a".into()),
        Target::Row(Item::Workspace(here(), "/api".into())),
        Target::Row(Item::Worktree(here(), "/api".into())),
        Target::Row(Item::Session(here(), "a".into())),
        Target::Row(Item::Waiting(here(), "a".into())),
        Target::Row(Item::Terminal(here(), 1)),
        Target::Row(Item::ProjectPart(here(), "p1".into(), ProjectPart::Tasks)),
        Target::Row(Item::ProjectPart(
            here(),
            "p1".into(),
            ProjectPart::Resources,
        )),
        Target::Row(Item::ProjectPart(here(), "p1".into(), ProjectPart::Issues)),
        Target::Row(Item::Project(here(), "p1".into())),
        Target::Row(Item::Resource(here(), "p1".into(), "r1".into())),
        Target::Row(Item::ProjectPart(
            here(),
            "p1".into(),
            ProjectPart::Repositories,
        )),
        Target::Row(Item::Task(here(), "t1".into())),
        Target::Row(Item::Bot(here(), "p1".into(), "b1".into())),
        Target::Tab(Tab::Session(here(), "a".into())),
        Target::Tab(Tab::Terminal(here(), 1)),
        Target::Link { at: 0, file: true },
        Target::Pinned { at: 0, file: true },
        Target::Commit { at: 0 },
        Target::Change { at: 0 },
        Target::Panel,
        Target::Code,
        Target::Lines(diff_tab()),
    ];
    for target in targets {
        for s in [None, Some(&own)] {
            for (action, label) in entries(&target, s, Reach::Here) {
                assert!(action.icon().is_some(), "{label}");
                assert!(action.spec().row.is_some(), "{label}");
            }
        }
    }
}

#[test]
fn a_link_of_the_overview_is_opened_or_copied_and_a_file_revealed_too() {
    assert_eq!(
        actions(Target::Link { at: 2, file: false }, None),
        [Action::CursorGo, Action::CursorCopy, Action::ResourceKeep]
    );
    assert_eq!(
        actions(Target::Link { at: 2, file: true }, None),
        [
            Action::CursorGo,
            Action::CursorCopy,
            Action::CursorReveal,
            Action::ResourceKeep
        ]
    );
}

#[test]
fn a_pinned_resource_opens_where_a_file_does_and_is_copied_edited_and_removed() {
    assert_eq!(
        grouped(Target::Pinned { at: 1, file: false }, None),
        [
            [&OPENS[..], &[Action::CursorCopy, Action::ResourceEdit]].concat(),
            vec![Action::ResourceRemove]
        ]
    );
    assert!(actions(Target::Pinned { at: 1, file: true }, None).contains(&Action::CursorReveal));
}

#[test]
fn the_panel_itself_offers_to_keep_a_resource() {
    assert_eq!(
        actions(Target::Panel, None),
        [
            Action::ResourceAdd,
            Action::MemoAdd,
            Action::ResourceCapture,
            Action::ResourceCaptureLater,
            Action::ResourceRecordClip
        ]
    );
}

#[test]
fn a_menu_draws_going_starting_and_ending_apart() {
    let s = session();
    assert_eq!(
        grouped(Target::Row(Item::Session(here(), "a".into())), Some(&s)),
        [
            [
                &OPENS[..],
                &[
                    Action::SessionRename,
                    Action::SessionMarkUnread,
                    Action::NotificationsMute,
                    Action::CursorCopy
                ]
            ]
            .concat(),
            vec![
                Action::SessionNew,
                Action::ShellOpen,
                Action::NeovimOpen,
                Action::BrowserOpen,
                Action::LocalIssues
            ],
            vec![Action::CursorClose, Action::SessionStop],
        ]
    );
    assert_eq!(
        grouped(Target::Tab(Tab::Terminal(here(), 1)), None),
        [
            vec![
                Action::ShellVsplit,
                Action::ShellSplit,
                Action::WindowLayoutTall,
                Action::WindowLayoutFat,
                Action::WindowLayoutGrid,
                Action::TabRename,
                Action::ConsoleBroadcastToggle
            ],
            vec![Action::TerminalRename],
            vec![Action::TabClose, Action::TerminalStop]
        ]
    );
    let draft = Tab::draft(here(), "/a");
    assert_eq!(
        actions(Target::Tab(draft), None),
        [
            Action::ShellVsplit,
            Action::ShellSplit,
            Action::WindowLayoutTall,
            Action::WindowLayoutFat,
            Action::WindowLayoutGrid,
            Action::TabRename
        ]
    );
}

/// What every row that opens offers first: where to open it.
const OPENS: [Action; 4] = [
    Action::CursorGo,
    Action::CursorSplit,
    Action::CursorVsplit,
    Action::CursorTab,
];

fn session() -> Session {
    tsumugi_model::testing::session("a").build()
}

fn actions(target: Target, s: Option<&Session>) -> Vec<Action> {
    entries(&target, s, Reach::Here)
        .into_iter()
        .map(|(a, _)| a)
        .collect()
}

#[test]
fn a_session_tsumugi_runs_can_be_opened_renamed_started_beside_and_ended() {
    let s = session();
    assert_eq!(
        actions(Target::Row(Item::Session(here(), "a".into())), Some(&s)),
        [
            &OPENS[..],
            &[
                Action::SessionRename,
                Action::SessionMarkUnread,
                Action::NotificationsMute,
                Action::CursorCopy,
                Action::SessionNew,
                Action::ShellOpen,
                Action::NeovimOpen,
                Action::BrowserOpen,
                Action::LocalIssues,
                Action::CursorClose,
                Action::SessionStop,
            ],
        ]
        .concat()
    );
}

#[test]
fn a_workspace_or_worktree_starts_sessions_and_shells_in_it() {
    let starts = [
        Action::SessionNew,
        Action::ShellOpen,
        Action::NeovimOpen,
        Action::BrowserOpen,
        Action::LocalIssues,
    ];
    assert_eq!(
        actions(Target::Row(Item::Workspace(here(), "/api".into())), None),
        [
            &[
                Action::CursorGo,
                Action::CursorCopy,
                Action::NotificationsMute
            ][..],
            &starts,
            &[
                Action::WorkspacePin,
                Action::WorktreeNew,
                Action::WorktreeDiff,
                Action::WorktreeBranch,
                Action::WorktreeReview,
                Action::WorktreeExplain,
                Action::WorktreeNotes,
                Action::WorktreeCleanup,
                Action::ProjectOpen,
                Action::WorkspaceRemove
            ]
        ]
        .concat()
    );
    assert_eq!(
        actions(Target::Row(Item::Worktree(here(), "/api".into())), None),
        [
            &OPENS[..],
            &[Action::CursorCopy, Action::NotificationsMute],
            &starts,
            &[
                Action::WorkspacePin,
                Action::WorktreeNew,
                Action::WorktreeStatusTodo,
                Action::WorktreeStatusInProgress,
                Action::WorktreeStatusInReview,
                Action::WorktreeStatusCompleted,
                Action::WorktreeStatusClear,
                Action::WorktreeDiff,
                Action::WorktreeBranch,
                Action::WorktreeReview,
                Action::WorktreeExplain,
                Action::WorktreeNotes,
                Action::WorktreeMerge,
                Action::WorktreeClose,
                Action::WorktreeDelete,
                Action::WorktreeCleanup,
                Action::WorktreeSleep,
                Action::WorktreeWake
            ]
        ]
        .concat()
    );
}

#[test]
fn the_plus_of_a_workspace_or_worktree_offers_a_new_worktree_beside_what_starts_work() {
    for row in [
        Item::Workspace(here(), "/api".into()),
        Item::Worktree(here(), "/api".into()),
    ] {
        let offered = actions(Target::Start(row), None);
        assert_eq!(offered.last(), Some(&Action::WorktreeNew));
    }
}

#[test]
fn a_project_s_headings_and_tasks_offer_what_their_keys_do_there() {
    let part = |part| Target::Row(Item::ProjectPart(here(), "p1".into(), part));
    assert_eq!(
        actions(part(ProjectPart::Tasks), None),
        [Action::CursorGo, Action::SessionNew, Action::ProjectOpen]
    );
    assert_eq!(
        actions(part(ProjectPart::Issues), None),
        [Action::CursorGo, Action::SessionNew, Action::ProjectOpen]
    );
    assert_eq!(
        actions(part(ProjectPart::Repositories), None),
        [Action::CursorGo, Action::WorkspaceAdd, Action::ProjectOpen]
    );
    assert_eq!(
        actions(part(ProjectPart::Bots), None),
        [Action::CursorGo, Action::BotAdd, Action::ProjectOpen]
    );
    assert_eq!(
        actions(
            Target::Row(Item::Bot(here(), "p1".into(), "b1".into())),
            None
        ),
        [
            Action::CursorGo,
            Action::BotEdit,
            Action::BotReset,
            Action::BotTidy,
            Action::BotDelete
        ]
    );
    // With one Home Chat the bot's row offers the session's actions too.
    let chat = session();
    let offered = actions(
        Target::Row(Item::Bot(here(), "p1".into(), "b1".into())),
        Some(&chat),
    );
    assert!(
        offered
            .windows(2)
            .any(|pair| pair == [Action::BotTidy, Action::BotTidyEnd])
    );
    for action in [
        Action::SessionMarkUnread,
        Action::SessionStop,
        Action::BotEdit,
    ] {
        assert!(offered.contains(&action), "{action:?}");
    }
    assert!(
        !offered.contains(&Action::SessionRename),
        "the row says the bot's name, not the session's"
    );
    assert_eq!(offered[0], Action::CursorGo);
    assert_eq!(
        actions(Target::Row(Item::Task(here(), "t1".into())), None),
        [
            Action::CursorGo,
            Action::TaskStart,
            Action::TaskSync,
            Action::WorktreeMerge,
            Action::TaskStop,
            Action::TaskHide,
            Action::ProjectOpen
        ]
    );
    let issue = Target::Row(Item::LocalIssue(here(), "/work".into(), "t2".into()));
    assert!(actions(issue, None).contains(&Action::CursorGo));
}

#[test]
fn a_project_s_resource_opens_and_is_removed_and_its_heading_keeps_one() {
    assert_eq!(
        actions(
            Target::Row(Item::Resource(here(), "p1".into(), "r1".into())),
            None
        ),
        [Action::CursorGo, Action::ResourceRemove]
    );
    assert_eq!(
        actions(
            Target::Row(Item::ProjectPart(
                here(),
                "p1".into(),
                ProjectPart::Resources
            )),
            None
        ),
        [
            Action::CursorGo,
            Action::ResourceAdd,
            Action::MemoAdd,
            Action::ProjectOpen
        ]
    );
}

#[test]
fn the_row_of_a_worktree_being_made_offers_nothing() {
    let row = Item::Pending(here(), "/api".into(), 1);
    assert_eq!(actions(Target::Row(row), None), Vec::<Action>::new());
}

#[test]
fn the_plus_of_a_project_offers_only_what_starts_work_there() {
    let start = Target::Start(Item::Project(here(), "p1".into()));
    assert_eq!(actions(start.clone(), None), STARTS[..6]);
    for (action, label) in entries(&start, None, Reach::Here) {
        assert!(action.icon().is_some(), "{label}");
        assert!(action.spec().row.is_some(), "{label}");
    }
}

#[test]
fn a_terminal_row_opens_it_starts_beside_it_and_offers_an_explicit_stop() {
    assert_eq!(
        actions(Target::Row(Item::Terminal(here(), 1)), None),
        [
            &OPENS[..],
            &[
                Action::TerminalRename,
                Action::CursorCopy,
                Action::SessionNew,
                Action::ShellOpen,
                Action::NeovimOpen,
                Action::BrowserOpen,
                Action::LocalIssues,
                Action::CursorClose,
                Action::TerminalStop,
            ],
        ]
        .concat()
    );
}

#[test]
fn a_file_opens_where_its_key_says_copies_its_path_makes_beside_it_and_closes_its_windows() {
    let file = Item::File {
        environment: here(),
        worktree: "/api".into(),
        path: "/api/a.rs".into(),
        dir: false,
    };
    assert_eq!(
        actions(Target::Row(file), None),
        [
            &OPENS[..],
            &[
                Action::CursorCopy,
                Action::SessionNew,
                Action::ShellOpen,
                Action::NeovimOpen,
                Action::BrowserOpen,
                Action::LocalIssues,
                Action::FileNew,
                Action::DirectoryNew,
                Action::CursorClose,
            ],
        ]
        .concat()
    );
}

#[test]
fn a_directory_and_the_files_heading_make_files_and_directories_in_them() {
    let dir = Item::File {
        environment: here(),
        worktree: "/api".into(),
        path: "/api/src".into(),
        dir: true,
    };
    let files = Item::Heading(here(), "/api".into(), crate::tree::nav::Heading::Files);
    let sessions = Item::Heading(here(), "/api".into(), crate::tree::nav::Heading::Sessions);
    for row in [dir, files] {
        let got = actions(Target::Row(row.clone()), None);
        assert!(
            got.ends_with(&[Action::FileNew, Action::DirectoryNew]),
            "{row:?}"
        );
    }
    assert!(!actions(Target::Row(sessions), None).contains(&Action::FileNew));
}

#[test]
fn a_heading_folds_and_has_nothing_to_copy() {
    let got = actions(
        Target::Row(Item::Heading(
            here(),
            "/api".into(),
            crate::tree::nav::Heading::Files,
        )),
        None,
    );
    assert_eq!(got[0], Action::CursorGo);
    assert!(!got.contains(&Action::CursorCopy));
}

#[test]
fn closing_a_tab_and_stopping_its_agent_or_terminal_are_distinct_actions() {
    let s = session();
    assert_eq!(
        actions(Target::Tab(Tab::Session(here(), "a".into())), Some(&s)),
        [
            Action::ShellVsplit,
            Action::ShellSplit,
            Action::WindowLayoutTall,
            Action::WindowLayoutFat,
            Action::WindowLayoutGrid,
            Action::TabRename,
            Action::TabClose,
            Action::SessionRename,
            Action::SessionStop
        ]
    );
    assert_eq!(
        actions(Target::Tab(Tab::Terminal(here(), 1)), None),
        [
            Action::ShellVsplit,
            Action::ShellSplit,
            Action::WindowLayoutTall,
            Action::WindowLayoutFat,
            Action::WindowLayoutGrid,
            Action::TabRename,
            Action::ConsoleBroadcastToggle,
            Action::TerminalRename,
            Action::TabClose,
            Action::TerminalStop
        ]
    );
}

const STARTS: [Action; 6] = [
    Action::SessionNew,
    Action::ShellOpen,
    Action::NeovimOpen,
    Action::BrowserOpen,
    Action::LocalIssues,
    Action::WorkspaceAdd,
];

#[test]
fn a_project_s_row_starts_work_in_it_opens_its_sheet_and_mutes_but_offers_nothing_of_a_machine() {
    let offered = actions(Target::Row(Item::Project(here(), "p1".into())), None);
    assert_eq!(
        offered,
        [
            &STARTS[..],
            &[
                Action::BotAdd,
                Action::ProjectOpen,
                Action::NotificationsMute,
                Action::CursorGo
            ]
        ]
        .concat()
    );
}

fn machine_actions(environment: EnvironmentId, reach: Reach) -> Vec<Action> {
    entries(
        &Target::Row(Item::Workspace(environment, "/r".into())),
        None,
        reach,
    )
    .into_iter()
    .map(|(a, _)| a)
    .filter(|a| {
        matches!(
            a,
            Action::MachineRetry | Action::MachinePair | Action::MachineEditor
        )
    })
    .collect()
}

#[test]
fn a_workspace_on_this_computer_offers_nothing_of_a_machine() {
    assert_eq!(machine_actions(here(), Reach::Here), []);
}

#[test]
fn a_workspace_on_a_work_machine_pairs_again_and_retries_only_while_the_window_waits_to() {
    use crate::testing::there;

    let reaching = |retryable| machine_actions(there(), Reach::Machine { retryable });
    assert_eq!(
        reaching(false),
        [Action::MachinePair, Action::MachineEditor]
    );
    assert_eq!(
        reaching(true),
        [
            Action::MachineRetry,
            Action::MachinePair,
            Action::MachineEditor
        ]
    );
}

#[test]
fn every_entry_of_a_work_machine_s_workspace_menu_shows_an_icon_and_has_a_row_in_the_table() {
    let target = Target::Row(Item::Workspace(crate::testing::there(), "/r".into()));
    for (action, label) in entries(&target, None, Reach::Machine { retryable: true }) {
        assert!(action.icon().is_some(), "{label}");
        assert!(action.spec().row.is_some(), "{label}");
    }
}

#[test]
fn a_commit_of_the_log_offers_what_can_be_done_with_it_and_runs_it_on_that_row() {
    let offered = grouped(Target::Commit { at: 3 }, None);
    let all: Vec<Action> = offered.concat();
    for action in [
        Action::DetailsNeovim,
        Action::DetailsOpenDiff,
        Action::LogOpenRemote,
        Action::LogCopyHash,
        Action::LogExplain,
        Action::LogBranch,
        Action::LogWorktree,
        Action::LogCherryPick,
        Action::LogRevert,
    ] {
        assert!(all.contains(&action), "{action:?}");
    }
    assert_eq!(all.len(), 9);
}

fn diff_tab() -> Tab {
    Tab::Diff {
        environment: here(),
        worktree: "/w".into(),
        spot: Box::new(tsumugi_model::repository::Spot::Files(
            tsumugi_model::repository::Rev::WorkingCopy,
        )),
    }
}

#[test]
fn a_changed_file_opens_its_diff_in_neovim_or_in_a_tab() {
    assert_eq!(
        actions(Target::Change { at: 2 }, None),
        [Action::DetailsNeovim, Action::DetailsOpenDiff]
    );
}

#[test]
fn the_panel_on_a_repository_opens_the_diff_where_the_cursor_is_and_keeps_resources() {
    assert_eq!(
        actions(Target::Code, None),
        [
            Action::DetailsNeovim,
            Action::DetailsOpenDiff,
            Action::ResourceAdd,
            Action::MemoAdd,
            Action::ResourceCapture,
            Action::ResourceCaptureLater,
            Action::ResourceRecordClip
        ]
    );
}

#[test]
fn the_lines_of_a_diff_open_the_file_in_neovim_and_its_tab_offers_shell_splits() {
    assert_eq!(
        actions(Target::Lines(diff_tab()), None),
        [Action::DiffNeovim]
    );
    assert_eq!(
        actions(Target::Tab(diff_tab()), None),
        [
            Action::ShellVsplit,
            Action::ShellSplit,
            Action::WindowLayoutTall,
            Action::WindowLayoutFat,
            Action::WindowLayoutGrid,
            Action::TabRename,
            Action::TabClose
        ]
    );
}

#[test]
fn a_session_whose_program_exited_is_offered_a_restart_first() {
    let mut s = session();
    s.rest = Some(tsumugi_model::Rest::Exited);
    let offered = actions(Target::Row(Item::Session(here(), "a".into())), Some(&s));
    assert_eq!(offered[OPENS.len()], Action::SessionRestart);
    assert!(
        !actions(
            Target::Row(Item::Session(here(), "a".into())),
            Some(&session())
        )
        .contains(&Action::SessionRestart)
    );
}

#[test]
fn only_a_dismissible_reply_adds_the_session_action() {
    let s = session();
    for target in [
        Target::Row(Item::Bot(here(), "p".into(), "b".into())),
        Target::Row(Item::Session(here(), "a".into())),
        Target::Row(Item::Waiting(here(), "a".into())),
        Target::Tab(Tab::Session(here(), "a".into())),
    ] {
        for enabled in [false, true] {
            assert_eq!(
                groups(&target, Some(&s), Reach::Here, enabled)
                    .into_iter()
                    .flatten()
                    .any(|(a, _)| a == Action::SessionDismissReplyWait),
                enabled
            );
        }
    }
}
