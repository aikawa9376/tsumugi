use super::super::schedules::tests::{
    bot_schedule, enabled, make_bot, ready, store as empty_store, ticking,
};
use super::*;
use tsumugi_model::BotScheduleMode;
use tsumugi_protocol::TreeWork;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

fn answer(text: &str, at_ms: u64) -> Answer {
    Answer {
        text: text.into(),
        at_ms: Some(at_ms),
        last: true,
    }
}

fn only(store: &Store) -> Awaited {
    let mut awaited = store.awaited_reports().unwrap();
    assert_eq!(awaited.len(), 1, "{awaited:?}");
    awaited.remove(0)
}

/// Queue the issue of a schedule on `day` and take it as merged.
fn run_on(store: &mut Store, id: &str, day: u64) -> Awaited {
    let due = day * DAY + 9 * HOUR;
    let run = store
        .settle_schedule(id, due, due, ready())
        .unwrap()
        .unwrap();
    store
        .finish_merged_local_issue(&run.issue.unwrap())
        .unwrap();
    only(store)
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
fn a_home_chat_run_awaits_its_report_and_keeps_it_with_its_bot_and_project() {
    let (directory, mut store) = empty_store();
    make_bot(&mut store);
    let (_, chat) = ticking(&mut store, 0);
    let id = bot_schedule(&mut store, BotScheduleMode::Chat);
    let due = 30 * MINUTE;
    store
        .settle_bot_chat(&id, Some(due), due, Some(chat))
        .unwrap();
    let run = only(&store);
    assert_eq!((run.due_ms, run.since_ms), (due, due));
    assert_eq!(
        run.of,
        Source::Chat {
            session: chat,
            undelivered: true
        }
    );
    store.take_next(chat).unwrap().unwrap();

    // The host may restart between the run and its report.
    drop(store);
    let mut store = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
    let run = only(&store);
    assert_eq!(
        run.of,
        Source::Chat {
            session: chat,
            undelivered: false
        }
    );
    assert!(
        store
            .save_report(&run, chat, &answer("# 朝\n\nAll well.", due + 5), true, 0)
            .unwrap()
    );
    assert!(store.awaited_reports().unwrap().is_empty());
    let reports = store.reports().unwrap();
    assert_eq!(reports.len(), 1);
    let report = &reports[0];
    let (_, schedule) = store.schedule_named(&id).unwrap();
    let project: String = store
        .connection
        .query_row("SELECT project FROM bots WHERE id = 'b1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(report.title, schedule.name);
    assert_eq!(report.at_ms, due + 5);
    assert_eq!(report.project, Some(project));
    assert!(report.bot.is_some() && report.unread && report.issue.is_none());
    let code = store.session(chat).unwrap().unwrap().code;
    assert_eq!(report.session.as_deref(), Some(code.as_str()));
    let read = store.report(report.id).unwrap();
    assert_eq!(read.body, "# 朝\n\nAll well.");
    assert_eq!(read.report, *report);

    // It is no longer awaited, so what the chat says later is not of it.
    assert!(
        !store
            .save_report(
                &run,
                chat,
                &answer("Something longer altogether", 9),
                true,
                0
            )
            .unwrap()
    );
}

#[test]
fn a_report_is_kept_once_for_a_run_and_a_fuller_one_replaces_it_and_is_unread_again() {
    let (_directory, mut store) = empty_store();
    let id = enabled(&mut store, "Triage", 0);
    let run = run_on(&mut store, &id, 0);
    assert!(matches!(
        run.of,
        Source::Issue(Some((LocalIssueState::Done, None)))
    ));
    let writer = SessionId::new();
    let save = |store: &mut Store, text: &str| {
        store
            .save_report(&run, writer, &answer(text, 1), false, 0)
            .unwrap()
    };
    assert!(save(&mut store, "A report"));
    assert!(!save(&mut store, "A report"));
    assert!(!save(&mut store, "Thanks"));
    let first = store.reports().unwrap();
    let through = caught_up(&mut store).through;
    store.ack_catch_up(through).unwrap();
    assert!(!store.reports().unwrap()[0].unread);

    assert!(save(&mut store, "A fuller report"));
    let second = store.reports().unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].id, first[0].id);
    assert!(second[0].unread);
    assert_eq!(store.report(first[0].id).unwrap().body, "A fuller report");
    assert_eq!(only(&store).schedule, id);
}

