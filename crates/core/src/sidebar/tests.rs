use super::*;
use tsumugi_model::{SessionId, State, Wait};

use crate::content::{Area, Tab};
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{here, listing, session, shows_there, there};

trait Press {
    fn press(self, name: &str) -> Self;
}

impl Press for Scenario {
    fn press(self, name: &str) -> Self {
        let run = self.send(Msg::Key {
            key: tsumugi_model::Key::new(name),
            probe: Box::default(),
        });
        let (action, key) = run
            .last_effects()
            .iter()
            .find_map(|effect| match effect {
                crate::effect::Effect::PerformKey(action, key) => {
                    Some((action.clone(), key.clone()))
                }
                _ => None,
            })
            .expect("the sidebar key resolves to an action");
        run.send(Msg::Perform {
            action,
            key: Some(key),
            probe: Box::default(),
        })
    }
}

fn key(id: &str) -> NodeKey {
    NodeKey::session(here(), id)
}

fn family() -> Scenario {
    let parent = SessionId::new();
    let child = SessionId::new();
    Scenario::new().event(listing([
        session("grandchild").parent(child).state(State::Working),
        session("parent").delegation(parent).state(State::Idle),
        session("child")
            .delegation(child)
            .parent(parent)
            .waiting(Wait::Permission),
        session("independent").state(State::Done),
    ]))
}

/// The rows of agents, past the headings of their projects.
fn agents(view: &Sidebar) -> Vec<&Row> {
    view.rows().iter().filter(|r| r.heading.is_none()).collect()
}

fn view(run: &Scenario) -> Sidebar {
    let mut view = Sidebar::default();
    view.rebuild(&run.state().hosts);
    view
}

#[test]
fn parents_precede_the_children_they_started_even_in_other_directories() {
    let view = view(&family());
    let rows = agents(&view);
    let parent = rows.iter().position(|r| r.key == key("parent")).unwrap();
    assert_eq!(rows[parent].depth, 0);
    assert_eq!(rows[parent + 1].key, key("child"));
    assert_eq!(rows[parent + 1].depth, 1);
    assert_eq!(rows[parent + 2].key, key("grandchild"));
    assert_eq!(rows[parent + 2].depth, 2);
    assert_eq!(rows[parent].counts.total(), 3);
    assert_eq!(rows[parent].counts.working, 1);
    assert_eq!(rows[parent].counts.waiting, 1);
    assert_eq!(view.totals.total(), 4);
}

#[test]
fn folding_a_family_keeps_its_activity_and_does_not_change_global_counts() {
    let run = family();
    let mut view = view(&run);
    view.selected = Some(key("grandchild"));
    view.collapsed.insert(key("parent"));
    view.rebuild(&run.state().hosts);
    assert_eq!(agents(&view).len(), 2);
    let parent = view.rows().iter().find(|r| r.key == key("parent")).unwrap();
    assert!(!parent.open);
    assert_eq!(parent.counts.active(), 1);
    assert_eq!(parent.counts.waiting, 1);
    assert_eq!(view.totals.total(), 4);
    assert_eq!(view.selected, Some(key("parent")));
}

#[test]
fn a_parent_no_longer_running_stays_above_its_children_as_an_unavailable_parent() {
    let parent = SessionId::new();
    let run = Scenario::new().event(listing([
        session("one").parent(parent).state(State::Working),
        session("two").parent(parent).state(State::Failed),
    ]));
    let view = view(&run);
    assert_eq!(agents(&view).len(), 3);
    assert_eq!(
        agents(&view)[0].key.identity,
        Identity::Parent(parent.to_string())
    );
    assert!(agents(&view)[0].session.is_none());
    assert!(
        agents(&view)[0].standing.is_none(),
        "a parent no longer listed is marked as none"
    );
    assert_eq!(agents(&view)[0].children, 2);
    assert_eq!(agents(&view)[0].counts.total(), 2);
    assert_eq!(view.totals.total(), 2);
}

/// A bot's Home Chat that queued a task, the task's leader and the leader's
/// worker.
fn requested() -> Scenario {
    let chat = SessionId::new();
    let leader = SessionId::new();
    Scenario::new().event(listing([
        session("worker").parent(leader).state(State::Working),
        session("leader")
            .delegation(leader)
            .requested_by("Reviewer", Some(chat))
            .state(State::Working),
        session("chat").delegation(chat).state(State::Idle),
    ]))
}

#[test]
fn a_leader_is_grouped_under_its_requester_and_its_workers_under_it() {
    let view = view(&requested());
    let rows = agents(&view);
    assert_eq!(
        rows.iter()
            .map(|r| (r.key.clone(), r.depth))
            .collect::<Vec<_>>(),
        [(key("chat"), 0), (key("leader"), 1), (key("worker"), 2)]
    );
    assert_eq!(rows[0].counts.total(), 3);
    assert_eq!(view.totals.total(), 3);
}

