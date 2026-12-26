//! The phone's connection to a work machine's work host, through the
//! gateway and over TLS that pins the machine's key: the hello and the
//! versions, the work watched as snapshot and patches, and a reply applied
//! once under its own stamp.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::watch::Receiver;
use tokio_rustls::client::TlsStream;
use tsumugi_model::config::UsageSettings;
use tsumugi_model::github::PullKey;
use tsumugi_model::{Agent, Session};
use tsumugi_net::{Channel, Remote};
use tsumugi_protocol::client::Frames;
use tsumugi_protocol::{
    Account, Answer, Ask, BotLatestReply, Change, CommandsSight, DISPLAY_WATCH_BARRIER,
    DetailsChange, Event, Hello, KEEP_FILE, MAX_KEPT_FILE_BYTES, MutationStamp, MutationState,
    PERMISSION_ANSWER, PHONE_LOGIN, PROFILE_USAGE, PermissionAnswer, PhoneLoginAsk, PromptChange,
    QUESTION_ANSWER, QUESTIONS_ANSWER, QUEUE_NOW, QuestionAnswer, QuestionReply, RemoteInfo,
    Request, SESSION_STATES, SPOKEN, Seq, SessionState, Sight, Version, WorkSnapshot, agree,
    decode, encode,
};

mod actions;
pub(crate) mod catch_up;
pub(crate) mod connector_login;
pub(crate) mod console;
pub(crate) mod ended;
mod issues;
pub(crate) mod lessons;
pub(crate) mod manage;
pub(crate) mod mcp_servers;
pub(crate) mod readiness;
pub(crate) mod reports;
pub(crate) mod review;
pub(crate) mod settings;
mod shown;
pub(crate) mod skills;
mod transport;
pub(crate) mod voice_input;
mod watch;
pub(crate) mod widget;

use actions::keep_image;
#[cfg(test)]
use actions::{answer, from_data_url, history_reply, history_request, permission_answer, submit};
pub(crate) use actions::{
    change_bot, change_project, check_direct, check_files, direct_ask, keep_files, prompt_history,
    read_pull_feedback, send_pull_feedback,
};
pub use actions::{
    open_bot, phone_login, picture, send_answer, send_permission, send_prompt, send_queued_now,
    start_side_chat, usage_profiles,
};
pub use issues::{create_issue, edit_issue, hide_issue, move_issue, order_issue, set_predecessors};
pub(crate) use shown::TAIL;
#[cfg(test)]
use shown::sight;
pub use shown::{Next, Shown};
pub use transport::{LinkError, Work, info, versions};
use transport::{
    apply, check_current, mutation_epoch, not_sent, open_mutation, open_mutation_hello, same_hosts,
    stamp, unknown,
};
#[cfg(test)]
use transport::{greeting, hello, read, read_info};
pub use watch::watch;
pub(crate) use watch::{DisplayPhase, Views, watch_with_mode};
#[cfg(test)]
use watch::{read_until, watch_patches};

use tsumugi_model::references::with_references;

use crate::issues::{Board, PullRequest};
use crate::pull_comments::{
    CommentArrivals, PullFeedback, PullFeedbackDelivery, PullFeedbackSelection,
};
use crate::reply::{Outcome, settled};
use crate::sessions::{self, SessionDetail, SessionEntry};
use crate::{OutgoingPrompt, PromptFile};

