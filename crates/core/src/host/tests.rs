use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Event, Request, Version};

use super::Link;
use crate::effect::Effect;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{self, here, listing, session};

// Events rather than builders, so one case can mix patches and snapshots.
fn patch(seq: u64) -> Event {
    testing::patch(seq).into()
}

fn snapshot(seq: u64) -> Event {
    testing::snapshot().seq(seq).into()
}

/// An environment other than the window's own.
fn there() -> EnvironmentId {
    EnvironmentId::new("there")
}

fn asks_snapshot(environment: EnvironmentId) -> Effect {
    Effect::Host {
        environment,
        request: Request::Snapshot,
    }
}

fn seq_of(run: &Scenario, environment: &EnvironmentId) -> Option<u64> {
    run.state().hosts.work(environment).map(|w| w.seq.0)
}

#[test]
fn new_pull_request_comments_name_the_pull_without_reannouncing_its_snapshot() {
    use tsumugi_model::github::{LinkedPull, PullKey};
    use tsumugi_protocol::{Change, PullRequestCommentSummary, WorkPatch, WorkSnapshot};

    let row = |pending, latest| PullRequestCommentSummary {
        failed_checks: vec![],
        pull: LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 7,
            },
            title: "Improve startup".into(),
            url: "https://github.com/org/repo/pull/7".into(),
            stage: None,
            stale: false,
        },
        pending,
        latest,
        draft_ready: false,
    };
    let initial = WorkSnapshot {
        pull_request_inbox: vec![row(1, 2)],
        ..WorkSnapshot::default()
    };
    let run = Scenario::new().event(Event::Snapshot(Box::new(initial)));
    assert!(run.state().chrome.status.line.is_none());
    let updates = |seq, pulls| {
        Event::Patch(WorkPatch {
            seq: tsumugi_protocol::Seq(seq),
            changes: vec![Change::PullRequestInbox(pulls)],
        })
    };
    let run = run.event(updates(1, vec![row(2, 3)]));
    assert!(run.last_effects().iter().any(|effect| matches!(
        effect, Effect::LapseNotice { text, .. }
        if text.contains("org/repo#7") && text.contains("Improve startup")
    )));
    let run = run
        .event(updates(2, Vec::new()))
        .event(updates(3, vec![row(1, 3)]));
    assert!(
        !run.last_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::LapseNotice { .. }))
    );
}

#[test]
fn opening_the_window_says_hello_in_every_version_it_speaks_to_its_own_environments_host() {
    let run = Scenario::new().send(Msg::Opened {
        environment: there(),
        home: Default::default(),
    });
    assert!(run.last_effects().contains(&Effect::Host {
        environment: there(),
        request: Request::Hello {
            versions: tsumugi_protocol::SPOKEN.to_vec(),
        },
    }));
    assert!(run.last_effects().iter().any(|effect| matches!(effect,
        Effect::Host { environment, request: Request::Watch(sight) }
            if environment == &there() && sight.carries
    )));
    assert_eq!(run.state().hosts.environment, there());
    assert_eq!(run.state().hosts.own().link, Link::Opening);
}

#[test]
fn opening_another_environment_greets_its_host_once_and_names_it() {
    let run = Scenario::new().send(Msg::EnvironmentOpened {
        environment: there(),
        name: "Work machine".into(),
    });
    assert!(matches!(run.last_effects(), [
        Effect::Host { environment, request: Request::Hello { versions } },
        Effect::Host { environment: watched, request: Request::Watch(sight) }
    ] if environment == &there() && watched == environment &&
        versions == tsumugi_protocol::SPOKEN && sight.carries));
    assert_eq!(
        run.state().hosts.get(&there()).map(|h| &h.link),
        Some(&Link::Opening)
    );
    assert_eq!(run.state().hosts.environment, here());
    let renamed = run.send(Msg::EnvironmentOpened {
        environment: there(),
        name: "Renamed".into(),
    });
    assert!(renamed.last_effects().is_empty());
    assert_eq!(renamed.state().hosts.name(&there()), "Renamed");
}

#[test]
fn naming_the_window_s_own_environment_does_not_greet_its_host_again() {
    let run = Scenario::new().send(Msg::EnvironmentOpened {
        environment: here(),
        name: "This computer".into(),
    });
    assert!(run.last_effects().is_empty());
    assert_eq!(run.state().hosts.name(&here()), "This computer");
}