#[test]
fn a_leader_whose_requester_ended_is_grouped_under_the_bots_current_home_chat() {
    // The host names the bot's current Home Chat as the holder.
    let current = SessionId::new();
    let run = Scenario::new().event(listing([
        session("leader")
            .requested_by("Reviewer", Some(current))
            .state(State::Working),
        session("current").delegation(current).state(State::Idle),
    ]));
    let view = view(&run);
    assert_eq!(agents(&view)[0].key, key("current"));
    assert_eq!(agents(&view)[1].key, key("leader"));
    assert_eq!(agents(&view)[1].depth, 1);
}

#[test]
fn a_leader_whose_requester_ended_and_was_no_bots_stays_at_the_top_without_a_placeholder() {
    let run = Scenario::new().event(listing([session("leader")
        .requested_by("Planner", None)
        .state(State::Working)]));
    let view = view(&run);
    assert_eq!(agents(&view).len(), 1);
    let row = &agents(&view)[0];
    assert_eq!((row.key.clone(), row.depth), (key("leader"), 0));
    assert_eq!(row.parent, Some(heading(None)), "under no placeholder");
    assert_eq!(
        row.session
            .as_ref()
            .and_then(|s| s.requester.as_ref())
            .map(|r| r.name.as_str()),
        Some("Planner"),
        "the row names the requester"
    );
}

#[test]
fn a_leader_whose_holder_is_not_listed_stays_at_the_top() {
    let run = Scenario::new().event(listing([session("leader")
        .requested_by("Reviewer", Some(SessionId::new()))
        .state(State::Working)]));
    let view = view(&run);
    assert_eq!(agents(&view).len(), 1);
    assert_eq!(agents(&view)[0].depth, 0);
}

#[test]
fn a_task_the_user_started_is_grouped_as_before() {
    let opener = SessionId::new();
    let run = Scenario::new().event(listing([
        session("leader").parent(opener).state(State::Working),
        session("opener").delegation(opener).state(State::Idle),
    ]));
    let view = view(&run);
    assert_eq!(agents(&view)[0].key, key("opener"));
    assert_eq!(agents(&view)[1].key, key("leader"));
    assert!(
        agents(&view)[1]
            .session
            .as_ref()
            .unwrap()
            .requester
            .is_none()
    );
}

#[test]
fn a_folded_requester_summarizes_its_leaders_and_their_workers() {
    let run = requested();
    let mut view = view(&run);
    view.collapsed.insert(key("chat"));
    view.rebuild(&run.state().hosts);
    assert_eq!(agents(&view).len(), 1);
    assert!(!agents(&view)[0].open);
    assert_eq!(agents(&view)[0].counts.working, 2);
    assert_eq!(agents(&view)[0].counts.total(), 3);
}

#[test]
fn parent_identities_never_link_sessions_across_environments() {
    let id = SessionId::new();
    let run = shows_there(
        Scenario::new().event(listing([session("same").delegation(id)])),
        [session("same").parent(id).state(State::Working)],
    );
    let view = view(&run);
    assert_eq!(agents(&view).len(), 3);
    let remote = view
        .rows()
        .iter()
        .find(|r| r.key == NodeKey::session(there(), "same"))
        .unwrap();
    assert_eq!(remote.depth, 1);
    assert_eq!(remote.parent.as_ref().unwrap().environment, there());
    assert_eq!(view.totals.total(), 2);
}

#[test]
fn a_cycle_lists_every_session_once_without_counting_it_twice() {
    let a = SessionId::new();
    let b = SessionId::new();
    let run = Scenario::new().event(listing([
        session("a").delegation(a).parent(b).state(State::Working),
        session("b").delegation(b).parent(a).state(State::Working),
    ]));
    let view = view(&run);
    assert_eq!(agents(&view).len(), 2);
    assert_eq!(agents(&view)[0].depth, 0);
    assert_eq!(agents(&view)[1].depth, 1);
    assert_eq!(agents(&view)[0].counts.total(), 2);
    assert_eq!(view.totals.working, 2);
}

#[test]
fn filtering_a_descendant_keeps_its_ancestors_and_temporarily_opens_its_family() {
    let run = family();
    let mut view = view(&run);
    view.collapsed.insert(key("parent"));
    view.filter = "GRANDCHILD".into();
    view.rebuild(&run.state().hosts);
    assert_eq!(
        agents(&view)
            .iter()
            .map(|r| r.key.clone())
            .collect::<Vec<_>>(),
        [key("parent"), key("child"), key("grandchild")]
    );
    assert!(agents(&view)[0].open);
    view.filter.clear();
    view.rebuild(&run.state().hosts);
    assert!(!agents(&view).iter().any(|r| r.key == key("grandchild")));
    view.selected = Some(key("grandchild"));
    view.filter = "no matching session".into();
    view.rebuild(&run.state().hosts);
    assert!(agents(&view).is_empty());
    assert!(view.selected.is_none());
}