/// How long a work host has to say hello, or to answer what it is asked.
const STEP: Duration = Duration::from_secs(10);
/// Probe a quiet notification stream to detect a silently dropped route.
const NOTIFICATION_IDLE: Duration = Duration::from_secs(300);
/// How long a reply's outcome is asked after, before it is told unknown.
const OUTCOME: Duration = Duration::from_secs(30);
/// How long the patches after one told are gathered before they are told
/// together. Each telling hands the phone its whole view, which it draws anew,
/// and a session at work sends many patches a second.
const GATHER: Duration = Duration::from_millis(100);
// Base64 and the inner request envelope must fit the host's 1 MiB mutation limit.
pub(crate) const MAX_PROMPT_IMAGE_BYTES: u32 = 750 * 1024;
/// The most bytes of a file one upload carries: what the work host keeps.
pub(crate) const MAX_PROMPT_FILE_BYTES: u32 = MAX_KEPT_FILE_BYTES;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_ports_only_while_visible() {
        let mut shown = Shown::default();
        for open in [false, true, false] {
            shown.machine_ports = open;
            let Next::Ask(request) = shown.update_sight() else {
                panic!()
            };
            assert!(matches!(*request,Request::Watch(s) if s.all_ports==open));
            if open {
                assert_eq!(
                    shown.set_paused(true),
                    Next::Ask(Box::new(Request::Watch(Box::default())))
                );
                shown.set_paused(false);
            }
        }
    }
    #[test]
    fn a_paused_display_has_empty_sight_and_restores_its_interests() {
        let mut shown = Shown {
            session: Some("a".into()),
            usage: true,
            reads_task_usage: true,
            task_usage: Some("task".into()),
            ..Shown::default()
        };
        let Next::Ask(foreground) = shown.update_sight() else {
            panic!("foreground sight")
        };
        assert!(matches!(&*foreground, Request::Watch(sight) if
            sight.details && sight.session.as_deref() == Some("a") &&
            sight.agents && sight.task_usage.as_deref() == Some("task")));
        assert_eq!(
            shown.set_paused(true),
            Next::Ask(Box::new(Request::Watch(Box::default())))
        );
        assert_eq!(shown.set_paused(false), Next::Ask(foreground));
    }

    mod connector_login_gateway;
    mod console_gateway;
    mod ended_gateway;
    #[cfg(unix)]
    mod files;
    #[cfg(unix)]
    mod images;
    mod issues;
    mod lessons_gateway;
    #[cfg(unix)]
    mod mcp_servers_gateway;
    #[cfg(unix)]
    mod projects_gateway;
    mod readiness_gateway;
    mod reports_gateway;
    #[cfg(unix)]
    mod review_gateway;
    mod review_resume_gateway;
    mod settings_gateway;
    #[cfg(unix)]
    mod skills_gateway;
    mod voice_input_gateway;
    mod watch;
    use tsumugi_model::State;
    use tsumugi_model::testing::session;
    use tsumugi_protocol::testing::{listed, patch, snapshot};
    use tsumugi_protocol::{Seq, SystemUsage, TreeChange};

    use crate::usage::system_resources;

    #[test]
    fn versions_that_share_none_say_which_side_is_to_update() {
        let v = Version;
        assert_eq!(versions(&[v(9)], &[v(8), v(9)]), Ok(v(9)));
        assert_eq!(versions(&[v(9)], &[v(10)]), Err(LinkError::AppTooOld));
        assert_eq!(versions(&[v(9)], &[v(8)]), Err(LinkError::HostTooOld));
        assert_eq!(versions(&[v(9)], &[]), Err(LinkError::HostTooOld));
    }

    #[test]
    fn a_snapshot_patch_or_answer_that_cannot_be_read_is_told_as_an_app_too_old_for_the_host() {
        let work = encode(&Event::Snapshot(Box::new(work_with(&[("a", 1)]))));
        assert!(matches!(read(&work), Ok(Some(Event::Snapshot(_)))));
        for line in [
            r#"{"type":"snapshot","seq":"nonsense"}"#,
            r#"{"type":"patch","seq":1,"changes":[{"tree":{"kind":"no_such_change"}}]}"#,
            r#"{"type":"answer","asked":1,"answer":{"kind":"no_such_answer"}}"#,
        ] {
            assert_eq!(read(line).unwrap_err(), LinkError::AppTooOld, "{line}");
        }
        assert!(!LinkError::AppTooOld.passing());
    }

    #[test]
    fn an_event_of_a_kind_the_window_does_not_know_is_skipped() {
        assert_eq!(read(r#"{"type":"from_the_future","x":1}"#), Ok(None));
        assert_eq!(read("not json"), Ok(None));
    }

    #[test]
    fn a_refusal_of_the_phone_is_told_apart_from_a_machine_that_cannot_be_reached() {
        assert_eq!(
            LinkError::from(tsumugi_net::Error::NotPaired),
            LinkError::NotPaired
        );
        assert_eq!(
            LinkError::from(tsumugi_net::Error::OtherServer),
            LinkError::OtherMachine
        );
        let lost = LinkError::from(tsumugi_net::Error::Unreachable("w:47130".into()));
        assert!(lost.passing());
        assert!(!LinkError::NotPaired.passing());
        assert!(!LinkError::AppTooOld.passing());
    }

    #[tokio::test]
    async fn a_gateway_that_closes_before_the_work_host_hello_can_be_retried() {
        use std::io::{Error, ErrorKind};
        let failed = hello(Ok(Err(Error::from(ErrorKind::UnexpectedEof)))).unwrap_err();
        assert_eq!(failed, LinkError::WorkUnavailable);
        assert!(failed.passing());
        assert_eq!(hello(Ok(Ok(None))).unwrap_err(), failed);
        let timed_out = tokio::time::timeout(Duration::ZERO, std::future::pending()).await;
        assert_eq!(hello(timed_out).unwrap_err(), failed);
    }

    #[test]
    fn an_authenticated_gateway_without_host_information_can_be_retried() {
        use std::io::{Error, ErrorKind};

        assert_eq!(read_info(Ok(Vec::new())), Err(LinkError::WorkUnavailable));
        let closed = tsumugi_net::Error::Io(Error::from(ErrorKind::UnexpectedEof));
        assert_eq!(read_info(Err(closed)), Err(LinkError::WorkUnavailable));
        assert_eq!(
            read_info(Err(tsumugi_net::Error::NotPaired)),
            Err(LinkError::NotPaired)
        );
    }

    fn waits(ids: &[(&str, u64)]) -> TreeChange {
        TreeChange::Waits {
            waits: ids.iter().map(|(id, n)| (id.to_string(), *n)).collect(),
            replies: None,
        }
    }

    fn work_with(ids: &[(&str, u64)]) -> WorkSnapshot {
        snapshot()
            .seq(5)
            .listed(listed().sessions(ids.iter().map(|(id, _)| session(*id).state(State::Done))))
            .with(|w| {
                w.tree.waits = ids.iter().map(|(id, n)| (id.to_string(), *n)).collect();
            })
            .build()
    }

    #[test]
    fn a_snapshot_asks_the_host_to_read_the_conversations_of_the_sessions_that_wait() {
        let mut shown = Shown::default();

        let next = shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let Next::Ask(request) = next else {
            panic!("{next:?}")
        };
        assert_eq!(
            *request,
            Request::Watch(Box::new(sight(
                None,
                ["a".to_string()].into_iter().collect(),
                false
            )))
        );
    }

    #[test]
    fn task_consumption_is_watched_only_while_its_details_are_shown_and_the_host_speaks_it() {
        let mut shown = Shown::default();
        let task = "task-a".to_string();
        assert_eq!(shown.show_task_usage(Some(task.clone())), Next::Nothing);

        shown.reads_task_usage = true;
        let Next::Ask(request) = shown.show_task_usage(Some(task.clone())) else {
            panic!("opening the details did not start a watch");
        };
        let Request::Watch(sight) = *request else {
            panic!("{request:?}")
        };
        assert_eq!(sight.task_usage.as_deref(), Some(task.as_str()));

        let Next::Ask(request) = shown.show_task_usage(None) else {
            panic!("closing the details did not update the watch");
        };
        let Request::Watch(sight) = *request else {
            panic!("{request:?}")
        };
        assert!(sight.task_usage.is_none());
    }

    #[test]
    fn the_notification_watch_leaves_conversation_and_usage_reads_to_the_foreground_client() {
        let mut shown = Shown {
            notifications_only: true,
            ..Shown::default()
        };

        assert_eq!(
            shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)])))),
            Next::Tell
        );
        assert_eq!(
            shown.take(Event::Patch(patch(6).change(waits(&[("a", 2)])).build())),
            Next::Tell
        );
        assert_eq!(shown.work().tree.waits["a"], 2);
        assert_eq!(shown.show_usage(true), Next::Tell);
        assert_eq!(shown.select(Some("a".into())), Next::Tell);
    }

    #[test]
    fn asks_and_notification_watches_use_the_lean_greeting_only_with_a_host_that_speaks_it() {
        assert!(matches!(
            greeting(true, &[Version(24)]),
            Request::Hello { .. }
        ));
        assert!(matches!(
            greeting(true, &[SESSION_STATES]),
            Request::HelloSessionStates { .. }
        ));
        assert!(matches!(
            greeting(false, &[SESSION_STATES]),
            Request::Hello { .. }
        ));
    }

    #[test]
    fn the_phone_tells_a_host_it_speaks_the_rollup_and_agrees_on_it() {
        let Request::Hello { versions, .. } = greeting(false, &[tsumugi_protocol::TIMELINE_ROLLUP])
        else {
            panic!("a window's greeting");
        };
        assert!(versions.contains(&tsumugi_protocol::TIMELINE_ROLLUP));
        assert_eq!(
            agree(SPOKEN, &[tsumugi_protocol::TIMELINE_ROLLUP]),
            Some(tsumugi_protocol::TIMELINE_ROLLUP)
        );
    }

    #[test]
    fn the_agents_are_in_sight_only_while_the_usage_is_shown() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[]))));

        let watching = |next: Next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => Some(sight.agents),
                other => panic!("{other:?}"),
            },
            _ => None,
        };
        assert_eq!(watching(shown.show_usage(true)), Some(true));
        assert_eq!(shown.show_usage(true), Next::Nothing);
        // What the machine is read for besides stays as it was.
        let Next::Ask(request) = shown.select(Some("opened".into())) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert!(sight.agents && sight.session.as_deref() == Some("opened"));
        assert_eq!(watching(shown.show_usage(false)), Some(false));
    }

    #[test]
    fn linked_pull_refresh_follows_overview_and_the_visible_issues() {
        use tsumugi_model::github::{LinkedPull, PullKey, PullStage};
        let key = PullKey {
            repository: "org/repo".into(),
            number: 7,
        };
        let mut work = work_with(&[]);
        work.tree.linked_pulls.insert(
            "issue".into(),
            vec![LinkedPull {
                key: key.clone(),
                title: "Handoff".into(),
                url: "https://github.com/org/repo/pull/7".into(),
                stage: Some(PullStage::Draft),
                stale: false,
            }],
        );
        let wanted = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => sight.linked_pulls,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let mut legacy = Shown::default();
        legacy.take(Event::Snapshot(Box::new(work.clone())));
        assert!(wanted(legacy.show_usage(true)).is_empty());
        assert_eq!(
            legacy.show_issue_pulls(BTreeSet::from(["issue".into()])),
            Next::Nothing
        );

        let mut shown = Shown {
            reads_linked_pulls: true,
            ..Shown::default()
        };
        assert!(wanted(shown.take(Event::Snapshot(Box::new(work)))).is_empty());
        assert!(wanted(shown.show_usage(true)).overview);
        assert!(wanted(shown.show_usage(false)).is_empty());
        let sight = wanted(shown.show_issue_pulls(BTreeSet::from(["issue".into()])));
        assert_eq!(sight.pulls, BTreeSet::from([key]));
        assert!(!sight.overview);
        assert!(wanted(shown.show_issue_pulls(BTreeSet::new())).is_empty());
    }

    #[test]
    fn reading_further_back_is_asked_of_the_open_session_alone() {
        let tails = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => sight.tails,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let ends =
            |a, b| std::collections::BTreeMap::from([("a".to_string(), a), ("b".to_string(), b)]);
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1), ("b", 1)]))));

        assert_eq!(tails(shown.select(Some("a".into()))), ends(TAIL, TAIL));
        let back = Some(("a".to_string(), 2 * TAIL));
        assert_eq!(
            tails(shown.show_earlier(back.clone())),
            ends(2 * TAIL, TAIL)
        );
        assert_eq!(shown.show_earlier(back), Next::Nothing);
        assert_eq!(tails(shown.select(Some("b".into()))), ends(TAIL, TAIL));
    }

    #[test]
    fn the_account_of_the_open_session_alone_is_in_sight_while_its_sheet_shows_usage() {
        use tsumugi_model::Agent;
        use tsumugi_protocol::AgentFacts;

        let facts = |agent, usage_limits| AgentFacts {
            agent,
            program: String::new(),
            usage_url: None,
            usage_limits,
        };
        let mut work = snapshot()
            .seq(5)
            .listed(
                listed().sessions([
                    session("claude")
                        .agent(Agent::Claude)
                        .profile("work", Some("/p/w")),
                    session("cursor").agent(Agent::Cursor),
                ]),
            )
            .build();
        work.agents.agents = vec![facts(Agent::Claude, true), facts(Agent::Cursor, false)];
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        let watching = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => *sight,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };

        // Nothing is asked for until the sheet shows it.
        let opened = watching(shown.select(Some("claude".into())));
        assert_eq!(opened.usage, None);

        let shown_usage = watching(shown.show_session_usage(true));
        assert_eq!(
            shown_usage.usage,
            Some(Account {
                agent: Agent::Claude,
                home: Some("/p/w".into()),
            })
        );
        // The Overview's reads and the machine's resources stay off.
        assert!(!shown_usage.agents);
        assert_eq!(shown_usage.system, Some(UsageSettings::NONE));
        assert_eq!(shown.show_session_usage(true), Next::Nothing);

        // An agent without usage limits is asked for nothing.
        let cursor = watching(shown.select(Some("cursor".into())));
        assert_eq!(cursor.usage, None);

        shown.select(Some("claude".into()));
        let closed = watching(shown.show_session_usage(false));
        assert_eq!(closed.usage, None);
    }

    #[test]
    fn the_machine_s_resources_are_requested_only_while_the_overview_is_open() {
        let mut shown = Shown::default();
        let watching = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => *sight,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let initial = watching(shown.take(Event::Snapshot(Box::new(work_with(&[])))));
        assert!(!initial.details);
        assert_eq!(initial.system, None);

        let overview = watching(shown.show_usage(true));
        assert!(overview.details);
        assert_eq!(overview.system, Some(UsageSettings::default()));
        assert_eq!(overview.session, None);
        assert!(overview.repositories.is_empty() && !overview.overview);

        shown.select(Some("opened".into()));
        let session = watching(shown.show_usage(false));
        assert!(session.details);
        assert_eq!(session.system, Some(UsageSettings::NONE));
        assert_eq!(session.session.as_deref(), Some("opened"));

        let closed = watching(shown.select(None));
        assert!(!closed.details);
        assert_eq!(closed.system, None);
    }

    #[test]
    fn usage_shown_while_the_work_is_taken_again_is_declared_once_it_is() {
        let mut shown = Shown {
            syncing: true,
            ..Shown::default()
        };
        assert_eq!(shown.show_usage(true), Next::Nothing);
        let Next::Ask(request) = shown.take(Event::Snapshot(Box::new(work_with(&[])))) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert!(sight.agents);
        assert!(sight.details && sight.system.is_some_and(|system| system.any()));
    }

    #[test]
    fn system_readings_keep_each_percentage_and_note_and_distinguish_missing_from_zero() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[]))));
        assert_eq!(system_resources(shown.work()), None);

        let change = DetailsChange::System {
            usage: SystemUsage {
                cpu: Some(0.0),
                gpu: None,
                memory: Some(50.5),
                storage: Some(95.01),
                cpu_note: "8 cores".into(),
                gpu_note: "GPU model".into(),
                memory_note: "8 / 16 GiB".into(),
                storage_note: "950 / 1000 GiB".into(),
                host_processes: None,
            },
        };
        assert_eq!(
            shown.take(Event::Patch(patch(6).change(change).build())),
            Next::Tell
        );
        let resources = system_resources(shown.work()).unwrap();
        assert_eq!(
            resources
                .iter()
                .map(|r| (r.label.as_str(), r.used, r.note.as_str()))
                .collect::<Vec<_>>(),
            [
                ("CPU", Some(0.0), "8 cores"),
                ("GPU", None, "GPU model"),
                ("Memory", Some(50.5), "8 / 16 GiB"),
                ("Storage", Some(95.01), "950 / 1000 GiB"),
            ]
        );
    }

    #[test]
    fn a_permission_request_told_while_a_session_waits_turns_its_prompt_and_clearing_it_returns_the_window()
     {
        use tsumugi_model::Wait;
        let request = |id| tsumugi_protocol::PermissionRequest {
            id,
            tool: "Bash".into(),
            target: "ls".into(),
            text: String::new(),
            offers_session: false,
            dangerous: false,
        };
        let work = snapshot()
            .seq(5)
            .listed(
                listed().sessions([session("a")
                    .session_id("c")
                    .state(State::Waiting(Wait::Permission))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        let prompt = |shown: &Shown| crate::sessions::sessions(shown.work())[0].prompt.clone();
        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::AtWindow { .. }
        ));

        let told = |request| DetailsChange::Permission {
            session: "a".into(),
            request,
        };
        shown.take(Event::Patch(
            patch(6).change(told(Some(request(8)))).build(),
        ));
        let crate::sessions::Prompt::Permission { wait: 3, request } = prompt(&shown) else {
            panic!("{:?}", prompt(&shown));
        };
        assert_eq!(request.request, 8);

        shown.take(Event::Patch(patch(7).change(told(None)).build()));
        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::AtWindow { .. }
        ));
    }

    #[test]
    fn a_transcript_append_brings_the_question_a_waiting_session_asks_to_the_phone() {
        use tsumugi_model::Wait;
        use tsumugi_model::conversation::{Message, Role, Tool};
        use tsumugi_protocol::TranscriptRead;

        let said = |text: &str| Message {
            role: Role::Assistant,
            text: text.into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        };
        let ask = Message {
            tool: Some(Tool {
                id: "q".into(),
                name: "AskUserQuestion".into(),
                summary: String::new(),
                input: r#"{"questions":[{"header":"Way","question":"Which way?","multiSelect":false,
                    "options":[{"label":"Fast","description":""},{"label":"Slow","description":""}]}]}"#
                    .into(),
                output: None,
                failed: false,
                lines: None,
            }),
            ..said("")
        };
        let mut work = snapshot()
            .seq(5)
            .listed(
                listed().sessions([session("a")
                    .session_id("c")
                    .state(State::Waiting(Wait::Input))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        work.details.sessions.insert(
            "a".into(),
            tsumugi_protocol::SessionRead {
                transcript: Some(TranscriptRead {
                    id: "c".into(),
                    messages: vec![said("working")],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        let prompt = |shown: &Shown| crate::sessions::sessions(shown.work())[0].prompt.clone();
        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::AtWindow { .. }
        ));

        assert!(shown.take_board().is_some());
        let append = DetailsChange::TranscriptAppend {
            session: "a".into(),
            id: "c".into(),
            keep: 1,
            messages: vec![ask],
            pictures: Vec::new(),
            queued: Vec::new(),
            queued_ids: Vec::new(),
        };
        shown.take(Event::Patch(patch(6).change(append).build()));
        assert!(shown.take_board().is_none());

        assert!(matches!(
            prompt(&shown),
            crate::sessions::Prompt::Question { wait: 3, .. }
        ));
    }

    #[test]
    fn the_open_session_is_told_again_when_its_subagents_or_its_standing_change() {
        use tsumugi_model::links::Links;
        use tsumugi_model::subagents::{Agent, Standing};
        let at = |state| listed().sessions([session("a").session_id("c").state(state)]);
        let mut shown = Shown {
            work: snapshot().seq(5).listed(at(State::Working)).build(),
            session: Some("a".into()),
            ..Shown::default()
        };
        assert!(sight(Some("a".into()), BTreeSet::new(), false).subagents);
        assert!(!sight(None, BTreeSet::new(), false).subagents);
        let links = |standing| DetailsChange::Links {
            session: "a".into(),
            links: Links {
                agents: vec![Agent {
                    call: "1".into(),
                    id: None,
                    description: "Look".into(),
                    title: None,
                    kind: None,
                    prompt: String::new(),
                    standing,
                    started_ms: None,
                    ended_ms: None,
                    steps: vec![],
                }],
                ..Links::default()
            },
        };
        let told = [
            (links(Standing::Running), true),
            (links(Standing::Running), false),
            (links(Standing::Done), true),
        ];
        for (seq, (change, expected)) in (6..).zip(told) {
            shown.take(patch(seq).change(change).into());
            assert_eq!(shown.take_detail().is_some(), expected);
        }
        shown.take(patch(9).listed(at(State::Idle)).into());
        assert!(shown.take_detail().is_some());
    }

    #[test]
    fn board_updates_follow_snapshots_resumes_and_board_inputs() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));
        assert!(shown.take_board().is_some());
        assert!(shown.take_board().is_none());
        let streaming = [
            DetailsChange::Conversation {
                session: "a".into(),
                conversation: tsumugi_protocol::ConversationRead {
                    id: "c".into(),
                    stats: Default::default(),
                    queued: vec![],
                    queued_ids: vec![],
                },
            },
            DetailsChange::Timeline {
                session: "a".into(),
                entries: vec![],
            },
        ];
        for (seq, change) in (6..).zip(streaming) {
            shown.take(patch(seq).change(change).into());
            assert!(shown.take_board().is_none());
        }
        let inputs = [
            Change::Tree(waits(&[("a", 2)])),
            Change::PullRequestInbox(vec![]),
            Change::Details(DetailsChange::TaskUsage {
                task: "task".into(),
                usage: None,
            }),
        ];
        for (seq, change) in (8..).zip(inputs) {
            shown.take(patch(seq).change(change).into());
            assert!(shown.take_board().is_some());
            assert!(shown.take_board().is_none());
        }
        shown.set_paused(true);
        shown.set_paused(false);
        assert!(shown.take_board().is_some());
    }

    #[test]
    fn a_patch_that_changes_nothing_of_what_is_read_only_tells_the_waits() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let next = shown.take(Event::Patch(patch(6).change(waits(&[("a", 2)])).build()));

        assert!(matches!(next, Next::Tell), "{next:?}");
        assert_eq!(shown.work().seq, Seq(6));
        assert_eq!(shown.work().tree.waits["a"], 2);
    }

    #[test]
    fn a_patch_already_in_the_snapshot_is_passed_over() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let next = shown.take(Event::Patch(patch(5).change(waits(&[])).build()));

        assert_eq!(next, Next::Nothing);
        assert_eq!(shown.work().tree.waits["a"], 1);
    }

    #[test]
    fn a_patch_missed_asks_for_the_whole_work_again() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("a", 1)]))));

        let next = shown.take(Event::Patch(patch(8).change(waits(&[])).build()));

        assert_eq!(next, Next::Ask(Box::new(Request::Snapshot)));
        assert_eq!(shown.work().seq, Seq(5));
    }

    #[test]
    fn selection_reads_its_timeline_and_transcript_and_drops_the_previous_selection() {
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work_with(&[("wait", 1)]))));
        let Next::Ask(request) = shown.select(Some("opened".into())) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert_eq!(sight.session.as_deref(), Some("opened"));
        assert!(sight.details);
        assert_eq!(
            sight.suggestions, sight.conversations,
            "suggested prompts are asked for the sessions whose conversation is read"
        );
        assert_eq!(
            sight.conversations.into_iter().collect::<Vec<_>>(),
            ["opened", "wait"]
        );
        let Next::Ask(request) = shown.select(None) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert_eq!(sight.session, None);
        assert_eq!(
            sight.conversations.into_iter().collect::<Vec<_>>(),
            ["wait"]
        );
    }

    #[test]
    fn only_a_listed_selection_declares_its_agent_login_and_directory_for_commands() {
        let mut shown = Shown::default();
        let work = snapshot()
            .listed(
                listed().sessions([session("a")
                    .agent(Agent::Pi)
                    .profile("pi", Some("/login"))
                    .cwd("/work")]),
            )
            .build();
        let watched = |next| match next {
            Next::Ask(request) => match *request {
                Request::Watch(sight) => sight.commands,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        assert_eq!(watched(shown.take(Event::Snapshot(Box::new(work)))), None);
        assert_eq!(watched(shown.select(Some("absent".into()))), None);
        let commands = watched(shown.select(Some("a".into()))).unwrap();
        assert_eq!(commands.agent, Agent::Pi);
        assert_eq!(commands.home, Some("/login".into()));
        assert_eq!(commands.dir, PathBuf::from("/work"));
        assert_eq!(watched(shown.select(None)), None);
    }

    #[test]
    fn commands_refresh_the_detail_and_only_the_current_agent_login_and_directory_are_offered() {
        use tsumugi_model::Command;
        use tsumugi_protocol::{CommandsRead, PromptChange};

        let row = || session("a").profile("claude", Some("/login")).cwd("/work");
        let work = snapshot().seq(5).listed(listed().sessions([row()])).build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        shown.select(Some("a".into()));
        assert!(shown.take_detail().unwrap().unwrap().commands.is_empty());

        let catalogue = CommandsRead {
            agent: Agent::Claude,
            home: Some("/login".into()),
            dir: "/work".into(),
            commands: vec![Command {
                name: "review".into(),
                description: "Review the change".into(),
                argument_hint: "[file]".into(),
            }],
        };
        let event = |seq, read| patch(seq).change(PromptChange::Commands { read }).into();
        for (seq, other) in [
            CommandsRead {
                agent: Agent::Pi,
                ..catalogue.clone()
            },
            CommandsRead {
                home: None,
                ..catalogue.clone()
            },
            CommandsRead {
                dir: "/elsewhere".into(),
                ..catalogue.clone()
            },
        ]
        .into_iter()
        .enumerate()
        {
            shown.take(event(6 + seq as u64, other));
            assert!(
                sessions::detail(shown.work(), "a", false)
                    .unwrap()
                    .commands
                    .is_empty()
            );
        }

        shown.take(event(9, catalogue.clone()));
        let commands = shown.take_detail().unwrap().unwrap().commands;
        assert_eq!(commands[0].name, "review");
        assert_eq!(commands[0].description, "Review the change");
        assert_eq!(commands[0].argument_hint, "[file]");
        shown.take(event(
            10,
            CommandsRead {
                dir: "/other".into(),
                ..catalogue.clone()
            },
        ));
        assert!(shown.take_detail().unwrap().unwrap().commands.is_empty());
        shown.take(event(11, catalogue));
        assert!(!shown.take_detail().unwrap().unwrap().commands.is_empty());

        let moved = patch(12).listed(listed().sessions([row().cwd("/new-work")]));
        let Next::Ask(request) = shown.take(moved.into()) else {
            panic!()
        };
        let Request::Watch(sight) = *request else {
            panic!()
        };
        assert_eq!(sight.commands.unwrap().dir, PathBuf::from("/new-work"));
        assert!(shown.take_detail().unwrap().unwrap().commands.is_empty());
    }

    #[test]
    fn latest_context_refreshes_the_open_sheet_even_when_totals_do_not_change() {
        let work = snapshot()
            .seq(5)
            .listed(listed().sessions([session("a").session_id("now")]))
            .build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        shown.select(Some("a".into()));
        let report = |context_used| DetailsChange::Conversation {
            session: "a".into(),
            conversation: tsumugi_protocol::ConversationRead {
                id: "now".into(),
                stats: tsumugi_model::ConversationStats {
                    context_used,
                    ..Default::default()
                },
                queued: Vec::new(),
                queued_ids: Vec::new(),
            },
        };
        shown.take(patch(6).change(report(Some(98_500))).into());
        assert_eq!(
            shown
                .take_detail()
                .unwrap()
                .unwrap()
                .consumption
                .unwrap()
                .context
                .as_deref(),
            Some("98.5k tokens")
        );
        shown.take(patch(7).change(report(None)).into());
        assert!(shown.take_detail().unwrap().unwrap().consumption.is_none());
        let probe = DetailsChange::Context {
            session: "a".into(),
            context: tsumugi_protocol::ContextRead {
                conversation: "now".into(),
                context: (500, 2000),
            },
        };
        shown.take(patch(8).change(probe).into());
        assert_eq!(
            shown
                .take_detail()
                .unwrap()
                .unwrap()
                .consumption
                .unwrap()
                .context
                .as_deref(),
            Some("25% used · 500 / 2k tokens")
        );
    }

    #[test]
    fn a_rollup_of_the_shown_session_refreshes_its_detail_and_another_sessions_does_not() {
        use tsumugi_model::timeline::rollup::{Kind, Node, Rollup, Standing, Summary};

        let rolled = |session: &str, standing| DetailsChange::TimelineRollup {
            session: session.into(),
            rollup: Some(Rollup {
                summary: Summary::default(),
                nodes: vec![Node {
                    kind: Kind::Session,
                    id: "w".into(),
                    title: "worker".into(),
                    standing,
                    progress: None,
                    session: Some("w".into()),
                    record: None,
                    code: None,
                    started_ms: None,
                    ended_ms: None,
                    entries: Vec::new(),
                    children: Vec::new(),
                    cut: 0,
                }],
                cut: 0,
            }),
        };
        let work = snapshot()
            .seq(5)
            .listed(listed().sessions([session("a"), session("b")]))
            .build();
        let mut shown = Shown::default();
        shown.take(Event::Snapshot(Box::new(work)));
        shown.select(Some("a".into()));
        assert!(shown.take_detail().unwrap().unwrap().rollup.is_none());

        shown.take(patch(6).change(rolled("b", Standing::Running)).into());
        assert!(shown.take_detail().is_none());

        shown.take(patch(7).change(rolled("a", Standing::Running)).into());
        let card = shown.take_detail().unwrap().unwrap().rollup.unwrap().cards[0].clone();
        assert_eq!(card.session.as_deref(), Some("w"));
        assert!(card.open);

        shown.take(
            patch(8)
                .change(DetailsChange::TimelineRollup {
                    session: "a".into(),
                    rollup: None,
                })
                .into(),
        );
        assert!(shown.take_detail().unwrap().unwrap().rollup.is_none());
    }
}
