use super::*;
use crate::delegation::store::NewSession;
use tsumugi_model::{LocalIssueState, NewLocalIssue};

const NOW: u64 = 1_000_000;

/// Two logins of Claude, `work` the fallback of `main`, with `guard` said
/// besides.
fn settings(guard: &str) -> Settings {
    Settings::parse(&format!(
        "[governor.usage_guard]\nfallback_profile = 'work'\n{guard}\n\
         [[profiles]]\nid = 'main'\nname = 'Main'\nagent = 'claude'\n\
         [[profiles]]\nid = 'work'\nname = 'Work'\nagent = 'claude'\nhome = '/work'\n\
         [[profiles]]\nid = 'twin'\nname = 'Twin'\nagent = 'claude'\n\
         [[profiles]]\nid = 'codex'\nname = 'Codex'\nagent = 'codex'\n"
    ))
    .unwrap()
}

fn id(profile: &str) -> ProfileId {
    profile.parse().unwrap()
}

fn limit(window: Window, percent: f64, resets_ms: Option<u64>) -> Limit {
    Limit {
        window,
        percent,
        resets_ms,
        severity: tsumugi_model::usage::Severity::Normal,
    }
}

fn session(percent: f64) -> Reading {
    Reading::Known(vec![limit(Window::Session, percent, Some(NOW + 10))])
}

/// What becomes of a start from Main, with what is read of Main and of any
/// other profile.
fn judged(settings: &Settings, main: Reading, other: Reading) -> Verdict {
    judge(
        settings,
        (&id("main"), None),
        None,
        |_| true,
        |profile, _| {
            if profile.id == id("main") {
                main.clone()
            } else {
                other.clone()
            }
        },
        NOW,
    )
}

fn held(verdict: Verdict) -> Held {
    let Verdict::Hold {
        short,
        alternative,
        standing,
    } = verdict
    else {
        panic!("{verdict:?} holds nothing");
    };
    Held {
        name: "Fix the login".into(),
        short,
        alternative,
        standing,
        start: None,
    }
}

#[test]
fn a_start_goes_on_while_its_account_has_the_threshold_left_or_more() {
    let settings = settings("");
    assert_eq!(judged(&settings, session(79.9), session(0.0)), Verdict::Go);
    assert_eq!(judged(&settings, session(80.0), session(0.0)), Verdict::Go);
    let short = held(judged(&settings, session(80.1), session(0.0))).short;
    assert_eq!(
        (short.window, short.left, short.keep),
        (Window::Session, 19, 20)
    );
    let week = |percent| Reading::Known(vec![limit(Window::Week, percent, None)]);
    assert_eq!(judged(&settings, week(90.0), session(0.0)), Verdict::Go);
    let short = held(judged(&settings, week(130.0), session(0.0))).short;
    assert_eq!(
        (short.window, short.left, short.keep),
        (Window::Week, 0, 10)
    );
}

#[test]
fn the_limit_with_the_later_reset_is_named_when_both_are_short() {
    let both = Reading::Known(vec![
        limit(Window::Week, 95.0, Some(NOW + 90)),
        limit(Window::Session, 95.0, Some(NOW + 10)),
    ]);
    let short = held(judged(&settings(""), both, session(0.0))).short;
    assert_eq!(short.window, Window::Week);
}

#[test]
fn a_limit_past_its_reset_or_with_a_threshold_of_zero_holds_nothing() {
    let past = Reading::Known(vec![limit(Window::Session, 100.0, Some(NOW))]);
    assert_eq!(judged(&settings(""), past, session(0.0)), Verdict::Go);
    let off = settings("session_min_left_pct = 0");
    assert_eq!(judged(&off, session(100.0), session(0.0)), Verdict::Go);
    let off = settings("enabled = false");
    assert_eq!(judged(&off, session(100.0), session(0.0)), Verdict::Go);
}