#[test]
fn tab_switches_views_without_changing_the_directory_tree_and_each_follows_the_shown_tab() {
    let run = family().send(Msg::Focus(Area::Sidebar));
    let tree = run.state().tree.clone();
    let run = run.press("Tab");
    assert_eq!(run.state().sidebar.panel, Panel::Agents);
    assert_eq!(run.state().tree.folds, tree.folds);
    assert_eq!(run.state().tree.selected, tree.selected);
    let selected = run.state().sidebar.selected.clone();
    let run = run.press("j");
    let moved = run.state().sidebar.selected.clone();
    assert_ne!(moved, selected);
    let run = run.press("Tab").press("Tab");
    // Moving the cursor showed that session, which each panel's cursor
    // comes back to as the keys come into it, the tree unfolding its way.
    assert_eq!(run.state().sidebar.selected, moved);
}

#[test]
fn moving_the_agents_cursor_shows_its_tab_and_keeps_the_panel_focused() {
    let mut run = family()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("parent")));
    for (pressed, id) in [
        ("j", "child"),
        ("j", "grandchild"),
        ("k", "child"),
        ("h", "child"),
        ("h", "parent"),
        ("l", "child"),
        ("k", "parent"),
        ("G", "child"),
    ] {
        run = run.press(pressed);
        assert_eq!(run.state().sidebar.selected, Some(key(id)), "{pressed}");
        assert_eq!(
            run.state().content.active(),
            Some(&Tab::Session(here(), id.into())),
            "{pressed}"
        );
        assert_eq!(run.state().content.focus, Area::Sidebar, "{pressed}");
        assert_eq!(run.state().details.shown.session.as_deref(), Some(id));
        assert_eq!(run.state().details.shown.environment, here());
    }
    let run = run.press("Enter");
    assert_eq!(run.state().content.focus, Area::Prompt);
    // The first row of all is the heading, which shows nothing.
    let shown = run.state().content.active().cloned();
    let run = run
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::Key {
            key: tsumugi_model::Key::new("g"),
            probe: Box::default(),
        })
        .press("g");
    assert_eq!(run.state().sidebar.selected, Some(heading(None)));
    assert_eq!(run.state().content.active(), shown.as_ref());
}

#[test]
fn moving_to_an_agent_in_another_environment_shows_that_environments_tab() {
    let run = shows_there(
        Scenario::new().event(listing([session("same")])),
        [session("same")],
    )
    .send(Msg::SidebarPanel(Panel::Agents))
    .send(Msg::SidebarSelect(key("same")))
    // Past the heading of the other environment's projects.
    .press("j")
    .press("j");
    assert_eq!(
        run.state().sidebar.selected,
        Some(NodeKey::session(there(), "same"))
    );
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(there(), "same".into()))
    );
    assert_eq!(run.state().content.focus, Area::Sidebar);
    assert_eq!(run.state().details.shown.environment, there());
    assert_eq!(run.state().details.shown.session.as_deref(), Some("same"));
}

#[test]
fn every_details_tab_follows_the_agents_cursor_while_the_keys_stay_in_agents() {
    use crate::chrome::panels::layout::Side;
    use crate::effect::Effect;
    use tsumugi_protocol::Request;

    for tab in 0..5 {
        let run = family()
            .send(crate::testing::show(Tab::Session(here(), "parent".into())))
            .send(Msg::PanelShow(Side::Details))
            .send(Msg::SidebarPanel(Panel::Agents))
            .send(Msg::SidebarSelect(key("parent")))
            .send(Msg::DetailsTab(tab))
            .press("j");
        let details = &run.state().details;
        assert_eq!(details.drill.tab(), tab);
        assert_eq!(details.shown.session.as_deref(), Some("child"));
        assert_eq!(
            details.shown.worktree.as_deref(),
            Some(std::path::Path::new("/r/child"))
        );
        assert_eq!(
            crate::details::shown_session(details, run.state().hosts.work(&here()))
                .unwrap()
                .name,
            "child-name"
        );
        assert!(run.last_effects().iter().any(|effect| matches!(effect,
            Effect::Host { environment, request: Request::Watch(sight) }
                if environment == &here()
                    && sight.details
                    && sight.session.as_deref() == Some("child")
                    && sight.repositories.iter().all(|repo| repo.worktree == std::path::Path::new("/r/child"))
        )), "details tab {tab} must read the session at the cursor");
        assert_eq!(run.state().content.focus, Area::Sidebar);
    }
}

#[test]
fn the_details_gone_into_from_agents_go_on_telling_of_its_row() {
    use crate::chrome::panels::layout::Side;

    let run = family()
        .send(crate::testing::show(Tab::Session(here(), "parent".into())))
        .send(Msg::PanelShow(Side::Details))
        .send(Msg::SidebarPanel(Panel::Tree))
        .send(Msg::TreeCursor(tree::nav::Item::Worktree(
            here(),
            "/r/independent".into(),
        )))
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("parent")))
        .press("j");
    let shown = run.state().details.shown.clone();
    assert_eq!(shown.session.as_deref(), Some("child"));
    let run = run.send(Msg::Focus(Area::Details));
    assert_eq!(run.state().details.shown, shown);
    assert_eq!(
        selected(run.state()),
        Some(tree::nav::Item::Session(here(), "child".into()))
    );
}

