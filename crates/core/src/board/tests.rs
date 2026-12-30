use tsumugi_model::conversation::{Message, Role};
use tsumugi_model::{SessionId, State, Wait};

use super::*;
use crate::actions::Action;
use crate::content::Tab;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{here, listing, session, session_tab, there};

const MINUTE: u64 = 60_000;

fn perform(run: Scenario, action: Action) -> Scenario {
    run.send(Msg::Perform {
        action,
        key: None,
        probe: Box::default(),
    })
}

fn tick(run: Scenario, now_ms: u64) -> Scenario {
    run.send(Msg::BoardClock(now_ms))
}

fn lanes(run: &Scenario) -> Vec<(Lane, Vec<String>)> {
    let state = run.state();
    state
        .board
        .lanes(&state.hosts, &state.tree.completions)
        .into_iter()
        .map(|l| (l.lane, l.cards.into_iter().map(|c| c.id).collect()))
        .collect()
}

fn ids(run: &Scenario, lane: Lane) -> Vec<String> {
    lanes(run)
        .into_iter()
        .find(|(l, _)| *l == lane)
        .map(|(_, cards)| cards)
        .unwrap_or_default()
}

fn selected(run: &Scenario) -> Option<String> {
    run.state().board.selected().map(|(_, id)| id.clone())
}

fn transcript(
    id: &str,
    session_id: &str,
    messages: &[(Role, &str)],
) -> tsumugi_protocol::DetailsChange {
    tsumugi_protocol::DetailsChange::Transcript {
        session: id.into(),
        transcript: tsumugi_protocol::TranscriptRead {
            id: session_id.into(),
            messages: messages
                .iter()
                .map(|(role, text)| Message {
                    role: *role,
                    text: (*text).into(),
                    at_ms: None,
                    thinking: false,
                    incoming: None,
                    turn_error: false,
                    narration: false,
                    tool: None,
                })
                .collect(),
            ..Default::default()
        },
    }
}

/// The lane of a session in `state` of an otherwise bare tree, `asking` being
/// the sessions whose turn that ended the host judged to wait for a reply.
fn lane(
    session: tsumugi_model::testing::SessionBuilder,
    asking: Option<&[&str]>,
    unread: bool,
    quiet_ms: u64,
) -> Lane {
    let session = session.cwd("/r").build();
    let replies: Option<std::collections::BTreeSet<String>> =
        asking.map(|ids| ids.iter().map(|id| id.to_string()).collect());
    let standing = crate::standing::of(&session, replies.as_ref());
    lane_of(&standing, session.state == State::Done, unread, quiet_ms)
}

#[test]
fn a_session_stands_in_the_lane_of_what_it_asks_of_the_user() {
    use tsumugi_model::Rest;
    let on = |state: State| session("s").state(state);
    for (session, asking, lane_is) in [
        (on(State::Waiting(Wait::Permission)), None, Lane::NeedsYou),
        (
            on(State::Waiting(Wait::Input)),
            Some(&[][..]),
            Lane::NeedsYou,
        ),
        (on(State::Failed), None, Lane::NeedsYou),
        (on(State::Done), Some(&["s"][..]), Lane::NeedsYou),
        (on(State::Done), None, Lane::NeedsYou),
        (on(State::Starting), None, Lane::Working),
        (on(State::Working), None, Lane::Working),
        (on(State::Background), None, Lane::Working),
        (on(State::Done), Some(&[][..]), Lane::Done),
        (on(State::Idle), None, Lane::Idle),
        (on(State::Awaiting), None, Lane::Idle),
        (
            on(State::Done).rest(Rest::Hibernated),
            Some(&["s"][..]),
            Lane::Idle,
        ),
        (on(State::Working).rest(Rest::Exited), None, Lane::Idle),
    ] {
        assert_eq!(
            lane(session.clone(), asking, false, 0),
            lane_is,
            "{session:?}"
        );
    }
}