#[test]
fn a_limit_of_one_model_is_not_compared() {
    let model = Reading::Known(vec![
        limit(Window::WeekOf("Opus".into()), 100.0, None),
        limit(Window::Other("extra".into()), 100.0, None),
    ]);
    for profile in ["main", "codex"] {
        assert_eq!(
            judge(
                &settings(""),
                (&id(profile), None),
                None,
                |_| true,
                |_, _| model.clone(),
                NOW
            ),
            Verdict::Go
        );
    }
}

#[test]
fn a_start_checks_only_its_models_pair_or_the_profile_default() {
    let mut s = settings("");
    let mut profile = AgentProfile::builtin(Agent::Antigravity);
    profile.id = id("main");
    *profile.options.model_mut() = "claude-test".into();
    s.profiles[0] = profile;
    let (session, week) = tsumugi_agents::adapter(Agent::Antigravity).usage_windows("claude-test");
    let run = |model: Option<&str>, primary, other, five| {
        judge(
            &s,
            (&id("main"), model),
            None,
            |_| false,
            |_, _| {
                Reading::Known(vec![
                    limit(Window::Week, primary, Some(NOW + 30)),
                    limit(week.clone(), other, Some(NOW + 20)),
                    limit(session.clone(), five, Some(NOW + 10)),
                ])
            },
            NOW,
        )
    };
    assert_eq!(run(None, 97., 50., 0.), Verdict::Go);
    assert_eq!(
        held(run(Some("primary"), 97., 50., 0.)).short.window,
        Window::Week
    );
    assert_eq!(run(Some("primary"), 50., 97., 100.), Verdict::Go);
    let low = held(run(None, 50., 97., 0.)).short;
    assert_eq!(
        (low.window, low.left, low.resets_ms),
        (week.clone(), 3, Some(NOW + 20))
    );
    let empty = held(run(None, 50., 50., 100.)).short;
    assert!(empty.spent && empty.says().contains(&window_name(&session)));
    assert_eq!(
        (empty.window, empty.left, empty.resets_ms),
        (session, 0, Some(NOW + 10))
    );
}

#[test]
fn a_start_on_an_account_whose_usage_is_not_known_is_not_held() {
    assert_eq!(
        judged(&settings(""), Reading::Unknown, session(100.0)),
        Verdict::Go
    );
    let account = Account {
        agent: Agent::Claude,
        home: None,
    };
    let readings = Readings::default();
    let start = Instant::now();
    // No usage watcher runs, so there is nothing to wait for.
    assert_eq!(readings.of(&account, start), Reading::Unknown);
    readings.begin();
    assert_eq!(readings.of(&account, start), Reading::Unread);
    assert_eq!(readings.wanted(start), std::slice::from_ref(&account));
    assert_eq!(readings.of(&account, start + PATIENCE), Reading::Unknown);
    // Read, but it said nothing.
    assert!(readings.settle(&account, start, None));
    assert_eq!(readings.of(&account, start), Reading::Unknown);
    readings.settle(&account, start, Some(Vec::new()));
    assert_eq!(readings.of(&account, start), Reading::Known(Vec::new()));
    // Too old to go by, it is asked for again.
    assert_eq!(readings.of(&account, start + CURRENT), Reading::Unread);
    assert!(readings.wanted(start + CURRENT + PATIENCE * 2).is_empty());
}

#[test]
fn each_action_holds_or_moves_a_short_start_as_it_says() {
    let ask = held(judged(&settings(""), session(86.0), session(0.0)));
    assert_eq!(ask.standing, Standing::Asking);
    let work = Alternative {
        model: None,
        effort: None,
        profile: id("work"),
        label: "Work".into(),
        automatic: false,
    };
    assert_eq!(ask.alternative, vec![work.clone()]);

    let pause = held(judged(
        &settings("action = 'pause'"),
        session(86.0),
        session(0.0),
    ));
    assert_eq!(pause.standing, Standing::Paused);

    let Verdict::Move(moved) = judged(
        &settings("action = 'fallback'"),
        session(86.0),
        session(0.0),
    ) else {
        panic!("it was not moved");
    };
    assert_eq!(moved.to, work);
    assert_eq!(moved.launch().profile.as_deref(), Some("work"));
    assert_eq!(
        moved.says(),
        "Started from Work instead: Main has 14% of its Session limit left, below the 20% to keep"
    );
}

