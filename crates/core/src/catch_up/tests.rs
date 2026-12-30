use super::*;
use crate::scenario::Scenario;
use crate::testing::{here, listing, session, shows_there, there};
use tsumugi_model::State;
use tsumugi_model::catch_up::{Acknowledged, Event, EventKind, Group, Question, QuestionKind};

fn snapshot() -> Snapshot {
    Snapshot {
        checkpoint: 2,
        through: 7,
        coverage_started_at_ms: 1,
        acknowledged_at_ms: Some(2),
        snapshot_at_ms: Some(3),
        lost_through: None,
        projects: vec![Group {
            project: None,
            questions: vec![Question {
                session: "question".into(),
                name: "Question".into(),
                kind: QuestionKind::Reply,
            }],
            reports: Vec::new(),
            previous_replies: Vec::new(),
            lessons: Vec::new(),
            events: vec![Event {
                sequence: 7,
                at_ms: 3,
                kind: EventKind::SessionFailed,
                issue: None,
                pull: None,
                trigger: None,
                session: Some(tsumugi_model::catch_up::Session {
                    id: "ended".into(),
                    name: "Ended".into(),
                    current_state: None,
                    code: None,
                }),
            }],
        }],
    }
}

const SHOWN: Confirmation = Confirmation {
    view: 1,
    epoch: 1,
    through: 7,
};

const LIVE: Connection = Connection {
    epoch: 1,
    supported: true,
};

fn displayed() -> Listing {
    let mut view = Listing::new(there(), 1);
    assert_eq!(view.connected(Some(LIVE)), Some(Operation::Read));
    view.complete(1, Operation::Read, Answer::CatchUp(snapshot()), 100);
    view
}

#[test]
fn catch_up_acknowledges_only_the_displayed_boundary_and_retains_questions() {
    let mut view = displayed();
    let ack = Operation::Acknowledge(7);
    assert_eq!(view.acknowledge(SHOWN), Some(ack));
    view.complete(
        1,
        ack,
        Answer::CatchUpAcknowledged(Acknowledged {
            checkpoint: 7,
            through: 8,
        }),
        200,
    );
    let read = view.snapshot.unwrap();
    assert!(read.projects[0].events.is_empty());
    assert_eq!(read.projects[0].questions[0].session, "question");
    assert_eq!(view.status, Status::Acknowledged { more: true });
}

#[test]
fn catch_up_keeps_its_cache_and_rejects_an_ack_from_a_lost_connection() {
    let mut view = displayed();
    let ack = view.acknowledge(SHOWN).unwrap();
    assert_eq!(view.connected(None), None);
    view.complete(
        1,
        ack,
        Answer::CatchUpAcknowledged(Acknowledged {
            checkpoint: 7,
            through: 7,
        }),
        200,
    );
    assert_eq!(view.last_fetch_ms, Some(100));
    assert_eq!(view.snapshot.as_ref(), Some(&snapshot()));
    assert_eq!(view.acknowledge(SHOWN), None);
    assert_eq!(view.connected(Some(Connection { epoch: 3, ..LIVE })), None);
    assert!(matches!(view.status, Status::Failed(_)));
    assert_eq!(view.acknowledge(SHOWN), None);
    assert_eq!(view.refresh(), Some(Operation::Read));
}

