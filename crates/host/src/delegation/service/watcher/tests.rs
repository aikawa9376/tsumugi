use std::path::PathBuf;

use super::*;
use crate::delegation::service::fixtures::{conversation_watch, watching};
use crate::settings::Settings;

#[tokio::test]
async fn an_attachment_after_the_terminal_snapshot_is_not_judged_by_it() {
    let (dir, context, _, native) = watching(Agent::Claude, None, vec![]);
    let listing = async {
        let mut store = context.store.lock().unwrap();
        let id = super::super::fixtures::register(&mut store, Agent::Claude, "new", dir.path());
        store.attach(id, native.id, None).unwrap();
        Ok(Vec::new())
    };
    Watcher::default()
        .listed(&context, listing, |_| async { Ok(Vec::new()) }, async {
            Ok(false)
        })
        .await
        .unwrap();
    let records = context.store.lock().unwrap().sessions().unwrap();
    let new = records.iter().find(|s| s.name == "new").unwrap();
    assert!(!new.ended);
}

#[tokio::test]
async fn the_conversation_another_agent_s_session_is_tagged_with_is_recorded() {
    let next = "223e4567-e89b-12d3-a456-426614174000";
    for agent in [Agent::Claude, Agent::Pi, Agent::OpenCode] {
        let tags = crate::sessions::conversation_tags(next);
        let (_dir, context, mut record, native) = watching(agent, None, tags);
        SessionWatch::learn_tagged_conversation(&context, &mut record, &native)
            .await
            .unwrap();
        assert_eq!(record.conversation.as_deref(), Some(next), "{agent:?}");
        let kept = context.store.lock().unwrap().known(record.id).unwrap();
        assert_eq!(kept.conversation.as_deref(), Some(next), "{agent:?}");
    }
}

#[test]
fn the_conversations_of_codex_cursor_and_antigravity_are_looked_up_and_the_others_tagged() {
    for agent in [Agent::Codex, Agent::Cursor, Agent::Antigravity] {
        assert!(looked_up(agent), "{agent:?}");
    }
    for agent in [Agent::Claude, Agent::Pi, Agent::OpenCode] {
        assert!(!looked_up(agent), "{agent:?}");
    }
}

