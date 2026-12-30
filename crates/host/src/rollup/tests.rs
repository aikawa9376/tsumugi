use std::collections::HashMap;

use tsumugi_model::timeline::{Entry, Op, Status};
use tsumugi_model::{LocalIssue, LocalIssueState, Priority, Requester, SessionId, State, Wait};

use super::*;
use crate::testing::record;

fn issue(id: &str, state: LocalIssueState) -> LocalIssue {
    LocalIssue {
        times: Default::default(),
        id: id.into(),
        number: 0,
        dir: "/repo".into(),
        title: format!("task {id}"),
        body: String::new(),
        state,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        project: None,
        members: Vec::new(),
        priority: Priority::default(),
        after: Vec::new(),
        bot: None,
        hidden: false,
        requester: None,
    }
}

/// `issue` queued by `by`, whose reports `holder` holds now.
fn queued(mut issue: LocalIssue, by: SessionId, holder: Option<SessionId>) -> LocalIssue {
    issue.requester = Some(Requester {
        session: by,
        bot: None,
        name: String::new(),
        holder,
    });
    issue
}

fn led(mut issue: LocalIssue, leader: SessionId) -> LocalIssue {
    issue.record = Some(leader);
    issue
}

fn live(state: State) -> Live {
    Live {
        state,
        awaiting_reply: false,
        listed: "t".into(),
    }
}

fn recorded(id: &str, op: Op) -> Entry {
    let _ = id;
    Entry {
        order: None,
        at_ms: 5,
        ops: vec![op],
    }
}

fn add(id: &str, status: Status) -> Op {
    Op::Add {
        id: id.into(),
        parent: None,
        title: id.into(),
        weight: None,
        status: Some(status),
        progress: None,
        description: None,
        note: None,
    }
}

struct World {
    sessions: Vec<Session>,
    issues: Vec<LocalIssue>,
    live: HashMap<SessionId, Live>,
    journals: HashMap<SessionCode, Vec<Entry>>,
}

impl World {
    fn new() -> Self {
        World {
            sessions: Vec::new(),
            issues: Vec::new(),
            live: HashMap::new(),
            journals: HashMap::new(),
        }
    }

    fn add(&mut self, session: Session) -> SessionId {
        let id = session.id;
        self.sessions.push(session);
        id
    }

    fn running(&mut self, session: Session, state: State) -> SessionId {
        let id = self.add(session);
        self.live.insert(id, live(state));
        id
    }

    fn rollup(&self, root: SessionId) -> Option<Rollup> {
        let facts = Facts {
            sessions: &self.sessions,
            issues: &self.issues,
            live: &self.live,
        };
        build(root, &facts, &mut |code| {
            self.journals.get(code).cloned().unwrap_or_default()
        })
    }
}

fn titles(nodes: &[Node]) -> Vec<&str> {
    nodes.iter().map(|n| n.title.as_str()).collect()
}

#[test]
fn a_session_with_nothing_below_it_has_no_rollup() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    w.running(record("other").build(), State::Working);
    assert_eq!(w.rollup(root), None);
}

#[test]
fn a_rollup_holds_the_sessions_opened_and_the_tasks_queued_each_with_what_is_below() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let worker = w.running(record("worker").parent(root).build(), State::Working);
    let sub = w.running(record("sub").parent(worker).build(), State::Working);
    let leader = w.running(record("leader").parent(root).build(), State::Working);
    let helper = w.running(record("helper").parent(leader).build(), State::Working);
    w.issues.push(led(
        queued(issue("a", LocalIssueState::Running), root, Some(root)),
        leader,
    ));
    let rollup = w.rollup(root).unwrap();
    // The leader stands for its task and is not listed as a session also.
    assert_eq!(titles(&rollup.nodes), ["task a", "worker"]);
    let task = &rollup.nodes[0];
    assert_eq!(task.kind, Kind::Task);
    assert_eq!(task.record, Some(leader));
    assert_eq!(task.session.as_deref(), Some("t"));
    assert_eq!(titles(&task.children), ["helper"]);
    let _ = helper;
    let session = &rollup.nodes[1];
    assert_eq!(session.kind, Kind::Session);
    assert_eq!(session.children[0].record, Some(sub));
    assert_eq!(rollup.summary.running, 4);
    assert_eq!(rollup.summary.total(), 4);
}

