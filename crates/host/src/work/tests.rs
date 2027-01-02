use tsumugi_model::links::Links;
use tsumugi_model::repository::{Listing, Spot};
use tsumugi_model::testing::{session, shell};
use tsumugi_model::{Agent, Past, Session};
use tsumugi_protocol::testing::{listed, snapshot};
use tsumugi_protocol::{
    Event, Offers, PastChange, PastSight, PastWork, PickSight, RepositoryRead, RepositorySight,
    Request, SPOKEN, Seq, Version,
};

use super::*;

/// The window a host run without one speaks as, in [`scenario`].
const LONE: WindowId = WindowId(1);

#[test]
fn detail_watchers_distinguish_reopened_and_new_windows_with_the_same_sight() {
    let mut host = Host::new(Work::default());
    let sight = Sight {
        session: Some("session".into()),
        conversations: ["session".into()].into(),
        repositories: vec![RepositorySight {
            worktree: "/repo".into(),
            spot: Spot::Log,
        }],
        ..Default::default()
    };
    let revisions = |host: &Host| {
        host.seen()
            .borrow()
            .iter()
            .map(|s| (s.conversation_sight, s.repository_sight))
            .collect::<Vec<_>>()
    };
    host.watch(WindowId(1), sight.clone());
    let first = revisions(&host)[0];
    host.watch(
        WindowId(1),
        Sight {
            details: true,
            ..sight.clone()
        },
    );
    assert_eq!(revisions(&host), [first]);
    host.watch(WindowId(1), Sight::default());
    host.watch(WindowId(1), sight.clone());
    let reopened = revisions(&host)[0];
    assert_ne!(first.0, reopened.0);
    assert_ne!(first.1, reopened.1);

    host.leave(WindowId(1));
    host.watch(WindowId(2), sight);
    let another = revisions(&host)[0];
    assert_ne!(reopened.0, another.0);
    assert_ne!(reopened.1, another.1);
}

#[test]
fn independent_watchers_share_publication_invalidations() {
    use crate::watch::Watched;
    use std::sync::{Arc, Mutex};
    let host = Arc::new(Mutex::new(two_windows("a", "b")));
    let watcher = || Watched::new(host.clone(), Arc::new(|_, _| {}));
    let reader = watcher();
    let writer = watcher();
    let revision = || reader.publication_revision();
    let before = revision();
    writer.record([TreeChange::Resources {
        resources: Vec::new(),
    }]);
    assert_ne!(before, revision());
}

#[test]
fn resources_reach_every_window_and_are_in_a_new_windows_snapshot() {
    let mut host = two_windows("a", "b");
    let resource = tsumugi_model::Resource {
        id: "resource".into(),
        project: "/project".into(),
        target: "https://example.com".into(),
        label: None,
        note: None,
    };
    let change = TreeChange::Resources {
        resources: vec![resource.clone()],
    };
    let sent = host.record([change.clone()]);
    for window in [A, B] {
        let event = to(window, sent.clone()).pop().unwrap();
        assert!(
            matches!(event, Event::Patch(patch) if patch.changes == [Change::Tree(change.clone())])
        );
    }
    let opened = host.handle(WindowId(3), hello(&[SPOKEN[0].0]));
    assert!(opened.iter().any(|(_, event)| matches!(event, Event::Snapshot(work) if work.tree.resources == [resource.clone()])));
}

#[test]
fn notices_reach_every_window_and_are_in_a_new_windows_snapshot() {
    let mut host = two_windows("a", "b");
    let notice = tsumugi_model::Notice {
        id: 3,
        kind: tsumugi_model::NoticeKind::Waiting,
        session: "s".into(),
        name: "s".into(),
        workspace: "api".into(),
        at_ms: 9,
        reason: "permission prompt".into(),
    };
    let change = TreeChange::Notices {
        notices: vec![notice.clone()],
    };
    let sent = host.record([change.clone()]);
    for window in [A, B] {
        let event = to(window, sent.clone()).pop().unwrap();
        assert!(
            matches!(event, Event::Patch(patch) if patch.changes == [Change::Tree(change.clone())])
        );
    }
    let opened = host.handle(WindowId(3), hello(&[SPOKEN[0].0]));
    assert!(opened.iter().any(
        |(_, event)| matches!(event, Event::Snapshot(work) if work.tree.notices == [notice.clone()])
    ));
}

#[test]
fn local_issues_reach_every_window_and_are_in_a_new_windows_snapshot() {
    let mut host = two_windows("a", "b");
    let issue = tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden: false,
        number: 3,
        members: Vec::new(),
        project: None,
        id: "issue".into(),
        dir: "/project".into(),
        title: "Fix it".into(),
        body: "Details".into(),
        state: tsumugi_model::LocalIssueState::Queued,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    };
    let change = TreeChange::LocalIssues {
        issues: vec![issue.clone()],
    };
    let sent = host.record([change.clone()]);
    for window in [A, B] {
        let event = to(window, sent.clone()).pop().unwrap();
        assert!(
            matches!(event, Event::Patch(patch) if patch.changes == [Change::Tree(change.clone())])
        );
    }
    let opened = host.handle(WindowId(3), hello(&[SPOKEN[0].0]));
    assert!(opened.iter().any(|(_, event)| matches!(event, Event::Snapshot(work) if work.tree.local_issues == [issue.clone()])));
}

/// A host run without a window: `requests` in turn, as one window asks
/// them, the work they leave and every event they draw for that window.
fn scenario(work: Work, requests: impl IntoIterator<Item = Request>) -> (Work, Vec<Event>) {
    let mut host = Host::new(work);
    let events = requests
        .into_iter()
        .flat_map(|request| host.handle(LONE, request))
        .filter(|(to, _)| *to == LONE)
        .map(|(_, event)| event)
        .collect();
    (host.work, events)
}

/// A host as the one window [`LONE`] is served by it.
trait Lone {
    /// What the host tells [`LONE`] for `request`, which it asked.
    fn on(&mut self, request: Request) -> Vec<Event>;
    /// What [`LONE`] is sent of `changes` read.
    fn read<C: Into<Change>>(&mut self, changes: impl IntoIterator<Item = C>) -> Option<Event>;
}

impl Lone for Host {
    fn on(&mut self, request: Request) -> Vec<Event> {
        to(LONE, self.handle(LONE, request))
    }

    fn read<C: Into<Change>>(&mut self, changes: impl IntoIterator<Item = C>) -> Option<Event> {
        to(LONE, self.record(changes)).into_iter().next()
    }
}

/// The events of `sent` for `window`.
fn to(window: WindowId, sent: Vec<Sent>) -> Vec<Event> {
    sent.into_iter()
        .filter(|(to, _)| *to == window)
        .map(|(_, event)| event)
        .collect()
}

const A: WindowId = WindowId(1);
const B: WindowId = WindowId(2);

/// A host two windows said hello to, each showing the session named.
fn two_windows(a: &str, b: &str) -> Host {
    let mut host = Host::default();
    for (window, session) in [(A, a), (B, b)] {
        host.handle(window, hello(&[SPOKEN[0].0]));
        host.handle(window, watch(Some(session), None));
    }
    host
}

#[test]
fn what_is_read_reaches_each_window_that_shows_it_and_no_other() {
    let mut host = two_windows("a", "b");
    let sent = host.record([links("a"), links("b")]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![links("a")]);
    assert_eq!(changes(to(B, sent).pop()), vec![links("b")]);
    host.handle(B, watch(Some("a"), None));
    let sent = host.record([links("a")]);
    assert!(to(A, sent.clone()).is_empty(), "A has it already");
    assert_eq!(changes(to(B, sent).pop()), vec![links("a")]);
}

#[test]
fn a_console_is_sent_its_session_s_question_and_not_its_transcript() {
    let mut host = Host::default();
    host.handle(A, hello(&[tsumugi_protocol::QUESTION_DETAILS.0]));
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            questions: ["b".into()].into(),
            ..Default::default()
        })),
    );
    let question = DetailsChange::Question {
        session: "b".into(),
        question: Some(tsumugi_protocol::QuestionRead {
            wait: 1,
            questions: Vec::new(),
            secrets: Vec::new(),
        }),
    };
    let transcript = DetailsChange::Transcript {
        session: "b".into(),
        transcript: tsumugi_protocol::TranscriptRead {
            id: "b-conversation".into(),
            messages: vec![],
            ..Default::default()
        },
    };
    let sent = host.record([question.clone(), transcript]);
    assert_eq!(changes(to(A, sent).pop()), vec![question]);
}

#[test]
fn transcripts_follow_visible_conversations_even_with_the_details_panel_closed() {
    let mut host = two_windows("a", "b");
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            conversations: ["b".into(), "c".into()].into(),
            ..Default::default()
        })),
    );
    let transcript = |id: &str| DetailsChange::Transcript {
        session: id.into(),
        transcript: tsumugi_protocol::TranscriptRead {
            id: format!("{id}-conversation"),
            messages: vec![],
            ..Default::default()
        },
    };
    let sent = host.record([transcript("b"), transcript("c")]);
    assert_eq!(
        changes(to(A, sent.clone()).pop()),
        vec![transcript("b"), transcript("c")]
    );
    assert!(
        to(B, sent).is_empty(),
        "a console does not ask for a transcript"
    );
    assert!(host.work.details().sessions.contains_key("c"));
    host.handle(A, watch(None, None));
    assert!(!host.work.details().sessions.contains_key("c"));
}

#[test]
fn each_window_s_patches_follow_on_from_its_own_snapshot() {
    let mut host = two_windows("a", "b");
    let seqs = |events: Vec<Event>| -> Vec<Seq> {
        events
            .into_iter()
            .filter_map(|e| match e {
                Event::Patch(p) => Some(p.seq),
                Event::Snapshot(s) => Some(s.seq),
                _ => None,
            })
            .collect()
    };
    let a = seqs(to(A, host.record([links("a")])));
    let b = seqs(to(B, host.record([links("b")])));
    let late = WindowId(3);
    let snapshot = seqs(to(late, host.handle(late, hello(&[SPOKEN[0].0]))));
    assert_eq!((a, b), (vec![Seq(1)], vec![Seq(1)]));
    let next = seqs(to(
        late,
        host.record([TreeChange::Failing {
            error: Some("gone".into()),
        }]),
    ));
    assert_eq!(next, vec![snapshot[0].next()]);
}

#[test]
fn a_window_said_hello_late_is_sent_what_every_window_is_and_nothing_another_shows() {
    let mut host = two_windows("a", "b");
    host.record([links("a")]);
    host.record([TreeChange::Failing {
        error: Some("no daemon".into()),
    }]);
    let late = WindowId(3);
    let Some(Event::Snapshot(snapshot)) = to(late, host.handle(late, hello(&[SPOKEN[0].0]))).pop()
    else {
        panic!("a snapshot");
    };
    assert_eq!(snapshot.tree.failing.as_deref(), Some("no daemon"));
    assert!(snapshot.details.sessions.is_empty());
}

#[test]
fn the_sessions_listed_and_the_terminals_opened_reach_every_window() {
    let mut host = two_windows("a", "b");
    let sent = host.handle(
        B,
        Request::TerminalOpened {
            terminal: shell(7, "/w"),
        },
    );
    assert_eq!(tree_changes(to(A, sent.clone())).len(), 1);
    assert_eq!(tree_changes(to(B, sent)).len(), 1);
    let sent = host.record([
        TreeChange::Failing { error: None },
        TreeChange::Failing {
            error: Some("x".into()),
        },
    ]);
    assert_eq!(to(A, sent.clone()).len(), 1);
    assert_eq!(to(B, sent).len(), 1);
}

#[test]
fn what_was_composed_or_read_for_one_window_reaches_it_alone() {
    let mut host = two_windows("a", "a");
    let sent = host.handle(
        A,
        Request::Compose {
            asked: 1,
            agent: Agent::Claude,
            text: "fix".into(),
            images: Vec::new(),
        },
    );
    assert_eq!(to(A, sent.clone()).len(), 1);
    assert!(to(B, sent).is_empty());
    let dialog = tsumugi_protocol::ConsoleChange::Dialog {
        dialog: tsumugi_protocol::Dialog {
            session: "a".into(),
            open: true,
        },
    };
    let sent = host.record_for(B, [dialog]);
    assert_eq!(sent.map(|(to, _)| to), Some(B));
    assert!(host.record_for(WindowId(9), [links("a")]).is_none(), "gone");
}