#[tokio::test]
async fn a_session_tagged_with_no_conversation_keeps_the_recorded_one() {
    let (_dir, context, mut record, native) = watching(Agent::Claude, None, Vec::new());
    let known = record.conversation.clone();
    SessionWatch::learn_tagged_conversation(&context, &mut record, &native)
        .await
        .unwrap();
    assert!(known.is_some());
    assert_eq!(record.conversation, known);
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_shortened_codex_title_keeps_its_lookup_path_for_a_conversation_switch() {
    let next = "123e4567-e89b-12d3-a457-426614174001";
    let title = "codex | 123e4567-e89b-12d3-a457-42661...";
    let (_dir, mut context, mut record, mut native) = conversation_watch("codex | project");
    let _native_dir = terminal_fixture(&mut context, &mut native).await;
    native.title = Some(title.into());
    let mut watcher = SessionWatch::default();

    assert!(
        !watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    assert!(!watcher.lookups.is_empty());

    watcher.resolved = Some((title.into(), next.into()));
    assert!(
        watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    assert_eq!(record.conversation.as_deref(), Some(next));
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_recorded_codex_conversation_is_backfilled_for_a_project_only_title() {
    let (_dir, mut context, mut record, mut native) = conversation_watch("codex | project");
    let _native_dir = terminal_fixture(&mut context, &mut native).await;
    let terminal = native.id;
    let daemon = context.daemon.clone();
    let known = record.conversation.clone().unwrap();

    assert!(
        !SessionWatch::default()
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );

    let tagged = daemon
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .find(|session| session.id == terminal)
        .unwrap();
    let Some(crate::sessions::Kept::Agent(visible)) =
        crate::sessions::read_any_environment(&tagged)
    else {
        panic!("the terminal session should remain an agent session");
    };
    assert_eq!(visible.session_id, known);
    daemon.end(terminal).await.unwrap();
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_resolved_codex_rollout_is_published_as_the_terminal_session_identity() {
    let (_dir, mut context, mut record, mut native) = conversation_watch("codex | project");
    let _native_dir = terminal_fixture(&mut context, &mut native).await;
    let terminal = native.id;
    native.title = Some(format!(
        "Codex · {}",
        record.conversation.as_deref().unwrap()
    ));
    let daemon = context.daemon.clone();
    let known = record.conversation.clone().unwrap();
    let mut watcher = SessionWatch::default();
    assert!(
        watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    let tagged = daemon
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .find(|session| session.id == terminal)
        .unwrap();
    let Some(crate::sessions::Kept::Agent(visible)) =
        crate::sessions::read_any_environment(&tagged)
    else {
        panic!("the terminal session should remain an agent session");
    };
    assert_eq!(visible.session_id, known);
    let resolved = "323e4567-e89b-12d3-a456-426614174000";
    native = daemon
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .find(|session| session.id == terminal)
        .unwrap();
    native.title = Some("codex | project".into());
    watcher.resolved = Some((native.title.clone().unwrap(), resolved.into()));
    assert!(
        watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    let listed = daemon.sessions().await.unwrap();
    let tagged = listed
        .iter()
        .find(|session| session.id == terminal)
        .unwrap();
    let Some(crate::sessions::Kept::Agent(visible)) = crate::sessions::read_any_environment(tagged)
    else {
        panic!("the terminal session should remain an agent session");
    };
    assert_eq!(visible.session_id, resolved);
    daemon.end(terminal).await.unwrap();
}

#[tokio::test]
async fn codex_delivery_waits_for_the_current_title_and_discards_an_old_lookup() {
    let next = "123e4567-e89b-12d3-a457-426614174001";
    let title = format!("codex | {}...", &next[..29]);
    let (_dir, mut context, mut record, mut native) = conversation_watch(&title);
    let _native_dir = terminal_fixture(&mut context, &mut native).await;
    let mut watcher = SessionWatch::default();
    // Keep the test independent of an installed provider.
    watcher.lookups.spawn(std::future::pending());
    assert!(
        !watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    watcher.resolved = Some(("old title".into(), next.into()));
    assert!(
        !watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    assert_ne!(record.conversation.as_deref(), Some(next));
    watcher.resolved = Some((title, next.into()));
    assert!(
        watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    assert_eq!(record.conversation.as_deref(), Some(next));
    assert_eq!(
        context
            .store
            .lock()
            .unwrap()
            .known(record.id)
            .unwrap()
            .conversation,
        record.conversation
    );
    assert!(
        watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
    native.title = None;
    assert!(
        !watcher
            .follow_conversation(&context, &mut record, &native)
            .await
            .unwrap()
    );
}

async fn terminal_fixture(
    context: &mut Context,
    native: &mut tsumugi_term::Session,
) -> tempfile::TempDir {
    use std::time::Duration;
    use tsumugi_term::{Daemon, Spawn};

    let dir = tempfile::Builder::new()
        .prefix("tsumugi-watcher-")
        .tempdir_in(tsumugi_sys::local::temp_dir())
        .unwrap();
    tsumugi_sys::fs::set_mode(dir.path(), 0o700).unwrap();
    let socket = dir.path().join("daemon.sock");
    crate::testing::serve_terminal(socket.clone());
    let daemon = Daemon::new(socket);
    for _ in 0..100 {
        if daemon.sessions().await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let id = daemon
        .spawn(Spawn {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "read answer".into()],
            cwd: dir.path().to_path_buf(),
            env: Vec::new(),
            tags: crate::sessions::agent_tags(
                Agent::Codex,
                "review",
                dir.path(),
                "",
                &Default::default(),
                1,
            ),
            cols: 80,
            rows: 24,
        })
        .await
        .unwrap();
    let title = native.title.clone();
    *native = daemon
        .sessions()
        .await
        .unwrap()
        .into_iter()
        .find(|session| session.id == id)
        .unwrap();
    native.title = title;
    context.daemon = daemon;
    dir
}

fn claude_screen(name: &str) -> Vec<String> {
    let path = format!(
        "{}/../agents/tests/screens/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn a_dialog_waits_on_the_user_at_once_and_a_silent_screen_stalls_only_after_a_while() {
    assert_eq!(
        readiness(Some(StartupReadiness::AwaitingTrust), Duration::ZERO),
        Some(Readiness::Waiting)
    );
    assert_eq!(readiness(None, STALL - Duration::from_millis(1)), None);
    assert_eq!(readiness(None, STALL), Some(Readiness::Stalled));
    assert_eq!(
        readiness(Some(StartupReadiness::Ready), STALL * 10),
        Some(Readiness::Ready)
    );
}

#[test]
fn tsumugi_s_channel_warning_is_left_to_the_user_unless_the_settings_allow_confirming_it() {
    let warning = claude_screen("dev-channels");
    assert_eq!(
        channel_warning_keys(Agent::Claude, false, false, &warning),
        None
    );
    assert_eq!(
        channel_warning_keys(Agent::Claude, true, false, &warning),
        Some(&b"\r"[..])
    );
    assert_eq!(
        channel_warning_keys(Agent::Claude, true, true, &warning),
        None
    );
}

#[test]
fn no_screen_but_the_warning_naming_tsumugi_s_channel_alone_is_confirmed() {
    let other = claude_screen("dev-channels")
        .into_iter()
        .map(|line| {
            line.replace(
                "Channels: server:tsumugi",
                "Channels: server:tsumugi, plugin:other@market",
            )
        })
        .collect::<Vec<_>>();
    for screen in [
        other,
        claude_screen("dev-channels-confirmed"),
        claude_screen("permissions"),
    ] {
        assert_eq!(
            channel_warning_keys(Agent::Claude, true, false, &screen),
            None
        );
    }
    assert_eq!(
        channel_warning_keys(Agent::Codex, true, false, &claude_screen("dev-channels")),
        None
    );
}

#[test]
fn a_message_is_handed_over_in_the_login_its_recipient_started_in_after_a_restart() {
    use crate::delegation::store::NewSession;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let launch = Settings::parse(
        "[[profiles]]\nid = \"codex\"\nagent = \"codex\"\n\n[[profiles]]\nid = \"codex-work\"\nagent = \"codex\"\nhome = \"/w/codex\"\n",
    )
    .unwrap();
    let new = |profile: &str, home: Option<&str>| NewSession {
        parent: None,
        agent: Agent::Codex,
        profile: profile.parse().unwrap(),
        home: home.map(PathBuf::from),
        name: profile.into(),
        cwd: "/repo".into(),
        launch: launch.clone(),
        model: None,
        permissions: Default::default(),
        started_ms: 1,
        name_given: false,
        code: None,
    };
    let to = {
        let mut store = Store::open(&path).unwrap();
        let (from, _) = store.register(new("codex", None)).unwrap();
        let (to, _) = store.register(new("codex-work", Some("/w/codex"))).unwrap();
        store.send(from, to, "review").unwrap();
        to
    };

    // Read again as a work host started anew does, asking only what was
    // recorded, never the settings in force.
    let mut store = Store::open(&path).unwrap();
    let (message, _, started) = next_delivery(&mut store, to).unwrap().unwrap();

    let (queued, _, _) = formatted(&mut store, to).unwrap().unwrap();
    assert_eq!(queued.id, message.id);
    assert!(store.take_next(to).unwrap().is_none());
    assert!(next_message(&store, to).unwrap().is_none());
    drop(store);
    let mut reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.take_next(to).unwrap().unwrap().0.id, message.id);

    assert_eq!(message.body, "review");
    assert_eq!(started.home, Some("/w/codex".into()));
}

#[test]
fn a_session_of_an_agent_its_settings_gave_no_profile_is_handed_its_messages() {
    use crate::delegation::store::NewSession;
    let dir = tempfile::tempdir().unwrap();
    let launch = Settings::parse(
        "[[profiles]]\nid = \"claude\"\nagent = \"claude\"\n\n[[profiles]]\nid = \"claude-work\"\nagent = \"claude\"\n",
    )
    .unwrap();
    let new = |agent: Agent| {
        let started = crate::programs::starting(&launch, Some(agent), None).unwrap();
        NewSession {
            parent: None,
            agent,
            profile: started.profile,
            home: started.home,
            name: agent.key().into(),
            cwd: "/repo".into(),
            launch: launch.clone(),
            model: None,
            permissions: Default::default(),
            started_ms: 1,
            name_given: false,
            code: None,
        }
    };
    let mut store = crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
    let (from, _) = store.register(new(Agent::Claude)).unwrap();
    let (to, _) = store.register(new(Agent::Codex)).unwrap();
    store.send(from, to, "review").unwrap();

    let (message, _, handed) = next_delivery(&mut store, to).unwrap().unwrap();

    assert_eq!(message.body, "review");
    assert_eq!((handed.agent(), handed.home), (Agent::Codex, None));
}

#[test]
fn a_message_taken_for_an_antigravity_session_is_not_handed_over_twice_unless_put_back() {
    use crate::delegation::service::fixtures::register;
    let (dir, context, record, _) = watching(Agent::Antigravity, None, Vec::new());
    let mut store = context.store.lock().unwrap();
    let from = register(&mut store, Agent::Claude, "leader", dir.path());
    store.send(from, record.id, "review").unwrap();

    let (message, text, started) = formatted(&mut store, record.id).unwrap().unwrap();
    assert_eq!(message.body, "review");
    assert!(text.contains("leader"));
    assert_eq!(started.agent(), Agent::Antigravity);
    assert!(formatted(&mut store, record.id).unwrap().is_none());
    assert!(store.next_undelivered(record.id).unwrap().is_none());

    store.finish_delivery(message.id, false).unwrap();
    let (again, _, _) = formatted(&mut store, record.id).unwrap().unwrap();
    assert_eq!(again.id, message.id);
}

#[tokio::test]
#[cfg_attr(windows, ignore = "runs its terminal's program with /bin/sh")]
async fn a_watch_tick_ends_an_abandoned_start_without_a_terminal() {
    let (_dir, mut context, record, mut native) = conversation_watch("codex");
    let _native_dir = terminal_fixture(&mut context, &mut native).await;
    Watcher::default().tick(&context).await.unwrap();
    assert!(
        context
            .store
            .lock()
            .unwrap()
            .known(record.id)
            .unwrap()
            .ended
    );
}

#[tokio::test(start_paused = true)]
async fn failed_and_silent_screens_leave_other_starts_conversations_and_deliveries_in_the_same_tick()
 {
    use crate::delegation::service::fixtures::register;
    let (dir, context, first, native) = watching(Agent::Claude, None, vec![]);
    let mut listed = vec![native.clone()];
    let next = "223e4567-e89b-12d3-a456-426614174000";
    let (starting, ready) = {
        let mut store = context.store.lock().unwrap();
        store.attach(first.id, 1, None).unwrap();
        for id in 2..=16 {
            let slow = register(&mut store, Agent::Claude, &format!("slow{id}"), dir.path());
            store.attach(slow, id, None).unwrap();
            listed.push(tsumugi_term::Session {
                id,
                ..native.clone()
            });
        }
        let starting = register(&mut store, Agent::Codex, "starting", dir.path());
        // A missing cwd prevents the queued task from invoking an installed Codex.
        let ready = register(
            &mut store,
            Agent::Codex,
            "ready",
            &dir.path().join("absent"),
        );
        for (id, session) in [(17, starting), (18, ready)] {
            store.attach(session, id, None).unwrap();
            listed.push(tsumugi_term::Session {
                id,
                title: Some(format!("Codex · {next}")),
                tags: crate::sessions::conversation_tags(next),
                ..native.clone()
            });
        }
        store.set_readiness(ready, Readiness::Ready).unwrap();
        store.send(first.id, ready, "review").unwrap();
        (starting, ready)
    };
    let mut watcher = Watcher::default();
    let start = tokio::time::Instant::now();
    watcher
        .listed(
            &context,
            async { Ok(listed) },
            |id| async move {
                match id {
                    1 => Err(tsumugi_term::Error::InputDisabled),
                    17 => Ok(vec!["› Ask Codex".into(), "? for shortcuts".into()]),
                    _ => std::future::pending().await,
                }
            },
            std::future::pending(),
        )
        .await
        .unwrap();
    assert!(start.elapsed() < Duration::from_secs(3));
    let store = context.store.lock().unwrap();
    assert_eq!(store.known(starting).unwrap().readiness, Readiness::Ready);
    assert_eq!(
        store.known(ready).unwrap().conversation.as_deref(),
        Some(next)
    );
    assert!(!watcher.sessions[&ready].deliveries.is_empty());
    assert!(watcher.sessions[&first.id].last_error.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_silent_host_defers_judgement_and_a_missing_final_screen_gets_one_retry() {
    let (_dir, context, record, mut native) = watching(Agent::Claude, None, vec![]);
    context
        .store
        .lock()
        .unwrap()
        .attach(record.id, native.id, None)
        .unwrap();
    native.exited = true;
    let mut watcher = Watcher::default();
    let known = || context.store.lock().unwrap().known(record.id).unwrap();
    let listed = &[native];
    watcher
        .listed(
            &context,
            async { Ok(listed.to_vec()) },
            |_| std::future::pending(),
            std::future::pending(),
        )
        .await
        .unwrap();
    assert!(!known().ended && !known().interrupted && known().exit.is_none());
    for retry in [false, true] {
        watcher
            .listed(
                &context,
                async { Ok(listed.to_vec()) },
                |_| std::future::pending(),
                async { Ok(false) },
            )
            .await
            .unwrap();
        assert_eq!(known().exit.is_some(), retry);
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_tag_reply_never_presses_even_when_the_tag_is_seen_next_time() {
    let pressed = std::cell::Cell::new(false);
    assert!(
        confirm(std::future::pending(), async {
            pressed.set(true);
            Ok(())
        })
        .await
        .is_err()
    );
    assert!(!pressed.get());
    let tags = tags::tagged(CHANNEL_CONFIRMED, "1");
    assert_eq!(
        channel_warning_keys(
            Agent::Claude,
            true,
            tags::value(&tags, CHANNEL_CONFIRMED).is_some(),
            &claude_screen("dev-channels")
        ),
        None
    );
}

#[test]
fn a_repeated_session_error_warns_once_until_recovery() {
    let mut last = None;
    let failed = Err(Error::storage("unavailable"));
    assert!(should_warn(&mut last, &failed));
    assert!(!should_warn(&mut last, &failed));
    assert!(!should_warn(&mut last, &Ok(())));
    assert!(should_warn(&mut last, &failed));
}

#[test]
fn only_codex_rollout_discovery_waits_between_attempts() {
    let now = Instant::now();
    let mut watch = SessionWatch::default();
    assert!(watch.discovery_due(Agent::Codex, now));
    assert!(!watch.discovery_due(Agent::Codex, now + Duration::from_millis(500)));
    assert!(watch.discovery_due(Agent::Cursor, now));
    assert!(watch.discovery_due(Agent::Antigravity, now));
    assert!(watch.discovery_due(Agent::Codex, now + Duration::from_secs(2)));
    assert!(SessionWatch::default().discovery_due(Agent::Codex, now));
}