#[test]
fn a_turn_that_only_reported_goes_idle_once_it_has_been_quiet_for_half_an_hour_and_not_before() {
    let done = || session("s").state(State::Done);
    let reported = Some(&[][..]);
    assert_eq!(lane(done(), reported, false, IDLE_AFTER_MS - 1), Lane::Done);
    assert_eq!(lane(done(), reported, false, IDLE_AFTER_MS), Lane::Idle);
    // One marked unread stays where it asks to be looked at.
    assert_eq!(lane(done(), reported, true, IDLE_AFTER_MS * 10), Lane::Done);
    // Work and waiting are never quiet.
    assert_eq!(
        lane(
            session("s").state(State::Working),
            None,
            false,
            IDLE_AFTER_MS * 10
        ),
        Lane::Working
    );
    assert_eq!(
        lane(
            session("s").state(State::Waiting(Wait::Input)),
            None,
            false,
            IDLE_AFTER_MS * 10
        ),
        Lane::NeedsYou
    );
    // A turn waiting for a reply asks for the user, however quiet.
    assert_eq!(
        lane(done(), Some(&["s"][..]), false, IDLE_AFTER_MS * 10),
        Lane::NeedsYou
    );
}

#[test]
fn the_board_has_a_lane_for_what_needs_the_user_what_works_and_what_is_done_and_idle_ones_only_on_request()
 {
    let run = Scenario::new().event(listing([
        session("w").state(State::Working),
        session("n").waiting(Wait::Permission),
        session("d").state(State::Done),
        session("i").state(State::Idle),
    ]));
    assert_eq!(
        lanes(&run),
        vec![
            (Lane::NeedsYou, vec!["n".to_string()]),
            (Lane::Working, vec!["w".to_string()]),
            (Lane::Done, vec!["d".to_string()]),
        ]
    );
    let run = perform(run, Action::BoardIdle);
    assert_eq!(ids(&run, Lane::Idle), vec!["i".to_string()]);
    assert_eq!(lanes(&run).len(), 4);
    let run = perform(run, Action::BoardIdle);
    assert_eq!(lanes(&run).len(), 3);
}

#[test]
fn a_card_moves_to_the_lane_of_its_new_state_and_the_cursor_goes_with_it() {
    let run = Scenario::new().event(listing([
        session("a").state(State::Working),
        session("b").state(State::Working),
    ]));
    let run = perform(run, Action::BoardDown);
    assert_eq!(selected(&run).as_deref(), Some("b"));
    let run = run.tell(tsumugi_protocol::TreeChange::Listed {
        listed: Box::new(
            tsumugi_protocol::testing::listed()
                .session(session("a").state(State::Working))
                .session(session("b").waiting(Wait::Permission))
                .build(),
        ),
    });
    assert_eq!(ids(&run, Lane::NeedsYou), vec!["b".to_string()]);
    assert_eq!(ids(&run, Lane::Working), vec!["a".to_string()]);
    // Neither the cursor nor what it is on is lost to the move.
    assert_eq!(selected(&run).as_deref(), Some("b"));
}

#[test]
fn a_cursor_whose_card_is_gone_stays_near_where_it_was() {
    let run = Scenario::new().event(listing([
        session("a").state(State::Working),
        session("b").state(State::Working),
        session("c").state(State::Working),
    ]));
    let run = perform(perform(run, Action::BoardDown), Action::BoardDown);
    assert_eq!(selected(&run).as_deref(), Some("c"));
    let run = run.tell(tsumugi_protocol::TreeChange::Listed {
        listed: Box::new(
            tsumugi_protocol::testing::listed()
                .session(session("a").state(State::Working))
                .session(session("b").state(State::Working))
                .build(),
        ),
    });
    assert_eq!(selected(&run).as_deref(), Some("b"));
}