#[test]
fn a_held_key_passes_rows_and_shows_the_one_it_rests_on() {
    use crate::actions::Action;
    use crate::chrome::panels::layout::Side;
    use crate::effect::Effect;
    use crate::update::step;

    let act = |action| Msg::Perform {
        action,
        key: None,
        probe: Box::default(),
    };
    for panel in [Panel::Agents, Panel::Tree] {
        let run = family()
            .send(crate::testing::show(Tab::Session(here(), "parent".into())))
            .send(Msg::PanelShow(Side::Details))
            .send(Msg::SidebarPanel(panel));
        let mut state = run.state().clone();
        step(&mut state, act(Action::CursorFirst));
        let before = (
            state.content.active().cloned(),
            state.details.shown.clone(),
            selected(&state),
        );
        let mut moved = Vec::new();
        for _ in 0..3 {
            moved = step(&mut state, act(Action::CursorDown));
            assert!(
                !moved.iter().any(|e| matches!(e, Effect::Host { .. })),
                "{panel:?}: {moved:?}"
            );
        }
        assert_ne!(selected(&state), before.2);
        assert_eq!(state.content.active(), before.0.as_ref());
        assert_eq!(state.details.shown, before.1);
        let Some(Effect::PreviewSoon(last)) =
            moved.iter().find(|e| matches!(e, Effect::PreviewSoon(_)))
        else {
            panic!("{panel:?}: the row is to be shown later");
        };
        // A move before the last does not show what the cursor is on now.
        step(&mut state, Msg::PreviewDue(last - 1));
        assert!(state.sidebar.due.is_some());
        let rested = {
            let mut state = state.clone();
            step(&mut state, Msg::PreviewDue(*last));
            state
        };
        assert!(rested.sidebar.due.is_none());
        // Anything else done first acts on the row as if it were shown.
        step(&mut state, Msg::Focus(Area::Details));
        assert!(state.sidebar.due.is_none());
        assert_eq!(state.content.active(), rested.content.active());
        assert_eq!(state.details.shown, rested.details.shown);
    }
}

#[test]
fn moving_to_an_unavailable_parent_keeps_the_tab_that_was_shown() {
    let run = Scenario::new()
        .event(listing([session("child").parent(SessionId::new())]))
        .send(crate::testing::show(Tab::Session(here(), "child".into())))
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("child")))
        .press("k");
    assert!(matches!(
        run.state().sidebar.selected.as_ref().unwrap().identity,
        Identity::Parent(_)
    ));
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(here(), "child".into()))
    );
    assert_eq!(run.state().content.focus, Area::Sidebar);
}

#[test]
fn agents_open_and_stop_the_selected_session_in_its_own_environment() {
    let run = shows_there(family(), [session("remote").state(State::Working)])
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(NodeKey::session(there(), "remote")));
    let run = run.press("Enter");
    assert_eq!(
        run.state().content.active(),
        Some(&Tab::Session(there(), "remote".into()))
    );
    let run = run.send(Msg::Focus(Area::Sidebar)).press("x");
    assert_ne!(
        run.state().content.active(),
        Some(&Tab::Session(there(), "remote".into()))
    );
    let run = run.send(Msg::Focus(Area::Sidebar)).press("X");
    match run.state().overlays.confirm.as_ref() {
        Some(crate::overlay::confirm::Ask::Stop(environment, session)) => {
            assert_eq!(environment, &there());
            assert_eq!(session.id, "remote");
        }
        other => panic!("expected a stop confirmation for the selected agent: {other:?}"),
    }
}

#[test]
fn h_and_l_fold_and_enter_agent_families_without_folding_the_directory_tree() {
    let run = family()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("parent")));
    let folds = run.state().tree.folds.clone();
    let run = run.press("h");
    assert_eq!(agents(&run.state().sidebar).len(), 2);
    let run = run.press("l").press("l");
    assert_eq!(run.state().sidebar.selected, Some(key("child")));
    assert_eq!(run.state().tree.folds, folds);
}

#[test]
fn tab_in_the_details_panel_does_not_switch_the_left_sidebar() {
    let run = family().send(Msg::Focus(Area::Details)).press("Tab");
    assert_eq!(run.state().sidebar.panel, Panel::Tree);
    assert_eq!(run.state().content.focus, Area::Details);
}

#[test]
fn an_unavailable_parent_does_not_rename_or_stop_the_session_in_the_console() {
    let parent = SessionId::new();
    let run = Scenario::new()
        .event(listing([session("orphan").parent(parent)]))
        .send(Msg::ShowSession(here(), "orphan".into()))
        .send(Msg::SidebarPanel(Panel::Agents));
    let run = run.send(Msg::SidebarSelect(NodeKey {
        environment: here(),
        identity: Identity::Parent(parent.to_string()),
    }));
    let run = run.press("X");
    assert!(run.state().overlays.confirm.is_none());
    let run = run.press("R");
    assert!(run.state().overlays.rename.is_none());
}