#[test]
fn catch_up_preserves_the_selected_host_and_opens_the_live_session_by_id() {
    let run = Scenario::new().event(listing([session("question")]));
    let mut run = shows_there(
        run,
        [session("question").state(State::Waiting(tsumugi_model::Wait::Input))],
    );
    run = run
        .send(Msg::Show {
            thing: crate::content::Tab::Session(there(), "question".into()),
            place: None,
            how: Some(crate::content::Opening::Existing),
        })
        .send(Msg::CatchUpOpen);
    let read = run.send(Msg::CatchUpConnection {
        view: 1,
        connection: Some(LIVE),
    });
    assert!(read.effects().iter().any(|effect| matches!(effect,
        Effect::CatchUpAsk { environment, operation: Operation::Read, .. } if *environment == there()
    )));
    let rendered = read
        .send(crate::testing::show(crate::testing::session_tab(
            "question",
        )))
        .send(Msg::CatchUpResult {
            view: 1,
            epoch: 1,
            operation: Operation::Read,
            answer: Answer::CatchUp(snapshot()),
            at_ms: 100,
        })
        .send(Msg::CatchUpAcknowledge(SHOWN));
    assert!(rendered.last_effects().iter().any(|effect| matches!(effect,
        Effect::CatchUpAsk { environment, operation: Operation::Acknowledge(7), .. } if *environment == there()
    )));
    let chosen = rendered.send(Msg::CatchUpOpenDestination(Destination::Question(
        "question".into(),
    )));
    assert_eq!(
        chosen.state().content.active(),
        Some(&crate::content::Tab::Session(there(), "question".into()))
    );
    assert_ne!(here(), there());
}

#[test]
fn catch_up_opens_a_hidden_done_task_by_id_from_the_keyboard() {
    use tsumugi_model::catch_up::Issue;
    use tsumugi_model::{Key, LocalIssueState};

    let task = tsumugi_model::LocalIssue {
        times: Default::default(),
        id: "hidden-task".into(),
        number: 206,
        dir: "/task".into(),
        title: "Catch Up".into(),
        body: "Task body".into(),
        state: LocalIssueState::Done,
        record: None,
        session: None,
        error: None,
        schedule: None,
        attempts: Vec::new(),
        project: Some("p".into()),
        members: Vec::new(),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
        hidden: true,
        requester: None,
    };
    let mut snapshot = snapshot();
    let group = &mut snapshot.projects[0];
    group.questions.clear();
    group.events[0] = Event {
        sequence: 7,
        at_ms: 3,
        kind: EventKind::TaskCompleted,
        issue: Some(Issue {
            id: task.id.clone(),
            number: task.number,
            title: task.title.clone(),
            project_task: true,
            state_at_event: LocalIssueState::Done,
            current_state: Some(LocalIssueState::Done),
        }),
        session: None,
        pull: None,
        trigger: None,
    };
    let run = Scenario::new()
        .event(crate::testing::snapshot().with(|work| work.tree.local_issues = vec![task]))
        .send(Msg::CatchUpOpen)
        .send(Msg::CatchUpConnection {
            view: 1,
            connection: Some(LIVE),
        })
        .send(Msg::CatchUpResult {
            view: 1,
            epoch: 1,
            operation: Operation::Read,
            answer: Answer::CatchUp(snapshot),
            at_ms: 100,
        })
        .send(Msg::PickerKey(Key::new("Enter")));
    let sheet = run.state().overlays.local_issues.as_ref().unwrap();
    assert_eq!(sheet.selected.as_deref(), Some("hidden-task"));
    assert_eq!(sheet.place.environment, here());
}

#[test]
fn catch_up_initial_unsupported_empty_and_failed_reads_have_distinct_states() {
    let mut view = Listing::new(here(), 1);
    assert_eq!(view.status, Status::Initial);
    assert_eq!(
        view.connected(Some(Connection {
            epoch: 1,
            supported: false
        })),
        None
    );
    assert_eq!(view.status, Status::Unsupported);
    assert_eq!(view.refresh(), None);
    assert_eq!(
        view.connected(Some(Connection { epoch: 3, ..LIVE })),
        Some(Operation::Read)
    );
    assert_eq!(view.status, Status::Loading);
    view.complete(
        3,
        Operation::Read,
        Answer::CatchUp(Snapshot {
            projects: vec![],
            through: 2,
            ..snapshot()
        }),
        200,
    );
    assert_eq!(view.status, Status::Ready);
    assert!(view.groups(None).is_empty());
    assert_eq!(view.acknowledge(SHOWN), None);
    assert_eq!(view.refresh(), Some(Operation::Read));
    view.complete(
        3,
        Operation::Read,
        Answer::Failed {
            text: "read failed".into(),
        },
        300,
    );
    assert_eq!(view.status, Status::Failed("read failed".into()));
    assert_eq!(view.last_fetch_ms, Some(200));
}