#[test]
fn the_answer_to_hello_decides_the_link_of_the_host_that_answered() {
    let cases = [
        (
            Event::Welcome {
                version: tsumugi_protocol::SPOKEN[0],
            },
            Link::Ready {
                version: tsumugi_protocol::SPOKEN[0],
            },
        ),
        (
            Event::Welcome {
                version: Version(u32::MAX),
            },
            Link::Refused {
                versions: vec![Version(u32::MAX)],
            },
        ),
        (
            Event::Refused {
                versions: vec![Version(7)],
            },
            Link::Refused {
                versions: vec![Version(7)],
            },
        ),
    ];
    for (event, link) in cases {
        let run = Scenario::new().event_from(there(), event.clone());
        let link_of = |environment| run.state().hosts.get(&environment).map(|h| &h.link);
        assert_eq!(link_of(there()), Some(&link), "{event:?}");
        assert_eq!(link_of(here()), Some(&Link::Opening), "{event:?}");
    }
}

#[test]
fn patches_apply_in_order_and_a_gap_asks_for_the_work_again_once() {
    // (events after a snapshot at 3, seq held, snapshots asked for)
    let cases: Vec<(Vec<Event>, Option<u64>, usize)> = vec![
        (vec![patch(4), patch(5)], Some(5), 0),
        (vec![patch(3)], Some(3), 0),
        (vec![patch(2), patch(4)], Some(4), 0),
        (vec![patch(5)], Some(3), 1),
        (vec![patch(5), patch(6), patch(7)], Some(3), 1),
        (vec![patch(5), snapshot(6), patch(8)], Some(6), 2),
        (vec![patch(5), snapshot(6), patch(7)], Some(7), 1),
    ];
    for environment in [here(), there()] {
        for (events, seq, asked) in cases.clone() {
            let run = Scenario::new()
                .event_from(environment.clone(), snapshot(3))
                .events_from(environment.clone(), events.clone());
            assert_eq!(seq_of(&run, &environment), seq, "{environment} {events:?}");
            let asks = run
                .effects()
                .iter()
                .filter(|e| **e == asks_snapshot(environment.clone()))
                .count();
            assert_eq!(asks, asked, "{environment} {events:?}");
        }
    }
}

#[test]
fn patches_before_the_first_snapshot_wait_for_it() {
    for environment in [here(), there()] {
        let run = Scenario::new().events_from(environment.clone(), [patch(1), patch(5)]);
        assert_eq!(run.state().hosts.work(&environment), None, "{environment}");
        // What the window shows is told; nothing is asked for.
        assert!(
            run.effects().iter().all(|e| matches!(e,
                Effect::Host { environment: to, request: Request::Watch(_) } if *to == environment)),
            "{environment} {:?}",
            run.effects()
        );
    }
}

#[test]
fn one_environments_snapshots_and_patches_leave_anothers_work_alone() {
    let run = Scenario::new()
        .event_from(here(), snapshot(3))
        .event_from(there(), snapshot(10))
        .event_from(there(), patch(11))
        .event_from(here(), patch(4));
    assert_eq!(seq_of(&run, &here()), Some(4));
    assert_eq!(seq_of(&run, &there()), Some(11));
}

#[test]
fn a_gap_in_one_environment_asks_only_its_host_for_the_work_again() {
    let run = Scenario::new()
        .event_from(here(), snapshot(3))
        .event_from(there(), snapshot(3))
        .event_from(there(), patch(5))
        .event_from(here(), patch(4));
    let asked: Vec<_> = run
        .effects()
        .iter()
        .filter(|e| {
            matches!(
                e,
                Effect::Host {
                    request: Request::Snapshot,
                    ..
                }
            )
        })
        .cloned()
        .collect();
    assert_eq!(asked, vec![asks_snapshot(there())]);
    assert_eq!(seq_of(&run, &here()), Some(4));
    // One host waiting for its snapshot does not keep another from asking.
    let run = run.event_from(here(), patch(6));
    assert_eq!(run.last_effects(), [asks_snapshot(here())]);
}

mod shown {
    use tsumugi_model::SessionId;
    use tsumugi_model::testing::SessionBuilder;

