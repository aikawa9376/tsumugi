//! Issues run on the work host, even without an open window.

use std::io::{BufRead, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::isolated::{Hosts, isolated};
use tsumugi_host::delegation::protocol::{self as delegation, Command, Start};
use tsumugi_host::settings::Tier;
use tsumugi_model::{LocalIssue, LocalIssueState, NewLocalIssue, SessionId, TryAs};
use tsumugi_protocol::{Answer, Ask, Event, Request, SPOKEN, WorkSnapshot, decode, encode};

fn link(root: &Path) -> std::io::BufReader<UnixStream> {
    let stream = UnixStream::connect(root.join("work.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let mut reader = std::io::BufReader::new(stream);
    let mut hello = String::new();
    reader.read_line(&mut hello).unwrap();
    reader
        .get_mut()
        .write_all(
            encode(&Request::Hello {
                versions: SPOKEN.to_vec(),
            })
            .as_bytes(),
        )
        .unwrap();
    loop {
        if matches!(event(&mut reader), Event::Snapshot(_)) {
            return reader;
        }
    }
}

fn event(reader: &mut std::io::BufReader<UnixStream>) -> Event {
    let mut line = String::new();
    assert!(
        reader.read_line(&mut line).unwrap() > 0,
        "the host disconnected"
    );
    decode(&line).unwrap()
}

fn ask(reader: &mut std::io::BufReader<UnixStream>, ask: Ask) -> Answer {
    reader
        .get_mut()
        .write_all(
            encode(&Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            })
            .as_bytes(),
        )
        .unwrap();
    loop {
        if let Event::Answer { asked: 1, answer } = event(reader) {
            return answer;
        }
    }
}

fn waiting_for(
    reader: &mut std::io::BufReader<UnixStream>,
    ready: impl Fn(&[LocalIssue]) -> bool,
) -> Vec<LocalIssue> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let issues = snapshot(reader).tree.local_issues;
        if ready(&issues) {
            return issues;
        }
        assert!(
            Instant::now() < deadline,
            "issues did not progress: {issues:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn snapshot(reader: &mut std::io::BufReader<UnixStream>) -> WorkSnapshot {
    reader
        .get_mut()
        .write_all(encode(&Request::Snapshot).as_bytes())
        .unwrap();
    loop {
        if let Event::Snapshot(work) = event(reader) {
            return *work;
        }
    }
}

#[test]
fn a_task_worker_choice_applies_to_fresh_supervised_launches_by_its_leader() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let agent = root.join("agent.sh");
    std::fs::write(
        &agent,
        r#"profile=$1
runs=$2
shift 2
case " $* " in
  ' app-server ')
    read -r request
    printf '{"id":"tsumugi-init","result":{}}\n'
    read -r request
    read -r request
    case "$request" in
      *model/list*) printf '{"id":"tsumugi-query","result":{"data":[{"id":"%s-model","displayName":"Test model"}]}}\n' "$profile" ;;
      *config/read*) printf '{"id":"tsumugi-query","result":{"config":{}}}\n' ;;
      *) printf '{"id":"tsumugi-query","result":{}}\n' ;;
    esac
    ;;
  *' --no-alt-screen '*)
    printf '%s\n%s\n' "$TSUMUGI_DELEGATION_ROOT" "$TSUMUGI_DELEGATION_TOKEN" > "$runs/$profile.session"
    printf '%s\n' "$@" > "$runs/$profile.args"
    mv "$runs/$profile.args" "$runs/$profile"
    exec sleep 600
    ;;
  *) printf '[]\n' ;;