#[test]
fn an_agent_context_menu_has_the_tree_session_actions_and_targets_its_own_row() {
    use crate::actions::Action;
    use crate::overlay::context_menu::{Reach, Target, entries};
    let session = session("remote").state(State::Working).build();
    let target = Target::Agent(there(), "remote".into());
    assert_eq!(
        entries(&target, Some(&session), Reach::Here)
            .into_iter()
            .filter(|(action, _)| *action != Action::AgentsReveal)
            .collect::<Vec<_>>(),
        entries(
            &Target::Row(crate::tree::nav::Item::Session(there(), "remote".into())),
            Some(&session),
            Reach::Here
        )
    );
    let run = shows_there(family(), [session]).send(Msg::SidebarPanel(Panel::Tree));
    let run = run.send(Msg::MenuRun {
        target,
        action: Action::SessionStop,
    });
    assert_eq!(run.state().sidebar.panel, Panel::Agents);
    let run = run.send(Msg::Perform {
        action: Action::SessionStop,
        key: None,
        probe: Box::default(),
    });
    match run.state().overlays.confirm.as_ref() {
        Some(crate::overlay::confirm::Ask::Stop(environment, session)) => {
            assert_eq!(environment, &there());
            assert_eq!(session.id, "remote");
        }
        other => panic!("the context menu must target the clicked agent: {other:?}"),
    }
}

#[test]
fn an_agent_menu_offers_show_in_tree() {
    use crate::overlay::context_menu::{Reach, Target, entries};
    let entries = entries(
        &Target::Agent(here(), "child".into()),
        Some(&session("child").build()),
        Reach::Here,
    );
    assert!(entries.iter().any(|(action, label)| {
        *action == crate::actions::Action::AgentsReveal && *label == "Show in Tree"
    }));
}

#[test]
fn showing_an_agent_in_tree_unfolds_its_directory_path_and_selects_its_own_row() {
    use crate::tree::nav::{Heading, Item};
    for remote in [false, true] {
        for flat in [false, true] {
            let directory = if flat { "/r" } else { "/r/topic" };
            let target = session("target").cwd(directory);
            let run = family().send(Msg::ShowSession(here(), "parent".into()));
            let (run, environment) = if remote {
                (shows_there(run, [target]), there())
            } else {
                (
                    run.event(listing([target, session("parent").cwd(directory)])),
                    here(),
                )
            };
            let ancestors = [
                Item::Workspace(environment.clone(), "/r".into()),
                Item::Worktree(environment.clone(), "/r/topic".into()),
                Item::Heading(environment.clone(), directory.into(), Heading::Sessions),
            ];
            let unrelated = Item::Workspace(environment.clone(), "/other".into());
            let mut run = run.send(Msg::TreeFold {
                row: unrelated.clone(),
                open: false,
            });
            for row in &ancestors {
                run = run.send(Msg::TreeFold {
                    row: row.clone(),
                    open: false,
                });
            }
            let run = run
                .send(Msg::TreeFilter("no matching session".into()))
                .send(Msg::SidebarPanel(Panel::Agents))
                .send(Msg::SidebarSelect(NodeKey::session(
                    environment.clone(),
                    "target",
                )))
                .send(Msg::SidebarFilter("target".into()));
            let content = run.state().content.clone();
            let run = run
                .send(Msg::Key {
                    key: tsumugi_model::Key::new("g"),
                    probe: Box::default(),
                })
                .press("t");
            let row = Item::Session(environment, "target".into());
            assert_eq!(run.state().sidebar.panel, Panel::Tree);
            assert_eq!(run.state().content.focus, Area::Sidebar);
            assert_eq!(run.state().content.windows, content.windows);
            assert_eq!(run.state().tree.selected.as_ref(), Some(&row));
            assert!(run.state().tree.rows().contains(&row));
            assert!(run.state().tree.filter.is_empty());
            assert!(!run.state().tree.folds.is_open(&unrelated));
            assert_eq!(run.state().sidebar.filter, "target");
            assert_eq!(
                run.state().sidebar.selected,
                Some(NodeKey::session(row.environment().clone(), "target"))
            );
        }
    }
}

#[test]
fn show_in_tree_from_an_agent_menu_targets_the_clicked_session() {
    use crate::overlay::context_menu::Target;
    let action = crate::actions::Action::AgentsReveal;
    let run = shows_there(family(), [session("remote")])
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("parent")))
        .send(Msg::MenuRun {
            target: Target::Agent(there(), "remote".into()),
            action: action.clone(),
        })
        .send(Msg::Perform {
            action,
            key: None,
            probe: Box::default(),
        });
    assert_eq!(run.state().sidebar.panel, Panel::Tree);
    assert_eq!(
        run.state().tree.selected,
        Some(tree::nav::Item::Session(there(), "remote".into()))
    );
}

