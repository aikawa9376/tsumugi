use super::super::requesters::tests::queue;
use super::super::tests::{new, store};
use super::*;
use tsumugi_protocol::TreeWork;

fn open(store: &mut Store, parent: Option<SessionId>, name: &str) -> SessionId {
    store.register(new(parent, name)).unwrap().0
}

fn project(store: &Store) {
    store
        .connection
        .execute(
            "INSERT INTO projects (id, name) VALUES ('p1', 'Project')",
            [],
        )
        .unwrap();
}

fn drawn(origin: &str, title: &str, lesson: &str) -> NewLesson {
    NewLesson {
        origin: origin.into(),
        kind: LessonOrigin::TaskReport,
        at_ms: 5,
        title: title.into(),
        lesson: lesson.into(),
        destination: LessonDestination::ProjectResource,
        project: Some("p1".into()),
        dir: Some("/repo".into()),
        issue: Some("i".into()),
        number: Some(3),
        task: Some("Review the cart".into()),
        bot: None,
        bot_name: None,
    }
}

fn caught_up(store: &mut Store) -> tsumugi_model::catch_up::Snapshot {
    store
        .read_catch_up(&TreeWork {
            listed: Some(Box::default()),
            ..Default::default()
        })
        .unwrap()
}

#[test]
fn the_task_of_a_leader_and_of_a_worker_below_it_is_found_and_none_outside_one() {
    let (dir, mut store) = store();
    project(&store);
    let leader = open(&mut store, None, "Leader");
    let worker = open(&mut store, Some(leader), "Worker");
    let below = open(&mut store, Some(worker), "Helper");
    let alone = open(&mut store, None, "Alone");
    let issue = queue(&dir, &mut store, None);
    store.begin_local_issue(&issue).unwrap();
    store.attach_local_issue(&issue, leader).unwrap();
    for session in [leader, worker, below] {
        let (_, found) = store.task_of(session).unwrap().unwrap();
        assert_eq!(found.id, issue);
        assert_eq!(
            store.project_of_issue(&found).unwrap().as_deref(),
            Some("p1")
        );
    }
    assert_eq!(store.task_of(alone).unwrap(), None);
}

#[test]
fn a_candidate_with_the_title_or_words_of_one_its_project_holds_is_not_made_again() {
    let (_dir, mut store) = store();
    let kept = store
        .propose_lesson(&drawn(
            "a",
            "Run tests through xtask",
            "Bare cargo test reaches the socket.",
        ))
        .unwrap()
        .unwrap();
    assert_eq!(kept.title, "Run tests through xtask");
    assert_eq!(kept.number, Some(3));
    assert!(store.lesson_drawn("a").unwrap());
    // The same title, however written, and the same words.
    assert_eq!(
        store
            .propose_lesson(&drawn("b", "run tests, through XTASK!", "Other words."))
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .propose_lesson(&drawn("c", "Another", "bare cargo test reaches the socket"))
            .unwrap(),
        None
    );
    // Settled ones count as well.
    store
        .settle_lesson(kept.id, Settled::Dismissed, None, 9)
        .unwrap();
    assert_eq!(
        store
            .propose_lesson(&drawn("d", "Run tests through xtask", "x"))
            .unwrap(),
        None
    );
    // Another project may hold the same lesson.
    let mut elsewhere = drawn(
        "e",
        "Run tests through xtask",
        "Bare cargo test reaches the socket.",
    );
    elsewhere.project = None;
    assert!(store.propose_lesson(&elsewhere).unwrap().is_some());
    assert_eq!(
        store.lesson_titles(Some("p1"), 10).unwrap(),
        vec!["Run tests through xtask".to_owned()]
    );
}

#[test]
fn the_same_report_or_recovery_makes_no_second_candidate() {
    let (_dir, mut store) = store();
    assert!(
        store
            .propose_lesson(&drawn("done:abc", "One", "Words one."))
            .unwrap()
            .is_some()
    );
    assert_eq!(
        store
            .propose_lesson(&drawn("done:abc", "Two", "Words two."))
            .unwrap(),
        None
    );
}

#[test]
fn a_settled_candidate_is_refused_as_gone() {
    let (_dir, mut store) = store();
    let kept = store
        .propose_lesson(&drawn("a", "One", "Words."))
        .unwrap()
        .unwrap();
    assert!(store.pending_lesson(kept.id).unwrap().pending);
    store
        .settle_lesson(
            kept.id,
            Settled::Applied,
            Some(("Edited", "Edited words.", LessonDestination::Obsidian)),
            9,
        )
        .unwrap();
    let settled = store.lesson(kept.id).unwrap();
    assert!(!settled.pending);
    assert_eq!(settled.lesson.title, "Edited");
    assert_eq!(settled.lesson.destination, LessonDestination::Obsidian);
    for error in [
        store.pending_lesson(kept.id).unwrap_err(),
        store
            .settle_lesson(kept.id, Settled::Dismissed, None, 10)
            .unwrap_err(),
        store.pending_lesson(999).unwrap_err(),
    ] {
        assert_eq!(error.code, Code::NotFound);
    }
}

#[test]
fn pending_candidates_are_grouped_by_project_in_catch_up_and_stay_through_an_acknowledgment() {
    let (_dir, mut store) = store();
    project(&store);
    let first = store
        .propose_lesson(&drawn("a", "One", "Words one."))
        .unwrap()
        .unwrap();
    let mut other = drawn("b", "Two", "Words two.");
    other.project = None;
    store.propose_lesson(&other).unwrap().unwrap();
    let settled = store
        .propose_lesson(&drawn("c", "Three", "Words three."))
        .unwrap()
        .unwrap();
    store
        .settle_lesson(settled.id, Settled::Dismissed, None, 9)
        .unwrap();
    let read = caught_up(&mut store);
    let of = |snapshot: &tsumugi_model::catch_up::Snapshot, project: Option<&str>| {
        snapshot
            .projects
            .iter()
            .find(|g| g.project.as_ref().map(|p| p.id.as_str()) == project)
            .map(|g| {
                g.lessons
                    .iter()
                    .map(|l| l.title.clone())
                    .collect::<Vec<_>>()
            })
    };
    assert_eq!(of(&read, Some("p1")), Some(vec!["One".to_owned()]));
    assert_eq!(of(&read, None), Some(vec!["Two".to_owned()]));
    assert_eq!(
        read.projects
            .iter()
            .find(|g| g.project.is_some())
            .unwrap()
            .project
            .as_ref()
            .unwrap()
            .name,
        "Project"
    );
    store.ack_catch_up(read.through).unwrap();
    let again = caught_up(&mut store);
    assert_eq!(of(&again, Some("p1")), Some(vec!["One".to_owned()]));
    store
        .settle_lesson(first.id, Settled::Applied, None, 10)
        .unwrap();
    assert_eq!(of(&caught_up(&mut store), Some("p1")), None);
}

#[test]
fn a_database_from_before_lessons_gains_them() {
    let (directory, store) = store();
    store
        .connection
        .execute_batch("DROP TABLE lessons; PRAGMA user_version = 47;")
        .unwrap();
    drop(store);
    let mut store = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
    assert_eq!(
        super::super::schema(&store.connection).unwrap(),
        super::super::SCHEMA_VERSION
    );
    assert!(
        store
            .propose_lesson(&drawn("a", "One", "Words."))
            .unwrap()
            .is_some()
    );
}