esac
"#,
    )
    .unwrap();
    let config = root.join("config/tsumugi");
    std::fs::create_dir_all(&config).unwrap();
    let profile = |id: &str| {
        format!(
            "[[profiles]]\nid = \"{id}\"\nagent = \"codex\"\n[profiles.codex]\nmodel = \"{id}-configured\"\n[profiles.launch]\ncommand = [\"/bin/sh\", \"{}\", \"{id}\", \"{}\"]\nvia_shell = false\n",
            agent.display(),
            root.display(),
        )
    };
    std::fs::write(
        config.join("settings.toml"),
        format!(
            "profile = \"usual\"\n[worker_tiers.light]\nprofile = \"usual\"\nmodel = \"usual-model\"\n{}{}{}",
            profile("usual"),
            profile("review"),
            profile("implement"),
        ),
    )
    .unwrap();
    hosts.run(&["terminal", "list", "--json"]);
    let mut window = link(root);
    let deadline = Instant::now() + Duration::from_secs(20);
    let catalog = loop {
        let catalog = snapshot(&mut window).profile_models;
        if ["usual", "review", "implement"].iter().all(|id| {
            catalog
                .iter()
                .any(|p| p.profile.as_str() == *id && p.models.is_some())
        }) {
            break catalog;
        }
        assert!(
            Instant::now() < deadline,
            "no models from the work host: {catalog:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        catalog
            .iter()
            .any(|p| p.default && p.profile.as_str() == "usual")
    );
    let project = SessionId::new().to_string();
    assert_eq!(
        ask(
            &mut window,
            Ask::CreateProject {
                id: project.clone(),
                name: "Example".into(),
                description: String::new(),
            }
        ),
        Answer::Done
    );
    let task = |title: &str| NewLocalIssue {
        id: SessionId::new().to_string(),
        dir: Default::default(),
        title: title.into(),
        body: "Read the project.".into(),
        project: Some(project.clone()),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
    };
    let selected = task("Review");
    assert!(matches!(
        ask(&mut window, Ask::StartTask {
            issue: selected.clone(),
            launch: TryAs::parse("review:usual-model").unwrap(),
            worker: TryAs::default(),
        }),
        Answer::Failed { text } if text.contains("does not list the model")
    ));
    assert!(matches!(
        ask(&mut window, Ask::StartTask {
            issue: selected.clone(),
            launch: TryAs::default(),
            worker: TryAs::parse("implement:usual-model").unwrap(),
        }),
        Answer::Failed { text } if text.contains("does not list the model")
    ));
    assert_eq!(
        ask(
            &mut window,
            Ask::StartTask {
                issue: selected.clone(),
                launch: TryAs::parse("review:review-model").unwrap(),
                worker: TryAs::parse("implement:implement-model").unwrap(),
            }
        ),
        Answer::Done
    );
    let saved = task("Saved");
    assert_eq!(
        ask(&mut window, Ask::CreateLocalIssue(saved.clone())),
        Answer::Done
    );
    let issues = waiting_for(&mut window, |issues| {
        issues.len() == 2 && root.join("review").exists()
    });
    let selected_dir = issues
        .iter()
        .find(|i| i.id == selected.id)
        .unwrap()
        .dir
        .clone();
    let saved_dir = issues
        .iter()
        .find(|i| i.id == saved.id)
        .unwrap()
        .dir
        .clone();
    assert_eq!(issues[1].state, LocalIssueState::Open);
    assert!(!root.join("usual").exists());
    let bot = hosts.run(&[
        "bot",
        "create",
        "--project",
        &project,
        "--name",
        "Reviewer",
        "--json",
    ]);
    let bot_id = &bot["result"]["bot"]["id"];
    let started = hosts.run(&[
        "issue",
        "start",
        &saved.id,
        "--profile",
        "usual",
        "--worker-profile",
        "usual",
        "--worker-model",
        "usual-model",
        "--bot",
        "Reviewer",
        "--json",
    ]);
    assert_eq!(started["result"]["issue"]["id"], saved.id);
    assert_eq!(started["result"]["issue"]["state"], "queued");
    assert_eq!(&started["result"]["issue"]["bot"], bot_id);
    waiting_for(&mut window, |_| root.join("usual").exists());
    for (profile, model) in [("review", "review-model"), ("usual", "usual-configured")] {
        let args = std::fs::read_to_string(root.join(profile)).unwrap();
        assert!(args.contains(&format!("--model\n{model}\n")), "{args}");
        assert!(args.contains("--sandbox\nread-only\n"), "{args}");
    }

    let credential =
        |profile| std::fs::read_to_string(root.join(format!("{profile}.session"))).unwrap();
    let leader = credential("review");
    let default_leader = credential("usual");
    std::fs::remove_file(root.join("usual")).unwrap();
    let configured = hosts.run(&[
        "issue",
        "start",
        "--project",
        &project,
        "--title",
        "Configured",
        "--body",
        "Read the project.",
        "--worker-profile",
        "implement",
        "--bot",
        "Reviewer",
        "--json",
    ]);
    let configured = &configured["result"]["issue"];
    assert_eq!(configured["state"], "queued");
    assert_eq!(configured["project"], project);
    assert_eq!(&configured["bot"], bot_id);
    let issues = waiting_for(&mut window, |_| root.join("usual").exists());
    let configured_dir = issues
        .iter()
        .find(|i| i.id == configured["id"].as_str().unwrap())
        .unwrap()
        .dir
        .clone();
    let configured_leader = credential("usual");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut start_worker = |caller: &str, start: Start, profile: &str, model: &str| {
        let output = root.join(profile);
        if output.exists() {
            std::fs::remove_file(&output).unwrap();
        }
        let (socket_root, token) = caller.trim_end().split_once('\n').unwrap();
        rt.block_on(delegation::ask(
            Path::new(socket_root),
            token,
            Command::StartSession(start),
            None,
        ))
        .unwrap();
        waiting_for(&mut window, |_| output.exists());
        let args = std::fs::read_to_string(output).unwrap();
        assert!(args.contains(&format!("--model\n{model}\n")), "{args}");
        assert!(!args.contains("--sandbox\nread-only\n"), "{args}");
    };
    let work_dir = selected_dir.join("repo");
    std::fs::create_dir(&work_dir).unwrap();
    let worker: Start = serde_json::from_value(serde_json::json!({
        "prompt": "Work on the task",
        "dir": work_dir,
        "supervised": true,
    }))
    .unwrap();
    let supervised = worker.clone();
    let tiered = Start {
        tier: Some(Tier::Light),
        ..worker.clone()
    };
    // A worker that names no launch of its own gets its task's.
    start_worker(&leader, worker.clone(), "implement", "implement-model");
    // One that names an agent, profile and model keeps them, and so does one
    // that names a tier, which the settings say what it starts.
    start_worker(
        &leader,
        Start {
            agent: Some(tsumugi_model::Agent::Codex),
            profile: Some("review".parse().unwrap()),
            model: Some("review-model".into()),
            ..worker
        },
        "review",
        "review-model",
    );
    start_worker(&leader, tiered.clone(), "usual", "usual-model");
    start_worker(
        &leader,
        Start {
            supervised: false,
            ..tiered.clone()
        },
        "usual",
        "usual-model",
    );
    start_worker(
        &leader,
        Start {
            dir: Some(saved_dir.clone()),
            ..tiered.clone()
        },
        "usual",
        "usual-model",
    );
    start_worker(
        &default_leader,
        Start {
            dir: Some(saved_dir),
            ..tiered.clone()
        },
        "usual",
        "usual-model",
    );
    start_worker(
        &configured_leader,
        Start {
            dir: Some(configured_dir.clone()),
            ..tiered
        },
        "usual",
        "usual-model",
    );
    start_worker(
        &configured_leader,
        Start {
            dir: Some(configured_dir),
            ..supervised
        },
        "implement",
        "implement-configured",
    );
}

