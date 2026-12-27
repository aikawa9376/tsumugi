use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn key(commit: &str) -> Key {
    Key {
        primary: "/r/api".into(),
        commit: commit.into(),
    }
}

fn passing(commit: &str) -> Report {
    Report {
        commit: commit.into(),
        passed: true,
        exit: Some(0),
        failed: Vec::new(),
        known: Vec::new(),
        terminal: None,
        tail: String::new(),
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[tokio::test]
async fn readiness_reads_the_gate_verdict_for_the_repository_and_commit_after_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let gate = Gate::default();
    let checked = key("abc");
    let other_repository = Key {
        primary: "/elsewhere/api".into(),
        ..checked.clone()
    };
    let terminal = tsumugi_model::TerminalResourceId::new();
    let failed = Report {
        passed: false,
        terminal: Some(terminal.to_string()),
        ..passing("abc")
    };
    assert_eq!(gate.status(root.path(), &checked), Ok(GateStatus::NeverRun));
    assert!(gate.require_pass(root.path(), &checked).is_err());
    keep_status(root.path(), &checked, &Ok(failed)).unwrap();
    assert_eq!(
        Gate::default().status(root.path(), &checked),
        Ok(GateStatus::Failed {
            terminal: Some(terminal)
        })
    );
    for other in [key("abcd"), other_repository] {
        assert_eq!(gate.status(root.path(), &other), Ok(GateStatus::NeverRun));
        assert!(gate.require_pass(root.path(), &other).is_err());
    }
    keep_status(root.path(), &checked, &Ok(passing("abc"))).unwrap();
    assert_eq!(gate.status(root.path(), &checked), Ok(GateStatus::Passed));
    assert!(Gate::default().require_pass(root.path(), &checked).is_ok());
}

#[tokio::test]
async fn readiness_reads_an_active_rerun_over_the_previous_gate_verdict() {
    let root = tempfile::tempdir().unwrap();
    let environment = crate::environment::Environment::at("test", root.path()).unwrap();
    let folder = environment.root.join("data/gate");
    let gate = Gate::default();
    let checked = key("abc");
    keep_status(&folder, &checked, &Ok(passing("abc"))).unwrap();

    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let (seen, held) = (started.clone(), release.clone());
    let run = gate.request(checked.clone(), PATIENCE, move || async move {
        seen.notify_one();
        held.notified().await;
        Ok(passing("abc"))
    });
    let check = async {
        started.notified().await;
        assert_eq!(gate.status(&folder, &checked), Ok(GateStatus::Running));
        assert!(
            gate.require_pass(&folder, &checked)
                .unwrap_err()
                .contains("still active")
        );
        release.notify_one();
    };
    let (answer, _) =
        crate::environment::run(Some(environment), async { tokio::join!(run, check) }).await;
    assert_eq!(answer.progress, Progress::Done(Ok(passing("abc"))));
}

#[test]
fn the_failed_tests_are_read_from_what_the_common_runners_print() {
    let log = "running 3 tests\n\
               test a::ok ... ok\n\
               test a::dns_lookup ... FAILED\n\
               test b::real_bug ... FAILED\n\
               test a::dns_lookup ... FAILED\n\
               --- FAIL: TestGo (0.01s)\n\
               not ok 4 - tap case\n";
    assert_eq!(
        failed_tests(log),
        ["a::dns_lookup", "b::real_bug", "TestGo", "4 - tap case"]
    );
}

#[test]
fn a_command_that_succeeds_passes_whatever_its_output_says() {
    let (passed, failed, known) = judge(0, "test x ... FAILED\n", &words(&["x"]));
    assert!(passed);
    assert!(failed.is_empty() && known.is_empty());
}

#[test]
fn a_command_that_fails_only_in_known_tests_passes_and_names_them() {
    let log = "test net::dns_lookup ... FAILED\ntest net::proxy ... FAILED\n";
    let (passed, failed, known) = judge(101, log, &words(&["dns_lookup", "proxy"]));
    assert!(passed);
    assert!(failed.is_empty());
    assert_eq!(known, ["net::dns_lookup", "net::proxy"]);
}

#[test]
fn one_failure_that_is_not_known_fails_the_gate() {
    let log = "test net::dns_lookup ... FAILED\ntest core::real_bug ... FAILED\n";
    let (passed, failed, known) = judge(101, log, &words(&["dns_lookup"]));
    assert!(!passed);
    assert_eq!(failed, ["core::real_bug"]);
    assert_eq!(known, ["net::dns_lookup"]);
}

#[test]
fn an_unexpected_failure_before_the_output_tail_fails_the_gate() {
    let root = tempfile::tempdir().unwrap();
    let plan = Plan {
        commit: "abc".into(),
        work: root.path().into(),
        log: root.path().join("log"),
        status: root.path().join("status"),
        env: Vec::new(),
        command: Vec::new(),
    };
    let gate = RepositoryGate {
        known_failures: words(&["dns_lookup"]),
        ..Default::default()
    };
    let padding = "running\n".repeat(40_000);
    let log = format!("test real_bug ... FAILED\n{padding}test dns_lookup ... FAILED\n");
    std::fs::write(&plan.log, log).unwrap();

    let report = conclude(&plan, &gate, Some(101), None).unwrap();
    assert!(!report.passed);
    assert_eq!(report.failed, ["real_bug"]);
    assert_eq!(report.known, ["dns_lookup"]);
    assert!(!report.tail.contains("real_bug"));
}

#[test]
fn a_failure_that_names_no_test_is_never_known() {
    let (passed, failed, known) = judge(2, "error: could not compile\n", &words(&["error"]));
    assert!(!passed);
    assert!(failed.is_empty() && known.is_empty());
}

#[test]
fn an_empty_known_word_excuses_nothing() {
    let (passed, ..) = judge(1, "test a ... FAILED\n", &words(&[""]));
    assert!(!passed);
}

#[test]
fn the_tail_is_the_last_lines() {
    assert_eq!(tail("a\nb\nc\nd", 2), "c\nd");
    assert_eq!(tail("a", 5), "a");
}

#[test]
fn the_command_is_run_in_a_subshell_that_keeps_its_status_in_a_file() {
    let text = script("just ci");
    assert!(text.contains("( just ci\n )"));
    assert!(text.contains("$TSUMUGI_GATE_STATUS"));
    assert!(text.contains("tee \"$TSUMUGI_GATE_LOG\""));
}

#[tokio::test]
async fn a_second_ask_for_the_commit_being_checked_joins_the_run_and_does_not_start_another() {
    let gate = Arc::new(Gate::default());
    let runs = Arc::new(AtomicUsize::new(0));
    let release = Arc::new(tokio::sync::Notify::new());
    let ask = |gate: Arc<Gate>| {
        let (runs, release) = (runs.clone(), release.clone());
        tokio::spawn(async move {
            gate.request(key("abc"), Duration::from_secs(5), move || async move {
                runs.fetch_add(1, Ordering::SeqCst);
                release.notified().await;
                Ok(passing("abc"))
            })
            .await
        })
    };
    let first = ask(gate.clone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = ask(gate.clone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    release.notify_one();

    let (first, second) = (first.await.unwrap(), second.await.unwrap());

    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(!first.joined && second.joined);
    assert_eq!(first.progress, Progress::Done(Ok(passing("abc"))));
    assert_eq!(second.progress, first.progress);
}

#[tokio::test]
async fn an_ask_for_another_commit_waits_until_the_run_before_it_has_ended() {
    let gate = Arc::new(Gate::default());
    let order = Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Notify::new());
    let slow = {
        let (gate, order, release) = (gate.clone(), order.clone(), release.clone());
        tokio::spawn(async move {
            gate.request(key("one"), Duration::from_secs(5), move || async move {
                order.lock().unwrap().push("one starts");
                release.notified().await;
                order.lock().unwrap().push("one ends");
                Ok(passing("one"))
            })
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let waiting = {
        let (gate, order) = (gate.clone(), order.clone());
        tokio::spawn(async move {
            gate.request(key("two"), Duration::from_secs(5), move || async move {
                order.lock().unwrap().push("two starts");
                Ok(passing("two"))
            })
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Nothing of the second has run while the first holds the gate.
    assert_eq!(*order.lock().unwrap(), ["one starts"]);
    assert_eq!(gate.pending(), 2);
    release.notify_one();

    slow.await.unwrap();
    waiting.await.unwrap();

    assert_eq!(
        *order.lock().unwrap(),
        ["one starts", "one ends", "two starts"]
    );
    assert_eq!(gate.pending(), 0);
}

#[tokio::test]
async fn an_ask_that_waits_too_long_is_told_how_far_the_run_has_got_and_the_run_goes_on() {
    let gate = Arc::new(Gate::default());
    let release = Arc::new(tokio::sync::Notify::new());
    let held = release.clone();
    let early = gate
        .request(key("abc"), Duration::from_millis(50), move || async move {
            held.notified().await;
            Ok(passing("abc"))
        })
        .await;
    assert_eq!(early.progress, Progress::Running);
    assert_eq!(told(&key("abc"), &early)["state"], "running");

    release.notify_one();
    // Asking again joins the run that went on.
    let later = gate
        .request(key("abc"), Duration::from_secs(5), || async {
            Err("started a second run".to_string())
        })
        .await;
    assert!(later.joined || matches!(later.progress, Progress::Done(Err(_))));
    if later.joined {
        assert_eq!(later.progress, Progress::Done(Ok(passing("abc"))));
    }
}

#[tokio::test]
async fn once_a_run_has_ended_the_next_ask_for_the_same_commit_runs_again() {
    let gate = Gate::default();
    let runs = Arc::new(AtomicUsize::new(0));
    for _ in 0..2 {
        let counted = runs.clone();
        let answer = gate
            .request(key("abc"), Duration::from_secs(5), move || async move {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(passing("abc"))
            })
            .await;
        assert!(!answer.joined);
    }
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[test]
fn the_answer_says_how_the_commit_stands() {
    let done = Answer {
        progress: Progress::Done(Ok(passing("abc"))),
        joined: true,
    };
    let told = told(&key("abc"), &done);
    assert_eq!(told["state"], "done");
    assert_eq!(told["report"]["passed"], true);
    assert_eq!(told["joined"], true);
    let queued = Answer {
        progress: Progress::Queued { ahead: 2 },
        joined: false,
    };
    assert_eq!(told_of(&queued)["ahead"], 2);
    let failed = Answer {
        progress: Progress::Done(Err("no shell".into())),
        joined: false,
    };
    assert_eq!(told_of(&failed)["error"], "no shell");
}

fn told_of(answer: &Answer) -> serde_json::Value {
    told(&key("abc"), answer)
}

#[tokio::test]
async fn a_failed_rerun_cannot_leave_a_pass_even_if_the_verdict_cannot_be_saved() {
    let root = tempfile::tempdir().unwrap();
    let checked = key("abc");
    keep_status(root.path(), &checked, &Ok(passing("abc"))).unwrap();
    let path = status_path(root.path(), &checked);
    let result = rerun(root.path(), &checked, || async {
        assert!(!path.exists());
        std::fs::create_dir(&path).unwrap();
        Err("failed".into())
    })
    .await;
    assert_eq!(result, Err("failed".into()));
    std::fs::remove_dir(path).unwrap();
    assert!(Gate::default().require_pass(root.path(), &checked).is_err());
}

#[tokio::test]
async fn a_rerun_that_cannot_clear_the_verdict_stops_before_the_command() {
    let root = tempfile::tempdir().unwrap();
    let checked = key("abc");
    std::fs::create_dir_all(status_path(root.path(), &checked)).unwrap();
    assert!(
        rerun(root.path(), &checked, || async {
            panic!("ran without clearing the verdict")
        })
        .await
        .is_err()
    );
}

#[tokio::test]
async fn queued_runs_follow_admission_order_and_count_only_unfinished_predecessors() {
    let gate = Gate::default();
    let (release, held) = tokio::sync::oneshot::channel();
    let (finish, waiting) = tokio::sync::oneshot::channel();
    let order = Arc::new(Mutex::new(Vec::new()));
    let ask = |name: &'static str, hold: Option<tokio::sync::oneshot::Receiver<()>>| {
        let order = order.clone();
        gate.request(key(name), PATIENCE, move || async move {
            order.lock().unwrap().push(name);
            if let Some(hold) = hold {
                hold.await.unwrap();
            }
            Ok(passing(name))
        })
    };
    let check = async {
        let ahead = || async {
            let answer = gate
                .request(key("three"), Duration::ZERO, || async {
                    panic!("third request was lost")
                })
                .await;
            assert!(answer.joined);
            answer.progress
        };
        assert_eq!(ahead().await, Progress::Queued { ahead: 2 });
        release.send(()).unwrap();
        while gate.pending() == 3 {
            tokio::task::yield_now().await;
        }
        assert_eq!(ahead().await, Progress::Queued { ahead: 1 });
        finish.send(()).unwrap();
    };
    tokio::join!(biased;
        ask("one", Some(held)),
        ask("two", Some(waiting)),
        ask("three", None),
        check,
    );
    assert_eq!(*order.lock().unwrap(), ["one", "two", "three"]);
}

#[tokio::test]
async fn environments_share_one_turn_but_never_join_or_read_each_others_runs() {
    use crate::environment::{Environment, run};
    let root = tempfile::tempdir().unwrap();
    let a = Environment::at("first", root.path()).unwrap();
    let b = Environment::at("second", root.path()).unwrap();
    let gate = Gate::default();
    let (release, held) = tokio::sync::oneshot::channel();
    let first = run(
        Some(a),
        gate.request(key("abc"), PATIENCE, move || async move {
            held.await.unwrap();
            Err("first log".into())
        }),
    );
    let second = run(Some(b), async {
        assert_eq!(
            gate.status(&folder(), &key("abc")),
            Ok(GateStatus::NeverRun)
        );
        let answer = gate
            .request(key("abc"), Duration::ZERO, || async { Ok(passing("abc")) })
            .await;
        assert!(!answer.joined);
        assert_eq!(answer.progress, Progress::Queued { ahead: 1 });
        release.send(()).unwrap();
        gate.request(key("abc"), PATIENCE, || async { panic!("lost run") })
            .await
    });
    let (first, second) = tokio::join!(biased; first, second);
    assert_eq!(first.progress, Progress::Done(Err("first log".into())));
    assert_eq!(second.progress, Progress::Done(Ok(passing("abc"))));
}
