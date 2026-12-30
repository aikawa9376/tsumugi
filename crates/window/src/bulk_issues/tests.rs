use std::cell::RefCell;
use tsumugi_window_shared::bulk_issues::Scope;

use tsumugi_core::tree::nav::Item;
use tsumugi_model::{EnvironmentId, Key, LocalIssueState as State, Priority};
use tsumugi_protocol::{Answer, Ask};

use crate::bulk_issues::{
    Action, Group, Issue, KeyAction, Outcome, Plan, Selection, issue_item, key_action, numbers,
};

fn environment(name: &str) -> EnvironmentId {
    EnvironmentId::new(name)
}

fn project(machine: &str, id: &str) -> Group {
    Group {
        environment: environment(machine),
        scope: Scope::Project(id.into()),
    }
}

fn issue(number: u64, state: State) -> Issue {
    Issue {
        id: format!("id-{number}"),
        number,
        state,
    }
}

#[test]
fn selecting_all_then_toggling_one_keeps_two_in_visible_order() {
    let rows = [
        issue(206, State::Open),
        issue(207, State::Open),
        issue(211, State::Open),
    ];
    let group = project("work", "project");
    let mut selection = Selection::default();
    selection.select_all(&group, &rows);
    selection.toggle(&group, &rows[1].id);
    assert_eq!(numbers(&selection.ordered(&group, &rows)), "#206、#211");
    selection.clear();
    assert!(selection.ordered(&group, &rows).is_empty());
}

#[test]
fn filtering_drops_the_row_and_reordering_or_relisting_preserves_the_remaining_ids() {
    let a = issue(206, State::Open);
    let b = issue(207, State::Open);
    let c = issue(211, State::Open);
    let group = project("work", "project");
    let mut selection = Selection::default();
    selection.select_all(&group, &[a.clone(), b.clone(), c.clone()]);
    selection.reconcile(Some(&group), &[c.clone(), a.clone(), c.clone()]);
    assert_eq!(
        numbers(&selection.ordered(&group, &[c.clone(), a.clone(), b.clone(), c.clone()])),
        "#211、#206"
    );
    assert_eq!(
        numbers(&selection.ordered(&group, &[a, b, c])),
        "#206、#211"
    );
}

#[test]
fn selecting_another_group_or_machine_replaces_the_old_group_even_with_the_same_id() {
    let rows = [issue(206, State::Open), issue(207, State::Open)];
    let group = project("work", "project");
    let other = project("work", "another");
    let remote = project("elsewhere", "another");
    let mut selection = Selection::default();
    selection.select_all(&group, &rows);
    selection.toggle(&other, &rows[0].id);
    assert!(selection.ordered(&group, &rows).is_empty());
    assert_eq!(numbers(&selection.ordered(&other, &rows)), "#206");
    selection.reconcile(Some(&remote), &rows);
    assert!(selection.ordered(&remote, &rows).is_empty());
    assert!(selection.ordered(&other, &rows).is_empty());
}

#[test]
fn github_issues_with_the_same_number_offer_no_bulk_selection() {
    use tsumugi_model::github::Listing;
    let work = environment("work");
    assert_eq!(
        issue_item(&Item::GitHubItem(
            work.clone(),
            "/repo".into(),
            Listing::Issues,
            206
        )),
        None
    );
    assert_eq!(
        issue_item(&Item::LocalIssue(
            work.clone(),
            "/repo".into(),
            "stable".into()
        )),
        Some("stable")
    );
    assert_eq!(
        issue_item(&Item::Task(work, "stable".into())),
        Some("stable")
    );
}