#[test]
fn saved_issues_wait_for_start_then_run_in_order_and_survive_a_work_host_restart() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let agent = root.join("agent.sh");
    let runs = root.join("runs");
    let release = root.join("release");
    let finished = root.join("finished");
    std::fs::write(
        &agent,
        format!(
            "case \" $* \" in *' --plugin-dir '*) ;; *) printf '[]\\n'; exit 0;; esac\n\
         printf '%s ' \"$@\" | tr '\\n' ' ' >> '{}'\necho >> '{}'\n\
         printf '\\033]7501;state=working\\033\\\\'\n\
         while [ ! -f '{}' ]; do sleep 0.05; done\n\
         printf '\\033]7501;state=done\\033\\\\'\necho done >> '{}'\nexec sleep 600\n",
            runs.display(),
            runs.display(),
            release.display(),
            finished.display(),
        ),
    )
    .unwrap();
    let config = root.join("config/tsumugi");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("settings.toml"), format!(
        "profile = \"fake\"\n[[profiles]]\nid = \"fake\"\nagent = \"claude\"\n[profiles.launch]\ncommand = [\"/bin/sh\", \"{}\"]\nvia_shell = false\n",
        agent.display(),
    )).unwrap();
    hosts.run(&["terminal", "list", "--json"]);
    let mut connection = link(root);
    let mut ids = Vec::new();
    for title in ["first request", "second request"] {
        let issue = NewLocalIssue {
            id: SessionId::new().to_string(),
            dir: root.into(),
            title: title.into(),
            body: "Do the requested work.".into(),
            project: None,
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        };
        ids.push(issue.id.clone());
        assert_eq!(
            ask(&mut connection, Ask::CreateLocalIssue(issue)),
            Answer::Done
        );
    }
    let saved = waiting_for(&mut connection, |issues| issues.len() == 2);
    assert!(
        saved
            .iter()
            .all(|issue| issue.state == LocalIssueState::Open && issue.session.is_none())
    );
    assert!(!runs.exists());
    for id in ids {
        assert_eq!(
            ask(&mut connection, Ask::StartLocalIssue { id }),
            Answer::Done
        );
    }
    let first = waiting_for(&mut connection, |issues| {
        issues.len() == 2 && issues[0].state == LocalIssueState::Running
    });
    assert_eq!(first[1].state, LocalIssueState::Queued);
    let session = first[0].session.clone();
    assert!(session.is_some());
    drop(connection);
    let restarted = isolated(root).args(["host", "restart"]).output().unwrap();
    assert!(
        restarted.status.success(),
        "{}",
        String::from_utf8_lossy(&restarted.stderr)
    );
    let mut connection = link(root);
    let resumed = waiting_for(&mut connection, |issues| {
        issues.len() == 2 && issues[0].state == LocalIssueState::Running
    });
    assert_eq!(resumed[0].session, session);
    assert_eq!(resumed[1].state, LocalIssueState::Queued);
    assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
    // No window connection is needed for either issue to finish and the
    // next one to start.
    drop(connection);
    std::fs::write(&release, "continue").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while std::fs::read_to_string(&finished)
        .unwrap_or_default()
        .matches("done\n")
        .count()
        < 2
    {
        assert!(Instant::now() < deadline, "the agents did not finish");
        std::thread::sleep(Duration::from_millis(25));
    }
    let mut connection = link(root);
    let done = waiting_for(&mut connection, |issues| {
        issues.len() == 2 && issues.iter().all(|i| i.state == LocalIssueState::Done)
    });
    assert_ne!(done[0].session, done[1].session);
    let launches = std::fs::read_to_string(&runs).unwrap();
    let launches: Vec<_> = launches.lines().collect();
    assert_eq!(launches.len(), 2);
    assert!(launches[0].contains("first request"));
    assert!(launches[1].contains("second request"));

    let id = done[0].id.clone();
    assert_eq!(
        ask(&mut connection, Ask::ReopenLocalIssue { id: id.clone() }),
        Answer::Done
    );
    let reopened = waiting_for(&mut connection, |issues| {
        issues[0].state == LocalIssueState::Open
    });
    assert!(reopened[0].session.is_none());
    assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 2);
    assert_eq!(
        ask(&mut connection, Ask::CloseLocalIssue { id: id.clone() }),
        Answer::Done
    );
    waiting_for(&mut connection, |issues| {
        issues[0].state == LocalIssueState::Closed
    });
    assert_eq!(
        ask(&mut connection, Ask::ReopenLocalIssue { id: id.clone() }),
        Answer::Done
    );
    assert_eq!(
        ask(&mut connection, Ask::DoneLocalIssue { id: id.clone() }),
        Answer::Done
    );
    waiting_for(&mut connection, |issues| {
        issues[0].state == LocalIssueState::Done
    });
    assert_eq!(
        ask(&mut connection, Ask::DeleteLocalIssue { id }),
        Answer::Done
    );
    waiting_for(&mut connection, |issues| {
        issues.len() == 1 && issues[0].id == done[1].id
    });
    assert_eq!(
        ask(
            &mut connection,
            Ask::DeleteLocalIssue {
                id: done[1].id.clone()
            }
        ),
        Answer::Done
    );
    waiting_for(&mut connection, |issues| issues.is_empty());
    drop(connection);
    let restarted = isolated(root).args(["host", "restart"]).output().unwrap();
    assert!(restarted.status.success());
    let mut connection = link(root);
    waiting_for(&mut connection, |issues| issues.is_empty());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        connection
            .get_mut()
            .write_all(encode(&Request::Snapshot).as_bytes())
            .unwrap();
        let work = loop {
            if let Event::Snapshot(work) = event(&mut connection) {
                break work;
            }
        };
        if work.tree.listed.as_ref().is_some_and(|listed| {
            done.iter().all(|issue| {
                listed
                    .sessions
                    .iter()
                    .any(|session| Some(&session.id) == issue.session.as_ref())
            })
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "deleting issues must leave their sessions intact"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn the_issue_command_changes_the_queue_the_running_work_host_owns() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    hosts.run(&["terminal", "list", "--json"]);
    let mut window = link(root);
    let dir = root.to_str().unwrap();
    let created = hosts.run(&[
        "issue",
        "create",
        "--title",
        "Check the docs",
        "--body",
        "Read them.",
        "--dir",
        dir,
        "--json",
    ]);
    assert_eq!(created["ok"], true);
    assert_eq!(created["result"]["issue"]["number"], 1);
    assert_eq!(created["result"]["issue"]["state"], "open");
    // The window learns of it without being asked.
    waiting_for(&mut window, |issues| {
        issues.len() == 1 && issues[0].title == "Check the docs"
    });

    let closed = hosts.run(&["issue", "close", "1", "--json"]);
    assert_eq!(closed["result"]["issue"]["state"], "closed");
    waiting_for(&mut window, |issues| {
        issues[0].state == LocalIssueState::Closed
    });
    let listed = hosts.run(&["issue", "list", "--state", "closed", "--dir", dir, "--json"]);
    assert_eq!(listed["result"]["issues"].as_array().unwrap().len(), 1);
    let none = hosts.run(&["issue", "list", "--state", "open", "--json"]);
    assert!(none["result"]["issues"].as_array().unwrap().is_empty());

    let id = created["result"]["issue"]["id"].as_str().unwrap();
    let reopened = hosts.run(&["issue", "reopen", &id[..8], "--json"]);
    assert_eq!(reopened["result"]["issue"]["state"], "open");
    let shown = hosts.run(&["issue", "show", "#1", "--json"]);
    assert_eq!(shown["result"]["issue"]["body"], "Read them.");

    // Taking an issue off the lists changes only that, and the window is told.
    let hidden = hosts.run(&["issue", "hide", "1", "--json"]);
    assert_eq!(hidden["result"]["issue"]["hidden"], true);
    assert_eq!(hidden["result"]["issue"]["state"], "open");
    waiting_for(&mut window, |issues| issues[0].hidden);
    let listed = hosts.run(&["issue", "list", "--json"]);
    assert!(listed["result"]["issues"].as_array().unwrap().is_empty());
    let off = hosts.run(&["issue", "list", "--hidden", "--json"]);
    assert_eq!(off["result"]["issues"].as_array().unwrap().len(), 1);
    hosts.run(&["issue", "unhide", "1", "--json"]);
    waiting_for(&mut window, |issues| !issues[0].hidden);
    assert_eq!(
        hosts.run(&["issue", "list", "--json"])["result"]["issues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Not a bare number: one no issue has falls back to the start of an id,
    // and the issue's random id may start with it.
    let missing = isolated(root)
        .args(["issue", "show", "z9", "--json"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    let said: serde_json::Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(said["ok"], false);
    assert_eq!(said["error"]["code"], "not_found");
    let plain = isolated(root)
        .args(["issue", "delete", "z9"])
        .output()
        .unwrap();
    assert_eq!(plain.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&plain.stderr).contains("No local issue"));

    let deleted = hosts.run(&["issue", "delete", "1", "--json"]);
    assert_eq!(deleted["result"]["deleted"], true);
    waiting_for(&mut window, |issues| issues.is_empty());
    let usage = isolated(root).args(["issue", "close"]).output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
}

#[test]
fn the_issue_command_orders_issues_by_priority_and_names_what_one_waits_for() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    hosts.run(&["terminal", "list", "--json"]);
    let dir = root.to_str().unwrap();
    for title in ["first", "second"] {
        hosts.run(&["issue", "create", "--title", title, "--dir", dir, "--json"]);
    }
    let low = hosts.run(&[
        "issue",
        "create",
        "--title",
        "last",
        "--dir",
        dir,
        "--priority",
        "low",
        "--after",
        "1",
        "--json",
    ]);
    assert_eq!(low["result"]["issue"]["priority"], "low");
    assert_eq!(low["result"]["issue"]["waiting_on"], serde_json::json!([1]));

    let high = hosts.run(&["issue", "edit", "2", "--priority", "high", "--json"]);
    assert_eq!(high["result"]["issue"]["priority"], "high");
    let listed = hosts.run(&["issue", "list", "--json"]);
    let numbers: Vec<_> = listed["result"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["number"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, [2, 1, 3]);

    hosts.run(&["issue", "close", "1", "--json"]);
    let shown = hosts.run(&["issue", "show", "3", "--json"]);
    assert_eq!(
        shown["result"]["issue"]["waiting_on"],
        serde_json::json!([])
    );
    let looped = isolated(root)
        .args(["issue", "edit", "1", "--after", "3", "--json"])
        .output()
        .unwrap();
    assert_eq!(looped.status.code(), Some(1));
    let freed = hosts.run(&["issue", "edit", "3", "--after", "none", "--json"]);
    assert_eq!(freed["result"]["issue"]["after"], serde_json::json!([]));
}

#[test]
fn the_schedule_command_keeps_a_timetable_that_queues_issues_on_the_running_work_host() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    hosts.run(&["terminal", "list", "--json"]);
    let mut window = link(root);
    let dir = root.to_str().unwrap();
    let created = hosts.run(&[
        "schedule",
        "create",
        "--name",
        "Weekday triage",
        "--prompt",
        "Triage new issues",
        "--trigger",
        "weekdays",
        "--time",
        "09:00",
        "--timezone",
        "Asia/Tokyo",
        "--dir",
        dir,
        "--disabled",
        "--json",
    ]);
    assert_eq!(created["ok"], true, "{created}");
    let schedule = &created["result"]["schedule"];
    assert_eq!(schedule["number"], 1);
    assert_eq!(schedule["enabled"], false, "a schedule is made paused");
    assert_eq!(schedule["cadence"]["kind"], "weekdays");
    assert!(
        schedule["next_ms"].is_null(),
        "a paused schedule is never due"
    );

    // Nothing is queued by a paused schedule, and an unknown zone is refused.
    let bad = isolated(root)
        .args(["schedule", "edit", "1", "--timezone", "Mars/Base", "--json"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(1));
    let none = hosts.run(&["issue", "list", "--json"]);
    assert!(none["result"]["issues"].as_array().unwrap().is_empty());

    let enabled = hosts.run(&["schedule", "edit", "1", "--enabled", "--json"]);
    assert_eq!(enabled["result"]["schedule"]["enabled"], true);
    assert!(enabled["result"]["schedule"]["next_ms"].is_number());

    let run = hosts.run(&["schedule", "run", "1", "--json"]);
    assert_eq!(run["result"]["run"]["outcome"], "queued", "{run}");
    let issues = hosts.run(&["issue", "list", "--json"]);
    let issue = &issues["result"]["issues"][0];
    assert_eq!(issue["title"], "Weekday triage");
    assert_eq!(issue["body"], "Triage new issues");
    assert_eq!(issue["schedule"], created["result"]["schedule"]["id"]);

    // Deleting the schedule leaves the issue it queued.
    let removed = hosts.run(&["schedule", "remove", "1", "--json"]);
    assert_eq!(removed["result"]["removed"], true);
    let listed = hosts.run(&["schedule", "list", "--json"]);
    assert!(listed["result"]["schedules"].as_array().unwrap().is_empty());
    waiting_for(&mut window, |issues| {
        issues.len() == 1 && issues[0].schedule.is_some()
    });
    let usage = isolated(root).args(["schedule", "edit"]).output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
}