#[test]
fn only_the_latest_twenty_reports_of_a_project_are_kept() {
    let (_directory, mut store) = empty_store();
    let many = enabled(&mut store, "Many", 0);
    make_bot(&mut store);
    let (_, chat) = ticking(&mut store, 0);
    let bot = bot_schedule(&mut store, BotScheduleMode::Chat);
    store
        .settle_bot_chat(&bot, Some(MINUTE), MINUTE, Some(chat))
        .unwrap();
    let run = only(&store);
    store
        .save_report(&run, chat, &answer("Of the project", 1), true, 0)
        .unwrap();
    for day in 0..KEPT_REPORTS as u64 + 3 {
        let run = run_on(&mut store, &many, day);
        store
            .save_report(&run, chat, &answer(&format!("Day {day}"), day), true, 0)
            .unwrap();
    }
    let reports = store.reports().unwrap();
    assert_eq!(reports.len(), KEPT_REPORTS + 1);
    assert_eq!(reports[0].at_ms, KEPT_REPORTS as u64 + 2);
    assert_eq!(reports[KEPT_REPORTS - 1].at_ms, 3);
    assert!(reports[KEPT_REPORTS].project.is_some());
    assert!(store.report(reports[KEPT_REPORTS - 1].id - 1).is_err());
}

#[test]
fn a_report_outlives_its_schedule_bot_and_issue() {
    let (_directory, mut store) = empty_store();
    let id = enabled(&mut store, "Triage", 0);
    let run = run_on(&mut store, &id, 0);
    store
        .save_report(&run, SessionId::new(), &answer("Kept", 1), true, 0)
        .unwrap();
    let before = store.reports().unwrap();
    store
        .delete_local_issue(before[0].issue.as_deref().unwrap())
        .unwrap();
    store.delete_schedule(&id).unwrap();
    assert_eq!(store.reports().unwrap(), before);
    assert_eq!(store.report(before[0].id).unwrap().body, "Kept");
}

#[test]
fn a_run_that_started_nothing_or_was_forgotten_awaits_no_report() {
    let (_directory, mut store) = empty_store();
    let id = enabled(&mut store, "Triage", 0);
    store
        .settle_schedule(&id, 9 * HOUR, 9 * HOUR, Err("gone".into()))
        .unwrap();
    assert!(store.awaited_reports().unwrap().is_empty());
    let run = run_on(&mut store, &id, 1);
    store.forget_awaited(&run).unwrap();
    assert!(store.awaited_reports().unwrap().is_empty());
    let now = store.run_schedule_now(&id, 2 * DAY, ready()).unwrap();
    assert_eq!(only(&store).due_ms, now.due_ms);
}

#[test]
fn catch_up_lists_an_unread_report_until_it_is_acknowledged() {
    let (_directory, mut store) = empty_store();
    let id = enabled(&mut store, "Triage", 0);
    let run = run_on(&mut store, &id, 0);
    store
        .save_report(&run, SessionId::new(), &answer("Kept", 7), true, 0)
        .unwrap();
    let read = caught_up(&mut store);
    let groups: Vec<_> = read
        .projects
        .iter()
        .filter(|g| !g.reports.is_empty())
        .collect();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].reports, store.reports().unwrap());
    assert_eq!(groups[0].reports[0].sequence, read.through);
    assert!(
        read.projects
            .iter()
            .flat_map(|g| &g.events)
            .all(|e| e.sequence != read.through)
    );
    store.ack_catch_up(read.through).unwrap();
    assert!(
        caught_up(&mut store)
            .projects
            .iter()
            .all(|g| g.reports.is_empty())
    );
    assert_eq!(store.reports().unwrap().len(), 1);
}