#[test]
fn catch_up_reopens_offline_with_the_cached_snapshot_for_the_same_environment() {
    let shown = Scenario::new()
        .send(Msg::CatchUpOpen)
        .send(Msg::CatchUpConnection {
            view: 1,
            connection: Some(LIVE),
        })
        .send(Msg::CatchUpResult {
            view: 1,
            epoch: 1,
            operation: Operation::Read,
            answer: Answer::CatchUp(snapshot()),
            at_ms: 100,
        })
        .send(Msg::PickerClose)
        .send(Msg::CatchUpOpen);
    let Some(Picking::CatchUp(view)) = &shown.state().picker.open else {
        panic!("Catch Up is closed")
    };
    assert_eq!(view.last_fetch_ms, Some(100));
    assert_eq!(view.snapshot.as_ref(), Some(&snapshot()));
    assert_eq!(view.status, Status::Stale);
    assert_eq!(view.confirmation(), None);
}

#[test]
fn catch_up_rejects_a_confirmation_from_an_older_rendered_snapshot() {
    let mut view = displayed();
    let earlier = view.confirmation().unwrap();
    assert_eq!(view.refresh(), Some(Operation::Read));
    view.complete(
        1,
        Operation::Read,
        Answer::CatchUp(Snapshot {
            through: 8,
            ..snapshot()
        }),
        200,
    );
    assert_eq!(view.acknowledge(earlier), None);
    let current = view.confirmation().unwrap();
    assert_eq!(view.acknowledge(current), Some(Operation::Acknowledge(8)));
}

fn reported() -> Snapshot {
    let mut snapshot = snapshot();
    snapshot.projects[0].reports = vec![tsumugi_model::Report {
        id: 4,
        title: "Morning brief".into(),
        at_ms: 3,
        project: None,
        bot: None,
        issue: None,
        session: None,
        sequence: 6,
        unread: true,
    }];
    snapshot
}

#[test]
fn catch_up_opens_a_report_from_the_keyboard() {
    let run = shows_there(
        Scenario::new().event(listing([session("a")])),
        [session("question")],
    );
    let mut state = run.state().clone();
    let mut view = Listing::new(there(), 1);
    view.connected(Some(LIVE));
    view.complete(1, Operation::Read, Answer::CatchUp(reported()), 100);
    // Its question is no longer asked, so the report is the first row.
    state.picker.open = Some(Picking::CatchUp(view));
    let effects = update::step(&mut state, Msg::PickerKey(tsumugi_model::Key::new("Enter")));
    assert!(effects.is_empty(), "{effects:?}");
    assert!(state.picker.open.is_none());
    let sheet = state.overlays.report.unwrap();
    assert_eq!((sheet.environment, sheet.report.id), (there(), 4));
}

#[test]
fn an_acknowledged_report_leaves_catch_up() {
    let mut view = Listing::new(there(), 1);
    view.connected(Some(LIVE));
    view.complete(1, Operation::Read, Answer::CatchUp(reported()), 100);
    assert_eq!(view.groups(None)[0].reports.len(), 1);
    let ack = view.acknowledge(SHOWN).unwrap();
    let answer = Answer::CatchUpAcknowledged(Acknowledged {
        checkpoint: 7,
        through: 7,
    });
    view.complete(1, ack, answer, 200);
    assert!(view.groups(None).iter().all(|g| g.reports.is_empty()));
}