#[test]
fn selection_keys_leave_tree_movement_editing_and_empty_escape_to_their_normal_routes() {
    let key =
        |name, list, group, row, selected| key_action(&Key::new(name), list, group, row, selected);
    assert_eq!(key("j", false, true, true, true), None);
    assert_eq!(key("j", true, true, true, true), Some(KeyAction::Next));
    assert_eq!(key(" ", false, true, false, true), None);
    assert_eq!(key(" ", false, true, true, false), Some(KeyAction::Toggle));
    assert_eq!(key("*", false, true, false, false), Some(KeyAction::All));
    assert_eq!(key("Escape", false, true, true, false), None);
    assert_eq!(
        key("Escape", true, true, true, true),
        Some(KeyAction::Clear)
    );
    assert_eq!(key("F2", false, true, true, true), Some(KeyAction::Menu));
    assert_eq!(key("F2", false, true, true, false), None);
    assert_eq!(key("Enter", false, true, true, true), None);
    let mut modified = Key::new(" ");
    modified.ctrl = true;
    assert_eq!(key_action(&modified, false, true, true, true), None);
}

#[test]
fn a_preview_uses_the_state_rules_of_each_single_operation() {
    let rows: Vec<_> = State::ALL
        .into_iter()
        .enumerate()
        .map(|(n, state)| issue(n as u64 + 1, state))
        .collect();
    let eligible = |action| Plan::new(action, rows.clone()).eligible();
    assert_eq!(eligible(Action::Hide), 6);
    assert_eq!(eligible(Action::Done), 4);
    assert_eq!(eligible(Action::Close), 4);
    assert_eq!(eligible(Action::Priority(Priority::High)), 9);
    assert!(matches!(
        Action::Priority(Priority::High).ask("stable".into()),
        Ask::OrderLocalIssue { id, priority: Some(Priority::High), after: None, .. } if id == "stable"
    ));
}

#[tokio::test]
async fn a_batch_reports_state_changes_and_partial_success_then_stops_after_unknown() {
    let rows = [
        issue(1, State::Open),
        issue(2, State::Running),
        issue(3, State::Queued),
        issue(4, State::Failed),
        issue(5, State::Cancelled),
    ];
    let sent = RefCell::new(Vec::new());
    let results = Plan::new(Action::Done, rows.to_vec())
        .run(|ask| {
            let Ask::DoneLocalIssue { id } = ask else {
                panic!("{ask:?}")
            };
            let answer = match id.as_str() {
                "id-1" => Answer::Done,
                "id-3" => Answer::Failed {
                    text: "Now running".into(),
                },
                "id-4" => Answer::Unconfirmed {
                    text: "Connection lost".into(),
                },
                _ => panic!("unexpected send"),
            };
            sent.borrow_mut().push(id);
            std::future::ready(Some(answer))
        })
        .await;
    assert_eq!(sent.into_inner(), ["id-1", "id-3", "id-4"]);
    assert!(matches!(results[0].1, Outcome::Succeeded));
    assert!(matches!(results[1].1, Outcome::Skipped(_)));
    assert!(matches!(&results[2].1, Outcome::Failed(text) if text == "Now running"));
    assert!(matches!(results[3].1, Outcome::Unknown(_)));
    assert!(matches!(results[4].1, Outcome::Skipped(_)));
}

#[tokio::test]
async fn disconnect_before_send_skips_the_remaining_rows_without_an_unknown_outcome() {
    let rows = [issue(1, State::Open), issue(2, State::Open)];
    let mut calls = 0;
    let results = Plan::new(Action::Close, rows.to_vec())
        .run(|_| {
            calls += 1;
            std::future::ready(None)
        })
        .await;
    assert_eq!(calls, 1);
    assert!(
        results
            .iter()
            .all(|(_, result)| matches!(result, Outcome::Skipped(_)))
    );
}

fn local(number: u64, state: State, project: Option<&str>, dir: &str) -> tsumugi_model::LocalIssue {
    tsumugi_model::LocalIssue {
        times: Default::default(),
        id: format!("id-{number}"),
        number,
        dir: dir.into(),
        title: format!("Issue {number}"),
        body: String::new(),
        state,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        project: project.map(str::to_owned),
        members: Vec::new(),
        priority: Priority::Normal,
        after: Vec::new(),
        bot: None,
        hidden: false,
        requester: None,
    }
}

