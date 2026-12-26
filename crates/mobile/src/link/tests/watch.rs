use super::*;

#[tokio::test]
async fn a_retained_display_restores_sight_and_catches_up_on_the_same_stream() {
    use tokio::sync::{mpsc, watch};
    use tsumugi_protocol::{BOT_EDIT_CHECKED, OBSIDIAN_VAULT};

    let cases: &[(&[Version], bool)] = &[
        (&[BOT_EDIT_CHECKED], false),
        (&[BOT_EDIT_CHECKED, OBSIDIAN_VAULT], false),
        (&[BOT_EDIT_CHECKED, DISPLAY_WATCH_BARRIER], true),
        (
            &[BOT_EDIT_CHECKED, DISPLAY_WATCH_BARRIER, OBSIDIAN_VAULT],
            true,
        ),
    ];
    for &(speaks, supports_barrier) in cases {
        let version = versions(SPOKEN, speaks).unwrap();
        assert_eq!(Some(version), speaks.last().copied());
        let (app, host) = tokio::io::duplex(16_384);
        let (read, requests) = tokio::io::split(app);
        let mut work = Work {
            events: Frames::new(BufReader::new(read)),
            requests,
            version,
        };
        let (read, mut events) = tokio::io::split(host);
        let mut requests = Frames::new(BufReader::new(read));
        let (_selected, selection) = watch::channel(Some("a".into()));
        let (_shown, usage) = watch::channel(true);
        let (_session, session_usage) = watch::channel(false);
        let (display, phase) = watch::channel(DisplayPhase::default());
        let (tell, mut told) = mpsc::unbounded_channel();
        let app = tokio::spawn(async move {
            watch_patches(
                &mut work,
                speaks,
                Views {
                    selection,
                    usage,
                    session_usage,
                    machine_ports: None,
                    task_usage: None,
                    earlier: None,
                    issue_pulls: None,
                    display: Some(phase),
                },
                false,
                |shown, revision| {
                    tell.send((revision, shown.map(|shown| shown.work.seq)))
                        .unwrap()
                },
            )
            .await
        });

        tokio::time::timeout(STEP, async {
            let take = |line: Option<String>| decode::<Request>(line.unwrap()).unwrap();
            let initial_snapshot: Event = snapshot().seq(5).into();
            events
                .write_all(encode(&initial_snapshot).as_bytes())
                .await
                .unwrap();
            let initial = take(requests.next().await.unwrap());
            assert!(matches!(&initial, Request::Watch(sight) if sight.agents));
            assert_eq!(told.recv().await, Some((0, Some(Seq(5)))));

            display.send_replace(DisplayPhase {
                foreground: false,
                revision: 1,
            });
            assert_eq!(
                take(requests.next().await.unwrap()),
                Request::Watch(Box::default())
            );
            let base_patch: Event = patch(6).into();
            events
                .write_all(encode(&base_patch).as_bytes())
                .await
                .unwrap();

            display.send_replace(DisplayPhase {
                foreground: true,
                revision: 2,
            });
            if !supports_barrier {
                assert!(
                    requests.next().await.unwrap().is_none(),
                    "a host advertising {speaks:?} needs a fresh stream"
                );
                assert!(app.await.unwrap().passing());
                return;
            }
            assert_eq!(take(requests.next().await.unwrap()), initial);
            let Request::WatchBarrier { asked } = take(requests.next().await.unwrap()) else {
                panic!("expected a barrier on the existing stream");
            };
            assert!(told.try_recv().is_err());
            let catch_up: Event = patch(7).into();
            events
                .write_all(encode(&catch_up).as_bytes())
                .await
                .unwrap();
            events
                .write_all(encode(&Event::WatchBarrierAck { asked, seq: Seq(7) }).as_bytes())
                .await
                .unwrap();
            assert_eq!(told.recv().await, Some((2, Some(Seq(7)))));

            // The only indication of a dropped final patch is the barrier's sequence.
            display.send_replace(DisplayPhase {
                foreground: false,
                revision: 3,
            });
            assert_eq!(
                take(requests.next().await.unwrap()),
                Request::Watch(Box::default())
            );
            display.send_replace(DisplayPhase {
                foreground: true,
                revision: 4,
            });
            assert_eq!(take(requests.next().await.unwrap()), initial);
            let Request::WatchBarrier { asked: resume } = take(requests.next().await.unwrap())
            else {
                panic!("expected a new barrier for the second resume");
            };
            assert!(resume > asked);
            // The old reply matches the phone's sequence, but not this resume.
            for (asked, seq) in [(asked, Seq(7)), (resume, Seq(8))] {
                events
                    .write_all(encode(&Event::WatchBarrierAck { asked, seq }).as_bytes())
                    .await
                    .unwrap();
            }
            assert_eq!(told.recv().await, Some((4, None)));
            assert_eq!(take(requests.next().await.unwrap()), Request::Snapshot);
            // An acknowledgement from before recovery cannot make the display live.
            for event in [
                Event::WatchBarrierAck {
                    asked: resume,
                    seq: Seq(7),
                },
                snapshot().seq(8).into(),
            ] {
                events.write_all(encode(&event).as_bytes()).await.unwrap();
            }
            let Request::WatchBarrier { asked: recovered } = take(requests.next().await.unwrap())
            else {
                panic!("expected a barrier after the new snapshot");
            };
            assert!(recovered > resume);
            assert!(told.try_recv().is_err());
            events
                .write_all(
                    encode(&Event::WatchBarrierAck {
                        asked: recovered,
                        seq: Seq(8),
                    })
                    .as_bytes(),
                )
                .await
                .unwrap();
            assert_eq!(told.recv().await, Some((4, Some(Seq(8)))));

            // A missing patch invalidates the live view and resynchronizes it.
            let gap: Event = patch(10).into();
            events.write_all(encode(&gap).as_bytes()).await.unwrap();
            assert_eq!(told.recv().await, Some((4, None)));
            assert_eq!(take(requests.next().await.unwrap()), Request::Snapshot);

            // The caller receives a passing failure when the stream hangs up.
            drop(events);
            drop(requests);
            assert!(app.await.unwrap().passing());
        })
        .await
        .unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_burst_of_patches_is_told_at_once_and_then_together() {
    use tokio::sync::{mpsc, watch};

    let version = versions(SPOKEN, SPOKEN).unwrap();
    let (app, host) = tokio::io::duplex(1 << 20);
    let (read, requests) = tokio::io::split(app);
    let mut work = Work {
        events: Frames::new(BufReader::new(read)),
        requests,
        version,
    };
    let (_requests, mut events) = tokio::io::split(host);
    let (_selected, selection) = watch::channel(None);
    let (_shown, usage) = watch::channel(false);
    let (_session, session_usage) = watch::channel(false);
    let (tell, mut told) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        watch_patches(
            &mut work,
            SPOKEN,
            Views {
                selection,
                usage,
                session_usage,
                machine_ports: None,
                task_usage: None,
                earlier: None,
                issue_pulls: None,
                display: None,
            },
            false,
            |shown, _| tell.send(shown.map(|shown| shown.work.seq)).unwrap(),
        )
        .await
    });
    let first: Event = snapshot().seq(5).into();
    events.write_all(encode(&first).as_bytes()).await.unwrap();
    assert_eq!(told.recv().await, Some(Some(Seq(5))));
    // Quiet for longer than patches are gathered: the next is told at once.
    tokio::time::sleep(GATHER * 2).await;
    let asked = tokio::time::Instant::now();
    for seq in 6..=30 {
        let event: Event = patch(seq).into();
        events.write_all(encode(&event).as_bytes()).await.unwrap();
    }
    assert_eq!(told.recv().await, Some(Some(Seq(6))));
    assert!(asked.elapsed() < GATHER);
    assert_eq!(told.recv().await, Some(Some(Seq(30))));
    assert!(asked.elapsed() <= GATHER * 2);
    tokio::time::sleep(GATHER * 3).await;
    assert!(told.try_recv().is_err());
}