#[test]
fn the_cursor_starts_on_the_first_card_and_moves_by_lane_with_h_and_l_and_by_card_with_j_and_k() {
    let run = Scenario::new().event(listing([
        session("n").waiting(Wait::Input),
        session("w1").state(State::Working),
        session("w2").state(State::Working),
        session("d").state(State::Done),
    ]));
    assert_eq!(selected(&run).as_deref(), Some("n"));
    let run = perform(run, Action::BoardRight);
    assert_eq!(
        selected(&run).as_deref(),
        Some(ids(&run, Lane::Working)[0].as_str())
    );
    let run = perform(run, Action::BoardDown);
    assert_eq!(
        selected(&run).as_deref(),
        Some(ids(&run, Lane::Working)[1].as_str())
    );
    // A lane with fewer cards takes the cursor to its last.
    let run = perform(run, Action::BoardRight);
    assert_eq!(selected(&run).as_deref(), Some("d"));
    // The last lane is where it stops.
    let run = perform(run, Action::BoardRight);
    assert_eq!(selected(&run).as_deref(), Some("d"));
    let run = perform(run, Action::BoardLeft);
    assert_eq!(
        selected(&run).as_deref(),
        Some(ids(&run, Lane::Working)[0].as_str())
    );
    let run = perform(run, Action::BoardUp);
    assert_eq!(
        selected(&run).as_deref(),
        Some(ids(&run, Lane::Working)[0].as_str())
    );
    let run = perform(run, Action::BoardLast);
    assert_eq!(
        selected(&run).as_deref(),
        Some(ids(&run, Lane::Working)[1].as_str())
    );
    let run = perform(run, Action::BoardFirst);
    assert_eq!(
        selected(&run).as_deref(),
        Some(ids(&run, Lane::Working)[0].as_str())
    );
}

#[test]
fn a_lane_without_cards_is_passed_over_by_h_and_l() {
    let run = Scenario::new().event(listing([
        session("n").waiting(Wait::Input),
        session("d").state(State::Done),
    ]));
    let run = perform(run, Action::BoardRight);
    assert_eq!(selected(&run).as_deref(), Some("d"));
    let run = perform(run, Action::BoardLeft);
    assert_eq!(selected(&run).as_deref(), Some("n"));
}

#[test]
fn enter_opens_the_session_of_the_card() {
    let run = Scenario::new().event(listing([
        session("a").state(State::Working),
        session("b").state(State::Working),
    ]));
    let run = perform(perform(run, Action::BoardDown), Action::BoardEnter);
    assert_eq!(run.state().content.focus, crate::content::Area::Prompt);
    assert_eq!(
        run.state().content.active(),
        Some(&session_tab("b")),
        "{:?}",
        run.state().content.active()
    );
}

#[test]
fn a_card_shows_the_last_words_of_the_user_and_of_the_agent_from_the_conversation() {
    let run = Scenario::new()
        .event(listing([session("a")
            .session_id("sid")
            .state(State::Working)]))
        .send(crate::testing::show(session_tab("a")))
        .tell(transcript(
            "a",
            "sid",
            &[
                (Role::User, "first question"),
                (Role::Assistant, "first answer"),
                (Role::User, "fix the build"),
                (Role::Assistant, "looking at it"),
            ],
        ));
    let state = run.state();
    let board = state.board.lanes(&state.hosts, &state.tree.completions);
    let card = &board[1].cards[0];
    assert_eq!(card.last_user.as_deref(), Some("fix the build"));
    assert_eq!(card.last_agent.as_deref(), Some("looking at it"));
}

#[test]
fn the_cards_of_a_board_that_is_shown_ask_the_host_to_read_their_conversations() {
    let run = Scenario::new().event(listing([
        session("a").state(State::Working),
        session("b").state(State::Done),
    ]));
    let sight = |run: &Scenario| crate::settle::sight(run.state(), &here()).conversations;
    assert!(sight(&run).is_empty());
    let run = run.send(crate::testing::show(Tab::Board(here())));
    assert_eq!(
        sight(&run),
        ["a".to_string(), "b".to_string()].into_iter().collect()
    );
}