    use super::*;
    use crate::content::{Area, Tab};

    fn opener(id: SessionId) -> SessionBuilder {
        session("opener").delegation(id)
    }

    /// The window looking at `looking`, listing `listed`, then the host
    /// listing `appearing` besides.
    fn appears(looking: &str, listed: Vec<SessionBuilder>, appearing: SessionBuilder) -> Scenario {
        let mut all = listed.clone();
        all.push(appearing);
        Scenario::new()
            .event_from(here(), listing(listed).seq(1))
            .send(testing::show(Tab::Session(here(), looking.into())))
            .event_from(here(), testing::patch(2).listed(listed_of(all)))
    }

    fn listed_of(sessions: Vec<SessionBuilder>) -> tsumugi_protocol::Listed {
        tsumugi_protocol::testing::listed()
            .sessions(sessions)
            .build()
    }

    fn focused(run: &Scenario) -> Option<Tab> {
        run.state().content.windows.focused().cloned()
    }

    fn opened(run: &Scenario, tab: &Tab) -> bool {
        run.state().content.windows.shows_anywhere(tab)
    }

    #[test]
    fn a_session_asked_to_be_shown_opens_with_the_keys_while_its_opener_is_looked_at() {
        let id = SessionId::new();
        let run = appears("opener", vec![opener(id)], session("new").parent(id).show());
        assert_eq!(focused(&run), Some(Tab::Session(here(), "new".into())));
        assert_eq!(run.state().content.focus, Area::Prompt);
    }

    #[test]
    fn a_session_appearing_while_the_user_looks_elsewhere_opens_behind_the_shown_tab() {
        let id = SessionId::new();
        let run = appears(
            "other",
            vec![opener(id), session("other")],
            session("new").parent(id).show(),
        );
        assert_eq!(focused(&run), Some(Tab::Session(here(), "other".into())));
        assert!(opened(&run, &Tab::Session(here(), "new".into())));
    }

    #[test]
    fn a_session_started_in_the_background_is_only_listed() {
        let id = SessionId::new();
        let run = appears("opener", vec![opener(id)], session("new").parent(id));
        assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
        assert!(!opened(&run, &Tab::Session(here(), "new".into())));
    }

    #[test]
    fn a_session_asked_to_be_shown_by_another_opener_opens_behind_the_shown_tab() {
        let run = appears(
            "opener",
            vec![opener(SessionId::new())],
            session("new").parent(SessionId::new()).show(),
        );
        assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
        assert!(opened(&run, &Tab::Session(here(), "new".into())));
    }

    #[test]
    fn a_session_no_session_opened_opens_behind_the_shown_tab() {
        let run = appears("other", vec![session("other")], session("new").show());
        assert_eq!(focused(&run), Some(Tab::Session(here(), "other".into())));
        assert!(opened(&run, &Tab::Session(here(), "new".into())));
    }

    #[test]
    fn a_session_shown_already_that_appears_again_keeps_its_one_tab() {
        // As a bot's Home Chat does when its host comes back.
        let run = Scenario::new()
            .event_from(here(), listing(vec![session("other")]).seq(1))
            .send(testing::show(Tab::Session(here(), "home".into())))
            .event_from(
                here(),
                testing::patch(2).listed(listed_of(vec![session("other"), session("home").show()])),
            );
        let tab = Tab::Session(here(), "home".into());
        assert_eq!(run.state().content.windows.tabs_showing(&tab).len(), 1);
    }

    /// A terminal of id `id` the session of delegation `opener` started,
    /// asking that it be shown.
    fn shown_terminal(id: u128, opener: SessionId) -> tsumugi_model::TerminalSession {
        tsumugi_model::TerminalSession {
            opener: Some(opener),
            show: true,
            ..tsumugi_model::testing::shell(id, "/r/opener")
        }
    }

    /// The window looking at `looking`, listing `listed`, then the host
    /// listing `appearing` besides them.
    fn terminal_appears(
        looking: &str,
        listed: Vec<SessionBuilder>,
        appearing: tsumugi_model::TerminalSession,
    ) -> Scenario {
        let all = tsumugi_protocol::testing::listed()
            .sessions(listed.clone())
            .terminal(appearing)
            .build();
        Scenario::new()
            .event_from(here(), listing(listed).seq(1))
            .send(testing::show(Tab::Session(here(), looking.into())))
            .event_from(here(), testing::patch(2).listed(all))
    }