#[test]
fn a_fallback_that_is_short_itself_asks_instead_of_going_round() {
    let settings = settings("action = 'fallback'");
    let asked = held(judged(&settings, session(86.0), session(90.0)));
    assert_eq!(asked.standing, Standing::Asking);
    assert_eq!(asked.alternative, vec![]);
    assert_eq!(asked.short.profile, id("main"));
    // One that cannot be read is not known to be short.
    assert!(matches!(
        judged(&settings, session(86.0), Reading::Unknown),
        Verdict::Move(_)
    ));
    assert_eq!(
        judged(&settings, session(86.0), Reading::Unread),
        Verdict::Unread
    );
}

#[test]
fn a_fallback_of_the_same_account_is_not_offered() {
    for guard in ["'twin'", "'main'", "'gone'"] {
        let mut settings = settings("action = 'fallback'");
        settings.governor.usage_guard.fallback_profile = Some(id(guard.trim_matches('\'')));
        let asked = held(judged(&settings, session(86.0), session(0.0)));
        assert_eq!(asked.standing, Standing::Asking);
        // Others are offered in its place, none of the same account.
        assert_eq!(offered(&asked), ["work", "codex"]);
        assert!(asked.alternative.iter().all(|to| to.automatic));
    }
    // Nor one that cannot do what is started.
    let refused = judge(
        &settings("action = 'fallback'"),
        (&id("main"), None),
        None,
        |_| false,
        |_, _| session(86.0),
        NOW,
    );
    assert_eq!(held(refused).alternative, vec![]);
}

/// [`settings`] with no fallback set.
fn unconfigured(guard: &str) -> Settings {
    let mut settings = settings(guard);
    settings.governor.usage_guard.fallback_profile = None;
    settings
}

/// What becomes of a short start from Main, with what is read of Work and of
/// Codex.
fn judged_each(settings: &Settings, work: Reading, codex: Reading) -> Verdict {
    judge(
        settings,
        (&id("main"), None),
        None,
        |_| true,
        |profile, _| match profile.id.as_str() {
            "work" => work.clone(),
            "codex" => codex.clone(),
            _ => session(86.0),
        },
        NOW,
    )
}

fn offered(held: &Held) -> Vec<&str> {
    held.alternative
        .iter()
        .map(|to| to.profile.as_str())
        .collect()
}

#[test]
fn with_no_fallback_the_other_profiles_with_room_are_offered_the_most_left_first() {
    let settings = unconfigured("");
    let asked = |work, codex| held(judged_each(&settings, work, codex));
    // Twin is of Main's account.
    let mut ask = asked(session(50.0), session(10.0));
    assert_eq!(offered(&ask), ["codex", "work"]);
    assert_eq!(ask.question().options[0].label, "Start it from Codex");
    assert_eq!(
        offered(&asked(session(10.0), session(50.0))),
        ["work", "codex"]
    );
    assert_eq!(
        offered(&asked(Reading::Unknown, session(50.0))),
        ["codex", "work"]
    );
    assert_eq!(offered(&asked(session(90.0), session(0.0))), ["codex"]);
    // One still being read neither delays the question nor joins it.
    assert_eq!(offered(&asked(Reading::Unread, session(0.0))), ["codex"]);
    assert_eq!(offered(&asked(Reading::Missing, session(0.0))), ["codex"]);

    ask.standing = ask.chosen(1).unwrap();
    let launch = ask.cleared().unwrap().unwrap().launch();
    assert_eq!(launch.profile.as_deref(), Some("codex"));
    assert_eq!((launch.model, launch.effort), (None, None));
}

#[test]
fn an_automatic_candidate_is_offered_to_choose_and_never_moved_to() {
    let none = unconfigured("action = 'fallback'");
    let asked = held(judged_each(&none, session(0.0), session(10.0)));
    assert_eq!(asked.standing, Standing::Asking);
    assert_eq!(offered(&asked), ["work", "codex"]);

    let short = settings("action = 'fallback'");
    let asked = held(judged_each(&short, session(90.0), session(0.0)));
    assert_eq!(offered(&asked), ["codex"]);
    assert_eq!(asked.short.resets_ms, Some(NOW + 10));
}