#[test]
fn the_sheet_groups_project_tasks_and_directory_issues_even_when_the_list_interleaves_them() {
    use crate::bulk_issues::SheetList;

    let machine = environment("work");
    let issues = [
        local(1, State::Open, Some("project"), "/repo"),
        local(2, State::Open, None, "/repo"),
        local(3, State::Open, Some("project"), "/else"),
        local(4, State::Open, None, "/repo/sub"),
        local(5, State::Open, None, "/repo"),
    ];
    let mut issues = issues;
    let mut selection = Selection::default();
    let project = SheetList::new(&machine, None, &issues, None);
    let project_group = project.group.unwrap();
    selection.select_all(&project_group, &project.rows);
    assert_eq!(
        numbers(&selection.ordered(&project_group, &project.rows)),
        "#1、#3"
    );

    let directory = SheetList::new(&machine, Some("id-2".into()), &issues, selection.group());
    let group = directory.cursor_group.unwrap();
    selection.toggle(&group, "id-2");
    assert!(selection.ordered(&project_group, &project.rows).is_empty());
    let directory = SheetList::new(&machine, Some("id-2".into()), &issues, selection.group());
    selection.select_all(&group, &directory.rows);
    assert_eq!(
        numbers(&selection.ordered(&group, &directory.rows)),
        "#2、#5"
    );

    issues[4].hidden = true;
    let hidden = SheetList::new(&machine, Some("id-2".into()), &issues, selection.group());
    selection.reconcile(hidden.group.as_ref(), &hidden.rows);
    issues[4].hidden = false;
    let relisted = SheetList::new(&machine, Some("id-2".into()), &issues, selection.group());
    assert_eq!(numbers(&selection.ordered(&group, &relisted.rows)), "#2");
}

#[test]
fn sheet_keys_cross_other_groups_and_toggle_three_checked_issues_down_to_two() {
    let machine = environment("work");
    let api = project("work", "api");
    let web = project("work", "web");
    let issues = [
        local(1, State::Open, Some("api"), "/api/one"),
        local(2, State::Open, Some("web"), "/web/two"),
        local(3, State::Open, Some("api"), "/api/three"),
        local(4, State::Open, Some("web"), "/web/four"),
        local(5, State::Open, Some("api"), "/api/five"),
    ];
    let mut cursor = None;
    let mut selection = Selection::default();
    let mut press = |keys: &str| {
        for key in keys.chars() {
            let list = super::SheetList::new(&machine, cursor.clone(), &issues, selection.group());
            let action = key_action(
                &Key::new(&key.to_string()),
                true,
                list.group.is_some(),
                list.cursor.is_some(),
                !selection.is_empty(),
            );
            match action {
                Some(KeyAction::Toggle) => list.toggle_cursor(&mut selection),
                Some(KeyAction::Next | KeyAction::Previous) => {
                    if let Some(next) = list.move_cursor(&issues, action == Some(KeyAction::Next)) {
                        cursor = Some(next);
                    }
                }
                _ => panic!("unexpected key {key:?}"),
            }
        }
        (cursor.clone(), selection.clone())
    };

    let (between, first) = press(" j");
    let api_rows = super::SheetList::new(&machine, None, &issues, Some(&api)).rows;
    assert_eq!(between.as_deref(), Some("id-2"));
    assert_eq!(numbers(&first.ordered(&api, &api_rows)), "#1");

    let (_, three) = press("j jj ");
    assert_eq!(numbers(&three.ordered(&api, &api_rows)), "#1、#3、#5");
    let (_, two) = press("kk ");
    assert_eq!(numbers(&two.ordered(&api, &api_rows)), "#1、#5");

    let other = super::SheetList::new(&machine, Some("id-2".into()), &issues, two.group());
    let mut changed = two;
    other.toggle_cursor(&mut changed);
    assert!(changed.ordered(&api, &api_rows).is_empty());
    assert!(changed.contains(&web, "id-2"));
}