#[test]
fn what_a_window_asks_carried_out_or_read_is_known_by_the_window_that_asked() {
    let mut host = two_windows("a", "b");
    let mut jobs = host.take_jobs().expect("taken once");
    let mut redraws = host.take_redraws().expect("taken once");
    let rename = Request::Rename {
        id: "b".into(),
        name: "fixer".into(),
        was: "fix".into(),
        agent: Agent::Claude,
    };
    host.handle(B, rename.clone());
    assert_eq!(jobs.try_recv().ok(), Some((B, rename)));
    host.handle(
        A,
        Request::Redrawn {
            session: "a".into(),
            agent: Agent::Claude,
        },
    );
    assert_eq!(redraws.try_recv().ok().map(|r| r.window), Some(A));
}

#[test]
fn a_neovim_on_a_file_no_window_shows_any_longer_is_asked_to_quit_and_nothing_else() {
    let mut host = two_windows("a", "b");
    let mut quits = host.take_quits().expect("taken once");
    let on_file = TerminalSession {
        program: TerminalProgram::Neovim,
        file: Some("/w/a.rs".into()),
        ..shell(7, "/w")
    };
    let on_nothing = TerminalSession {
        program: TerminalProgram::Neovim,
        ..shell(8, "/w")
    };
    for terminal in [on_file, on_nothing, shell(9, "/w")] {
        host.handle(A, Request::TerminalOpened { terminal });
    }
    let showing = |ids: &[u128]| {
        Request::Watch(Box::new(Sight {
            terminals: ids.iter().copied().collect(),
            ..Sight::default()
        }))
    };
    host.handle(A, showing(&[7, 8, 9]));
    host.handle(B, showing(&[7]));
    host.handle(A, showing(&[]));
    assert!(quits.try_recv().is_err(), "another window shows it");
    host.handle(B, showing(&[]));
    assert_eq!(quits.try_recv().ok(), Some(7));
    assert!(quits.try_recv().is_err());
    host.handle(A, showing(&[7]));
    host.leave(A);
    assert!(
        quits.try_recv().is_err(),
        "a window gone shows nothing it hid"
    );
}

#[test]
fn the_lister_counts_the_latest_typing_any_window_saw_and_forgets_a_window_gone() {
    let mut host = two_windows("a", "b");
    let inputs = host.inputs();
    host.handle(
        A,
        Request::Typed {
            inputs: BTreeMap::from([(7, 1_000), (8, 5_000)]),
        },
    );
    host.handle(
        B,
        Request::Typed {
            inputs: BTreeMap::from([(7, 3_000)]),
        },
    );
    assert_eq!(*inputs.borrow(), BTreeMap::from([(7, 3_000), (8, 5_000)]));
    host.leave(B);
    assert_eq!(*inputs.borrow(), BTreeMap::from([(7, 1_000), (8, 5_000)]));
}

#[test]
fn the_watchers_see_what_every_window_shows_until_it_goes() {
    let mut host = two_windows("a", "b");
    let seen = host.seen();
    let shown = || -> Vec<Option<String>> {
        seen.borrow()
            .iter()
            .map(|s| s.sight.session.clone())
            .collect()
    };
    assert_eq!(shown(), [Some("a".into()), Some("b".into())]);
    host.record([links("a"), links("b")]);
    host.leave(A);
    assert_eq!(shown(), [Some("b".into())]);
    assert_eq!(
        host.work().details().sessions.keys().collect::<Vec<_>>(),
        ["b"],
        "what A alone showed is no longer kept"
    );
}

#[test]
fn a_repository_read_reaches_the_windows_that_list_it_as_it_was_read() {
    let mut host = Host::default();
    for (window, spot) in [
        (A, Spot::Log),
        (B, Spot::Files(tsumugi_model::repository::Rev::WorkingCopy)),
    ] {
        host.handle(window, hello(&[SPOKEN[0].0]));
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                repositories: vec![RepositorySight {
                    worktree: "/w".into(),
                    spot,
                }],
                ..Default::default()
            })),
        );
    }
    let sent = host.record([log("/w")]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![log("/w")]);
    assert!(to(B, sent).is_empty(), "B lists the changes, not the log");
}

#[test]
fn a_listing_meant_for_some_windows_reaches_those_alone() {
    let mut host = two_windows("a", "b");
    host.handle(
        B,
        Request::Watch(Box::new(Sight {
            tree: tsumugi_protocol::TreeSight {
                every_worktree: true,
                ..Default::default()
            },
            ..Default::default()
        })),
    );
    let listing = TreeChange::Listed {
        listed: Box::default(),
    };
    let sent = host.record_to([listing], |s| s.tree.every_worktree);
    assert!(to(A, sent.clone()).is_empty());
    assert_eq!(tree_changes(to(B, sent)).len(), 1);
}

#[test]
fn a_window_that_lists_every_port_has_the_running_terminals_read_too() {
    let mut host = Host::default();
    host.handle(A, hello(&[SPOKEN[0].0]));
    let seen = host.seen();
    let ended = TerminalSession {
        exit: Some(1),
        ..shell(8, "/w")
    };
    for terminal in [shell(7, "/w"), ended] {
        host.handle(A, Request::TerminalOpened { terminal });
    }
    assert!(seen.borrow()[0].port_targets.is_empty());
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            details: true,
            all_ports: true,
            ..Default::default()
        })),
    );
    let read = |seen: &watch::Receiver<Vec<Seen>>| -> Vec<String> {
        let seen = seen.borrow();
        seen[0].port_targets.iter().map(|t| t.id.clone()).collect()
    };
    assert_eq!(read(&seen), [tsumugi_model::daemon::hex(7)]);
    host.handle(A, Request::TerminalClosed { id: 7 });
    assert!(read(&seen).is_empty());
}

#[test]
fn web_servers_go_to_a_window_on_a_session_and_every_port_to_one_that_lists_them_all() {
    let mut host = two_windows("a", "a");
    host.handle(
        B,
        Request::Watch(Box::new(Sight {
            session: Some("a".into()),
            details: true,
            all_ports: true,
            ..Default::default()
        })),
    );
    let listing = |numbers: &[u16]| DetailsChange::Ports {
        session: "a".into(),
        ports: numbers
            .iter()
            .map(|&port| tsumugi_model::Port {
                port,
                ..Default::default()
            })
            .collect(),
    };
    let (every, web) = (listing(&[3000, 5037]), listing(&[3000]));
    let mut sent = host.record_to([every.clone()], every_port);
    sent.extend(host.record_to([web.clone()], |s| !every_port(s)));
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![web]);
    assert_eq!(changes(to(B, sent).pop()), vec![every]);
}

#[test]
fn what_takes_a_while_is_queued_for_the_background_and_answers_nothing_at_once() {
    let mut host = Host::default();
    let mut jobs = host.take_jobs().expect("taken once");
    assert!(host.take_jobs().is_none());
    let stop = Request::Stop {
        session: Box::new(Session::default()),
    };
    let rename = Request::Rename {
        id: "0a".into(),
        name: "fixer".into(),
        was: "fix".into(),
        agent: Agent::Claude,
    };
    assert!(host.on(stop.clone()).is_empty());
    assert!(host.on(rename.clone()).is_empty());
    assert_eq!(jobs.try_recv().ok(), Some((LONE, stop)));
    assert_eq!(jobs.try_recv().ok(), Some((LONE, rename)));
}

#[test]
fn the_commands_read_reach_the_window_only_for_what_it_has_in_sight() {
    use tsumugi_protocol::{CommandsRead, CommandsSight};
    let mut host = Host::default();
    let sight = Sight {
        commands: Some(CommandsSight {
            agent: Agent::Claude,
            home: None,
            dir: "/w".into(),
        }),
        ..Default::default()
    };
    host.on(Request::Watch(Box::new(sight)));
    let read = |dir: &str| PromptChange::Commands {
        read: CommandsRead {
            agent: Agent::Claude,
            home: None,
            dir: dir.into(),
            commands: Vec::new(),
        },
    };
    assert!(host.read([read("/elsewhere")]).is_none());
    assert!(host.read([read("/w")]).is_some());
    let wanted = host.commands_wanted();
    assert!(host.on(Request::CommandsWanted).is_empty());
    assert!(wanted.has_changed().unwrap());
}

#[test]
fn the_host_tells_every_agent_s_program_and_usage_as_its_adapter_does() {
    let work = Work::configured(ConfigWork::default()).snapshot();
    for agent in Agent::ALL {
        let adapter = tsumugi_agents::adapter(agent);
        let facts = work.agents.of(agent).expect("every agent is told of");
        assert_eq!(facts.program, adapter.program());
        assert_eq!(facts.usage_url.as_deref(), adapter.usage_url());
        assert_eq!(facts.usage_limits, adapter.capabilities().usage_limits);
    }
}

fn hello(versions: &[u32]) -> Request {
    Request::Hello {
        versions: versions.iter().copied().map(Version).collect(),
    }
}

#[test]
fn the_host_answers_hello_by_the_versions_both_speak() {
    let work = Work(WorkSnapshot {
        seq: Seq(4),
        ..Default::default()
    });
    let cases = [
        (
            hello(&[SPOKEN[0].0]),
            vec![
                Event::Welcome { version: SPOKEN[0] },
                snapshot().seq(4).into(),
            ],
        ),
        (
            hello(&[u32::MAX]),
            vec![Event::Refused {
                versions: SPOKEN.to_vec(),
            }],
        ),
        (
            hello(&[]),
            vec![Event::Refused {
                versions: SPOKEN.to_vec(),
            }],
        ),
    ];
    for (request, want) in cases {
        let (_, events) = scenario(work.clone(), [request.clone()]);
        assert_eq!(events, want, "{request:?}");
    }
}

#[test]
fn a_session_subscriber_is_told_whether_each_turn_that_ended_waits_for_a_reply() {
    use tsumugi_model::State;
    use tsumugi_protocol::SessionState;

    let mut host = two_windows("a", "b");
    host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    let sessions: Vec<Session> = [
        ("asks", State::Done),
        ("reports", State::Done),
        ("busy", State::Working),
    ]
    .into_iter()
    .map(|(id, state)| session(id).state(state).into())
    .collect();
    let sent = host.record([
        TreeChange::Listed {
            listed: Box::new(listed().sessions(sessions.clone()).build()),
        },
        TreeChange::Waits {
            waits: [("asks".into(), 5), ("reports".into(), 6)].into(),
            replies: Some(["asks".to_owned()].into()),
        },
    ]);
    let Some(Event::SessionStates {
        sessions: Some(told),
    }) = to(LONE, sent).pop()
    else {
        panic!("the subscriber was told no states");
    };
    let reply = |id: &str| {
        told.iter()
            .find(|s: &&SessionState| s.id == id)
            .unwrap()
            .reply
    };
    assert_eq!(reply("asks"), Some(true));
    assert_eq!(reply("reports"), Some(false));
    assert_eq!(reply("busy"), None);
}

#[test]
fn a_session_subscriber_is_told_which_bot_a_home_chat_is_of() {
    use tsumugi_protocol::{HomeChatAddress, SessionState};

    let mut host = two_windows("a", "b");
    host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    let mut chat: Session = session("chat").into();
    chat.home_chat = Some("b1".into());
    let mut side: Session = session("side").into();
    side.started_as = Some("b1".into());
    let project = tsumugi_model::testing::project("p1", "P")
        .bot("b1", "Lead", "/bots/b1")
        .build();
    let sent = host.record([
        TreeChange::Projects {
            projects: vec![project],
        },
        TreeChange::Listed {
            listed: Box::new(
                listed()
                    .sessions([chat, side, session("other").into()])
                    .build(),
            ),
        },
    ]);
    let Some(Event::SessionStates {
        sessions: Some(told),
    }) = to(LONE, sent).pop()
    else {
        panic!("the subscriber was told no states");
    };
    let address = |id: &str| {
        told.iter()
            .find(|s: &&SessionState| s.id == id)
            .unwrap()
            .home_chat
            .clone()
    };
    assert_eq!(
        address("chat"),
        Some(HomeChatAddress {
            project: "p1".into(),
            bot: "b1".into()
        })
    );
    assert_eq!(address("other"), None);
    assert_eq!(address("side"), None);
    assert_eq!(
        told.iter()
            .find(|s| s.id == "side")
            .unwrap()
            .started_as
            .as_deref(),
        Some("b1")
    );
}