#[test]
fn a_bot_s_home_chat_rolls_up_the_tasks_queued_by_its_earlier_chats_too() {
    let mut w = World::new();
    let old = w.add(record("old chat").ended().build());
    let chat = w.running(record("chat").build(), State::Idle);
    w.issues
        .push(queued(issue("a", LocalIssueState::Queued), old, Some(chat)));
    w.issues
        .push(queued(issue("b", LocalIssueState::Open), old, None));
    let rollup = w.rollup(chat).unwrap();
    assert_eq!(titles(&rollup.nodes), ["task a"]);
    assert_eq!(rollup.nodes[0].standing, Standing::Waiting);
    assert_eq!(w.rollup(old).unwrap().nodes.len(), 2);
}

#[test]
fn a_task_not_led_yet_is_a_waiting_node_with_no_session() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    w.issues.push(queued(
        issue("a", LocalIssueState::Queued),
        root,
        Some(root),
    ));
    let node = &w.rollup(root).unwrap().nodes[0];
    assert_eq!(node.kind, Kind::Task);
    assert_eq!(node.standing, Standing::Waiting);
    assert_eq!(
        (node.session.clone(), node.record, node.code.clone()),
        (None, None, None)
    );
    assert_eq!(node.progress, None);
}

#[test]
fn a_task_taken_off_the_lists_is_not_below_its_requester() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let mut hidden = queued(issue("a", LocalIssueState::Done), root, Some(root));
    hidden.hidden = true;
    w.issues.push(hidden);
    assert_eq!(w.rollup(root), None);
}

#[test]
fn a_session_reached_twice_or_by_a_cycle_is_listed_once() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let leader = w.running(record("leader").parent(root).build(), State::Working);
    // Queued by the root and by the leader itself, and the leader also opened
    // by the root.
    w.issues.push(led(
        queued(issue("a", LocalIssueState::Running), root, Some(root)),
        leader,
    ));
    w.issues.push(led(
        queued(issue("b", LocalIssueState::Running), leader, Some(leader)),
        leader,
    ));
    let rollup = w.rollup(root).unwrap();
    assert_eq!(rollup.summary.total(), 2);
    let all = rollup.flatten();
    assert_eq!(all.iter().filter(|n| n.record == Some(leader)).count(), 1);
}

#[test]
fn the_rollup_stops_four_levels_down_and_counts_what_is_within() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let mut parent = root;
    for level in 1..=6 {
        parent = w.running(
            record(&format!("level {level}")).parent(parent).build(),
            State::Working,
        );
    }
    let rollup = w.rollup(root).unwrap();
    assert_eq!(rollup.summary.total(), MAX_DEPTH as u32);
    let mut deepest = 0;
    let mut at = &rollup.nodes;
    while let Some(node) = at.first() {
        deepest += 1;
        at = &node.children;
    }
    assert_eq!(deepest, MAX_DEPTH);
}

#[test]
fn only_the_newest_finished_children_of_a_node_are_listed_and_the_rest_counted() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    for n in 0..(KEEP_FINISHED + 3) {
        w.running(
            record(&format!("old {n}"))
                .parent(root)
                .started_ms(n as u64)
                .build(),
            State::Done,
        );
    }
    w.running(record("busy").parent(root).build(), State::Working);
    let rollup = w.rollup(root).unwrap();
    assert_eq!(rollup.nodes.len(), KEEP_FINISHED + 1);
    assert_eq!(rollup.nodes[0].title, "busy");
    assert_eq!(rollup.nodes[1].title, format!("old {}", KEEP_FINISHED + 2));
    assert_eq!(rollup.cut, 3);
    // The summary counts the ones left out too.
    assert_eq!(rollup.summary.done, (KEEP_FINISHED + 3) as u32);
    assert_eq!(rollup.summary.running, 1);
}

#[test]
fn a_node_s_standing_is_read_from_its_session_its_issue_and_its_agent_s_tasks() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let waiting = w.running(
        record("asks").parent(root).build(),
        State::Waiting(Wait::Input),
    );
    let blocked = w.running(record("stuck").parent(root).build(), State::Working);
    let replied = w.running(record("replies").parent(root).build(), State::Idle);
    w.live.get_mut(&replied).unwrap().awaiting_reply = true;
    let finished = w.running(record("finished").parent(root).build(), State::Idle);
    let sleeping = w.add(record("asleep").parent(root).build());
    let code = |id| w.sessions.iter().find(|s| s.id == id).unwrap().code.clone();
    let journals = [
        (
            code(blocked),
            vec![recorded("b", add("b", Status::Blocked))],
        ),
        (
            code(finished),
            vec![recorded("f", add("f", Status::Completed))],
        ),
    ];
    w.journals.extend(journals);
    w.issues.push(queued(
        issue("x", LocalIssueState::Failed),
        root,
        Some(root),
    ));
    w.issues.push(queued(
        issue("y", LocalIssueState::Cancelled),
        root,
        Some(root),
    ));
    let rollup = w.rollup(root).unwrap();
    let standing = |id| {
        rollup
            .nodes
            .iter()
            .find(|n| n.record == Some(id))
            .unwrap()
            .standing
    };
    assert_eq!(standing(waiting), Standing::AwaitingUser);
    assert_eq!(standing(blocked), Standing::Blocked);
    assert_eq!(standing(replied), Standing::AwaitingUser);
    assert_eq!(standing(finished), Standing::Done);
    assert_eq!(standing(sleeping), Standing::Waiting);
    assert_eq!(rollup.summary.failed, 2);
}