#[test]
fn keyboard_motion_in_the_tree_keeps_checked_tasks_across_unrelated_rows() {
    use tsumugi_core::{
        actions::Action, console::Probe, content::Area, effect::Effect, msg::Msg, state::ViewState,
        update::step,
    };
    use tsumugi_model::{
        SessionId,
        testing::{project as build_project, session},
    };
    use tsumugi_protocol::{
        Event,
        testing::{listed, snapshot},
    };

    let mut state = ViewState::default();
    let environment = state.hosts.environment.clone();
    let projects = vec![
        build_project("api", "API")
            .bot("bot", "Bot", "/bot")
            .build(),
    ];
    let mut started = local(1, State::Running, Some("api"), "/api/one");
    started.record = Some(SessionId::new());
    let open = local(3, State::Open, Some("api"), "/api/three");
    let started_row = Item::Task(environment.clone(), started.id.clone());
    let between_row = Item::Bot(environment.clone(), "api".into(), "bot".into());
    let open_row = Item::LocalIssue(environment.clone(), open.dir.clone(), open.id.clone());
    step(
        &mut state,
        Msg::Host {
            environment: environment.clone(),
            event: Event::from(snapshot().with(move |work| {
                work.tree.projects = projects;
                work.tree.local_issues = vec![started, open];
            })),
        },
    );
    let rows = state.tree.rows().to_vec();
    let position = |item| rows.iter().position(|candidate| candidate == item).unwrap();
    let first_index = position(&started_row);
    let last_index = position(&open_row);
    assert!(first_index < position(&between_row));
    assert!(position(&between_row) < last_index);

    let mut selection = Selection::default();
    step(&mut state, Msg::Focus(Area::Sidebar));
    step(&mut state, Msg::TreeCursor(started_row.clone()));
    let first = super::tree_rows(&state.tree, &state.hosts, selection.group());
    let (group, issue) = &first.items[&started_row];
    selection.toggle(group, &issue.id);

    for row in &rows[first_index + 1..=last_index] {
        let effects = step(
            &mut state,
            Msg::Key {
                key: Key::new("j"),
                probe: Box::new(Probe::default()),
            },
        );
        let (action, key) = effects
            .into_iter()
            .find_map(|effect| match effect {
                Effect::PerformKey(action, key) => Some((action, key)),
                _ => None,
            })
            .unwrap();
        assert_eq!(action, Action::CursorDown);
        step(
            &mut state,
            Msg::Perform {
                action,
                key: Some(key),
                probe: Box::new(Probe::default()),
            },
        );
        assert_eq!(state.tree.selected.as_ref(), Some(row));
        let between = super::tree_rows(&state.tree, &state.hosts, selection.group());
        selection.reconcile(between.group.as_ref(), &between.rows);
        assert!(selection.contains(group, &issue.id));
        assert_eq!(between.group.as_ref(), Some(group));
    }
    let end = super::tree_rows(&state.tree, &state.hosts, selection.group());
    let (group, issue) = &end.items[&open_row];
    selection.toggle(group, &issue.id);
    assert_eq!(numbers(&selection.ordered(group, &end.rows)), "#1、#3");

    use tsumugi_core::tree::nav::ProjectPart;
    state.tree.folds.set(
        &Item::ProjectPart(environment.clone(), "api".into(), ProjectPart::Issues),
        false,
    );
    step(&mut state, Msg::TreeCursor(started_row));
    let folded = super::tree_rows(&state.tree, &state.hosts, selection.group());
    selection.reconcile(folded.group.as_ref(), &folded.rows);
    assert_eq!(numbers(&selection.ordered(group, &folded.rows)), "#1");

    let another = tsumugi_model::EnvironmentId::new("another");
    step(
        &mut state,
        Msg::EnvironmentOpened {
            environment: another.clone(),
            name: "Another".into(),
        },
    );
    step(
        &mut state,
        Msg::Host {
            environment: another.clone(),
            event: Event::from(
                snapshot().listed(
                    listed()
                        .session(session("away").cwd("/elsewhere"))
                        .repo("/elsewhere"),
                ),
            ),
        },
    );
    let remote_workspace = Item::Workspace(another, "/elsewhere".into());
    assert!(state.tree.rows().contains(&remote_workspace));
    step(&mut state, Msg::TreeCursor(remote_workspace));
    let other = super::tree_rows(&state.tree, &state.hosts, selection.group());
    selection.reconcile(other.group.as_ref(), &other.rows);
    assert!(selection.is_empty());
}