#[test]
fn a_session_quiet_for_half_an_hour_since_its_last_input_is_idle_with_the_minutes_told() {
    let started = 10 * MINUTE;
    let run = Scenario::new().event(listing([session("a")
        .state(State::Done)
        .started_ms(started)
        .last_input_ms(started + MINUTE)]));
    // Seen before, the user has nothing left to look at in it.
    let run = run.send(crate::testing::show(session_tab("a")));
    let run = tick(run, started + 20 * MINUTE);
    assert_eq!(ids(&run, Lane::Done), vec!["a".to_string()]);
    let run = tick(run, started + MINUTE + IDLE_AFTER_MS);
    let state = run.state();
    let board = state.board.lanes(&state.hosts, &state.tree.completions);
    // Idle is hidden until asked for.
    assert!(board.iter().all(|l| l.cards.is_empty()));
    let run = perform(run, Action::BoardIdle);
    let state = run.state();
    let board = state.board.lanes(&state.hosts, &state.tree.completions);
    let idle = board.iter().find(|l| l.lane == Lane::Idle).unwrap();
    assert_eq!(idle.cards[0].quiet_ms, IDLE_AFTER_MS);
    assert_eq!(idle.cards[0].quiet(), "30m idle");
}

#[test]
fn a_state_the_board_sees_change_counts_from_the_change() {
    let run = Scenario::new().event(listing([session("a").state(State::Working).started_ms(1)]));
    let run = tick(run, 100 * MINUTE);
    let run = run.tell(tsumugi_protocol::TreeChange::Listed {
        listed: Box::new(
            tsumugi_protocol::testing::listed()
                .session(session("a").state(State::Done).started_ms(1))
                .build(),
        ),
    });
    let run = run.send(crate::testing::show(session_tab("a")));
    let run = tick(run, 100 * MINUTE + 29 * MINUTE);
    assert_eq!(ids(&run, Lane::Done), vec!["a".to_string()]);
    let run = tick(run, 100 * MINUTE + 30 * MINUTE);
    assert!(ids(&run, Lane::Done).is_empty());
}

#[test]
fn the_newest_change_leads_its_lane() {
    let run = Scenario::new().event(listing([
        session("old").state(State::Working),
        session("new").state(State::Working),
    ]));
    let run = tick(run, 10 * MINUTE);
    let run = run.tell(tsumugi_protocol::TreeChange::Listed {
        listed: Box::new(
            tsumugi_protocol::testing::listed()
                .session(session("old").state(State::Working))
                .session(session("new").state(State::Done))
                .build(),
        ),
    });
    let run = tick(run, 11 * MINUTE).tell(tsumugi_protocol::TreeChange::Listed {
        listed: Box::new(
            tsumugi_protocol::testing::listed()
                .session(session("old").state(State::Done))
                .session(session("new").state(State::Done))
                .build(),
        ),
    });
    assert_eq!(
        ids(&run, Lane::Done),
        vec!["old".to_string(), "new".to_string()]
    );
}

#[test]
fn the_query_finds_cards_by_name_agent_project_and_what_was_said() {
    for (query, found) in [
        ("", vec!["a", "b"]),
        ("BUILD", vec!["a"]),
        ("docs", vec!["b"]),
        ("linker", vec!["a"]),
        ("claude", vec!["a", "b"]),
        ("nothing like it", vec![]),
    ] {
        let run = Scenario::new()
            .event(listing([
                session("a")
                    .name("fix-build")
                    .session_id("sa")
                    .state(State::Working),
                session("b").name("write-docs").state(State::Working),
            ]))
            .send(crate::testing::show(session_tab("a")))
            .tell(transcript(
                "a",
                "sa",
                &[(Role::Assistant, "the linker fails")],
            ))
            .send(Msg::BoardQuery(query.into()));
        let mut all: Vec<_> = lanes(&run).into_iter().flat_map(|(_, c)| c).collect();
        all.sort();
        assert_eq!(all, found, "{query:?}");
    }
}