#[test]
fn an_unavailable_parent_cannot_reveal_the_session_in_the_console() {
    let parent = SessionId::new();
    let run = Scenario::new()
        .event(listing([session("orphan").parent(parent)]))
        .send(Msg::ShowSession(here(), "orphan".into()))
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(NodeKey {
            environment: here(),
            identity: Identity::Parent(parent.to_string()),
        }));
    let tree = run.state().tree.clone();
    let run = run.send(Msg::Perform {
        action: crate::actions::Action::AgentsReveal,
        key: None,
        probe: Box::default(),
    });
    assert_eq!(run.state().sidebar.panel, Panel::Agents);
    assert_eq!(run.state().tree, tree);
}

#[test]
fn a_tree_context_menu_focuses_tree_even_after_an_agent_had_the_cursor() {
    use crate::actions::Action;
    use crate::overlay::context_menu::Target;
    let run = family()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::MenuRun {
            target: Target::Row(crate::tree::nav::Item::Session(here(), "child".into())),
            action: Action::SessionStop,
        });
    assert_eq!(run.state().sidebar.panel, Panel::Tree);
}

/// The counts of `sessions` the host listed, `asking` of them with a turn that
/// ended waiting for the user's reply.
fn counted(sessions: Vec<crate::testing::SessionBuilder>, asking: &[&str]) -> Counts {
    let run = Scenario::new().event(crate::testing::replying(listing(sessions), asking));
    view(&run).totals
}

#[test]
fn a_session_waiting_for_a_reply_is_counted_with_those_waiting_on_a_dialog() {
    let counts = counted(
        vec![
            session("asks").state(State::Done),
            session("dialog").waiting(Wait::Permission),
        ],
        &["asks"],
    );
    assert_eq!((counts.waiting, counts.idle), (2, 0));
}

#[test]
fn a_session_whose_turn_ended_with_a_report_is_counted_idle() {
    let counts = counted(vec![session("reports").state(State::Done)], &[]);
    assert_eq!((counts.waiting, counts.idle), (0, 1));
}

#[test]
fn a_worker_whose_turn_ended_is_counted_idle_even_when_it_asked_in_words() {
    let lead = SessionId::new();
    let counts = counted(
        vec![
            session("lead").delegation(lead).state(State::Working),
            session("worker").parent(lead).state(State::Done),
        ],
        &["worker"],
    );
    assert_eq!((counts.waiting, counts.working, counts.idle), (0, 1, 1));
}

#[test]
fn a_session_that_sleeps_is_counted_apart_and_one_whose_program_exited_is_counted_failed() {
    let counts = counted(
        vec![
            session("asleep")
                .state(State::Done)
                .rest(tsumugi_model::Rest::Hibernated),
            session("gone")
                .state(State::Working)
                .rest(tsumugi_model::Rest::Exited),
            session("broke").state(State::Failed),
        ],
        &["asleep"],
    );
    assert_eq!(
        (
            counts.resting,
            counts.failed,
            counts.waiting,
            counts.working
        ),
        (1, 2, 0, 0)
    );
    assert_eq!(counts.total(), 3);
}

#[test]
fn a_waiting_awaiting_or_starting_session_is_counted_as_it_is_marked() {
    let counts = counted(
        vec![
            session("awaits").state(State::Awaiting),
            session("starts").state(State::Starting),
            session("behind").state(State::Background),
        ],
        &[],
    );
    assert_eq!(
        (
            counts.idle,
            counts.starting,
            counts.background,
            counts.active()
        ),
        (1, 1, 1, 2)
    );
}

/// Sessions each in a directory of its own, so a project's repository is the
/// directory a session runs in.
fn outside_git<const N: usize>(
    sessions: [tsumugi_model::testing::SessionBuilder; N],
) -> tsumugi_protocol::testing::SnapshotBuilder {
    use tsumugi_protocol::testing::{listed, snapshot};
    snapshot().listed(listed().outside_git().sessions(sessions))
}

fn grouped() -> Scenario {
    grouped_into(true)
}

/// The sessions of [`grouped`], with or without its projects.
fn grouped_into(projects: bool) -> Scenario {
    use tsumugi_model::testing::project;
    let leader = SessionId::new();
    Scenario::new().event(
        outside_git([
            session("loose").cwd("/nowhere").state(State::Idle),
            session("beta").cwd("/b").state(State::Working),
            session("alpha")
                .cwd("/a")
                .delegation(leader)
                .state(State::Working),
            // Works in another project, and stays with its parent.
            session("child")
                .cwd("/b")
                .parent(leader)
                .waiting(Wait::Permission),
        ])
        .with(move |w| {
            if !projects {
                return;
            }
            w.tree.projects = vec![
                project("a", "Alpha").repo("/a").build(),
                project("b", "Beta").repo("/b").build(),
                project("c", "Empty").repo("/c").build(),
            ];
        }),
    )
}

fn heading(project: Option<&str>) -> NodeKey {
    NodeKey {
        environment: here(),
        identity: Identity::Project(project.map(str::to_owned)),
    }
}

fn listed(view: &Sidebar) -> Vec<(NodeKey, usize)> {
    view.rows()
        .iter()
        .map(|r| (r.key.clone(), r.depth))
        .collect()
}