#[test]
fn a_session_subscriber_sees_only_changes_to_the_states_that_can_notify() {
    use tsumugi_model::{State, Wait};
    use tsumugi_protocol::SessionState;

    let mut host = two_windows("a", "b");
    let initial = host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    assert_eq!(
        to(LONE, initial),
        [
            Event::Welcome {
                version: *SPOKEN.last().unwrap()
            },
            Event::SessionStates { sessions: None },
            Event::PullRequestCommentStates { pulls: Vec::new() },
        ]
    );

    let state = State::Waiting(Wait::Permission);
    let session: Session = session("a").state(state.clone()).into();
    let waits = TreeChange::Waits {
        waits: [("a".into(), 5)].into(),
        replies: None,
    };
    let sent = host.record([
        TreeChange::Listed {
            listed: Box::new(listed().session(session.clone()).build()),
        },
        waits.clone(),
    ]);
    assert_eq!(
        to(LONE, sent),
        [Event::SessionStates {
            sessions: Some(vec![SessionState {
                auto_nudge_notice: None,
                id: session.id.clone(),
                name: session.name.clone(),
                state,
                rest: None,
                wait: Some(5),
                reply: None,
                parent: None,
                requester: None,
                question: None,
                question_agent: None,
                consulting_for: None,
                home_chat: None,
                started_as: None,
            }]),
        }]
    );

    let sent = host.record([
        TreeChange::Listed {
            listed: Box::new(listed().session(session).kept("/other").build()),
        },
        waits,
    ]);
    assert!(to(LONE, sent.clone()).is_empty());
    assert!(!to(B, sent).is_empty());
    host.leave(LONE);
    assert!(
        to(
            LONE,
            host.record([TreeChange::Waits {
                waits: Default::default(),
                replies: None,
            }])
        )
        .is_empty()
    );
}

#[test]
fn a_session_subscriber_is_told_which_listed_session_opened_each_session() {
    use tsumugi_model::SessionId;
    let (lead, orphan) = (SessionId::new(), SessionId::new());
    let mut host = Host::default();
    host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    let sent = host.record([TreeChange::Listed {
        listed: Box::new(
            listed()
                .sessions([
                    session("lead").delegation(lead),
                    session("worker").parent(lead),
                    session("stray").parent(orphan),
                ])
                .build(),
        ),
    }]);
    let Some(Event::SessionStates {
        sessions: Some(states),
    }) = to(LONE, sent).into_iter().next()
    else {
        panic!("the subscriber is sent the states");
    };
    let parents: Vec<_> = states
        .iter()
        .map(|state| (state.id.as_str(), state.parent.as_deref()))
        .collect();
    assert_eq!(
        parents,
        [("lead", None), ("stray", None), ("worker", Some("lead"))]
    );
}

#[test]
fn a_waiting_question_is_sent_only_to_subscribers_that_speak_question_states() {
    use tsumugi_model::Wait;
    use tsumugi_protocol::{ChoiceQuestion, QUESTION_DETAILS, QUESTION_STATES, QuestionRead};

    let mut host = Host::default();
    let hello = |version| Request::HelloSessionStates {
        versions: vec![version],
    };
    let listing = |state| TreeChange::Listed {
        listed: Box::new(
            listed()
                .session(session("a").agent(Agent::Claude).state(state))
                .build(),
        ),
    };
    let waiting = State::Waiting(Wait::Input);
    host.record([
        Change::from(listing(waiting)),
        TreeChange::Waits {
            waits: [("a".into(), 5)].into(),
            replies: None,
        }
        .into(),
    ]);
    host.handle(A, hello(QUESTION_STATES));
    host.handle(B, hello(QUESTION_DETAILS));

    let received = |window, sent| {
        to(window, sent).into_iter().find_map(|event| match event {
            Event::SessionStates { sessions } => Some(sessions.unwrap().pop().unwrap()),
            _ => None,
        })
    };
    let question = |wait, text: &str| QuestionRead {
        wait,
        questions: vec![ChoiceQuestion {
            header: String::new(),
            text: text.into(),
            options: vec![],
            multiple: false,
            allows_own: true,
        }],
        secrets: Vec::new(),
    };
    let read = |question| DetailsChange::Question {
        session: "a".into(),
        question: Some(question),
    };

    let first = question(5, "Which way?");
    let sent = host.record([read(first.clone())]);
    let state = received(A, sent.clone()).unwrap();
    assert_eq!(state.question, Some(first.clone()));
    assert_eq!(state.question_agent, Some(Agent::Claude));
    assert!(received(B, sent).is_none());
    let late = WindowId(11);
    assert_eq!(
        received(late, host.handle(late, hello(QUESTION_STATES)))
            .unwrap()
            .question,
        Some(first)
    );
    let old = WindowId(12);
    let state = received(old, host.handle(old, hello(QUESTION_DETAILS))).unwrap();
    assert_eq!((state.question, state.question_agent), (None, None));

    let next = question(6, "Which file?");
    let sent = host.record([read(next.clone())]);
    assert_eq!(received(A, sent.clone()).unwrap().question, Some(next));
    assert!(received(B, sent).is_none());
    assert!(host.record([read(question(6, "Which file?"))]).is_empty());

    let sent = host.record([listing(State::Working)]);
    let state = received(A, sent.clone()).unwrap();
    assert_eq!((state.question, state.question_agent), (None, None));
    assert_eq!(received(B, sent).unwrap().state, State::Working);
    assert!(host.record([read(question(6, "Which file?"))]).is_empty());
}

#[test]
fn a_background_question_read_is_for_the_wait_it_started_in() {
    use tsumugi_model::Wait;
    use tsumugi_protocol::{QUESTION_STATES, QuestionRead};

    let mut host = Host::default();
    let listing = |state| TreeChange::Listed {
        listed: Box::new(
            listed()
                .session(session("a").agent(Agent::Claude).state(state))
                .build(),
        ),
    };
    let waits = |wait| TreeChange::Waits {
        waits: [("a".into(), wait)].into(),
        replies: None,
    };
    host.record([
        Change::from(listing(State::Waiting(Wait::Input))),
        waits(5).into(),
    ]);
    assert!(host.pending_session_questions().is_empty());
    host.handle(
        A,
        Request::HelloSessionStates {
            versions: vec![QUESTION_STATES],
        },
    );
    let first = host.pending_session_questions().pop().unwrap();
    assert_eq!(first.session.id, "a");
    host.record([waits(6)]);
    let next = host.pending_session_questions().pop().unwrap();
    assert_eq!(next.wait, 6);
    assert!(
        host.record_session_question(&first, || panic!("wait changed"))
            .is_empty()
    );
    let question = QuestionRead {
        wait: 6,
        questions: vec![],
        secrets: Vec::new(),
    };
    let sent = host.record_session_question(&next, || Some(Some(question.clone())));
    let Event::SessionStates {
        sessions: Some(states),
    } = to(A, sent).pop().unwrap()
    else {
        panic!("the background read is sent on the session-state stream");
    };
    assert_eq!(states[0].question.as_ref(), Some(&question));
    assert!(host.pending_session_questions().is_empty());
    host.record([listing(State::Working)]);
    assert!(host.pending_session_questions().is_empty());
}

#[test]
fn a_session_subscriber_is_told_a_requested_leader_sits_under_the_session_holding_its_reports() {
    use tsumugi_model::SessionId;
    let (home, opener) = (SessionId::new(), SessionId::new());
    let mut host = Host::default();
    host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    let sent = host.record([TreeChange::Listed {
        listed: Box::new(
            listed()
                .sessions([
                    session("home").delegation(home),
                    session("opener").delegation(opener),
                    session("leader")
                        .parent(opener)
                        .requested_by("home", Some(home)),
                    session("gone").requested_by("ended", Some(SessionId::new())),
                ])
                .build(),
        ),
    }]);
    let Some(Event::SessionStates {
        sessions: Some(states),
    }) = to(LONE, sent).into_iter().next()
    else {
        panic!("the subscriber is sent the states");
    };
    let parents: Vec<_> = states
        .iter()
        .map(|state| (state.id.as_str(), state.parent.as_deref()))
        .collect();
    assert_eq!(
        parents,
        [
            ("gone", None),
            ("home", None),
            ("leader", Some("home")),
            ("opener", None)
        ]
    );
}

#[test]
fn a_session_subscriber_is_told_who_requested_the_task_a_leader_leads() {
    use tsumugi_model::{Requester, SessionId};
    let record = SessionId::new();
    let requester = Requester {
        session: SessionId::new(),
        bot: Some("b1".into()),
        name: "Reviewer".into(),
        holder: Some(SessionId::new()),
    };
    let mut host = Host::default();
    host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    let lead = session("lead")
        .delegation(record)
        .requester(requester.clone());
    let sent = host.record([TreeChange::Listed {
        listed: Box::new(listed().sessions([session("other"), lead]).build()),
    }]);
    let Some(Event::SessionStates {
        sessions: Some(states),
    }) = to(LONE, sent).into_iter().next()
    else {
        panic!("the subscriber is sent the states");
    };
    let found: Vec<_> = states
        .iter()
        .map(|state| (state.id.as_str(), state.requester.clone()))
        .collect();
    assert_eq!(found, [("lead", Some(requester)), ("other", None)]);
}

#[test]
fn a_client_of_the_version_before_requesters_is_agreed_with_and_reads_the_states_as_before() {
    use tsumugi_protocol::HOME_CHAT_RESET;
    let mut host = Host::default();
    let sent = host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN
                .iter()
                .copied()
                .filter(|v| *v <= HOME_CHAT_RESET)
                .collect(),
        },
    );
    assert_eq!(
        to(LONE, sent)[0],
        Event::Welcome {
            version: HOME_CHAT_RESET
        }
    );
    let mut state = tsumugi_protocol::SessionState {
        auto_nudge_notice: None,
        id: "a".into(),
        name: "A".into(),
        state: State::Idle,
        rest: None,
        wait: None,
        reply: None,
        parent: None,
        requester: None,
        question: None,
        question_agent: None,
        consulting_for: None,
        home_chat: None,
        started_as: None,
    };
    // Without a requester the states are written exactly as before, and with
    // one the only addition is a field an older client does not read.
    let before = serde_json::to_value(&state).unwrap();
    assert!(before.get("requester").is_none());
    state.requester = Some(tsumugi_model::Requester {
        session: tsumugi_model::SessionId::new(),
        bot: None,
        name: "Asker".into(),
        holder: None,
    });
    let mut after = serde_json::to_value(&state).unwrap();
    assert!(after.as_object_mut().unwrap().remove("requester").is_some());
    assert_eq!(after, before);
}

#[test]
fn states_without_an_opener_read_and_are_written_as_before() {
    let old = r#"{"id":"a","name":"A","state":"Idle","rest":null,"wait":null}"#;
    let read: tsumugi_protocol::SessionState = serde_json::from_str(old).unwrap();
    assert_eq!(read.parent, None);
    assert_eq!(serde_json::to_string(&read).unwrap(), old);
}

#[test]
fn a_session_subscriber_s_ping_returns_only_a_pong() {
    let mut host = Host::default();
    assert!(host.handle(LONE, Request::Ping).is_empty());
    host.handle(
        LONE,
        Request::HelloSessionStates {
            versions: SPOKEN.to_vec(),
        },
    );
    assert_eq!(host.handle(LONE, Request::Ping), [(LONE, Event::Pong)]);
}

#[test]
fn a_window_that_lost_track_is_sent_the_whole_work() {
    let (work, events) = scenario(
        Work(WorkSnapshot {
            seq: Seq(9),
            ..Default::default()
        }),
        [Request::Snapshot],
    );
    assert_eq!(events, vec![snapshot().seq(9).into()]);
    assert_eq!(
        work,
        Work(WorkSnapshot {
            seq: Seq(9),
            ..Default::default()
        })
    );
}

fn watch(session: Option<&str>, worktree: Option<&str>) -> Request {
    Request::Watch(Box::new(Sight {
        session: session.map(Into::into),
        repositories: worktree
            .map(|w| RepositorySight {
                worktree: w.into(),
                spot: Spot::Log,
            })
            .into_iter()
            .collect(),
        ..Default::default()
    }))
}

fn links(session: &str) -> DetailsChange {
    DetailsChange::Links {
        session: session.into(),
        links: Links::default(),
    }
}

fn log(worktree: &str) -> DetailsChange {
    DetailsChange::Repository {
        worktree: worktree.into(),
        read: RepositoryRead {
            spot: Spot::Log,
            listing: Ok(Listing::Log(Vec::new())),
            revision: None,
        },
    }
}