#[test]
fn a_project_chip_keeps_only_that_project_s_cards_and_the_chips_count_what_each_holds() {
    let run = Scenario::new().event(listing([
        session("a").cwd("/one/x").state(State::Working),
        session("b").cwd("/one/y").state(State::Working),
        session("c").cwd("/two/z").state(State::Done),
    ]));
    let state = run.state();
    let projects = state.board.projects(&state.hosts, &state.tree.completions);
    let named: Vec<_> = projects
        .iter()
        .map(|p| (p.name.as_str(), p.count))
        .collect();
    assert_eq!(named.iter().map(|(_, n)| n).sum::<usize>(), 3);
    let first = projects[0].name.clone();
    let run = run.send(Msg::BoardProject(first.clone()));
    let state = run.state();
    let kept: usize = state
        .board
        .lanes(&state.hosts, &state.tree.completions)
        .iter()
        .map(|l| l.cards.len())
        .sum();
    assert_eq!(kept, projects[0].count);
    let run = run.send(Msg::BoardProject(first));
    let state = run.state();
    let all: usize = state
        .board
        .lanes(&state.hosts, &state.tree.completions)
        .iter()
        .map(|l| l.cards.len())
        .sum();
    assert_eq!(all, 3);
}

#[test]
fn the_project_and_state_keys_step_through_their_chips_and_the_clear_key_drops_every_filter() {
    let run = Scenario::new().event(listing([
        session("a").cwd("/one/x").state(State::Working),
        session("c").cwd("/two/z").state(State::Done),
    ]));
    let run = perform(run, Action::BoardProject);
    assert_eq!(run.state().board.projects.len(), 1);
    let run = perform(run, Action::BoardState);
    assert_eq!(run.state().board.states.len(), 1);
    let run = run.send(Msg::BoardQuery("x".into()));
    let run = perform(run, Action::BoardClear);
    assert!(run.state().board.projects.is_empty());
    assert!(run.state().board.states.is_empty());
    assert!(run.state().board.query.is_empty());
}

#[test]
fn a_state_chip_keeps_only_that_lane() {
    let run = Scenario::new().event(listing([
        session("a").state(State::Working),
        session("c").state(State::Done),
    ]));
    let run = run.send(Msg::BoardLane(Lane::Done));
    assert_eq!(ids(&run, Lane::Done), vec!["c".to_string()]);
    assert!(ids(&run, Lane::Working).is_empty());
}

#[test]
fn a_filter_that_hides_the_card_under_the_cursor_moves_the_cursor_to_what_is_left() {
    let run = Scenario::new().event(listing([
        session("a").name("alpha").state(State::Working),
        session("b").name("beta").state(State::Working),
    ]));
    let run = perform(run, Action::BoardDown);
    assert_eq!(selected(&run).as_deref(), Some("b"));
    let run = run.send(Msg::BoardQuery("alpha".into()));
    assert_eq!(selected(&run).as_deref(), Some("a"));
}

#[test]
fn grouped_by_opener_the_workers_of_a_session_fold_under_its_card() {
    let leader = SessionId::new();
    let run = Scenario::new().event(listing([
        session("lead").delegation(leader).state(State::Working),
        session("w1").parent(leader).state(State::Working),
        session("w2").parent(leader).waiting(Wait::Input),
        session("solo").state(State::Done),
    ]));
    // Apart, every session has its card.
    assert_eq!(ids(&run, Lane::Working).len(), 2);
    let run = perform(run, Action::BoardGroup);
    assert_eq!(ids(&run, Lane::Working), vec!["lead".to_string()]);
    assert!(ids(&run, Lane::NeedsYou).is_empty());
    let state = run.state();
    let board = state.board.lanes(&state.hosts, &state.tree.completions);
    let card = &board[1].cards[0];
    let mut children: Vec<_> = card
        .children
        .iter()
        .map(|c| (c.id.as_str(), c.lane))
        .collect();
    children.sort();
    assert_eq!(
        children,
        vec![("w1", Lane::Working), ("w2", Lane::NeedsYou)]
    );
    // What the workers ask of the user shows on the opener's card.
    assert_eq!(card.asking, 1);
}