    #[test]
    fn a_terminal_asked_to_be_shown_switches_the_tab_without_taking_the_keys() {
        let id = SessionId::new();
        let run = terminal_appears("opener", vec![opener(id)], shown_terminal(7, id));
        assert_eq!(focused(&run), Some(Tab::Terminal(here(), 7)));
        assert_eq!(run.state().content.focus, Area::Sidebar);
    }

    #[test]
    fn a_terminal_appearing_while_the_input_has_focus_opens_behind_the_shown_tab() {
        let id = SessionId::new();
        let run = Scenario::new()
            .event_from(here(), listing(vec![opener(id)]).seq(1))
            .send(testing::show(Tab::Session(here(), "opener".into())))
            .send(Msg::Focus(Area::Prompt))
            .event_from(
                here(),
                testing::patch(2).listed(
                    tsumugi_protocol::testing::listed()
                        .sessions([opener(id)])
                        .terminal(shown_terminal(7, id)),
                ),
            );
        assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
        assert_eq!(run.state().content.focus, Area::Prompt);
        assert!(opened(&run, &Tab::Terminal(here(), 7)));
    }

    #[test]
    fn a_terminal_appearing_keeps_the_focus_of_each_non_input_area() {
        for area in [Area::Sidebar, Area::Details, Area::Console] {
            let id = SessionId::new();
            let run = Scenario::new()
                .event_from(here(), listing(vec![opener(id)]).seq(1))
                .send(testing::show(Tab::Session(here(), "opener".into())))
                .send(Msg::Focus(area))
                .event_from(
                    here(),
                    testing::patch(2).listed(
                        tsumugi_protocol::testing::listed()
                            .sessions([opener(id)])
                            .terminal(shown_terminal(7, id)),
                    ),
                );
            assert_eq!(focused(&run), Some(Tab::Terminal(here(), 7)));
            assert_eq!(run.state().content.focus, area);
        }
    }

    #[test]
    fn a_terminal_appearing_while_the_user_looks_elsewhere_opens_behind_the_shown_tab() {
        let id = SessionId::new();
        let run = terminal_appears(
            "other",
            vec![opener(id), session("other")],
            shown_terminal(7, id),
        );
        assert_eq!(focused(&run), Some(Tab::Session(here(), "other".into())));
        assert!(opened(&run, &Tab::Terminal(here(), 7)));
    }

    #[test]
    fn a_terminal_started_in_the_background_is_only_listed() {
        let id = SessionId::new();
        let unasked = tsumugi_model::TerminalSession {
            show: false,
            ..shown_terminal(7, id)
        };
        let run = terminal_appears("opener", vec![opener(id)], unasked);
        assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
        assert!(!opened(&run, &Tab::Terminal(here(), 7)));
    }

    #[test]
    fn a_terminal_started_by_another_or_by_no_session_opens_behind_the_shown_tab() {
        let id = SessionId::new();
        for opener_of_it in [Some(SessionId::new()), None] {
            let terminal = tsumugi_model::TerminalSession {
                opener: opener_of_it,
                ..shown_terminal(7, id)
            };
            let run = terminal_appears("opener", vec![opener(id)], terminal);
            assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
            assert!(opened(&run, &Tab::Terminal(here(), 7)));
        }
    }

    #[test]
    fn of_two_sessions_appearing_one_takes_the_keys_and_the_other_opens_behind() {
        let id = SessionId::new();
        let all = vec![
            opener(id),
            session("first").parent(id).show(),
            session("second").parent(id).show(),
        ];
        let run = Scenario::new()
            .event_from(here(), listing(vec![opener(id)]).seq(1))
            .send(testing::show(Tab::Session(here(), "opener".into())))
            .event_from(here(), testing::patch(2).listed(listed_of(all)));
        assert_eq!(focused(&run), Some(Tab::Session(here(), "first".into())));
        assert!(opened(&run, &Tab::Session(here(), "second".into())));
    }