#[tokio::test]
async fn a_silent_retained_watch_times_out_instead_of_becoming_live() {
    let deadline = Some(tokio::time::Instant::now());
    assert!(
        read_until(deadline, std::future::pending())
            .await
            .unwrap_err()
            .passing()
    );
}

#[tokio::test(start_paused = true)]
async fn unrelated_events_do_not_extend_the_resume_deadline() {
    let deadline = Some(tokio::time::Instant::now() + STEP);
    for _ in 0..STEP.as_secs() {
        assert_eq!(
            read_until(deadline, std::future::ready(Ok(Event::Pong))).await,
            Ok(Event::Pong)
        );
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    assert!(
        read_until(deadline, std::future::ready(Ok(Event::Pong)))
            .await
            .unwrap_err()
            .passing()
    );
}

#[test]
fn an_image_the_host_sends_as_a_data_url_is_read_as_its_bytes() {
    assert_eq!(
        from_data_url("data:image/png;base64,iVBORw0KGgo="),
        Some(b"\x89PNG\r\n\x1a\n".to_vec())
    );
    for refused in [
        "",
        "image/png;base64,AAAA",
        "data:image/png,AAAA",
        "data:x;base64,!!",
    ] {
        assert_eq!(from_data_url(refused), None, "{refused}");
    }
}

#[test]
fn history_matches_the_ask_and_directory_and_keeps_the_latest_two_hundred_exact_prompts() {
    use tsumugi_protocol::{CommandsSight, HistoryRead, PromptChange};

    let context = CommandsSight {
        agent: Agent::Pi,
        home: Some("/login".into()),
        dir: "/worktree/subdir".into(),
    };
    assert_eq!(
        history_request(3, &context),
        Request::History {
            asked: 3,
            agent: Agent::Pi,
            home: Some("/login".into()),
            project: context.dir.clone(),
        }
    );
    let mut sent: Vec<_> = (0..220).map(|n| n.to_string()).collect();
    sent.extend(["217", "run", "run\nagain ", "run", "run "].map(str::to_owned));
    let event = |asked, project: PathBuf| {
        patch(6)
            .change(PromptChange::History {
                read: HistoryRead {
                    asked,
                    project,
                    sent: sent.clone(),
                },
            })
            .into()
    };

    assert_eq!(
        history_reply(event(1, context.dir.clone()), 3, &context.dir),
        None
    );
    assert_eq!(
        history_reply(event(3, "/other".into()), 3, &context.dir),
        None
    );
    let prompts = history_reply(event(3, context.dir.clone()), 3, &context.dir).unwrap();
    assert_eq!(prompts.len(), 200);
    assert_eq!(
        &prompts[..7],
        ["run ", "run", "run\nagain ", "217", "219", "218", "216"]
    );
    assert_eq!(prompts.last().unwrap(), "23");
}

#[test]
fn a_normal_message_uses_submit_prompt_without_a_wait() {
    let Request::Ask { ask, .. } = submit("a", Agent::Codex, None, "hi\nagain", Vec::new()) else {
        panic!()
    };
    assert_eq!(
        *ask,
        Ask::SubmitPrompt {
            session: "a".into(),
            agent: Agent::Codex,
            text: "hi\nagain".into(),
            images: Vec::new(),
            wait: None,
        }
    );
}

#[test]
fn a_reply_names_the_wait_it_answers_and_attaches_nothing() {
    let Request::Ask { ask, .. } = submit("a", Agent::Codex, Some(7), "go on", Vec::new()) else {
        panic!()
    };
    assert_eq!(
        *ask,
        Ask::SubmitPrompt {
            session: "a".into(),
            agent: Agent::Codex,
            text: "go on".into(),
            images: Vec::new(),
            wait: Some(7),
        }
    );
}

fn reply(multiple: bool, options: u8, picked: &[u8], own: Option<&str>) -> QuestionReply {
    QuestionReply {
        multiple,
        options,
        picked: picked.to_vec(),
        own: own.map(Into::into),
    }
}

#[test]
fn an_answer_names_the_wait_it_answers() {
    let replies = vec![reply(true, 3, &[1, 3], None), reply(false, 2, &[2], None)];
    let Request::Ask { ask, .. } =
        answer(QUESTIONS_ANSWER, "a", Agent::Claude, 7, replies.clone()).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        *ask,
        Ask::AnswerQuestions {
            session: "a".into(),
            agent: Agent::Claude,
            wait: 7,
            replies,
        }
    );
}