#[test]
fn a_worker_whose_opener_is_not_listed_keeps_its_own_card_when_grouped() {
    let gone = SessionId::new();
    let run = Scenario::new().event(listing([session("w").parent(gone).state(State::Working)]));
    let run = perform(run, Action::BoardGroup);
    assert_eq!(ids(&run, Lane::Working), vec!["w".to_string()]);
}

#[test]
fn a_session_of_another_environment_is_a_card_of_the_board_too() {
    let run = crate::testing::shows_there(
        Scenario::new().event(listing([session("a").state(State::Working)])),
        [session("t").state(State::Working)],
    );
    let state = run.state();
    let board = state.board.lanes(&state.hosts, &state.tree.completions);
    let environments: Vec<_> = board[1]
        .cards
        .iter()
        .map(|c| c.environment.clone())
        .collect();
    assert!(environments.contains(&here()));
    assert!(environments.contains(&there()));
}

#[test]
fn opening_the_board_shows_one_tab_for_it() {
    let run = Scenario::new().event(listing([session("a").state(State::Working)]));
    let run = perform(run, Action::BoardOpen);
    assert_eq!(run.state().content.active(), Some(&Tab::Board(here())));
    let run = perform(run, Action::BoardOpen);
    let shown = run.state().content.windows.shown();
    assert_eq!(
        shown.iter().filter(|t| matches!(t, Tab::Board(_))).count(),
        1
    );
}

fn task() -> tsumugi_model::LocalIssue {
    tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 42,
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
    }
}

#[test]
fn bot_homes_and_tasks_share_their_project_chip() {
    let run = Scenario::new().event(
        listing([
            session("home").cwd("/bots/b1").state(State::Working),
            session("leader").cwd("/tasks/t1").state(State::Working),
        ])
        .with(|w| {
            w.tree.projects = vec![
                tsumugi_model::testing::project("p1", "Tools")
                    .bot("b1", "Ada", "/bots/b1")
                    .build(),
            ];
            w.tree.local_issues = vec![task()];
        }),
    );
    let s = run.state();
    let cards = s.board.all(&s.hosts, None, &s.tree.completions);
    assert_eq!(cards.len(), 2);
    assert!(cards.iter().all(|c| c.project == "Tools"));
    assert!(cards.iter().any(|c| c.worktree == "Ada"));
    assert!(cards.iter().any(|c| c.worktree == "#42 Members"));
}

#[test]
fn failures_and_replies_have_distinct_reasons_and_tones() {
    let run = Scenario::new().event(crate::testing::replying(
        listing([
            session("failed").state(State::Failed),
            session("reply").state(State::Done),
        ]),
        &["reply"],
    ));
    let s = run.state();
    let cards = s.board.all(&s.hosts, None, &s.tree.completions);
    assert!(
        cards
            .iter()
            .any(|c| c.tone() == Tone::Error && c.ask.is_some())
    );
    assert!(
        cards
            .iter()
            .any(|c| c.tone() == Tone::Attention
                && c.ask.as_deref() == Some("Waiting for your reply"))
    );
}

#[test]
fn the_current_turn_error_takes_precedence_over_the_status() {
    let session = session("broken")
        .state(State::Failed)
        .says("offline")
        .build();
    let standing = standing::of(&session, None);
    let tsumugi_protocol::DetailsChange::Transcript { mut transcript, .. } = transcript(
        "broken",
        "id",
        &[(Role::Assistant, "quota\n exceeded"), (Role::User, "retry")],
    ) else {
        unreachable!()
    };
    transcript.messages[0].turn_error = true;
    assert_eq!(
        reasons(&session, &standing, None, Some(&transcript)).as_deref(),
        Some("offline")
    );
    transcript.messages.pop();
    assert_eq!(
        reasons(&session, &standing, None, Some(&transcript)).as_deref(),
        Some("quota exceeded")
    );
}