fn session_keys(view: &Sidebar) -> Vec<NodeKey> {
    let mut keys: Vec<_> = view
        .rows()
        .iter()
        .filter(|r| matches!(r.key.identity, Identity::Session(_)))
        .map(|r| r.key.clone())
        .collect();
    keys.sort();
    keys
}

#[test]
fn sessions_are_grouped_under_their_projects_heading_in_the_trees_order() {
    let view = view(&grouped());
    assert_eq!(
        listed(&view),
        [
            (heading(Some("a")), 0),
            (key("alpha"), 0),
            (key("child"), 1),
            (heading(Some("b")), 0),
            (key("beta"), 0),
            (heading(None), 0),
            (key("loose"), 0),
        ],
        "a family goes to its top parent's project, a project with none is not listed"
    );
    let rows = view.rows();
    assert_eq!(rows[0].heading.as_deref(), Some("Alpha"));
    assert_eq!(rows[5].heading.as_deref(), Some("No project"));
    assert_eq!(rows[1].parent, Some(heading(Some("a"))));
    assert_eq!(rows[0].counts.total(), 2);
    assert_eq!(rows[0].counts.waiting, 1);
    assert_eq!(rows[0].counts.working, 1);
    assert_eq!(rows[3].counts.total(), 1);
    assert_eq!(view.totals.total(), 4);
}

#[test]
fn a_tasks_leader_and_a_bots_home_chat_go_to_their_project() {
    use tsumugi_model::testing::project;
    let run = Scenario::new().event(
        outside_git([
            session("leader").cwd("/tasks/t/repo"),
            session("chat").cwd("/bots/b"),
        ])
        .with(|w| {
            w.tree.projects = vec![
                project("a", "Alpha")
                    .bot("b", "Reviewer", "/bots/b")
                    .build(),
                project("z", "Zed").build(),
            ];
            w.tree.local_issues = vec![tsumugi_model::LocalIssue {
                times: Default::default(),
                id: "t".into(),
                number: 1,
                dir: "/tasks/t".into(),
                title: "Task".into(),
                body: String::new(),
                state: tsumugi_model::LocalIssueState::Running,
                record: None,
                session: None,
                error: None,
                schedule: None,
                attempts: Vec::new(),
                project: Some("z".into()),
                members: Vec::new(),
                priority: Default::default(),
                after: Vec::new(),
                bot: None,
                requester: None,
                hidden: false,
            }];
        }),
    );
    assert_eq!(
        listed(&view(&run)),
        [
            (heading(Some("a")), 0),
            (key("chat"), 0),
            (heading(Some("z")), 0),
            (key("leader"), 0),
        ]
    );
}

#[test]
fn grouping_neither_loses_a_session_nor_lists_one_twice_also_under_find() {
    let ungrouped = grouped_into(false);
    for filter in ["", "child", "alpha", "/b", "nothing"] {
        let shown = |run: &Scenario| {
            let mut view = Sidebar {
                filter: filter.into(),
                ..Sidebar::default()
            };
            view.rebuild(&run.state().hosts);
            session_keys(&view)
        };
        assert_eq!(shown(&grouped()), shown(&ungrouped), "{filter:?}");
    }
}

#[test]
fn headings_are_cursor_stops_that_fold_and_unfold() {
    let run = grouped()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("beta")))
        .press("k");
    assert_eq!(run.state().sidebar.selected, Some(heading(Some("b"))));
    let run = run.press("h");
    assert_eq!(run.state().sidebar.rows().len(), 6);
    assert_eq!(run.state().sidebar.selected, Some(heading(Some("b"))));
    let run = run.press("l");
    assert_eq!(run.state().sidebar.rows().len(), 7);
    let run = run.press("l");
    assert_eq!(run.state().sidebar.selected, Some(key("beta")));
    let run = run.press("h");
    assert_eq!(
        run.state().sidebar.selected,
        Some(heading(Some("b"))),
        "h on a top session goes to its heading"
    );
    let run = run.press("Enter");
    assert_eq!(run.state().sidebar.rows().len(), 6);
    let run = run.press("Enter");
    assert_eq!(run.state().sidebar.rows().len(), 7);
}

#[test]
fn an_action_on_a_session_does_nothing_on_a_heading() {
    let run = grouped()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(heading(Some("a"))));
    let windows = run.state().content.windows.clone();
    let run = run.press("X").press("R").press("x");
    assert!(run.state().overlays.confirm.is_none());
    assert!(run.state().overlays.rename.is_none());
    assert_eq!(run.state().content.windows, windows);
}

#[test]
fn the_keys_coming_into_agents_unfold_the_project_of_the_shown_session() {
    let run = grouped()
        .send(Msg::ShowSession(here(), "beta".into()))
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarFold(heading(Some("b"))))
        .send(Msg::SidebarPanel(Panel::Tree))
        .send(Msg::SidebarPanel(Panel::Agents));
    assert_eq!(run.state().sidebar.selected, Some(key("beta")));
    assert!(
        run.state()
            .sidebar
            .rows()
            .iter()
            .any(|r| r.key == key("beta"))
    );
}