#[test]
fn an_answer_to_a_single_question_that_takes_one_option_still_reaches_a_work_machine_that_speaks_only_the_earlier_ask()
 {
    let ask = |replies| {
        let Request::Ask { ask, .. } =
            answer(QUESTION_ANSWER, "a", Agent::Claude, 7, replies).unwrap()
        else {
            panic!()
        };
        *ask
    };
    let one = |answer| Ask::AnswerQuestion {
        session: "a".into(),
        agent: Agent::Claude,
        wait: 7,
        answer,
    };
    assert_eq!(
        ask(vec![reply(false, 2, &[2], None)]),
        one(QuestionAnswer::Option { number: 2 })
    );
    assert_eq!(
        ask(vec![reply(false, 2, &[], Some("neither"))]),
        one(QuestionAnswer::Own {
            number: 3,
            text: "neither".into()
        })
    );
}

#[test]
fn an_answer_the_older_work_machine_cannot_take_is_told_and_not_sent() {
    for replies in [
        vec![reply(true, 2, &[1], None)],
        vec![reply(false, 2, &[1], None), reply(false, 2, &[2], None)],
    ] {
        assert!(answer(QUESTION_ANSWER, "a", Agent::Claude, 7, replies.clone()).is_err());
        assert!(answer(PROFILE_USAGE, "a", Agent::Claude, 7, replies).is_err());
    }
    assert!(
        answer(
            PROFILE_USAGE,
            "a",
            Agent::Claude,
            7,
            vec![reply(false, 2, &[1], None)]
        )
        .is_ok()
    );
    assert!(
        answer(
            Version(20),
            "a",
            Agent::Claude,
            7,
            vec![reply(false, 2, &[1], None)]
        )
        .is_err()
    );
}
#[test]
fn another_agents_answer_needs_a_work_machine_that_reads_questions() {
    let replies = vec![reply(false, 3, &[1], None)];
    for agent in [Agent::Codex, Agent::Pi] {
        assert!(
            answer(
                tsumugi_protocol::PERMISSION_ANSWER,
                "a",
                agent,
                7,
                replies.clone()
            )
            .is_err()
        );
        assert!(
            answer(
                tsumugi_protocol::QUESTION_DETAILS,
                "a",
                agent,
                7,
                replies.clone()
            )
            .is_ok()
        );
    }
}