#[test]
fn a_held_start_is_a_question_while_it_asks_and_opens_its_issue() {
    let mut view = displayed();
    let held = crate::held::tests::held(1, Some("i"), None);
    let question = &mut view.snapshot.as_mut().unwrap().projects[0].questions[0];
    question.session = held.id.clone();
    let mut work = tsumugi_protocol::testing::snapshot()
        .listed(tsumugi_protocol::testing::listed())
        .build();
    let asked = |view: &Listing, work: &WorkSnapshot| {
        view.groups(Some(work))
            .iter()
            .map(|group| group.questions.len())
            .sum::<usize>()
    };
    assert_eq!(asked(&view, &work), 0);
    work.tree.held_starts = vec![held.clone()];
    assert_eq!(asked(&view, &work), 1);
    work.tree.held_starts[0].paused = true;
    assert_eq!(asked(&view, &work), 0);

    let mut answered = snapshot();
    answered.projects[0].questions[0].session = held.id.clone();
    let run = Scenario::new()
        .event(
            tsumugi_protocol::testing::snapshot()
                .listed(tsumugi_protocol::testing::listed())
                .with({
                    let held = held.clone();
                    move |work| {
                        work.tree.held_starts = vec![held];
                        work.tree.local_issues = vec![crate::local_issues::tests::issue("i")];
                    }
                }),
        )
        .send(Msg::CatchUpOpen)
        .send(Msg::CatchUpConnection {
            view: 1,
            connection: Some(LIVE),
        })
        .send(Msg::CatchUpResult {
            view: 1,
            epoch: 1,
            operation: Operation::Read,
            answer: Answer::CatchUp(answered),
            at_ms: 100,
        })
        .send(Msg::CatchUpOpenDestination(Destination::Question(held.id)));
    assert!(run.state().picker.open.is_none());
    let sheet = run.state().overlays.local_issues.as_ref().unwrap();
    assert_eq!(sheet.selected.as_deref(), Some("i"));
}

#[test]
fn a_run_opens_the_pull_request_its_event_happened_on() {
    let run = tsumugi_model::TriggerRun {
        source: tsumugi_model::TriggerSource::GithubCheckFailed,
        mode: Default::default(),
        subject: "o/r#12".into(),
        url: "https://github.com/o/r/pull/12".into(),
        items: vec!["build".into()],
        report: None,
    };
    let Destination::Pull(pull) = run_destination(&run) else {
        panic!("not a pull request");
    };
    assert_eq!((pull.key.repository.as_str(), pull.key.number), ("o/r", 12));
    assert_eq!(pull.url, run.url);
}

#[test]
fn catch_up_opens_the_summary_of_a_failed_session_that_ended() {
    let code: tsumugi_model::SessionCode = "f9vu".parse().unwrap();
    let mut event = snapshot().projects[0].events[0].clone();
    let shown = |event: &Event, listed: Option<tsumugi_model::testing::SessionBuilder>| {
        let work = listing(listed);
        event_destination(event, Some(&work.build()))
    };
    // One from before codes were kept has nothing to be found by.
    assert_eq!(shown(&event, None), None);
    event.session.as_mut().unwrap().code = Some(code.clone());
    assert_eq!(shown(&event, None), Some(Destination::Ended(code.clone())));
    assert_eq!(
        shown(&event, Some(session("again").code("f9vu"))),
        Some(Destination::Session("again".into()))
    );
}

fn lesson(id: u64) -> tsumugi_model::Lesson {
    tsumugi_model::Lesson {
        id,
        title: "Run tests through xtask".into(),
        lesson: "Bare cargo test reaches the live socket.".into(),
        destination: tsumugi_model::LessonDestination::ProjectResource,
        origin: tsumugi_model::LessonOrigin::TaskReport,
        at_ms: 3,
        project: None,
        issue: Some("i".into()),
        number: Some(3),
        task: Some("Gate trap".into()),
        bot: None,
        bot_name: None,
    }
}

fn taught() -> Snapshot {
    let mut snapshot = reported();
    snapshot.projects[0].lessons = vec![lesson(5)];
    snapshot
}