#[test]
fn the_preview_reads_current_states_and_leaves_hidden_and_removed_issues_out() {
    let mut plan = Plan::new(
        Action::Hide,
        (1..=4).map(|n| issue(n, State::Open)).collect(),
    );
    let mut hidden = local(3, State::Open, None, "/repo");
    hidden.hidden = true;
    plan.refresh(&[
        local(1, State::Running, None, "/repo"),
        local(2, State::Done, None, "/repo"),
        hidden,
    ]);
    assert_eq!(plan.eligible(), 1);
    assert_eq!(plan.rows[0].0.state, State::Running);
    assert!(plan.rows[0].1.as_ref().unwrap().contains("running"));
    assert!(plan.rows[2].1.as_ref().unwrap().contains("hidden"));
    assert!(plan.rows[3].1.as_ref().unwrap().contains("no longer"));
}

#[test]
fn project_bot_choices_stay_in_the_project_and_directory_choices_span_the_machine() {
    use tsumugi_model::testing::project as build_project;

    let available = [
        build_project("api", "API")
            .bot("a", "API Bot", "/a")
            .build(),
        build_project("web", "Web")
            .bot("w", "Web Bot", "/w")
            .build(),
        build_project("old", "Old")
            .bot("o", "Old Bot", "/o")
            .archived()
            .build(),
        build_project("empty", "Empty").build(),
    ];
    let ids = |group: Group| {
        super::dialog::projects(&group, &available)
            .map(|project| project.id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(project("work", "api")), ["api"]);
    assert_eq!(
        ids(Group {
            environment: environment("work"),
            scope: Scope::Directory("/repo".into())
        }),
        ["api", "web"]
    );
}

#[test]
fn a_home_chat_draft_uses_the_daemon_session_and_keeps_its_text_and_attachments_when_unfocused() {
    use tsumugi_core::{
        content::Tab,
        prompt::{drafts::Drafts, images::Attachments},
    };
    use tsumugi_model::testing::{project, session, tree};

    let machine = environment("work");
    let bot = project("api", "API")
        .bot("a", "API Bot", "/bot")
        .build()
        .bots
        .remove(0);
    let tree = tree()
        .session(
            session("terminal-id")
                .cwd("/bot")
                .session_id("conversation-id"),
        )
        .session(session("unrelated").cwd("/else"))
        .build();
    let chat = super::dialog::home_tab(&machine, &tree, &bot, "terminal-id");
    assert_eq!(
        chat,
        Some(Tab::Session(machine.clone(), "terminal-id".into()))
    );
    assert_eq!(
        super::dialog::home_tab(&machine, &tree, &bot, "conversation-id"),
        None
    );
    assert_eq!(
        super::dialog::home_tab(&machine, &tree, &bot, "unrelated"),
        None
    );

    let other = Some(Tab::Session(environment("elsewhere"), "terminal-id".into()));
    let mut drafts = Drafts::default();
    let mut images = Attachments::default();
    drafts.show(chat.clone(), String::new());
    images.show(chat.clone());
    images.add(vec!["existing.png".into()]);
    drafts.show(other.clone(), "Existing chat draft".into());
    images.show(other.clone());
    assert!(!drafts.add(
        &chat,
        &[super::draft_text(&[
            issue(206, State::Open),
            issue(207, State::Open),
            issue(206, State::Open),
            issue(211, State::Open),
        ])]
    ));
    assert_eq!(
        drafts.show(chat.clone(), "Other draft".into()).as_deref(),
        Some("Existing chat draft\n#206、#207、#211 を進めてください。")
    );
    images.show(chat);
    assert_eq!(images.current(), [std::path::PathBuf::from("existing.png")]);
    assert_eq!(
        drafts.show(other, String::new()).as_deref(),
        Some("Other draft")
    );
}