#[test]
fn a_permission_answer_names_the_session_wait_and_request_it_answers() {
    let Request::Ask { ask, .. } = permission_answer(
        PERMISSION_ANSWER,
        "a",
        Agent::Claude,
        7,
        3,
        PermissionAnswer::AllowSession,
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(
        *ask,
        Ask::AnswerPermission {
            session: "a".into(),
            agent: Agent::Claude,
            wait: 7,
            request: 3,
            answer: PermissionAnswer::AllowSession,
        }
    );
}

#[test]
fn a_permission_answer_the_older_work_machine_cannot_take_is_told_and_not_sent() {
    for version in [Version(20), QUEUE_NOW, tsumugi_protocol::TIMELINE_ROLLUP] {
        assert!(
            permission_answer(version, "a", Agent::Claude, 7, 3, PermissionAnswer::Allow).is_err(),
            "{version:?}"
        );
    }
}

#[cfg(test)]
mod catch_up_tests {
    #[test]
    fn catch_up_checks_the_actual_asks_welcome_and_exact_capability() {
        use tsumugi_protocol::{CATCH_UP, Hello, TASK_OVERLAPS, Version};

        let mut hello = Hello {
            speaks: vec![TASK_OVERLAPS],
            build: "test".into(),
            endpoint: None,
            terminal: None,
            mutation_epoch: None,
        };
        assert!(!super::catch_up::supported(&hello, TASK_OVERLAPS));
        hello.speaks.push(CATCH_UP);
        assert!(!super::catch_up::supported(&hello, Version(CATCH_UP.0 - 1)));
        assert!(super::catch_up::supported(&hello, TASK_OVERLAPS));
    }
}