fn changes(event: Option<Event>) -> Vec<DetailsChange> {
    match event {
        Some(Event::Patch(patch)) => patch
            .changes
            .into_iter()
            .filter_map(|c| match c {
                Change::Details(c) => Some(c),
                Change::Tree(_)
                | Change::Past(_)
                | Change::Pick(_)
                | Change::Place(_)
                | Change::Prompt(_)
                | Change::Config(_)
                | Change::Console(_)
                | Change::ProfileModels(_)
                | Change::PullRequestInbox(_) => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
fn what_the_host_reads_reaches_the_window_once_and_only_while_shown() {
    let mut host = Host::default();
    host.on(watch(Some("a"), Some("/w")));
    // (read, what the window is sent)
    let cases = [
        (vec![links("a")], vec![links("a")]),
        (vec![links("a")], vec![]),
        (vec![links("b"), log("/v")], vec![]),
        (vec![log("/w"), log("/w")], vec![log("/w")]),
    ];
    for (read, want) in cases {
        assert_eq!(changes(host.read(read.clone())), want, "{read:?}");
    }
    assert_eq!(host.work().snapshot().seq, Seq(2));
}

fn listing(dir: Option<&str>) -> Request {
    Request::Watch(Box::new(Sight {
        past: Some(PastSight {
            dir: dir.map(Into::into),
        }),
        ..Default::default()
    }))
}

fn pasts(dir: Option<&str>, ids: &[&str]) -> PastChange {
    PastChange::Listed {
        sight: PastSight {
            dir: dir.map(Into::into),
        },
        conversations: ids
            .iter()
            .map(|id| Past {
                agent: Agent::Claude,
                id: id.to_string(),
                cwd: "/r".into(),
                title: id.to_string(),
                at_ms: 0,
                ..Default::default()
            })
            .collect(),
    }
}

fn past_changes(events: impl IntoIterator<Item = Event>) -> Vec<PastChange> {
    events
        .into_iter()
        .flat_map(|e| match e {
            Event::Patch(patch) => patch.changes,
            _ => Vec::new(),
        })
        .filter_map(|c| match c {
            Change::Past(c) => Some(c),
            _ => None,
        })
        .collect()
}

#[test]
fn the_conversations_listed_reach_the_window_only_for_the_list_it_shows() {
    let mut host = Host::default();
    host.on(listing(Some("/r")));
    // (listed, what the window is sent)
    let cases = [
        (pasts(Some("/r"), &["a"]), vec![pasts(Some("/r"), &["a"])]),
        (pasts(Some("/r"), &["a"]), vec![]),
        (pasts(None, &["a", "b"]), vec![]),
        (pasts(Some("/q"), &["c"]), vec![]),
    ];
    for (read, want) in cases {
        assert_eq!(past_changes(host.read([read.clone()])), want, "{read:?}");
    }
}

#[test]
fn closing_or_changing_the_list_drops_the_conversations_listed() {
    let mut host = Host::default();
    host.on(listing(Some("/r")));
    host.read([pasts(Some("/r"), &["a"])]);
    assert_eq!(past_changes(host.on(listing(None))), vec![PastChange::Left]);
    host.read([pasts(None, &["a", "b"])]);
    assert_eq!(
        past_changes(host.on(watch(None, None))),
        vec![PastChange::Left]
    );
    assert_eq!(host.work().snapshot().past, PastWork::default());
    assert!(host.on(watch(None, None)).is_empty());
}

#[test]
fn moving_away_drops_what_was_read_for_what_is_no_longer_shown() {
    let mut host = Host::default();
    host.on(watch(Some("a"), Some("/w")));
    host.read([links("a"), log("/w")]);
    let events = host.on(watch(Some("a"), Some("/v")));
    assert_eq!(
        changes(events.into_iter().next()),
        vec![DetailsChange::RepositoryLeft {
            worktree: "/w".into(),
            spot: Spot::Log,
        }]
    );
    let events = host.on(watch(None, None));
    assert_eq!(
        changes(events.into_iter().next()),
        vec![DetailsChange::SessionLeft {
            session: "a".into()
        }]
    );
    assert_eq!(host.work().details(), &DetailsWork::default());
    assert!(host.on(watch(None, None)).is_empty());
}

#[test]
fn a_list_of_every_port_keeps_nothing_else_of_a_session_no_window_shows() {
    let mut host = Host::default();
    let every_port = |session: Option<&str>| {
        Request::Watch(Box::new(Sight {
            session: session.map(Into::into),
            details: true,
            all_ports: true,
            ..Default::default()
        }))
    };
    let ports = || DetailsChange::Ports {
        session: "a".into(),
        ports: Vec::new(),
    };
    host.on(every_port(Some("a")));
    host.read([links("a"), ports()]);
    let events = host.on(every_port(None));
    assert_eq!(
        changes(events.into_iter().next()),
        vec![
            DetailsChange::SessionLeft {
                session: "a".into()
            },
            ports(),
        ]
    );
    let read = &host.work().details().sessions["a"];
    assert_eq!((&read.links, read.ports.is_some()), (&None, true));
    assert!(host.on(every_port(None)).is_empty());
}

#[test]
fn the_watchers_are_told_what_the_window_shows_and_when_to_read_again() {
    let mut host = Host::default();
    let seen = host.seen();
    let again = host.again();
    host.on(watch(Some("a"), None));
    assert_eq!(seen.borrow()[0].sight.session.as_deref(), Some("a"));
    assert!(!again.has_changed().unwrap());
    assert!(host.on(Request::ReadAgain).is_empty());
    assert!(again.has_changed().unwrap());
}

fn tree_changes(events: Vec<Event>) -> Vec<TreeChange> {
    events
        .into_iter()
        .flat_map(|e| match e {
            Event::Patch(patch) => patch.changes,
            _ => Vec::new(),
        })
        .filter_map(|c| match c {
            Change::Tree(c) => Some(c),
            Change::Details(_)
            | Change::Past(_)
            | Change::Pick(_)
            | Change::Place(_)
            | Change::Prompt(_)
            | Change::Config(_)
            | Change::Console(_)
            | Change::ProfileModels(_)
            | Change::PullRequestInbox(_) => None,
        })
        .collect()
}

fn sees(marked: &[&str], listed: &[&str]) -> Request {
    Request::Watch(Box::new(Sight {
        tree: tsumugi_protocol::TreeSight {
            marked: marked.iter().map(Into::into).collect(),
            listed: listed.iter().map(Into::into).collect(),
            ..Default::default()
        },
        ..Default::default()
    }))
}

fn entries(dir: &str) -> TreeChange {
    TreeChange::Entries {
        dir: dir.into(),
        entries: Vec::new(),
    }
}

fn marks(worktree: &str) -> TreeChange {
    TreeChange::Marks {
        worktree: worktree.into(),
        marks: Default::default(),
    }
}

#[test]
fn the_sessions_and_github_reach_the_window_whatever_it_shows_and_the_files_only_while_listed() {
    let mut host = Host::default();
    host.on(sees(&["/w"], &["/w"]));
    let failing = TreeChange::Failing {
        error: Some("no daemon".into()),
    };
    let github = TreeChange::GitHub {
        repository: "/v".into(),
        github: Some(Box::new(tsumugi_model::github::Repository::new("o/v"))),
    };
    // (read, what the window is sent)
    let cases = [
        (vec![failing.clone()], vec![failing]),
        (vec![github.clone()], vec![github]),
        (
            vec![entries("/w"), marks("/w")],
            vec![entries("/w"), marks("/w")],
        ),
        (vec![entries("/v"), marks("/v")], vec![]),
    ];
    for (read, want) in cases {
        let got = tree_changes(host.read(read.clone()).into_iter().collect());
        assert_eq!(got, want, "{read:?}");
    }
    let left = tree_changes(host.on(sees(&[], &[])));
    assert_eq!(
        left,
        [
            TreeChange::MarksLeft {
                worktree: "/w".into()
            },
            TreeChange::EntriesLeft { dir: "/w".into() },
        ]
    );
    assert!(host.work().tree().entries.is_empty());
}

#[test]
fn a_terminal_the_window_opens_or_closes_is_placed_at_once() {
    let mut host = Host::default();
    host.read([TreeChange::Listed {
        listed: Box::new(
            listed()
                .session(session("a").cwd("/w"))
                .outside_git()
                .build(),
        ),
    }]);
    let opened = host.on(Request::TerminalOpened {
        terminal: shell(7, "/w"),
    });
    assert_eq!(tree_changes(opened).len(), 1);
    let ids = |host: &Host| {
        host.work()
            .tree()
            .tree()
            .worktrees()
            .flat_map(|w| w.terminals.iter().map(|t| t.id))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&host), [7]);
    assert_eq!(host.work().tree().terminals().len(), 1);
    let again = host.on(Request::TerminalOpened {
        terminal: shell(7, "/w"),
    });
    assert!(
        again.is_empty(),
        "a terminal listed already changes nothing"
    );
    host.on(Request::TerminalClosed { id: 7 });
    assert!(ids(&host).is_empty());
    assert!(host.work().tree().terminals().is_empty());
}

/// What `window` was last told is listed: the terminals, and those placed in
/// its tree.
fn terminals_told(window: WindowId, sent: Vec<Sent>) -> (Vec<u128>, Vec<u128>) {
    let listed = tree_changes(to(window, sent))
        .into_iter()
        .find_map(|change| match change {
            TreeChange::Listed { listed } => Some(listed),
            _ => None,
        })
        .expect("listed anew");
    let placed = listed
        .tree
        .worktrees()
        .flat_map(|w| w.terminals.iter().map(|t| t.id))
        .collect();
    (listed.terminals.iter().map(|t| t.id).collect(), placed)
}

/// A reading that found the session `name` and `terminals` in `/w`.
fn found(name: &str, terminals: &[u128]) -> tsumugi_protocol::Listed {
    listed()
        .session(session(name).cwd("/w"))
        .terminals(terminals.iter().map(|id| shell(*id, "/w")))
        .outside_git()
        .build()
}

#[test]
fn what_opened_or_closed_while_the_list_was_read_wins_over_it() {
    let mut host = two_windows("a", "b");
    host.record_listed(found("a", &[1]), |_| true);
    host.begin_reading();
    host.terminal_opened(shell(7, "/w"));
    host.terminal_closed(1);
    // For the windows that list what runs, then for those that list it all.
    for name in ["b", "c"] {
        let sent = host.record_listed(found(name, &[1]), |_| true);
        assert_eq!(terminals_told(A, sent.clone()), (vec![7], vec![7]));
        assert_eq!(terminals_told(B, sent), (vec![7], vec![7]));
        let listed: Vec<_> = host
            .work()
            .tree()
            .terminals()
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(listed, [7]);
    }
    // One opened between the two counts for the second.
    host.terminal_opened(shell(8, "/w"));
    let sent = host.record_listed(found("d", &[1]), |_| true);
    assert_eq!(terminals_told(A, sent), (vec![7, 8], vec![7, 8]));
    host.end_reading();
}

#[test]
fn a_terminal_closed_while_the_list_was_read_stays_closed_though_told_again_it_opened() {
    let mut host = two_windows("a", "b");
    host.begin_reading();
    host.terminal_opened(shell(7, "/w"));
    host.terminal_closed(7);
    host.handle(
        A,
        Request::TerminalOpened {
            terminal: shell(7, "/w"),
        },
    );
    host.record_listed(found("a", &[7]), |_| true);
    assert!(host.work().tree().terminals().is_empty());
}

#[test]
fn a_reading_begun_after_a_terminal_opened_or_closed_is_taken_as_it_is() {
    let mut host = two_windows("a", "b");
    host.begin_reading();
    host.terminal_opened(shell(7, "/w"));
    host.terminal_closed(1);
    host.record_listed(found("a", &[]), |_| true);
    host.end_reading();
    assert!(host.since.is_none());
    host.terminal_opened(shell(8, "/w"));
    assert!(host.since.is_none(), "nothing is kept between readings");
    host.begin_reading();
    host.record_listed(found("b", &[1]), |_| true);
    let listed: Vec<_> = host
        .work()
        .tree()
        .terminals()
        .iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(listed, [1]);
}

#[test]
fn the_lister_is_told_when_to_list_again_and_what_was_typed() {
    let mut host = Host::default();
    let relist = host.relist();
    let inputs = host.inputs();
    assert!(host.on(Request::Relist).is_empty());
    assert!(relist.has_changed().unwrap());
    let typed = BTreeMap::from([(7, 1_000)]);
    assert!(
        host.on(Request::Typed {
            inputs: typed.clone()
        })
        .is_empty()
    );
    assert!(inputs.has_changed().unwrap());
    assert_eq!(*inputs.borrow(), typed);
}

#[test]
fn the_watchers_read_the_session_shown_as_the_host_lists_it() {
    let mut host = Host::default();
    let seen = host.seen();
    let listing = |session_id: &str| TreeChange::Listed {
        listed: Box::new(
            listed()
                .session(session("a").session_id(session_id))
                .build(),
        ),
    };
    host.on(watch(Some("a"), None));
    assert_eq!(seen.borrow()[0].session, None, "not listed yet");
    host.read([listing("first")]);
    let conversation = || {
        seen.borrow()[0]
            .session
            .as_ref()
            .map(|s| s.session_id.clone())
    };
    assert_eq!(conversation().as_deref(), Some("first"));
    host.read([listing("resumed")]);
    assert_eq!(conversation().as_deref(), Some("resumed"));
    host.on(watch(None, None));
    assert_eq!(seen.borrow()[0].session, None);
}

fn picking(listed: &[&str]) -> Request {
    Request::Watch(Box::new(Sight {
        pick: Some(PickSight {
            listed: listed.iter().map(Into::into).collect(),
            ..PickSight::default()
        }),
        ..Default::default()
    }))
}

fn offers(recent: &str) -> PickChange {
    PickChange::Offers {
        offers: Offers {
            recent: vec![recent.into()],
            ..Default::default()
        },
    }
}

fn patched(events: impl IntoIterator<Item = Event>) -> Vec<Change> {
    events
        .into_iter()
        .flat_map(|e| match e {
            Event::Patch(patch) => patch.changes,
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn the_picker_s_offers_reach_the_window_while_it_is_open_and_leave_as_it_closes() {
    let mut host = Host::default();
    assert!(patched(host.read([offers("/a")])).is_empty());
    host.on(picking(&[]));
    assert_eq!(
        patched(host.read([offers("/a")])),
        vec![Change::Pick(offers("/a"))]
    );
    assert_eq!(
        patched(host.on(watch(None, None))),
        vec![Change::Pick(PickChange::Left)]
    );
    assert_eq!(host.work().snapshot().pick.offers, None);
}

#[test]
fn what_github_listed_for_the_picker_reaches_the_window_while_it_is_open_and_leaves_as_it_closes() {
    let mut host = Host::default();
    let owned = PickChange::Owned {
        owner: "o".into(),
        repositories: vec!["r".into()],
    };
    let accounts = PickChange::Accounts {
        owners: vec!["me".into()],
    };
    host.on(picking(&[]));
    assert_eq!(
        patched(host.read([owned.clone(), accounts.clone()])),
        vec![Change::Pick(owned), Change::Pick(accounts)]
    );
    assert_eq!(
        patched(host.on(watch(None, None))),
        vec![Change::Pick(PickChange::Left)]
    );
    assert_eq!(host.work().snapshot().pick, Default::default());
}

#[test]
fn a_worktrees_files_reach_only_the_pickers_searching_it_and_leave_as_it_closes() {
    let searching = |worktree: &str| {
        Request::Watch(Box::new(Sight {
            pick: Some(PickSight {
                files: [worktree.into()].into(),
                ..PickSight::default()
            }),
            ..Default::default()
        }))
    };
    let files = |worktree: &str| PickChange::Files {
        worktree: worktree.into(),
        files: vec!["a.rs".into()],
    };
    let mut host = Host::default();
    host.on(searching("/w"));
    assert_eq!(
        patched(host.read([files("/other"), files("/w")])),
        vec![Change::Pick(files("/w"))]
    );
    assert_eq!(
        patched(host.on(watch(None, None))),
        vec![Change::Pick(PickChange::Left)]
    );
}

#[test]
fn the_conversations_found_reach_only_the_pickers_still_searching_for_those_words() {
    let searching = |words: &str| {
        Request::Watch(Box::new(Sight {
            pick: Some(PickSight {
                conversations: Some(words.into()),
                ..PickSight::default()
            }),
            ..Default::default()
        }))
    };
    let found = |words: &str| PickChange::Conversations {
        words: words.into(),
        found: Vec::new(),
    };
    let mut host = Host::default();
    host.on(searching("login"));
    assert_eq!(
        patched(host.read([found("logi"), found("login")])),
        vec![Change::Pick(found("login"))]
    );
}

#[test]
fn a_history_asked_for_is_read_and_reaches_the_window_whatever_it_shows() {
    let mut host = Host::default();
    let mut asked = host.take_histories().expect("taken once");
    let ask = Request::History {
        asked: 1,
        agent: Agent::Claude,
        home: None,
        project: "/w".into(),
    };
    assert!(host.on(ask).is_empty());
    assert_eq!(
        asked.try_recv().ok().map(|a| (a.window, a.asked)),
        Some((LONE, 1))
    );
    let read = PromptChange::History {
        read: tsumugi_protocol::HistoryRead {
            asked: 1,
            project: "/w".into(),
            sent: vec!["fix".into()],
        },
    };
    assert_eq!(
        patched(host.record_for(LONE, [read.clone()]).map(|(_, e)| e)),
        vec![Change::Prompt(read)]
    );
}

#[test]
fn the_worktree_in_the_middle_is_read_while_it_is_there_and_left_as_it_goes() {
    let mut host = Host::default();
    let read = |worktree: &str| PlaceChange::Read {
        read: tsumugi_protocol::PlaceRead {
            worktree: tsumugi_protocol::HostPath::local(worktree),
            files: vec!["a.rs".into()],
        },
    };
    let middle = |worktree: Option<&str>| {
        Request::Watch(Box::new(Sight {
            place: worktree.map(tsumugi_protocol::HostPath::local),
            ..Default::default()
        }))
    };
    assert!(patched(host.read([read("/w")])).is_empty());
    host.on(middle(Some("/w")));
    assert!(patched(host.read([read("/v")])).is_empty(), "not shown");
    assert_eq!(
        patched(host.read([read("/w")])),
        vec![Change::Place(read("/w"))]
    );
    assert!(patched(host.on(middle(Some("/w")))).is_empty());
    assert_eq!(
        patched(host.on(middle(Some("/v")))),
        vec![Change::Place(PlaceChange::Left)]
    );
    assert_eq!(host.work().snapshot().place.read, None);
}

#[test]
fn the_directories_the_picker_lists_are_listed_beside_the_tree_s() {
    let mut host = Host::default();
    host.on(picking(&["/home"]));
    // (read, what the window is sent)
    let cases = [
        (entries("/home"), vec![entries("/home")]),
        (entries("/w"), vec![]),
    ];
    for (read, want) in cases {
        let sent = host.read([read.clone()]).into_iter().collect();
        assert_eq!(tree_changes(sent), want, "{read:?}");
    }
    assert_eq!(
        tree_changes(host.on(watch(None, None))),
        vec![TreeChange::EntriesLeft {
            dir: "/home".into()
        }]
    );
}

#[test]
fn the_configuration_read_reaches_every_window_once_whatever_it_shows() {
    use tsumugi_protocol::{ConfigChange, ConfigFile, FileText};
    let read = |text: &str| ConfigChange::Settings {
        file: ConfigFile {
            path: "/c/settings.toml".into(),
            text: FileText::Read { text: text.into() },
        },
    };
    let configured = Work::configured(ConfigWork {
        settings: Some(match read("zoom = 1.25\n") {
            ConfigChange::Settings { file } => file,
            ConfigChange::Keys { .. } | ConfigChange::Configured { .. } => unreachable!(),
        }),
        keys: None,
        configured: None,
    });
    let mut host = Host::new(configured.clone());
    assert_eq!(
        host.on(hello(&[SPOKEN[0].0])).last(),
        Some(&Event::Snapshot(Box::new(configured.snapshot())))
    );
    assert!(patched(host.read([read("zoom = 1.25\n")])).is_empty());
    assert_eq!(
        patched(host.read([read("zoom = 1.5\n")])),
        vec![Change::Config(read("zoom = 1.5\n"))]
    );
}

#[tokio::test]
async fn a_browser_command_skips_a_phone_that_connected_before_the_window() {
    let mut host = Host::default();
    host.handle(A, hello(&[109]));
    host.handle(A, Request::Watch(Box::default()));
    host.handle(B, hello(&[109]));
    host.handle(
        B,
        Request::Watch(Box::new(Sight {
            carries: true,
            ..Default::default()
        })),
    );
    let relay = host.browser();
    relay
        .call(
            host.command_window(),
            |window, event| {
                assert_eq!(window, B);
                let Event::Browser(call) = event else {
                    panic!()
                };
                assert!(relay.answered(
                    call.call,
                    tsumugi_protocol::BrowserResult::Done {
                        value: serde_json::Value::Null,
                    }
                ));
            },
            "/work".into(),
            tsumugi_protocol::BrowserCommand::TabList,
            std::time::Duration::ZERO,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_browser_command_with_only_a_phone_fails_without_sending() {
    let mut host = Host::default();
    host.handle(A, hello(&[109]));
    host.handle(A, Request::Watch(Box::default()));
    let failed = host
        .browser()
        .call(
            host.command_window(),
            |_, _| panic!("sent to phone"),
            "/work".into(),
            tsumugi_protocol::BrowserCommand::TabList,
            std::time::Duration::ZERO,
        )
        .await
        .unwrap_err();
    assert!(failed.contains("No Tsumugi window is open"));
}

#[test]
fn a_legacy_window_is_only_a_fallback_for_commands() {
    let mut host = Host::default();
    host.handle(A, hello(&[108]));
    host.handle(B, hello(&[109]));
    assert_eq!(host.command_window(), Some(A));
    host.handle(
        B,
        Request::Watch(Box::new(Sight {
            carries: true,
            ..Default::default()
        })),
    );
    assert_eq!(host.command_window(), Some(B));
}

#[tokio::test]
async fn a_window_that_leaves_fails_the_browser_command_it_was_handed() {
    let mut host = two_windows("a", "b");
    let (relay, window) = (host.browser(), host.command_window());
    assert_eq!(window, Some(A));
    let asked = tokio::spawn(async move {
        relay
            .call(
                window,
                |_, _| {},
                "/work".into(),
                tsumugi_protocol::BrowserCommand::TabList,
                std::time::Duration::from_secs(30),
            )
            .await
    });
    // The command waits on the oldest window; the other leaving changes
    // nothing, and the oldest leaving ends the wait.
    while host.browser().pending() == 0 {
        tokio::task::yield_now().await;
    }
    host.leave(B);
    assert!(!asked.is_finished());
    host.leave(A);
    let failed = asked.await.unwrap().unwrap_err();
    assert!(failed.contains("window closed"), "{failed}");
}

fn keeps(id: &str, target: tsumugi_model::ScheduleTarget) -> tsumugi_model::Schedule {
    tsumugi_model::Schedule {
        id: id.into(),
        number: 1,
        name: id.into(),
        prompt: String::new(),
        dir: "/project".into(),
        profile: None,
        timezone: "UTC".into(),
        cadence: tsumugi_model::Cadence::Daily { hour: 9, minute: 0 },
        target,
        enabled: true,
        grace_minutes: 720,
        next_ms: None,
        last: None,
        held_ms: None,
    }
}

fn schedules(of: &Event) -> Vec<String> {
    match of {
        Event::Snapshot(work) => work.tree.schedules.iter().map(|s| s.id.clone()).collect(),
        Event::Patch(patch) => patch
            .changes
            .iter()
            .flat_map(|change| match change {
                Change::Tree(TreeChange::Schedules { schedules, .. }) => {
                    schedules.iter().map(|s| s.id.clone()).collect()
                }
                _ => Vec::new(),
            })
            .collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_window_that_speaks_an_older_version_is_not_sent_a_memory_tidy_among_the_schedules() {
    use tsumugi_protocol::SESSION_STATES;
    let tidy = keeps(
        "tidy",
        tsumugi_model::ScheduleTarget::Tidy { bot: "b".into() },
    );
    let queue = keeps("queue", tsumugi_model::ScheduleTarget::Queue);
    let both = TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![queue.clone(), tidy.clone()],
    };
    let mut host = Host::default();
    host.record([both]);

    let old = host.handle(A, hello(&[SESSION_STATES.0]));
    assert_eq!(schedules(&old[1].1), ["queue"]);
    assert_eq!(
        host.handle(A, Request::Snapshot)
            .iter()
            .map(|(_, event)| schedules(event))
            .collect::<Vec<_>>(),
        [["queue"]]
    );
    let new = host.handle(B, hello(&SPOKEN.iter().map(|v| v.0).collect::<Vec<_>>()));
    assert_eq!(schedules(&new[1].1), ["queue", "tidy"]);

    // A later change reaches each window in the shape it can read.
    let more = keeps("more", tsumugi_model::ScheduleTarget::Queue);
    let later = TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![tidy.clone(), queue.clone(), more],
    };
    let sent = host.record([later]);
    assert_eq!(schedules(&to(A, sent.clone())[0]), ["queue", "more"]);
    assert_eq!(schedules(&to(B, sent)[0]), ["tidy", "queue", "more"]);

    // A change only a newer window can read is not sent to an older one.
    let only = TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![queue.clone(), tidy],
    };
    let sent = host.record([only]);
    assert_eq!(schedules(&to(A, sent.clone())[0]), ["queue"]);
    assert_eq!(schedules(&to(B, sent)[0]), ["queue", "tidy"]);
    let sent = host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![
            queue,
            keeps(
                "tidy",
                tsumugi_model::ScheduleTarget::Tidy { bot: "c".into() },
            ),
        ],
    }]);
    assert!(to(A, sent.clone()).is_empty(), "nothing A can read changed");
    assert_eq!(to(B, sent).len(), 1);
}

#[test]
fn a_bot_schedule_is_sent_only_to_a_peer_that_reads_its_target() {
    use tsumugi_model::{BotScheduleMode, ScheduleTarget};
    use tsumugi_protocol::{BOT_SCHEDULE, REVIEW_MOBILE};
    let bot = keeps(
        "bot",
        ScheduleTarget::Bot {
            bot: "b".into(),
            mode: BotScheduleMode::Chat,
        },
    );
    let queue = keeps("queue", ScheduleTarget::Queue);
    let mut host = Host::default();
    host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![queue.clone(), bot.clone()],
    }]);
    let old = host.handle(A, hello(&[REVIEW_MOBILE.0]));
    let at_introduction = host.handle(B, hello(&[BOT_SCHEDULE.0]));
    let current = WindowId(3);
    let latest = host.handle(current, hello(&[SPOKEN.last().unwrap().0]));
    assert_eq!(schedules(&old[1].1), ["queue"]);
    assert_eq!(schedules(&at_introduction[1].1), ["queue", "bot"]);
    assert_eq!(schedules(&latest[1].1), ["queue", "bot"]);
    let sent = host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![queue],
    }]);
    assert!(to(A, sent.clone()).is_empty());
    assert_eq!(schedules(&to(B, sent.clone())[0]), ["queue"]);
    assert_eq!(schedules(&to(current, sent)[0]), ["queue"]);
}