    #[test]
    fn a_terminal_listed_again_is_not_shown_again() {
        let id = SessionId::new();
        let both = || {
            tsumugi_protocol::testing::listed()
                .sessions([opener(id)])
                .terminal(shown_terminal(7, id))
                .build()
        };
        let run = Scenario::new()
            .event_from(here(), testing::snapshot().listed(both()).seq(1))
            .send(testing::show(Tab::Session(here(), "opener".into())))
            .event_from(here(), testing::patch(2).listed(both()));
        assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
    }

    #[test]
    fn a_session_listed_again_is_not_shown_again() {
        let id = SessionId::new();
        let both = || vec![opener(id), session("new").parent(id).show()];
        let run = Scenario::new()
            .event_from(here(), listing(both()).seq(1))
            .send(testing::show(Tab::Session(here(), "opener".into())))
            .event_from(here(), testing::patch(2).listed(listed_of(both())));
        assert_eq!(focused(&run), Some(Tab::Session(here(), "opener".into())));
    }
}

#[test]
fn a_session_is_found_only_in_the_environment_it_runs_in() {
    let run = Scenario::new()
        .event_from(here(), listing([session("a").name("here-a")]))
        .event_from(there(), listing([session("b").name("there-b")]));
    let name = |environment: EnvironmentId, id: &str| {
        run.state()
            .hosts
            .session(&environment, id)
            .map(|(_, s)| s.name.clone())
    };
    assert_eq!(name(here(), "a").as_deref(), Some("here-a"));
    assert_eq!(name(there(), "b").as_deref(), Some("there-b"));
    assert_eq!(name(there(), "a"), None);
    assert_eq!(name(here(), "b"), None);
    assert_eq!(name(EnvironmentId::new("elsewhere"), "a"), None);
}

#[test]
fn the_same_session_id_in_two_environments_is_two_sessions() {
    let run = Scenario::new()
        .event_from(here(), listing([session("a").name("here-a")]))
        .event_from(there(), listing([session("a").name("there-a")]));
    let name = |environment: EnvironmentId| {
        run.state()
            .hosts
            .session(&environment, "a")
            .map(|(_, s)| s.name.clone())
    };
    assert_eq!(name(here()).as_deref(), Some("here-a"));
    assert_eq!(name(there()).as_deref(), Some("there-a"));
}

#[test]
fn what_the_host_says_of_a_request_is_said_in_the_status_line_and_typing_goes_to_the_pane() {
    use tsumugi_protocol::{Told, Typing};

    use crate::content::Tab;

    let said = |told: Told| {
        Scenario::new()
            .event(Event::Told(told))
            .state()
            .chrome
            .status
            .line
            .clone()
    };
    let notice = said(Told::Notice {
        text: "ended fix".into(),
    });
    assert_eq!(notice.as_deref(), Some("ended fix"));
    let failure = said(Told::Failure {
        text: "cannot end fix".into(),
    });
    assert_eq!(failure.as_deref(), Some("cannot end fix"));
    let typing = vec![Typing::Paste {
        text: "/rename fixer".into(),
    }];
    for environment in [here(), there()] {
        let run = Scenario::new().event_from(
            environment.clone(),
            Event::Type {
                session: "0a".into(),
                typing: typing.clone(),
            },
        );
        assert!(
            run.last_effects().contains(&Effect::TypeInto {
                tab: Tab::Session(environment.clone(), "0a".into()),
                typing: typing.clone(),
            }),
            "{environment}"
        );
    }
}

#[test]
fn a_failure_a_host_repeats_is_said_once_until_its_work_comes_again() {
    use tsumugi_protocol::Told;

    let failure = || {
        Event::Told(Told::Failure {
            text: "cannot reach the work host".into(),
        })
    };
    let line = |run: &Scenario| run.state().chrome.status.line.clone();
    let repeated = Scenario::new()
        .event(failure())
        .send(Msg::Status(None))
        .event(failure());
    assert_eq!(line(&repeated), None);
    let again = repeated.event(listing([session("a")])).event(failure());
    assert_eq!(line(&again).as_deref(), Some("cannot reach the work host"));
}

#[test]
fn a_host_that_answers_again_takes_its_failure_off_the_status_line() {
    use tsumugi_protocol::Told;

    let lost = || {
        Scenario::new().event(Event::Told(Told::Failure {
            text: "cannot reach the work host".into(),
        }))
    };
    let back = || Event::Welcome {
        version: tsumugi_protocol::SPOKEN[0],
    };
    let line = |run: &Scenario| run.state().chrome.status.line.clone();
    assert_eq!(line(&lost().event(back())), None);
    let other = lost().send(Msg::Status(Some("Saved".into()))).event(back());
    assert_eq!(line(&other).as_deref(), Some("Saved"));
}