fn tasks(issues: Vec<tsumugi_model::LocalIssue>) -> Scenario {
    let run = Scenario::new().event(crate::testing::snapshot().with(move |w| {
        w.tree.projects = vec![tsumugi_model::testing::project("p1", "Tools").build()];
        w.tree.local_issues = issues;
    }));
    perform(run, Action::BoardOpen).send(Msg::BoardTasks(true))
}

#[test]
fn tasks_include_the_backlog_and_enter_opens_the_selected_issue() {
    use tsumugi_model::LocalIssueState::*;
    let run = tasks(
        [Open, Queued, Running, Waiting, Failed, Done, Closed]
            .into_iter()
            .map(|state| tsumugi_model::LocalIssue {
                id: state.word().into(),
                state,
                hidden: state == Closed,
                ..task()
            })
            .collect(),
    );
    assert_eq!(ids(&run, Lane::Backlog), ["open", "queued"]);
    assert_eq!(ids(&run, Lane::Working), ["running"]);
    assert_eq!(ids(&run, Lane::NeedsYou), ["failed", "waiting"]);
    assert_eq!(ids(&run, Lane::Done), ["done"]);
    let run = perform(perform(run, Action::BoardRight), Action::BoardEnter);
    assert_eq!(
        run.state()
            .overlays
            .local_issues
            .as_ref()
            .unwrap()
            .selected
            .as_deref(),
        Some("running")
    );
}

#[test]
fn leftover_worktrees_request_attention_and_inspection_before_merge() {
    let mut issue = task();
    issue.state = tsumugi_model::LocalIssueState::Done;
    issue.members.push(tsumugi_model::project::TaskMember {
        alias: "r".into(),
        path: "/tasks/t1/r".into(),
        branch: "topic".into(),
        base: "base".into(),
        ready: true,
        error: None,
        kept: Some(tsumugi_model::project::NOT_IN_MAIN.into()),
    });
    let run = tasks(vec![issue]);
    assert_eq!(ids(&run, Lane::NeedsYou), ["t1"]);
    let run = run.send(Msg::BoardInspect(here(), "t1".into()));
    assert!(run.last_effects().iter().any(|e| matches!(e,Effect::WorktreeMergeInspect{path,..} if path==std::path::Path::new("/tasks/t1/r"))));
    assert!(
        !run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::WorktreeMerge { .. }))
    );
}

#[test]
fn space_reviews_a_running_task_against_its_base() {
    use tsumugi_model::repository::{Rev, Spot};
    let mut issue = task();
    issue.members.push(tsumugi_model::project::TaskMember {
        alias: "r".into(),
        path: "/tasks/t1/r".into(),
        branch: "topic".into(),
        base: "base".into(),
        ready: true,
        error: None,
        kept: None,
    });
    let run = perform(tasks(vec![issue]), Action::BoardExpand);
    assert!(
        run.state().content.windows.shown().iter().any(
            |tab| matches!(tab,Tab::Diff{spot,..} if spot.as_ref()==&Spot::Stream(Rev::Base("base".into())))
        )
    );
}

#[test]
fn a_home_chat_groups_only_with_its_current_consultation() {
    let lead = SessionId::new();
    for consulting in [false, true] {
        let mut chat = session("chat").parent(lead).state(State::Working).build();
        chat.home_chat = Some("bot".into());
        chat.consulting_for = consulting.then_some(lead);
        let run = Scenario::new().event(listing([
            session("lead")
                .delegation(lead)
                .state(State::Working)
                .build(),
            chat,
        ]));
        let run = perform(run, Action::BoardGroup);
        assert_eq!(
            ids(&run, Lane::Working).len(),
            if consulting { 1 } else { 2 }
        );
    }
}