#[test]
fn a_one_time_schedule_is_sent_only_to_a_peer_that_reads_it() {
    use tsumugi_protocol::{ONCE_SCHEDULE, REPLY_WAIT_DISMISS};
    let daily = keeps("daily", tsumugi_model::ScheduleTarget::Queue);
    let once = tsumugi_model::Schedule {
        cadence: tsumugi_model::Cadence::once("2026-12-28 10:37").unwrap(),
        ..keeps("once", tsumugi_model::ScheduleTarget::Queue)
    };
    let all = vec![daily.clone(), once];
    let mut host = Host::default();
    host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: all.clone(),
    }]);
    let old = host.handle(A, hello(&[REPLY_WAIT_DISMISS.0]));
    let current = host.handle(B, hello(&[ONCE_SCHEDULE.0]));
    assert_eq!(schedules(&old[1].1), ["daily"]);
    assert_eq!(schedules(&current[1].1), ["daily", "once"]);
    host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: Vec::new(),
    }]);
    let sent = host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: all,
    }]);
    assert_eq!(schedules(&to(A, sent.clone())[0]), ["daily"]);
    assert_eq!(schedules(&to(B, sent)[0]), ["daily", "once"]);
}

#[test]
fn a_window_that_speaks_the_current_version_is_sent_every_schedule() {
    let tidy = keeps(
        "tidy",
        tsumugi_model::ScheduleTarget::Tidy { bot: "b".into() },
    );
    let mut host = Host::default();
    host.record([TreeChange::Schedules {
        reports: Vec::new(),
        schedules: vec![tidy],
    }]);
    let current = SPOKEN.last().unwrap().0;
    let opened = host.handle(A, hello(&[current]));
    assert_eq!(schedules(&opened[1].1), ["tidy"]);
}