#[test]
fn a_database_from_before_reports_gains_them_without_turning_finished_issues_into_reports() {
    let (directory, mut store) = empty_store();
    let id = enabled(&mut store, "Triage", 0);
    run_on(&mut store, &id, 0);
    store
        .connection
        .execute_batch(
            "DROP TABLE schedule_reports; DROP TABLE schedule_awaited; PRAGMA user_version = 45;",
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
    assert!(store.reports().unwrap().is_empty());
    assert!(store.awaited_reports().unwrap().is_empty());
    run_on(&mut store, &id, 1);
}

#[test]
fn a_held_chat_tick_does_not_replace_the_previous_turn_awaiting_its_report() {
    let (_directory, mut store) = empty_store();
    make_bot(&mut store);
    let (_, chat) = ticking(&mut store, 0);
    let id = bot_schedule(&mut store, BotScheduleMode::Chat);
    store
        .settle_bot_chat(&id, Some(10), 10, Some(chat))
        .unwrap();
    store.take_next(chat).unwrap().unwrap();
    store.settle_bot_chat(&id, Some(20), 20, None).unwrap();
    store.settle_bot_chat(&id, None, 30, Some(chat)).unwrap();
    let mut runs = store.awaited_reports().unwrap();
    runs.sort_by_key(|r| r.due_ms);
    assert_eq!(runs.len(), 2);
    assert_eq!(
        runs[0].of,
        Source::Chat {
            session: chat,
            undelivered: false
        }
    );
    assert_eq!(
        runs[1].of,
        Source::Chat {
            session: chat,
            undelivered: true
        }
    );
    assert_eq!(runs[0].before_ms, Some(30));
    store.take_next(chat).unwrap().unwrap();
    assert!(
        store
            .save_report(&runs[0], chat, &answer("first", 25), true, 40)
            .unwrap()
    );
    assert!(
        store
            .save_report(&only(&store), chat, &answer("second", 35), true, 40)
            .unwrap()
    );
    assert_eq!(store.reports().unwrap().len(), 2);
}

#[test]
fn version_55_keeps_the_report_awaited_at_version_54() {
    let (directory, mut store) = empty_store();
    let id = enabled(&mut store, "Triage", 0);
    run_on(&mut store, &id, 0);
    make_bot(&mut store);
    let (_, chat) = ticking(&mut store, 0);
    let bot = bot_schedule(&mut store, BotScheduleMode::Chat);
    store
        .settle_bot_chat(&bot, Some(10), 10, Some(chat))
        .unwrap();
    let mut first = store.awaited_reports().unwrap();
    first.sort_by_key(|r| r.number);
    store.connection.execute_batch(
        "ALTER TABLE schedule_awaited RENAME TO current_awaited;
         CREATE TABLE schedule_awaited (schedule TEXT PRIMARY KEY, number INTEGER NOT NULL,
         title TEXT NOT NULL, dir TEXT NOT NULL, due_ms INTEGER NOT NULL, since_ms INTEGER NOT NULL,
         bot TEXT, issue TEXT, session TEXT);
         INSERT INTO schedule_awaited SELECT schedule,number,title,dir,due_ms,since_ms,bot,issue,session
         FROM current_awaited;
         DROP TABLE current_awaited;
         PRAGMA user_version = 54;"
    ).unwrap();
    drop(store);
    let mut store = Store::open(&directory.path().join("delegation/state.sqlite3")).unwrap();
    let mut migrated = store.awaited_reports().unwrap();
    migrated.sort_by_key(|r| r.number);
    assert_eq!(migrated, first);
    store.run_schedule_now(&id, DAY, ready()).unwrap();
    assert_eq!(store.awaited_reports().unwrap().len(), 3);
}