#[test]
fn a_session_that_ended_leaves_the_rollup() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    w.add(record("closed").parent(root).ended().build());
    w.running(record("busy").parent(root).build(), State::Working);
    assert_eq!(titles(&w.rollup(root).unwrap().nodes), ["busy"]);
}

#[test]
fn a_task_done_or_closed_leaves_the_rollup() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    w.running(record("worker").parent(root).build(), State::Working);
    for (id, state) in [
        ("done", LocalIssueState::Done),
        ("closed", LocalIssueState::Closed),
        ("failed", LocalIssueState::Failed),
    ] {
        w.issues.push(queued(issue(id, state), root, Some(root)));
    }
    let rollup = w.rollup(root).unwrap();
    assert_eq!(titles(&rollup.nodes), ["worker", "task failed"]);
}

#[test]
fn a_running_task_whose_leader_s_turn_ended_still_runs() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let leader = w.running(record("leader").parent(root).build(), State::Done);
    let code = w
        .sessions
        .iter()
        .find(|s| s.id == leader)
        .unwrap()
        .code
        .clone();
    w.journals.insert(
        code,
        vec![
            recorded("a", add("a", Status::InProgress)),
            recorded("b", add("b", Status::Pending)),
        ],
    );
    w.issues.push(led(
        queued(issue("a", LocalIssueState::Running), root, Some(root)),
        leader,
    ));
    let rollup = w.rollup(root).unwrap();
    assert_eq!(rollup.nodes[0].standing, Standing::Running);
    assert_ne!(rollup.nodes[0].progress, Some(100));
}

#[test]
fn a_node_s_share_is_that_of_its_agent_s_tasks_and_a_done_node_s_is_whole() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let half = w.running(record("half").parent(root).build(), State::Working);
    let none = w.running(record("none").parent(root).build(), State::Working);
    let done = w.running(record("done").parent(root).build(), State::Done);
    let code = |w: &World, id| w.sessions.iter().find(|s| s.id == id).unwrap().code.clone();
    let key = code(&w, half);
    w.journals.insert(
        key,
        vec![Entry {
            order: None,
            at_ms: 1,
            ops: vec![add("a", Status::Completed), add("b", Status::Pending)],
        }],
    );
    let rollup = w.rollup(root).unwrap();
    let progress = |id| {
        rollup
            .nodes
            .iter()
            .find(|n| n.record == Some(id))
            .unwrap()
            .progress
    };
    assert_eq!(progress(half), Some(50));
    assert_eq!(progress(none), None);
    assert_eq!(progress(done), Some(100));
}

#[test]
fn a_node_carries_its_agent_s_journal_and_when_it_began_and_ended() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let worker = w.running(
        record("worker").parent(root).started_ms(7).build(),
        State::Done,
    );
    let code = w
        .sessions
        .iter()
        .find(|s| s.id == worker)
        .unwrap()
        .code
        .clone();
    w.journals.insert(
        code.clone(),
        vec![recorded("a", add("a", Status::Completed))],
    );
    let node = &w.rollup(root).unwrap().nodes[0];
    assert_eq!(node.code, Some(code));
    assert_eq!(node.started_ms, Some(7));
    assert_eq!(node.ended_ms, Some(5));
    assert_eq!(node.entries.len(), 1);
}

#[test]
fn a_session_brought_back_keeps_the_work_its_earlier_record_opened() {
    let mut w = World::new();
    let root = w.running(record("root").build(), State::Idle);
    let before = w.add(record("worker").parent(root).ended().build());
    let child = w.running(record("child").parent(before).build(), State::Working);
    let mut after = record("worker").parent(root).build();
    after.brought_back_by = None;
    let after = w.running(after, State::Working);
    w.sessions
        .iter_mut()
        .find(|s| s.id == before)
        .unwrap()
        .brought_back_by = Some(after);
    let rollup = w.rollup(root).unwrap();
    assert_eq!(titles(&rollup.nodes), ["worker"]);
    assert_eq!(rollup.nodes[0].record, Some(after));
    assert_eq!(rollup.nodes[0].children[0].record, Some(child));
}