fn issue_ids(of: &Event) -> Vec<String> {
    let ids = |issues: &[tsumugi_model::LocalIssue]| issues.iter().map(|i| i.id.clone()).collect();
    match of {
        Event::Snapshot(work) => ids(&work.tree.local_issues),
        Event::Patch(patch) => patch
            .changes
            .iter()
            .flat_map(|change| match change {
                Change::Tree(TreeChange::LocalIssues { issues }) => ids(issues),
                _ => Vec::new(),
            })
            .collect(),
        other => panic!("{other:?}"),
    }
}

fn an_issue(id: &str, hidden: bool) -> tsumugi_model::LocalIssue {
    tsumugi_model::LocalIssue {
        times: Default::default(),
        hidden,
        number: 1,
        members: Vec::new(),
        project: None,
        id: id.into(),
        dir: "/project".into(),
        title: id.into(),
        body: String::new(),
        state: tsumugi_model::LocalIssueState::Done,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        requester: None,
    }
}

#[test]
fn a_window_that_cannot_tell_an_issue_taken_off_is_not_sent_it() {
    use tsumugi_protocol::{ISSUE_HIDE, QUEUE_NOW};
    let both = TreeChange::LocalIssues {
        issues: vec![an_issue("kept", false), an_issue("off", true)],
    };
    let mut host = Host::default();
    host.record([both]);

    let old = host.handle(A, hello(&[QUEUE_NOW.0]));
    assert_eq!(issue_ids(&old[1].1), ["kept"]);
    let new = host.handle(B, hello(&[QUEUE_NOW.0, ISSUE_HIDE.0]));
    assert_eq!(issue_ids(&new[1].1), ["kept", "off"]);

    // A later change reaches each window in the shape it can read.
    let sent = host.record([TreeChange::LocalIssues {
        issues: vec![
            an_issue("kept", false),
            an_issue("off", true),
            an_issue("more", false),
        ],
    }]);
    assert_eq!(issue_ids(&to(A, sent.clone())[0]), ["kept", "more"]);
    assert_eq!(issue_ids(&to(B, sent)[0]), ["kept", "off", "more"]);

    // Taking an issue off changes nothing an older window is shown.
    let sent = host.record([TreeChange::LocalIssues {
        issues: vec![
            an_issue("kept", false),
            an_issue("off", true),
            an_issue("more", true),
        ],
    }]);
    assert_eq!(issue_ids(&to(A, sent.clone())[0]), ["kept"]);
    assert_eq!(to(B, sent).len(), 1);
}

fn said(text: &str) -> tsumugi_model::conversation::Message {
    tsumugi_model::conversation::Message {
        role: tsumugi_model::conversation::Role::Assistant,
        text: text.into(),
        at_ms: None,
        thinking: false,
        incoming: None,
        turn_error: false,
        narration: false,
        tool: None,
    }
}

fn transcript(id: &str, texts: &[&str]) -> DetailsChange {
    DetailsChange::Transcript {
        session: "a".into(),
        transcript: tsumugi_protocol::TranscriptRead {
            id: id.into(),
            messages: texts.iter().map(|t| said(t)).collect(),
            ..Default::default()
        },
    }
}

/// A host a window speaking `version` is watching the conversation of "a" in,
/// which it has been sent whole.
fn reading_a(version: u32, texts: &[&str]) -> Host {
    let mut host = Host::default();
    host.handle(A, hello(&[SPOKEN[0].0, version]));
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            conversations: ["a".into()].into(),
            ..Default::default()
        })),
    );
    let sent = host.record([transcript("c", texts)]);
    assert_eq!(changes(to(A, sent).pop()), vec![transcript("c", texts)]);
    host
}

fn append_of(sent: Vec<Sent>) -> (usize, Vec<String>) {
    match changes(to(A, sent).pop()).as_slice() {
        [DetailsChange::TranscriptAppend { keep, messages, .. }] => {
            (*keep, messages.iter().map(|m| m.text.clone()).collect())
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn side_chat_queue_identity_changes_reach_a_window_even_when_text_is_unchanged() {
    let mut host = reading_a(tsumugi_protocol::BOT_SIDE_CHAT.0, &["one"]);
    for id in [1, 2] {
        let mut change = transcript("c", &["one"]);
        if let DetailsChange::Transcript { transcript, .. } = &mut change {
            transcript.queued = vec!["same".into()];
            transcript.queued_ids = vec![Some(id)];
        }
        let sent = host.record([change]);
        assert!(
            matches!(changes(to(A, sent).pop()).as_slice(), [DetailsChange::TranscriptAppend { queued_ids, .. }] if queued_ids == &[Some(id)])
        );
    }
}

#[test]
fn a_window_that_reads_appends_is_sent_only_what_a_transcript_gained() {
    let mut host = reading_a(tsumugi_protocol::TRANSCRIPT_APPEND.0, &["one", "two"]);

    assert!(host.record([transcript("c", &["one", "two"])]).is_empty());
    let sent = host.record([transcript("c", &["one", "two", "three"])]);

    assert_eq!(append_of(sent), (2, vec!["three".to_string()]));
    assert_eq!(
        host.windows[&A].work.details().sessions["a"]
            .transcript
            .as_ref()
            .unwrap()
            .messages
            .len(),
        3,
        "the host keeps what the window holds whole"
    );
}

#[test]
fn a_message_changed_after_it_was_sent_is_sent_again_with_what_follows_it() {
    let mut host = reading_a(
        tsumugi_protocol::TRANSCRIPT_APPEND.0,
        &["one", "two", "three"],
    );

    let sent = host.record([transcript("c", &["one", "TWO", "three", "four"])]);

    assert_eq!(
        append_of(sent),
        (1, vec!["TWO".into(), "three".into(), "four".into()])
    );
}

#[test]
fn a_transcript_that_shrank_was_rewritten_or_is_of_another_conversation_is_sent_whole() {
    let long: Vec<String> = (0..80).map(|n| n.to_string()).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let mut rewritten = long.clone();
    rewritten[3] = "again";
    rewritten.push("81");
    for next in [
        transcript("c", &["x"]),
        transcript("other", &["one", "two", "three"]),
    ] {
        let mut host = reading_a(tsumugi_protocol::TRANSCRIPT_APPEND.0, &["one", "two"]);
        let sent = host.record([next.clone()]);
        assert_eq!(changes(to(A, sent).pop()), vec![next]);
    }
    let mut host = reading_a(tsumugi_protocol::TRANSCRIPT_APPEND.0, &long);
    let next = transcript("c", &rewritten);
    let sent = host.record([next.clone()]);
    assert_eq!(changes(to(A, sent).pop()), vec![next]);
}

/// `n` turns of ten messages each, the first of each the user's, with a
/// picture on every message whose place ends in 5.
fn turns(n: usize) -> DetailsChange {
    let texts: Vec<String> = (0..n * 10).map(|at| at.to_string()).collect();
    let mut change = transcript("c", &texts.iter().map(String::as_str).collect::<Vec<_>>());
    if let DetailsChange::Transcript { transcript, .. } = &mut change {
        for at in (0..n * 10).step_by(10) {
            transcript.messages[at].role = tsumugi_model::conversation::Role::User;
            transcript.pictures.push(tsumugi_protocol::MessagePictures {
                stamps: Default::default(),
                message: at + 5,
                paths: vec![(at + 5).to_string().into()],
            });
        }
    }
    change
}

fn wanting(host: &mut Host, tails: &[(&str, usize)]) {
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            conversations: ["a".into()].into(),
            tails: tails.iter().map(|(id, n)| (id.to_string(), *n)).collect(),
            ..Default::default()
        })),
    );
}