#[test]
fn a_host_s_failure_is_named_after_its_environment_while_several_are_shown() {
    use tsumugi_protocol::Told;

    let run = Scenario::new()
        .send(Msg::EnvironmentOpened {
            environment: there(),
            name: "There".into(),
        })
        .event_from(
            there(),
            Event::Told(Told::Failure {
                text: "cannot reach the work host".into(),
            }),
        );
    assert_eq!(
        run.state().chrome.status.line.as_deref(),
        Some("There: cannot reach the work host")
    );
}

#[test]
fn a_browser_command_from_a_host_is_handed_to_the_window_with_the_environment_it_came_from() {
    use tsumugi_protocol::{BrowserCall, BrowserCommand};

    let call = BrowserCall {
        call: 5,
        dir: "/r".into(),
        command: BrowserCommand::TabList,
    };
    for environment in [here(), there()] {
        let run = Scenario::new().event_from(environment.clone(), Event::Browser(call.clone()));
        assert!(
            run.last_effects().contains(&Effect::Browser {
                environment: environment.clone(),
                call: call.clone(),
            }),
            "{environment}"
        );
    }
}

fn usage(cpu: f32) -> tsumugi_protocol::SystemUsage {
    tsumugi_protocol::SystemUsage {
        cpu: Some(cpu),
        gpu: None,
        memory: None,
        storage: None,
        cpu_note: String::new(),
        gpu_note: String::new(),
        memory_note: String::new(),
        storage_note: String::new(),
        host_processes: None,
    }
}

#[test]
fn what_the_host_read_for_the_details_changes_nothing_else_the_hosts_tell() {
    let run = Scenario::new().event_from(here(), snapshot(1));
    let held = run.state().hosts.without_details();
    let readings = run.state().hosts.readings();

    let run = run.event_from(
        here(),
        testing::patch(2).change(tsumugi_protocol::DetailsChange::System { usage: usage(0.5) }),
    );

    let hosts = &run.state().hosts;
    assert!(hosts.same_but_details(&held));
    assert!(!hosts.same_readings(&readings));
    assert_eq!(
        hosts.readings()[&here()]
            .system
            .as_ref()
            .and_then(|s| s.cpu),
        Some(0.5)
    );
}

#[test]
fn what_the_host_tells_besides_the_details_changes_nothing_they_read() {
    let run = Scenario::new().event_from(here(), snapshot(1));
    let held = run.state().hosts.without_details();
    let readings = run.state().hosts.readings();

    let run = run.event_from(
        here(),
        testing::patch(2).listed(testing::listed().session(session("a"))),
    );

    let hosts = &run.state().hosts;
    assert!(!hosts.same_but_details(&held));
    assert!(hosts.same_readings(&readings));
}

#[test]
fn a_host_heard_from_for_the_first_time_changes_both_the_hosts_and_their_readings() {
    let run = Scenario::new().event_from(here(), snapshot(1));
    let held = run.state().hosts.without_details();
    let readings = run.state().hosts.readings();

    let run = run.event_from(there(), snapshot(1));

    let hosts = &run.state().hosts;
    assert!(!hosts.same_but_details(&held));
    assert!(!hosts.same_readings(&readings));
}

#[test]
fn the_hosts_without_the_details_read_with_their_readings_as_the_hosts_do() {
    let run = Scenario::new().event_from(
        here(),
        testing::snapshot()
            .seq(4)
            .with(|w| w.details.system = Some(usage(0.25))),
    );
    let hosts = &run.state().hosts;
    let apart = hosts.without_details();
    let readings = hosts.readings();

    assert_eq!(apart.work(&here()).map(|w| &w.details.system), Some(&None));
    let joined = apart.joined(&here(), &readings).expect("work");
    assert_eq!(joined.details.system, Some(usage(0.25)));
    assert_eq!(joined.seq, hosts.work(&here()).unwrap().seq);
    assert!(hosts.same_but_details(&apart));
    assert!(hosts.same_readings(&readings));
}