#[test]
fn a_profile_whose_program_is_not_found_is_not_installed() {
    let mut profile = AgentProfile::builtin(Agent::Codex);
    profile.launch.command = vec!["/bin/sh".into()];
    assert!(installed(&profile));
    profile.launch.command = vec!["/nowhere/codex".into()];
    assert!(!installed(&profile));
}

#[test]
fn a_configured_fallback_that_can_be_offered_brings_no_other_profile() {
    let asked = held(judged_each(&settings(""), session(0.0), session(0.0)));
    assert_eq!(offered(&asked), ["work"]);
    assert!(!asked.alternative[0].automatic);
}

#[test]
fn another_order_of_automatic_candidates_does_not_ask_anew() {
    let settings = unconfigured("");
    let run = |work, codex| judged_each(&settings, session(work), session(codex));
    let ask = held(run(10.0, 50.0));
    assert_eq!(again(&ask, &run(50.0, 10.0), NOW), None);
    assert!(again(&ask, &run(10.0, 90.0), NOW).is_some());
}

#[test]
fn a_held_start_says_when_no_configured_fallback_could_be_offered_and_old_data_reads_without() {
    let told = |held: &Held| {
        shown(1, None, None, held)
            .expect("it is held")
            .no_configured_fallbacks
    };
    assert!(!told(&a_held()));
    let none = unconfigured("");
    let auto = held(judged_each(&none, session(0.0), session(0.0)));
    assert!(told(&auto));
    assert!(told(&held(judged_each(
        &none,
        session(90.0),
        session(90.0)
    ))));
    let written = serde_json::to_value(&auto).unwrap();
    assert_eq!(serde_json::from_value::<Held>(written).unwrap(), auto);
    let old: Alternative =
        serde_json::from_value(serde_json::json!({"profile": "work", "label": "Work"})).unwrap();
    assert!(!old.automatic);
}

#[test]
fn each_answer_lets_the_start_go_or_waits() {
    let mut ask = held(judged(&settings(""), session(86.0), session(0.0)));
    let labels = |held: &Held| {
        held.question()
            .options
            .into_iter()
            .map(|option| option.label)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(&ask),
        [
            "Start it from Work",
            "Start it as it is",
            "Wait until the limit resets"
        ]
    );
    assert_eq!(ask.cleared(), None);
    assert_eq!(ask.chosen(0), None);
    assert_eq!(ask.chosen(4), None);

    ask.standing = ask.chosen(1).unwrap();
    assert_eq!(ask.cleared().unwrap().unwrap().to.profile, id("work"));
    ask.standing = Standing::Asking;
    ask.standing = ask.chosen(2).unwrap();
    assert_eq!(ask.cleared(), Some(None));
    ask.standing = Standing::Asking;
    ask.standing = ask.chosen(3).unwrap();
    assert_eq!(ask.standing, Standing::Paused);
    // Waiting, it can still be let go, and is asked no more by itself.
    assert_eq!(labels(&ask), ["Start it from Work", "Start it as it is"]);
    let short = judged(&settings(""), session(99.0), session(0.0));
    assert_eq!(again(&ask, &short, NOW), None);
    assert_eq!(again(&ask, &Verdict::Go, NOW), Some(Verdict::Go));
    // Past the reset it is judged anew.
    assert_eq!(again(&ask, &short, NOW + 10), Some(short));
}

#[test]
fn with_nothing_left_waiting_comes_before_a_start_that_would_stop() {
    let nothing = |percent| judged(&settings(""), session(percent), session(95.0));
    let mut low = held(nothing(91.0));
    let options = |held: &Held| held.question().options;
    assert_eq!(options(&low)[0].label, "Start it as it is");
    // The question that says there is some left is asked anew once there is none.
    assert_eq!(again(&low, &nothing(93.0), NOW), None);
    assert_eq!(again(&low, &nothing(100.0), NOW), Some(nothing(100.0)));

    let mut spent = held(nothing(100.0));
    let shown = options(&spent);
    assert_eq!(shown[0].label, "Wait until the limit resets");
    assert!(shown[1].about.contains("stop at once"));
    assert_eq!(spent.chosen(1), Some(Standing::Paused));
    assert_eq!(spent.chosen(2), Some(Standing::Cleared { moved: false }));
    assert_eq!(low.chosen(1), Some(Standing::Cleared { moved: false }));
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
    (dir, store)
}