/// How many messages came before what the window was sent, the first of it
/// and how many there are, each picture checked to be with its message.
fn end_of(sent: Vec<Sent>) -> (usize, String, usize) {
    match changes(to(A, sent).pop()).as_slice() {
        [DetailsChange::Transcript { transcript: t, .. }] => {
            for p in &t.pictures {
                assert_eq!(
                    p.paths[0].to_string_lossy(),
                    t.messages[p.message].text,
                    "a picture stays with its message"
                );
            }
            (t.before, t.messages[0].text.clone(), t.messages.len())
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_window_that_wants_the_end_of_a_conversation_is_sent_it_and_then_what_it_gains() {
    let mut host = Host::default();
    host.handle(A, hello(&[SPOKEN[0].0, SPOKEN.last().unwrap().0]));
    wanting(&mut host, &[("a", 15)]);

    // Fifteen from the end is within the turn that begins at 80.
    let sent = host.record([turns(10)]);
    assert_eq!(end_of(sent), (80, "80".into(), 20));
    assert_eq!(
        host.work().details().sessions["a"]
            .transcript
            .as_ref()
            .unwrap()
            .messages
            .len(),
        100,
        "the host itself keeps the whole"
    );
    assert!(host.record([turns(10)]).is_empty());

    let (keep, gained) = append_of(host.record([turns(11)]));
    assert_eq!((keep, gained.len(), gained[0].as_str()), (20, 10, "100"));

    wanting(&mut host, &[("a", 60)]);
    assert_eq!(end_of(host.record([turns(11)])), (50, "50".into(), 60));
    wanting(&mut host, &[("a", 500)]);
    assert_eq!(end_of(host.record([turns(11)])), (0, "0".into(), 110));
}

#[test]
fn a_window_that_names_no_end_for_a_conversation_is_sent_all_of_it() {
    let mut host = Host::default();
    host.handle(A, hello(&[SPOKEN[0].0, SPOKEN.last().unwrap().0]));
    wanting(&mut host, &[("another", 5)]);
    assert_eq!(end_of(host.record([turns(3)])), (0, "0".into(), 30));
}

#[test]
fn a_window_that_does_not_read_appends_is_sent_every_transcript_whole() {
    let mut host = reading_a(SPOKEN[0].0, &["one", "two"]);

    let sent = host.record([transcript("c", &["one", "two", "three"])]);

    assert_eq!(
        changes(to(A, sent).pop()),
        vec![transcript("c", &["one", "two", "three"])]
    );
}

fn suggested(own: &str) -> DetailsChange {
    DetailsChange::Suggestions {
        session: "a".into(),
        suggestions: Some(tsumugi_protocol::SuggestionsRead {
            conversation: "c".into(),
            turn: 2,
            own: Some(own.into()),
            generated: Vec::new(),
        }),
    }
}

fn asking_for(version: u32, session: &str) -> Host {
    let mut host = Host::default();
    host.handle(A, hello(&[SPOKEN[0].0, version]));
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            suggestions: [session.into()].into(),
            ..Default::default()
        })),
    );
    host
}

#[test]
fn suggested_prompts_are_read_only_for_the_sessions_a_window_asks_for() {
    let mut host = asking_for(tsumugi_protocol::SUGGESTIONS.0, "a");
    let sent = host.record([suggested("go on")]);
    assert_eq!(changes(to(A, sent).pop()), vec![suggested("go on")]);

    let mut host = asking_for(tsumugi_protocol::SUGGESTIONS.0, "b");
    assert!(to(A, host.record([suggested("go on")])).is_empty());
}

#[test]
fn a_window_that_speaks_an_older_version_is_not_sent_suggested_prompts() {
    let mut host = asking_for(tsumugi_protocol::TRANSCRIPT_APPEND.0, "a");
    assert!(to(A, host.record([suggested("go on")])).is_empty());
}

#[test]
fn turn_snapshots_are_sent_only_to_windows_that_can_read_them() {
    let mut host = Host::default();
    for (window, version, session) in [(A, 34, "a"), (B, 33, "a"), (WindowId(3), 34, "b")] {
        host.handle(window, hello(&[version]));
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                session: Some(session.into()),
                turn_snapshots: true,
                ..Default::default()
            })),
        );
    }
    let change = DetailsChange::TurnSnapshots {
        session: "a".into(),
        read: Some(tsumugi_protocol::TurnSnapshotsRead {
            worktree: "/repo".into(),
            snapshots: Vec::new(),
        }),
    };
    let sent = host.record([change.clone()]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![change]);
    assert!(to(B, sent.clone()).is_empty());
    assert!(to(WindowId(3), sent).is_empty());
}

#[test]
fn ended_codes_are_sent_only_to_windows_that_read_them_and_show_the_conversation() {
    let mut host = Host::default();
    let reads = tsumugi_protocol::ENDED_SESSIONS.0;
    let old = tsumugi_protocol::VOICE_INPUT.0;
    let watch = |session: &str| {
        Request::Watch(Box::new(Sight {
            conversations: [session.to_string()].into(),
            ..Default::default()
        }))
    };
    for (window, version, session) in [(A, reads, "a"), (B, old, "a"), (WindowId(3), reads, "b")] {
        host.handle(window, hello(&[version]));
        host.handle(window, watch(session));
    }
    let change = DetailsChange::EndedCodes {
        session: "a".into(),
        codes: ["f9vu".parse().unwrap()].into(),
    };
    let sent = host.record([change.clone()]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![change]);
    assert!(to(B, sent.clone()).is_empty());
    assert!(to(WindowId(3), sent).is_empty());
}

#[test]
fn the_rollup_is_sent_only_to_windows_that_speak_it_and_show_the_session() {
    let mut host = Host::default();
    for (window, version, session) in [
        (A, tsumugi_protocol::TIMELINE_ROLLUP.0, "a"),
        (B, tsumugi_protocol::KEEP_FILE.0, "a"),
        (WindowId(3), tsumugi_protocol::TIMELINE_ROLLUP.0, "b"),
    ] {
        host.handle(window, hello(&[version]));
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                session: Some(session.into()),
                ..Default::default()
            })),
        );
    }
    let change = DetailsChange::TimelineRollup {
        session: "a".into(),
        rollup: Some(tsumugi_model::timeline::rollup::Rollup::default()),
    };
    let sent = host.record([change.clone()]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![change]);
    assert!(to(B, sent.clone()).is_empty());
    assert!(to(WindowId(3), sent).is_empty());
}

#[test]
fn a_permission_request_is_sent_only_to_windows_that_speak_it_and_show_the_conversation() {
    let mut host = Host::default();
    for (window, version, session) in [
        (A, tsumugi_protocol::PERMISSION_ANSWER.0, "a"),
        (B, tsumugi_protocol::TIMELINE_ROLLUP.0, "a"),
        (WindowId(3), tsumugi_protocol::PERMISSION_ANSWER.0, "b"),
    ] {
        host.handle(window, hello(&[version]));
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                conversations: [session.to_string()].into(),
                ..Default::default()
            })),
        );
    }
    let change = DetailsChange::Permission {
        session: "a".into(),
        request: Some(tsumugi_protocol::PermissionRequest {
            id: 1,
            tool: "Bash".into(),
            target: "ls".into(),
            text: String::new(),
            offers_session: false,
            dangerous: false,
        }),
    };
    let sent = host.record([change.clone()]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![change]);
    assert!(to(B, sent.clone()).is_empty());
    assert!(to(WindowId(3), sent).is_empty());
}

#[test]
fn question_details_go_only_to_peers_that_speak_them_and_watch_the_conversation() {
    use tsumugi_protocol::{PERMISSION_ANSWER, QUESTION_DETAILS, QuestionRead};
    let mut host = Host::default();
    for (window, version, session) in [
        (A, QUESTION_DETAILS.0, "a"),
        (B, PERMISSION_ANSWER.0, "a"),
        (WindowId(3), QUESTION_DETAILS.0, "b"),
    ] {
        host.handle(window, hello(&[version]));
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                conversations: [session.to_string()].into(),
                ..Default::default()
            })),
        );
    }
    let change = DetailsChange::Question {
        session: "a".into(),
        question: Some(QuestionRead {
            wait: 3,
            questions: vec![],
            secrets: Vec::new(),
        }),
    };
    let sent = host.record([change.clone()]);
    assert_eq!(changes(to(A, sent.clone()).pop()), vec![change]);
    assert!(to(B, sent.clone()).is_empty());
    assert!(to(WindowId(3), sent).is_empty());

    let mut work = Work::default();
    work.apply(
        DetailsChange::Question {
            session: "a".into(),
            question: Some(QuestionRead {
                wait: 3,
                questions: vec![],
                secrets: Vec::new(),
            }),
        }
        .into(),
    );
    assert!(
        Shown::new(work, PERMISSION_ANSWER).work.0.details.sessions["a"]
            .question
            .is_none()
    );
}

#[test]
fn consumption_patches_keep_the_old_conversation_shape_and_show_tasks_only_in_sight() {
    let mut host = Host::default();
    let other = WindowId(3);
    let latest = WindowId(4);
    use tsumugi_protocol::{BOT_SCHEDULE, SESSION_USAGE};

    for (window, version, task) in [
        (A, SESSION_USAGE.0, "task-a"),
        (B, BOT_SCHEDULE.0, "task-a"),
        (other, SESSION_USAGE.0, "task-b"),
        (latest, SPOKEN.last().unwrap().0, "task-a"),
    ] {
        host.handle(window, hello(&[version]));
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                session: Some("a".into()),
                task_usage: Some(task.into()),
                ..Default::default()
            })),
        );
    }

    let task = DetailsChange::TaskUsage {
        task: "task-a".into(),
        usage: Some(tsumugi_model::TaskUsage::default()),
    };
    let conversation = DetailsChange::Conversation {
        session: "a".into(),
        conversation: tsumugi_protocol::ConversationRead {
            id: "conversation".into(),
            stats: tsumugi_model::ConversationStats {
                tokens: Some(tsumugi_model::Tokens {
                    input: 30,
                    output: 20,
                    cached: None,
                    cache_write: Some(12),
                }),
                ..Default::default()
            },
            queued: Vec::new(),
            queued_ids: Vec::new(),
        },
    };
    let sent = host.record([task.clone(), conversation.clone()]);
    assert_eq!(
        changes(to(A, sent.clone()).pop()),
        vec![task.clone(), conversation.clone()]
    );
    assert_eq!(
        changes(to(latest, sent.clone()).pop()),
        vec![task, conversation.clone()]
    );
    assert_eq!(changes(to(other, sent.clone()).pop()), vec![conversation]);
    let old = to(B, sent);
    let [Event::Patch(patch)] = old.as_slice() else {
        panic!("{old:?}")
    };
    let wire: serde_json::Value = serde_json::from_str(&tsumugi_protocol::encode(patch)).unwrap();
    assert_eq!(
        wire["changes"][0]["details"]["conversation"]["stats"]["tokens"],
        serde_json::json!({"input": 30, "output": 20, "cached": 0})
    );
    assert_eq!(wire["changes"].as_array().unwrap().len(), 1);

    assert_eq!(
        changes(to(A, host.handle(A, Request::Watch(Box::default()))).pop()),
        vec![
            DetailsChange::SessionLeft {
                session: "a".into()
            },
            DetailsChange::TaskUsage {
                task: "task-a".into(),
                usage: None
            },
        ]
    );
}

#[test]
fn old_peers_neither_receive_linked_pull_changes_nor_create_refresh_demand() {
    use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
    use tsumugi_protocol::{LinkedPullSight, PULL_REQUEST_HANDOFF, WORKTREE_PIN};

    let mut host = Host::default();
    let key = PullKey {
        repository: "org/repo".into(),
        number: 3,
    };
    let mut link = LinkedPull {
        key: key.clone(),
        title: "Draft".into(),
        url: "https://github.com/org/repo/pull/3".into(),
        stage: Some(PullStage::Draft),
        stale: false,
    };
    host.record([
        TreeChange::LocalIssues {
            issues: vec![an_issue("task", false)],
        },
        TreeChange::LinkedPulls {
            issues: [("task".into(), vec![link.clone()])].into(),
        },
    ]);
    for (window, version) in [(A, WORKTREE_PIN), (B, PULL_REQUEST_HANDOFF)] {
        let opened = host.handle(window, hello(&[version.0]));
        let Event::Snapshot(work) = &opened[1].1 else {
            panic!("no snapshot");
        };
        assert_eq!(
            work.tree.local_issues[0].state,
            tsumugi_model::LocalIssueState::Done
        );
        assert_eq!(work.tree.linked_pulls.is_empty(), window == A);
        host.handle(
            window,
            Request::Watch(Box::new(Sight {
                linked_pulls: LinkedPullSight {
                    pulls: [key.clone()].into(),
                    overview: true,
                },
                ..Default::default()
            })),
        );
    }
    assert!(host.windows[&A].seen.sight.linked_pulls.is_empty());
    assert!(!host.windows[&B].seen.sight.linked_pulls.is_empty());
    link.stage = Some(PullStage::Closed);
    let sent = host.record([TreeChange::LinkedPulls {
        issues: [("task".into(), vec![link])].into(),
    }]);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, B);
    assert_eq!(
        host.windows[&B].work.tree().local_issues[0].state,
        tsumugi_model::LocalIssueState::Done
    );
}