#[test]
fn find_that_leaves_the_cursors_row_out_moves_it_to_a_match_not_a_heading() {
    let run = grouped()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("loose")))
        .send(Msg::SidebarFilter("beta".into()));
    assert_eq!(run.state().sidebar.selected, Some(key("beta")));
}

#[test]
fn a_headings_menu_is_the_tree_projects_without_folding_the_tree() {
    use crate::overlay::context_menu::{Reach, Target, entries};
    let project = crate::tree::nav::Item::Project(here(), "a".into());
    let of = |target| {
        entries(&target, None, Reach::Here)
            .into_iter()
            .map(|(action, _)| action)
            .collect::<Vec<_>>()
    };
    let mut expected = of(Target::Row(project.clone()));
    expected.retain(|action| *action != crate::actions::Action::CursorGo);
    assert_eq!(of(Target::Heading(project)), expected);
}

#[test]
fn a_headings_menus_stay_in_agents_until_something_is_chosen() {
    use crate::overlay::context_menu::Target;
    let project = crate::tree::nav::Item::Project(here(), "a".into());
    for target in [
        Target::Heading(project.clone()),
        Target::Start(project.clone()),
    ] {
        let open = grouped()
            .send(Msg::SidebarPanel(Panel::Agents))
            .send(Msg::MenuOpen {
                target: target.clone(),
                x: 0.0,
                y: 0.0,
                reach: crate::overlay::context_menu::Reach::Here,
            });
        assert!(open.state().overlays.menu.is_some());
        assert_eq!(open.state().sidebar.panel, Panel::Agents);
        let chosen = open.send(Msg::MenuRun {
            target,
            action: crate::actions::Action::SessionNew,
        });
        assert_eq!(chosen.state().sidebar.panel, Panel::Tree);
        assert_eq!(chosen.state().tree.selected, Some(project.clone()));
    }
}

#[test]
fn a_restarted_hosts_first_listing_replaces_tabs_tree_and_agents() {
    use crate::testing::{session_tab, show_in};
    let run = Scenario::new()
        .event(listing([session("old").cwd("/r")]))
        .send(show_in(session_tab("old"), "/r"))
        .event(listing([session("new").cwd("/r")]));
    let state = run.state();
    assert_ne!(state.content.active(), Some(&session_tab("old")));
    assert!(state.tree.narrowed(&here()).find("new").is_some());
    assert!(agents(&state.sidebar).iter().any(|r| r.key == key("new")));
}

#[test]
fn closing_agents_in_a_row_selects_the_next_then_previous_sibling_then_parent() {
    let parent = SessionId::new();
    let family = |ids: &[&str]| {
        listing(
            std::iter::once(session("parent").delegation(parent))
                .chain(ids.iter().map(|id| session(id).parent(parent))),
        )
    };
    let mut run = Scenario::new().event(family(&["a", "b", "c"]));
    let mut view = view(&run);
    let mut ids = ["a", "b", "c"];
    ids.sort_by_key(|id| view.rows().iter().position(|r| r.key == key(id)).unwrap());
    let [a, b, c] = ids;
    view.selected = Some(key(a));
    run = run.event(family(&[b, c]));
    view.rebuild(&run.state().hosts);
    assert_eq!(view.selected, Some(key(b)));
    view.selected = Some(key(c));
    run = run.event(family(&[b]));
    view.rebuild(&run.state().hosts);
    assert_eq!(view.selected, Some(key(b)));
    run = run.event(family(&[]));
    view.rebuild(&run.state().hosts);
    assert_eq!(view.selected, Some(key("parent")));
}

#[test]
fn folding_the_other_headings_or_all_of_them_keeps_the_cursor_under_its_own() {
    let run = grouped()
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(key("beta")));
    let perform = |run: Scenario, action| {
        run.send(Msg::Perform {
            action,
            key: None,
            probe: Box::default(),
        })
    };
    let folds = run.state().tree.folds.clone();

    let run = perform(run, crate::actions::Action::TreeFoldOthers);
    let sidebar = &run.state().sidebar;
    assert_eq!(session_keys(sidebar), [key("beta")]);
    assert_eq!(sidebar.selected, Some(key("beta")));

    let run = perform(run, crate::actions::Action::TreeFoldAll);
    let sidebar = &run.state().sidebar;
    assert!(session_keys(sidebar).is_empty());
    assert_eq!(sidebar.selected, Some(heading(Some("b"))));

    // On a folded heading, keeping it open unfolds it.
    let run = perform(run, crate::actions::Action::TreeFoldOthers);
    assert_eq!(session_keys(&run.state().sidebar), [key("beta")]);

    let run = perform(run, crate::actions::Action::TreeUnfoldAll);
    let sidebar = &run.state().sidebar;
    assert_eq!(sidebar.rows().len(), 7);
    assert_eq!(sidebar.selected, Some(heading(Some("b"))));
    assert_eq!(run.state().tree.folds, folds);
}