/// Queue an issue called `name`: its id.
fn queue(store: &mut Store, dir: &Path, name: &str) -> String {
    let id = tsumugi_model::SessionId::new().to_string();
    store
        .add_local_issue(NewLocalIssue {
            id: id.clone(),
            title: name.into(),
            body: String::new(),
            dir: dir.into(),
            project: None,
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        })
        .unwrap();
    store.start_local_issue(&id).unwrap();
    id
}

fn a_held() -> Held {
    held(judged(&settings(""), session(86.0), session(0.0)))
}

#[test]
fn a_held_start_outlives_the_store_being_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let start = serde_json::from_value(serde_json::json!({
        "prompt": "review", "model": "opus", "attempts": [{"profile": "main"}]
    }))
    .unwrap();
    let kept = Held {
        start: Some(Box::new(start)),
        ..a_held()
    };
    let mut store = Store::open(&path).unwrap();
    let a = queue(&mut store, dir.path(), "a");
    store.hold_issue(&a, &a_held()).unwrap();
    let opener = opener(&mut store, dir.path());
    store.hold_session(opener, &kept).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let rows = store.held_starts().unwrap();
    assert_eq!(rows[0].issue.as_deref(), Some(a.as_str()));
    assert_eq!((rows[1].opener, &rows[1].held), (Some(opener), &kept));
    // Asked anew, a start has a key of its own.
    store.replace_held_start(rows[0].key, &a_held()).unwrap();
    let again = store.held_starts().unwrap();
    assert!(again.iter().all(|row| row.key != rows[0].key));
    assert!(store.take_held_start(rows[1].key).unwrap());
    assert!(!store.take_held_start(rows[1].key).unwrap());
}

fn opener(store: &mut Store, dir: &Path) -> tsumugi_model::SessionId {
    store
        .register(NewSession {
            parent: None,
            agent: Agent::Claude,
            profile: id("main"),
            home: None,
            name: "lead".into(),
            cwd: dir.into(),
            launch: Settings::default(),
            model: None,
            permissions: Default::default(),
            started_ms: 1,
            name_given: false,
            code: None,
        })
        .unwrap()
        .0
}