#[test]
fn pull_request_feedback_reaches_only_capable_work_and_notification_peers() {
    use tsumugi_protocol::{PULL_REQUEST_COMMENTS, PULL_REQUEST_HANDOFF};

    let mut host = Host::new(Work::default());
    let old = WindowId(81);
    let new = WindowId(82);
    let lean = WindowId(83);
    for (window, version) in [(old, PULL_REQUEST_HANDOFF), (new, PULL_REQUEST_COMMENTS)] {
        host.handle(
            window,
            Request::Hello {
                versions: vec![version],
            },
        );
    }
    let init = host.handle(
        lean,
        Request::HelloSessionStates {
            versions: vec![PULL_REQUEST_COMMENTS],
        },
    );
    assert!(init.contains(&(lean, Event::PullRequestCommentStates { pulls: vec![] })));
    let summary = serde_json::from_value(serde_json::json!({
        "pull": {
            "key": { "repository": "o/r", "number": 2 },
            "title": "Change", "url": "https://github.com/o/r/pull/2", "stage": "open"
        },
        "pending": 1, "latest": 5, "draft_ready": false
    }))
    .unwrap();
    let events = host.record([Change::PullRequestInbox(vec![summary])]);
    assert!(
        events
            .iter()
            .any(|(id, e)| *id == new && matches!(e, Event::Patch(_)))
    );
    assert!(!events.iter().any(|(id, _)| *id == old));
    assert!(
        events
            .iter()
            .any(|(id, e)| *id == lean && matches!(e, Event::PullRequestCommentStates { .. }))
    );
}

#[test]
fn a_held_start_is_told_only_to_clients_that_can_read_it() {
    use tsumugi_model::Wait;
    use tsumugi_model::usage::Window;
    use tsumugi_protocol::{
        BOT_CROSS_PROJECT_READ, CI_FAILURES, HELD_STARTS, HeldStart, QuestionRead,
    };

    let held = |paused| HeldStart {
        id: HeldStart::id_of("1"),
        name: "Fix the login".into(),
        issue: Some("i".into()),
        opener: None,
        profile: "Claude".into(),
        agent: Agent::Claude,
        window: Window::Session,
        left: 14,
        resets_ms: None,
        paused,
        no_configured_fallbacks: false,
        question: QuestionRead {
            wait: 1,
            questions: Vec::new(),
            secrets: Vec::new(),
        },
    };
    let told = |starts| Change::from(TreeChange::HeldStarts { starts });

    let mut host = Host::default();
    host.record([
        Change::from(TreeChange::Listed {
            listed: Box::new(listed().build()),
        }),
        told(vec![held(false)]),
    ]);
    let hello = |version| Request::Hello {
        versions: vec![version],
    };
    for (window, version, read) in [
        (WindowId(20), CI_FAILURES, 0),
        (WindowId(21), HELD_STARTS, 1),
        (WindowId(22), BOT_CROSS_PROJECT_READ, 1),
    ] {
        let first = to(window, host.handle(window, hello(version)));
        let snapshot = first
            .iter()
            .find_map(|event| match event {
                Event::Snapshot(work) => Some(work),
                _ => None,
            })
            .unwrap();
        assert_eq!(snapshot.tree.held_starts.len(), read);
        host.record([told(vec![held(true)])]);
        let sent = to(window, host.record([told(vec![held(false)])]));
        assert_eq!(!sent.is_empty(), read == 1, "{sent:?}");
    }
    host.record([told(Vec::new())]);

    for (window, version) in [(A, HELD_STARTS), (B, CI_FAILURES)] {
        host.handle(
            window,
            Request::HelloSessionStates {
                versions: vec![version],
            },
        );
    }
    let sent = host.record([told(vec![held(false)])]);
    let states = to(A, sent.clone());
    let [
        Event::SessionStates {
            sessions: Some(asking),
        },
    ] = states.as_slice()
    else {
        panic!("{states:?}");
    };
    assert_eq!(asking[0].id, held(false).id);
    assert_eq!(asking[0].state, State::Waiting(Wait::Input));
    assert_eq!(asking[0].wait, Some(1));
    assert!(to(B, sent).is_empty());
    // One that waits for its reset asks nothing.
    let sent = host.record([told(vec![held(true)])]);
    assert_eq!(
        to(A, sent),
        [Event::SessionStates {
            sessions: Some(Vec::new())
        }]
    );
}

#[test]
fn usage_estimates_only_reach_windows_that_speak_version_85() {
    let mut host = Host::default();
    host.handle(A, hello(&[82]));
    host.handle(B, hello(&[85]));
    let change = DetailsChange::UsageEstimate {
        profile: "claude".into(),
        estimate: Some(tsumugi_protocol::UsageEstimate {
            model: "m".into(),
            effort: None,
            cost: 23.,
            left: 2,
            resets_ms: None,
        }),
    };
    let result = host.record([change]);
    assert!(to(A, result.clone()).is_empty());
    assert!(!to(B, result).is_empty());
}

#[test]
fn shell_activity_is_sent_only_to_new_windows_and_only_when_changed() {
    let change = |busy| TreeChange::ShellActivity {
        busy: [(tsumugi_model::daemon::hex(7), busy)].into(),
    };
    let mut host = Host::default();
    host.record([change(false)]);
    for (window, version, reads) in [(WindowId(20), 85, false), (WindowId(21), 86, true)] {
        let first = to(window, host.handle(window, hello(&[version])));
        assert!(
            first.iter().any(
                |e| matches!(e,Event::Snapshot(work) if work.tree.shell_busy.is_empty()!=reads)
            )
        );
        host.record([change(false)]);
        assert_eq!(!to(window, host.record([change(true)])).is_empty(), reads);
        assert!(to(window, host.record([change(true)])).is_empty());
    }
}

#[test]
fn only_a_connected_capable_window_needs_shell_samples() {
    let mut host = Host::default();
    let seen = host.seen();
    host.handle(A, hello(&[85]));
    host.handle(
        A,
        Request::TerminalOpened {
            terminal: shell(7, "/w"),
        },
    );
    assert!(seen.borrow()[0].shells.is_empty());
    host.handle(B, hello(&[86]));
    assert_eq!(seen.borrow()[0].shells, [Target::from(&shell(7, "/w"))]);
    host.leave(B);
    assert!(seen.borrow()[0].shells.is_empty());
    host.leave(A);
    assert!(seen.borrow().is_empty());
}

#[test]
fn machine_readings_follow_visible_meters_and_arrive_when_opened() {
    use crate::settings::UsageSettings;
    let reading = |cpu| DetailsChange::System {
        usage: tsumugi_protocol::SystemUsage {
            cpu: Some(cpu),
            ..Default::default()
        },
    };
    let mut host = Host::default();
    host.record([reading(23.0)]);
    let welcome = host.handle(A, hello(&[SPOKEN[0].0]));
    assert!(
        matches!(to(A, welcome).pop(), Some(Event::Snapshot(work)) if work.details.system.is_none())
    );
    for system in [None, Some(UsageSettings::default())] {
        host.watch(A, Sight::default());
        assert!(host.record([reading(24.0)]).is_empty());
        host.watch(
            A,
            Sight {
                details: true,
                system: Some(UsageSettings::NONE),
                ..Default::default()
            },
        );
        assert!(host.record([reading(25.0)]).is_empty());
        let visible = Sight {
            details: true,
            system,
            ..Default::default()
        };
        assert_eq!(
            changes(to(A, host.watch(A, visible.clone())).pop()),
            vec![reading(25.0)]
        );
        assert!(host.watch(A, visible.clone()).is_empty());
        host.watch(A, Sight::default());
        assert_eq!(
            changes(to(A, host.watch(A, visible)).pop()),
            vec![reading(25.0)]
        );
        assert_eq!(
            changes(to(A, host.record([reading(26.0)])).pop()),
            vec![reading(26.0)]
        );
    }
}

#[test]
fn host_processes_can_be_watched_without_hardware_meters() {
    let mut host = Host::default();
    host.handle(A, hello(&[SPOKEN[0].0]));
    let mut sight = Sight {
        host_processes: true,
        system: Some(crate::settings::UsageSettings::NONE),
        ..Default::default()
    };
    let reading = DetailsChange::System {
        usage: tsumugi_protocol::SystemUsage {
            host_processes: Some(Default::default()),
            ..Default::default()
        },
    };
    host.watch(A, sight.clone());
    assert!(host.record([reading.clone()]).is_empty());
    sight.details = true;
    assert_eq!(changes(to(A, host.watch(A, sight)).pop()), vec![reading]);
}

#[test]
fn active_sessions_restart_the_host_idle_clock() {
    let mut host = Host::default();
    let listing = |state| TreeChange::Listed {
        listed: Box::new(
            listed()
                .session(session("a").agent(Agent::Claude).state(state))
                .build(),
        ),
    };
    for state in [State::Starting, State::Working, State::Background] {
        host.record([listing(state)]);
        assert!(host.idle_since.is_none());
        host.record([listing(State::Idle)]);
        let since = host.idle_since.unwrap();
        host.record([listing(State::Done)]);
        assert_eq!(host.idle_since, Some(since));
    }
}

#[test]
fn a_second_window_gets_task_usage_without_waiting_for_a_change() {
    let mut host = Host::default();
    let watch_task = || {
        Request::Watch(Box::new(Sight {
            task_usage: Some("task".into()),
            ..Default::default()
        }))
    };
    for window in [A, B] {
        host.handle(window, hello(&[SPOKEN.last().unwrap().0]));
    }
    host.handle(A, watch_task());
    let task = DetailsChange::TaskUsage {
        task: "task".into(),
        usage: Some(tsumugi_model::TaskUsage {
            without_tokens: 3,
            ..Default::default()
        }),
    };
    host.record([task.clone()]);
    assert_eq!(
        changes(to(B, host.handle(B, watch_task())).pop()),
        vec![task]
    );
    assert!(host.handle(B, watch_task()).is_empty());
}

#[cfg(target_os = "linux")]
mod memory;

#[test]
fn layout_templates_are_hidden_in_old_snapshots_and_patches() {
    use tsumugi_protocol::{LAYOUT_TEMPLATES, TERMINAL_FLOATING};
    let mut host = Host::default();
    let templates = vec![tsumugi_model::LayoutTemplate {
        id: "a".into(),
        project: "/p".into(),
        label: "a".into(),
        body: tsumugi_model::LayoutBody {
            version: 1,
            tabs: vec![],
        },
    }];
    host.record([TreeChange::LayoutTemplates {
        templates: templates.clone(),
    }]);
    for (window, version, count) in [(A, TERMINAL_FLOATING, 0), (B, LAYOUT_TEMPLATES, 1)] {
        let sent = host.handle(window, hello(&[version.0]));
        let Event::Snapshot(snapshot) = &sent[1].1 else {
            panic!()
        };
        assert_eq!(snapshot.tree.layout_templates.len(), count);
    }
    let sent = host.record([TreeChange::LayoutTemplates { templates: vec![] }]);
    assert!(to(A, sent.clone()).is_empty());
    assert!(
        matches!(&to(B,sent)[0],Event::Patch(patch) if matches!(patch.changes.first(),Some(Change::Tree(TreeChange::LayoutTemplates{..}))))
    );
}

#[test]
fn layout_prefers_the_desktop_with_the_pane_and_never_calls_a_phone_or_old_window() {
    let mut host = Host::default();
    let target = |host: &Host| host.layout_window(|s| s.terminals.contains(&42));
    assert!(target(&host).is_err());
    host.handle(A, hello(&[112]));
    host.handle(A, Request::Watch(Box::default()));
    assert!(target(&host).is_err());
    host.handle(B, hello(&[109]));
    host.handle(
        B,
        Request::Watch(Box::new(Sight {
            carries: true,
            ..Default::default()
        })),
    );
    assert!(target(&host).unwrap_err().contains("update"));
    host.handle(
        A,
        Request::Watch(Box::new(Sight {
            carries: true,
            ..Default::default()
        })),
    );
    host.handle(B, hello(&[112]));
    host.handle(
        B,
        Request::Watch(Box::new(Sight {
            carries: true,
            terminals: [42].into(),
            ..Default::default()
        })),
    );
    assert_eq!(target(&host), Ok(B));
    assert_eq!(host.layout_window(|_| false), Ok(A));
}