#[test]
fn catch_up_lists_a_lesson_and_opens_it_to_edit() {
    let run = shows_there(
        Scenario::new().event(listing([session("a")])),
        [session("question")],
    );
    let mut state = run.state().clone();
    let mut view = Listing::new(there(), 1);
    view.connected(Some(LIVE));
    view.complete(1, Operation::Read, Answer::CatchUp(taught()), 100);
    // A lesson stays through an acknowledgment, as a question does.
    let ack = view.acknowledge(SHOWN).unwrap();
    let answer = Answer::CatchUpAcknowledged(Acknowledged {
        checkpoint: 7,
        through: 7,
    });
    view.complete(1, ack, answer, 200);
    assert_eq!(view.groups(None)[0].lessons, vec![lesson(5)]);
    // Its question is no longer asked, so the lesson is the first row.
    state.picker.open = Some(Picking::CatchUp(view));
    let effects = update::step(&mut state, Msg::PickerKey(tsumugi_model::Key::new("Enter")));
    assert!(effects.is_empty(), "{effects:?}");
    assert!(state.picker.open.is_none());
    let sheet = state.overlays.lesson.clone().unwrap();
    assert_eq!((sheet.environment, sheet.lesson.id), (there(), 5));
    update::step(&mut state, Msg::LessonClose);
    assert!(state.overlays.lesson.is_none());
}

#[test]
fn an_approved_lesson_leaves_catch_up() {
    let mut state = crate::state::ViewState::default();
    let mut view = Listing::new(there(), 1);
    view.connected(Some(LIVE));
    let mut snapshot = taught();
    snapshot.projects[0].lessons.push(lesson(6));
    state.picker.open = Some(Picking::CatchUp(view));
    completed(
        &mut state,
        1,
        1,
        Operation::Read,
        Answer::CatchUp(snapshot),
        100,
    );
    crate::lesson::open(&mut state, there(), lesson(5));
    update::step(&mut state, Msg::LessonSettled(there(), 5));
    assert!(state.overlays.lesson.is_none());
    let Some(Picking::CatchUp(view)) = &state.picker.open else {
        panic!("Catch Up closed")
    };
    let left: Vec<u64> = view.groups(None)[0].lessons.iter().map(|l| l.id).collect();
    assert_eq!(left, vec![6]);
    let kept = &state.picker.catch_up_cache[&there()].snapshot;
    assert_eq!(kept.projects[0].lessons.len(), 1);
    // Another host's candidate of the same id is left as it is.
    update::step(&mut state, Msg::LessonSettled(here(), 6));
    let Some(Picking::CatchUp(view)) = &state.picker.open else {
        panic!("Catch Up closed")
    };
    assert_eq!(view.groups(None)[0].lessons.len(), 1);
}

#[test]
fn catch_up_expands_a_previous_reply_then_opens_its_summary_and_drops_it_on_ack() {
    let mut view = displayed();
    let group = &mut view.snapshot.as_mut().unwrap().projects[0];
    group.questions.clear();
    group.events.clear();
    let code = tsumugi_model::SessionCode::random();
    group
        .previous_replies
        .push(tsumugi_model::catch_up::PreviousReply {
            bot: "Reviewer".into(),
            text: "Done".into(),
            at_ms: 3,
            tidy: false,
            code: code.clone(),
        });
    assert_eq!(view.groups(None).len(), 1);
    let mut state = Scenario::new().state().clone();
    state.hosts.own_mut().link = crate::host::Link::Ready {
        version: tsumugi_protocol::ENDED_SESSIONS,
    };
    view.environment = here();
    state.picker.open = Some(Picking::CatchUp(view.clone()));
    let enter = || Msg::PickerKey(tsumugi_model::Key::new("Enter"));
    assert!(update::step(&mut state, enter()).is_empty());
    assert_eq!(
        super::listing(&mut state).unwrap().expanded.as_ref(),
        Some(&code)
    );
    assert!(
        matches!(update::step(&mut state, enter()).as_slice(), [Effect::AskEnded {code: opened, ..}] if opened == &code)
    );
    let ack = view.acknowledge(SHOWN).unwrap();
    view.complete(
        1,
        ack,
        Answer::CatchUpAcknowledged(Acknowledged {
            checkpoint: 7,
            through: 7,
        }),
        200,
    );
    assert!(view.groups(None).is_empty());
}