#[test]
fn a_held_issue_keeps_its_place_in_the_queue_and_cancelling_it_withdraws_the_question() {
    let (dir, mut store) = store();
    let a = queue(&mut store, dir.path(), "a");
    let b = queue(&mut store, dir.path(), "b");
    let due = |store: &Store| {
        store
            .due_local_issues()
            .unwrap()
            .into_iter()
            .map(|issue| issue.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(due(&store), [a.as_str()]);
    store.hold_issue(&a, &a_held()).unwrap();
    // It is still the one to start next, and nothing passes it.
    assert_eq!(due(&store), [a.as_str()]);
    assert!(
        store
            .claim_cleared_issues(&BTreeSet::new())
            .unwrap()
            .is_empty()
    );
    let shown = store.shown_held_starts().unwrap();
    assert_eq!(shown[0].issue.as_deref(), Some(a.as_str()));
    assert_eq!(shown[0].reading(), "Session 14% left");

    store.cancel_local_issue(&a).unwrap();
    store.forget_idle_held_issues().unwrap();
    assert!(store.shown_held_starts().unwrap().is_empty());
    assert_eq!(due(&store), [b.as_str()]);

    store.hold_issue(&b, &a_held()).unwrap();
    let claimed = store
        .claim_cleared_issues(&BTreeSet::from([b.clone()]))
        .unwrap();
    assert_eq!(claimed[0].state, LocalIssueState::Starting);
    assert!(store.held_starts().unwrap().is_empty());
}

#[tokio::test]
async fn an_answer_to_a_held_start_is_taken_once_and_an_old_wait_is_refused() {
    let (dir, mut store) = store();
    let root = dir.path().join("root");
    drop(store);
    std::fs::create_dir_all(&root).unwrap();
    store = Store::open(&crate::delegation::app::database(&root)).unwrap();
    let a = queue(&mut store, dir.path(), "a");
    store.hold_issue(&a, &a_held()).unwrap();
    let watched = Watched::new(
        std::sync::Arc::new(Mutex::new(crate::work::Host::default())),
        std::sync::Arc::new(|_, _| {}),
    );
    let pick = |picked: Vec<u8>| {
        vec![QuestionReply {
            multiple: false,
            options: 3,
            picked,
            own: None,
        }]
    };
    let first = store.shown_held_starts().unwrap().remove(0);
    let wait = first.question.wait;
    for wrong in [Vec::new(), vec![1, 2], vec![9]] {
        assert!(
            answer(&watched, &root, &first.id, wait, &pick(wrong))
                .await
                .is_err()
        );
    }
    answer(&watched, &root, &first.id, wait, &pick(vec![3]))
        .await
        .unwrap();
    let paused = watched.host().work().tree().held_starts.clone();
    assert!(paused[0].paused);
    // The question answered is gone, though the start waits on.
    let refused = answer(&watched, &root, &first.id, wait, &pick(vec![1]))
        .await
        .unwrap_err();
    assert_eq!(refused.code, Code::NotFound);
    let next = &paused[0];
    answer(
        &watched,
        &root,
        &next.id,
        next.question.wait,
        &pick(vec![1]),
    )
    .await
    .unwrap();
    assert!(watched.host().work().tree().held_starts.is_empty());
    let row = store.held_starts().unwrap().remove(0);
    assert_eq!(row.held.cleared().unwrap().unwrap().to.profile, id("work"));
}

#[tokio::test]
async fn the_queue_clears_a_short_issue_only_as_the_settings_or_the_user_say() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    let mut store = Store::open(&crate::delegation::app::database(&root)).unwrap();
    let a = queue(&mut store, dir.path(), "a");
    let watched = Watched::new(
        std::sync::Arc::new(Mutex::new(crate::work::Host::default())),
        std::sync::Arc::new(|_, _| {}),
    );
    let with = |guard: &str| {
        let mut settings = settings(guard);
        settings.profile = id("main");
        settings
    };
    let read = |home: Option<&str>, percent| {
        let account = Account {
            agent: Agent::Claude,
            home: home.map(Into::into),
        };
        let limits = vec![limit(
            Window::Session,
            percent,
            Some(tsumugi_model::time::now_ms() + 60_000),
        )];
        watched
            .usage_readings()
            .settle(&account, Instant::now(), Some(limits));
    };
    // Its account is being read: it is neither started nor asked about.
    watched.usage_readings().begin();
    let ask = with("");
    assert!(clear_queue(&watched, &root, &ask).await.unwrap().is_empty());
    assert!(store.held_starts().unwrap().is_empty());

    read(None, 86.0);
    read(Some("/work"), 0.0);
    assert!(clear_queue(&watched, &root, &ask).await.unwrap().is_empty());
    let first = store.held_starts().unwrap().remove(0);
    assert_eq!(first.held.standing, Standing::Asking);
    // Looked at again, the question stays the one that was asked.
    clear_queue(&watched, &root, &ask).await.unwrap();
    assert_eq!(store.held_starts().unwrap()[0].key, first.key);

    let pause = with("action = 'pause'");
    assert!(
        clear_queue(&watched, &root, &pause)
            .await
            .unwrap()
            .is_empty()
    );
    let paused = store.held_starts().unwrap().remove(0);
    assert_eq!(paused.held.standing, Standing::Paused);

    let mut let_go = paused.held.clone();
    let_go.standing = Standing::Cleared { moved: true };
    store.replace_held_start(paused.key, &let_go).unwrap();
    let cleared = clear_queue(&watched, &root, &ask).await.unwrap();
    let moved = cleared[&a].as_ref().unwrap();
    assert_eq!(moved.to.profile, id("work"));

    // By itself it goes on once its account has enough left again.
    store.hold_issue(&a, &a_held()).unwrap();
    read(None, 10.0);
    let cleared = clear_queue(&watched, &root, &ask).await.unwrap();
    assert_eq!(cleared[&a], None);

    store.hold_issue(&a, &a_held()).unwrap();
    read(None, 86.0);
    let fallback = with("action = 'fallback'");
    let cleared = clear_queue(&watched, &root, &fallback).await.unwrap();
    assert_eq!(cleared[&a].as_ref().unwrap().to.profile, id("work"));
}

#[tokio::test]
async fn a_request_goes_on_when_its_account_is_not_read_in_time() {
    let watched = Watched::new(
        std::sync::Arc::new(Mutex::new(crate::work::Host::default())),
        std::sync::Arc::new(|_, _| {}),
    );
    watched.usage_readings().begin();
    let settings = settings("");
    let dir = tempfile::tempdir().unwrap();
    let within = |until| {
        settled(
            &watched,
            dir.path(),
            &settings,
            (&settings.profile, None),
            None,
            |_| true,
            until,
        )
    };
    assert_eq!(within(Instant::now()).await, Verdict::Unread);
}

#[test]
fn parallel_work_can_hold_a_start() {
    let main = Reading::Reserved(
        vec![limit(Window::Session, 56., Some(NOW + 10))],
        25.,
        1,
        None,
    );
    assert!(matches!(
        judged(&settings("action = 'fallback'"), main.clone(), session(0.)),
        Verdict::Move(_)
    ));
    let shortage = held(judged(&settings(""), main, session(0.))).short;
    assert_eq!(shortage.left, 19);
    assert!(shortage.says().contains("44.0% - 25.0% reserved for 1"));
}

#[test]
fn tier_choices_precede_defaults_and_keep_their_own_launch() {
    let s = settings(
        "fallback_profiles=['twin','gone','work','codex']\n[[presets]]\nname='review'\n[[presets.fallbacks]]\nprofile='codex'\nmodel='astra'\neffort='low'",
    );
    let mut ask = held(judge(
        &s,
        (&id("main"), None),
        Some("review"),
        |_| true,
        |p, _| {
            if p.id == id("main") {
                session(99.)
            } else {
                Reading::Unknown
            }
        },
        NOW,
    ));
    assert_eq!(ask.choices().len(), 4);
    ask.standing = ask.chosen(1).unwrap();
    let launch = ask.cleared().unwrap().unwrap().launch();
    assert_eq!(launch.model.as_deref(), Some("astra"));
    assert_eq!(launch.effort.as_deref(), Some("low"));
    ask.standing = ask.chosen(2).unwrap();
    let launch = ask.cleared().unwrap().unwrap().launch();
    assert_eq!(launch.profile.as_deref(), Some("work"));
    assert_eq!((launch.model, launch.effort), (None, None));
}
#[test]
fn skips_short_candidates_and_waits_for_the_first_usable_account() {
    let s = settings("action='fallback'\nfallback_profiles=['codex']");
    let run = |last: Reading| {
        judge(
            &s,
            (&id("main"), None),
            None,
            |_| true,
            |p, _| match p.id.as_str() {
                "main" => session(99.),
                "work" => Reading::Known(vec![
                    limit(Window::Week, 99., Some(NOW + 7)),
                    limit(Window::Session, 99., Some(NOW + 1)),
                ]),
                _ => last.clone(),
            },
            NOW,
        )
    };
    assert!(matches!(run(session(10.)),Verdict::Move(m) if m.to.profile==id("codex")));
    let mut previous = held(run(session(98.)));
    assert_eq!(previous.short.resets_ms, Some(NOW + 7));
    previous.short.resets_ms = Some(NOW + 10);
    assert!(again(&previous, &run(session(98.)), NOW).is_some());
}

#[test]
fn an_unlisted_model_is_skipped_when_the_account_has_answered() {
    let mut catalog = tsumugi_model::ModelCatalog::default();
    let profile = id("work");
    catalog.configure(
        vec![tsumugi_model::Asked {
            profile: profile.clone(),
            agent: Agent::Claude,
            home: None,
            through: String::new(),
        }],
        profile.clone(),
    );
    let to = Alternative {
        profile,
        label: "Work".into(),
        model: Some("gone".into()),
        effort: None,
        automatic: false,
    };
    assert!(to.offered(&catalog, ""));
    let generation = catalog.to_ask()[0].1;
    catalog.learn(
        generation,
        vec![tsumugi_model::ProviderModel {
            id: "opus".into(),
            ..Default::default()
        }],
    );
    assert!(!to.offered(&catalog, ""));
}

#[test]
fn a_candidates_cost_and_running_reservations_must_both_fit() {
    let s = settings("");
    let run = |cost| {
        let mut limits = vec![
            limit(Window::Session, 70., None),
            limit(Window::Week, 85., None),
        ];
        forecast(&mut limits, cost);
        held(judged(
            &s,
            session(95.),
            Reading::Reserved(limits, 5., 1, None),
        ))
        .alternative
    };
    assert_eq!(run((5., 5.)).len(), 1);
    assert!(run((5.1, 0.)).is_empty());
    assert!(run((0., 5.1)).is_empty());
}

#[test]
fn each_start_and_fallback_uses_its_own_agent_reserve() {
    let s = settings(
        "fallback_profiles=['codex']\n[[governor.usage_guard.agents]]\nagent='codex'\nsession_min_left_pct=0",
    );
    assert_eq!(
        judge(
            &s,
            (&id("codex"), None),
            None,
            |_| true,
            |_, _| session(95.),
            NOW
        ),
        Verdict::Go
    );
    let ask = held(judged(&s, session(95.), session(95.)));
    assert_eq!(ask.short.keep, 20);
    assert_eq!(ask.alternative.len(), 1);
    assert_eq!(ask.alternative[0].profile, id("codex"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_review_reads_history_off_the_runtime_once_per_account_even_across_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let _store =
        crate::delegation::store::tests::prepared_at(&crate::delegation::app::database(root));
    let watched = Watched::new(
        std::sync::Arc::new(Mutex::new(crate::work::Host::default())),
        std::sync::Arc::new(|_, _| {}),
    );
    let settings = settings("action = 'fallback'");
    let readings = watched.usage_readings();
    readings.begin();
    for (home, percent) in [(None, 86.), (Some("/work".into()), 0.)] {
        readings.settle(
            &Account {
                agent: Agent::Claude,
                home,
            },
            Instant::now(),
            Some(vec![limit(
                Window::Session,
                percent,
                Some(tsumugi_model::time::now_ms() + 60_000),
            )]),
        );
    }
    let mut review = Review::new(&watched, root, &settings);
    for name in ["main", "twin", "main"] {
        let Verdict::Move(moved) = review.verdict((&id(name), None), None, |_| true).await else {
            panic!("expected a fallback for {name}");
        };
        assert_eq!(moved.to.profile, id("work"));
    }
    assert_eq!(review.reports.reads.len(), 2);
    assert!(
        review
            .reports
            .reads
            .iter()
            .all(|thread| *thread != std::thread::current().id())
    );
}

#[test]
fn a_tidy_is_kept_off_a_spent_account_whether_or_not_the_usage_guard_is_on() {
    for (guard, holds_what_is_kept) in [("enabled = false", false), ("enabled = true", true)] {
        let settings = unattended(&settings(&format!("{guard}\naction = 'pause'")));
        let verdict = |percent| judged(&settings, session(percent), session(100.));
        assert!(matches!(verdict(100.), Verdict::Hold { .. }), "{guard}");
        assert!(matches!(verdict(50.), Verdict::Go), "{guard}");
        // 10% left, under the 20% the guard keeps.
        assert_eq!(
            matches!(verdict(90.), Verdict::Hold { .. }),
            holds_what_is_kept,
            "{guard}"
        );
    }
}
