use super::*;
use tsumugi_model::daemon::hex;
use tsumugi_model::testing::shell;

#[test]
fn details_edits_the_displayed_project_across_tree_selections() {
    use crate::tree::nav::ProjectPart;
    for row in [
        Item::Project(here(), "other".into()),
        Item::ProjectPart(here(), "other".into(), ProjectPart::Bots),
        Item::Workspace(here(), "/shared".into()),
    ] {
        let run = scenario()
            .with_state(|s| {
                s.content.focus = crate::content::Area::Details;
                s.tree.selected = Some(row);
            })
            .send(Msg::EditProject(here(), "shown".into()));
        let sheet = run.state().overlays.project_sheet.as_ref().unwrap();
        assert_eq!(sheet.project.as_deref(), Some("shown"));
        assert!(sheet.seed.is_none());
        assert_eq!(run.state().content.focus, crate::content::Area::Details);
    }
}

#[test]
fn details_edits_the_displayed_bot_from_bot_and_home_chat_rows() {
    for row in [
        Item::Bot(here(), "other".into(), "other".into()),
        Item::Session(here(), "home".into()),
    ] {
        let run = scenario()
            .with_state(|s| {
                s.content.focus = crate::content::Area::Details;
                s.tree.selected = Some(row);
            })
            .send(Msg::EditBot(here(), "shown".into(), "bot".into()));
        let sheet = run.state().overlays.bot_sheet.as_ref().unwrap();
        assert_eq!(sheet.environment, here());
        assert_eq!(sheet.project, "shown");
        assert_eq!(sheet.bot.as_deref(), Some("bot"));
        assert_eq!(run.state().content.focus, crate::content::Area::Details);
    }
}

#[test]
fn another_environment_s_tab_has_its_details_read_by_that_environment_s_host() {
    use crate::testing::{shows_there, there};
    let run = scenario().event(snapshot().listed(listing()));
    let run =
        shows_there(run, [session("b").cwd("/t")]).send(Msg::ShowSession(there(), "b".into()));
    let watched_by = |environment: &EnvironmentId| {
        run.state()
            .hosts
            .get(environment)
            .map(|h| h.watched.session.clone())
    };
    assert_eq!(watched_by(&there()), Some(Some("b".into())));
    assert_eq!(watched_by(&here()), Some(None));
    let again = run.send(Msg::DetailsReadAgain);
    assert_eq!(
        again.last_effects(),
        [Effect::Host {
            environment: there(),
            request: Request::ReadAgain,
        }]
    );
}

#[test]
fn the_host_is_asked_to_read_what_the_panel_shows_once_each_time_it_changes() {
    let run = scenario().send_all([
        shown(Some("a"), Some("/w")),
        shown(Some("a"), Some("/w")),
        Msg::DetailsTab(LOG),
        Msg::DetailsTab(LOG),
        shown(None, Some("/w")),
    ]);
    let sights: Vec<_> = watched(&run)
        .into_iter()
        .map(|s| {
            (
                s.session,
                s.overview,
                s.repositories
                    .into_iter()
                    .map(|r| (r.worktree, r.spot))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        sights,
        [
            (
                Some("a".into()),
                true,
                vec![
                    ("/w".into(), Spot::Files(Rev::WorkingCopy)),
                    ("/w".into(), Spot::Branch)
                ]
            ),
            (Some("a".into()), false, vec![("/w".into(), Spot::Log)]),
            (None, false, vec![("/w".into(), Spot::Log)]),
        ]
    );
}

#[test]
fn opening_the_turn_snapshots_heading_focuses_the_list() {
    use tsumugi_protocol::{TurnSnapshot, TurnSnapshotKind, TurnSnapshotsRead};
    let run = Scenario::new()
        .event(work(DetailsWork::default()))
        .send(shown(Some("a"), Some("/w")))
        .send(Msg::DetailsTab(1))
        .event(patch(2).change(DetailsChange::TurnSnapshots {
            session: "a".into(),
            read: Some(TurnSnapshotsRead {
                worktree: "/w".into(),
                snapshots: vec![TurnSnapshot {
                    number: 1,
                    kind: TurnSnapshotKind::Turn,
                    commit: "abc".into(),
                    at_ms: 0,
                }],
            }),
        }))
        .send(Msg::DetailsKey(Key::Open));
    assert!(run.effects().contains(&Effect::FocusTurnSnapshots));
}

#[test]
fn the_same_path_on_another_machine_keeps_neither_session_nor_commit() {
    use crate::testing::there;
    let mut details = Details::default();
    follow(
        &mut details,
        &Showing {
            tab: Some(Tab::Session(there(), "work".into())),
            place: Some(Place::at(&there(), "/w")),
        },
    );
    assert!(details.drill.open(&Listing::Log(three_commits())));
    follow(
        &mut details,
        &Showing {
            tab: Some(Tab::Viewer(here(), "/w/photo.png".into())),
            place: Some(Place::at(&here(), "/w")),
        },
    );
    assert_eq!(details.shown.session, None);
    assert_eq!(details.drill.commit(), None);
}

#[test]
fn switching_sessions_in_one_worktree_leaves_the_previous_prompt_row() {
    let mut details = Details::default();
    let session = |id: &str| Showing {
        tab: Some(Tab::Session(here(), id.into())),
        place: Some(Place::at(&here(), "/w")),
    };
    follow(&mut details, &session("a"));
    let prompt = crate::details::PromptRow::new(tsumugi_model::links::Prompt {
        turn: 1,
        text: "first".into(),
        at_ms: None,
    });
    assert!(
        details
            .drill
            .open(&Listing::Entries(vec![Entry::Prompt(prompt)]))
    );
    follow(&mut details, &session("b"));
    assert!(!details.drill.shows_row());
}

#[test]
fn a_new_worktree_takes_the_panel_back_to_its_sheet_s_top() {
    let log = RepositoryRead {
        spot: Spot::Log,
        listing: Ok(Read::Log(vec![tsumugi_model::repository::Commit {
            id: "c1".into(),
            ..Default::default()
        }])),
        revision: None,
    };
    let opened = scenario()
        .event(snapshot().listed(listing().worktree(crate::testing::worktree("/v", "/w", "other"))))
        .send_all([
            shown(Some("a"), Some("/w")),
            shown(None, Some("/w")),
            Msg::DetailsTab(LOG),
        ])
        .event(patch(2).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: log,
        }))
        .send(Msg::DetailsKey(Key::Open));
    assert_eq!(
        opened.state().details.drill.spot(),
        Some(Spot::Files(Rev::Commit("c1".into())))
    );
    let same = opened.send(shown(Some("a"), Some("/w")));
    assert_eq!(
        same.state().details.drill.spot(),
        Some(Spot::Files(Rev::Commit("c1".into())))
    );
    // A draft is where it was made, as a session not listed is not.
    let moved = same.send(Msg::Show {
        thing: Tab::draft(here(), "/v"),
        place: Some(Place::at(&here(), "/v")),
        how: None,
    });
    assert_eq!(moved.state().details.drill, Drill::new(LOG));
}

#[test]
fn the_sheet_keys_choose_a_sheet_and_step_along_from_its_top() {
    let cases: Vec<(Vec<Msg>, usize)> = vec![
        (vec![], OVERVIEW),
        (vec![Msg::DetailsTab(CHANGES)], CHANGES),
        (vec![Msg::DetailsTabStep(1)], CHANGES),
        (vec![Msg::DetailsTabStep(-1)], TIMELINE + 1),
        (
            vec![Msg::DetailsTab(TIMELINE), Msg::DetailsTabStep(1)],
            TIMELINE + 1,
        ),
    ];
    for (msgs, sheet) in cases {
        let run = scenario()
            .send(shown(Some("a"), Some("/w")))
            .send_all(msgs.clone());
        assert_eq!(run.state().details.drill, Drill::new(sheet), "{msgs:?}");
    }
}

#[test]
fn the_keys_on_the_entries_use_the_row_selected() {
    let links = Links {
        urls: vec![link(LinkKind::Url, "https://a.dev")],
        files: vec![link(LinkKind::File(Touch::Edited), "/w/a.rs")],
        ..Default::default()
    };
    // (keys, effects of the last); rows: Links heading, url, Files
    // heading, file.
    let cases: Vec<(Vec<Key>, Vec<Effect>)> = vec![
        (
            vec![Key::Down, Key::Open],
            vec![Effect::Open {
                environment: here(),
                target: "https://a.dev".into(),
            }],
        ),
        (
            vec![Key::Down, Key::Copy],
            vec![Effect::Copy {
                text: "https://a.dev".into(),
                done: "Copied https://a.dev".into(),
            }],
        ),
        (vec![Key::Down, Key::Reveal], vec![]),
        (
            vec![Key::Last, Key::Reveal],
            vec![Effect::Reveal {
                environment: here(),
                path: "/w/a.rs".into(),
            }],
        ),
        (
            vec![Key::Last, Key::Open],
            vec![Effect::Open {
                environment: here(),
                target: "/w/a.rs".into(),
            }],
        ),
        (vec![Key::Copy], vec![]),
    ];
    for (keys, want) in cases {
        let run = scenario()
            .event(work(read("a", with_links(links.clone()))))
            .send_all([
                shown(Some("a"), None),
                Msg::DetailsShowComponent(Component::Files),
            ])
            .send_all(keys.iter().copied().map(Msg::DetailsKey));
        assert_eq!(local(&run), want, "{keys:?}");
    }
}

#[test]
fn opening_a_session_row_shows_it_while_it_runs() {
    let peers = |name: &str| Links {
        peers: vec![Peer {
            name: name.into(),
            sent: true,
            received: false,
        }],
        ..Default::default()
    };
    let running = scenario()
        .event(work(read("a", with_links(peers("b")))))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(AGENTS)])
        .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
    assert_eq!(local(&running), [Effect::ShowSession(here(), "b".into())]);
    let gone = scenario()
        .event(work(read("a", with_links(peers("gone")))))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(AGENTS)])
        .send(Msg::DetailsClick(1));
    assert_eq!(local(&gone), [Effect::Notice("gone is not running".into())]);
    let revealed = gone.send(Msg::DetailsKey(Key::Reveal));
    assert_eq!(local(&revealed), []);
}

#[test]
fn a_heading_folds_its_group_and_stays_selected() {
    let links = Links {
        urls: (0..3)
            .map(|i| link(LinkKind::Url, &format!("https://{i}.dev")))
            .collect(),
        files: vec![link(LinkKind::File(Touch::Read), "/w/a.rs")],
        ..Default::default()
    };
    let run = scenario()
        .event(work(read("a", with_links(links))))
        .send_all([
            shown(Some("a"), None),
            Msg::DetailsShowComponent(Component::Files),
        ])
        .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Fold)]);
    let d = &run.state().details;
    assert!(is_folded(d, Group::Links));
    let listing = entries_of(&run).unwrap();
    assert_eq!(d.drill.selected(&listing), listing.heading(Group::Links));
    let unfolded = run.send(Msg::DetailsKey(Key::Open));
    assert!(!is_folded(&unfolded.state().details, Group::Links));
}

#[test]
fn the_panel_is_open_with_its_side_panel_and_reads_by_the_settings() {
    let run = scenario().event(crate::config::testing::configured(
        "[details]\nlinks_shown = 3\n",
    ));
    assert!(run.state().details.shown.open);
    assert_eq!(run.state().details.shown.settings.links_shown, 3);
    let hidden = run.send(Msg::PanelToggle(
        crate::chrome::panels::layout::Side::Details,
    ));
    assert!(!hidden.state().details.shown.open);
    let again = hidden.send(Msg::PanelToggle(
        crate::chrome::panels::layout::Side::Details,
    ));
    assert!(again.state().details.shown.open);
}

#[test]
fn a_group_folded_shows_its_first_few_again_once_unfolded() {
    let links = Links {
        files: (0..8)
            .map(|i| link(LinkKind::File(Touch::Read), &format!("/w/{i}.rs")))
            .collect(),
        ..Default::default()
    };
    let run = scenario()
        .event(crate::config::testing::configured(
            "[details]\nlinks_shown = 2\n",
        ))
        .event(work(read("a", with_links(links))))
        .send_all([
            shown(Some("a"), None),
            Msg::DetailsShowComponent(Component::Files),
        ]);
    // Rows: heading, two files, the row to show all.
    let all = run.send(Msg::DetailsClick(3));
    assert_eq!(all.state().details.opened, HashSet::from([Group::Files]));
    let folded = all.send(Msg::DetailsClick(0));
    assert!(folded.state().details.opened.is_empty());
    let unfolded = folded.send(Msg::DetailsClick(0));
    let Some(Listing::Entries(entries)) = entries_of(&unfolded) else {
        panic!("no entries");
    };
    assert_eq!(entries.len(), 4);
}

#[test]
fn process_rows_are_available_without_a_transcript_and_follow_only_the_shown_session() {
    let processes = SessionRead {
        processes: Some(vec![Process {
            key: "process-123".into(),
            pid: 123,
            name: "server".into(),
            ..Default::default()
        }]),
        ..Default::default()
    };
    let run = scenario()
        .event(work(read("session-one", processes)))
        .send(shown(Some("session-one"), None));
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        panic!("processes without transcript links")
    };
    assert!(
        entries
            .iter()
            .any(|e| matches!(e, Entry::Process(p) if p.pid == 123))
    );
    let other = entries_of(&run.send(shown(Some("session-two"), None)));
    assert!(
        !matches!(other, Some(Listing::Entries(e)) if e.iter().any(|e| matches!(e, Entry::Process(_))))
    );
}

#[test]
fn profiles_toggle_from_their_configured_fold() {
    let settings = format!(
        "{PORTS_TAB}[[panel.environment.tabs]]
title='Status'
components=['environment', {{component='profiles', folded=true}}]"
    );
    let mut run = Scenario::new()
        .event(crate::config::testing::configured(&settings))
        .send(shown(Some("a"), None))
        .send(Msg::DetailsTab(1));
    for expected in [true, false, true] {
        let Some(Listing::Entries(rows)) = entries_of(&run) else {
            panic!("missing profiles")
        };
        assert!(matches!(rows.as_slice(), [Entry::Heading { folded, .. }] if *folded == expected));
        run = run.send(Msg::DetailsClick(0));
    }
}

#[test]
fn status_keeps_the_listener_owner_when_another_session_is_selected() {
    let ports = SessionRead {
        ports: Some(vec![listening(5173, "localhost")]),
        ..Default::default()
    };
    let run = Scenario::new()
        .event(crate::config::testing::configured(PORTS_TAB))
        .event(work(read("b", ports)))
        .send(shown(Some("a"), None))
        .send(Msg::DetailsTab(1));
    let Some(Listing::Entries(rows)) = entries_of(&run) else {
        panic!("missing Status ports")
    };
    assert!(matches!(
        rows.first(),
        Some(Entry::Heading {
            group: Group::Ports,
            folded: true,
            ..
        })
    ));
    let run = run.send(Msg::DetailsClick(0));
    let Some(Listing::Entries(rows)) = entries_of(&run) else {
        panic!("missing Status ports")
    };
    let row = &rows[1];
    assert!(matches!(row,Entry::Listener(port,owner) if owner.id=="b" && port.port==5173));
    assert!(matches!(
        used(&run.state().details, row, Use::Open(Opening::Existing)).as_slice(),
        [Effect::OpenPort { port: 5173, .. }]
    ));
    assert!(
        matches!(used(&run.state().details,row,Use::Copy).as_slice(),[Effect::Copy{text,..}] if text.contains("5173"))
    );
}

/// The ports listed, as `owner:port`.
fn listed_ports(run: &Scenario) -> Vec<String> {
    let work = run.state().hosts.own_work().unwrap();
    listeners(&run.state().details, work)
        .iter()
        .map(|row| match row {
            Entry::Listener(port, owner) => format!("{}:{}", owner.name, port.port),
            other => panic!("{other:?} is no port"),
        })
        .collect()
}

#[test]
fn status_lists_the_ports_of_running_terminals_beside_those_of_sessions() {
    let ended = tsumugi_model::TerminalSession {
        exit: Some(0),
        ..shell(8, "/r")
    };
    let mut read = DetailsWork::default();
    for (id, port) in [("a".to_string(), 3000), (hex(7), 4000), (hex(8), 5000)] {
        read.sessions.entry(id).or_default().ports = Some(vec![listening(port, "localhost")]);
    }
    let run = Scenario::new()
        .event(crate::config::testing::configured(PORTS_TAB))
        .event(
            snapshot()
                .listed(listing().terminals([shell(7, "/r"), ended]))
                .details(read),
        )
        .send(shown(Some("a"), None))
        .send(Msg::DetailsTab(1));
    assert_eq!(listed_ports(&run), ["a:3000", "shell-7:4000"]);
}

#[test]
fn a_project_lists_the_ports_of_the_terminals_in_it_and_of_those_its_sessions_opened() {
    let opener = tsumugi_model::SessionId::new();
    let lead = session("lead").cwd("/shop/api").delegation(opener);
    let opened = tsumugi_model::TerminalSession {
        opener: Some(opener),
        ..shell(8, "/elsewhere")
    };
    let mut read = DetailsWork::default();
    for (id, port) in [(7, 4000), (8, 5000), (9, 6000)] {
        read.sessions.entry(hex(id)).or_default().ports = Some(vec![listening(port, "localhost")]);
    }
    let run = Scenario::new()
        .event(
            snapshot()
                .listed(listed().outside_git().session(lead).terminals([
                    shell(7, "/shop/web"),
                    opened,
                    shell(9, "/elsewhere"),
                ]))
                .with(|w| {
                    w.tree.projects = vec![
                        tsumugi_model::testing::project("p", "Shop")
                            .repo("/shop")
                            .build(),
                    ];
                })
                .details(read),
        )
        .with_state(|s| {
            s.details.shown.open = true;
            s.details.shown.project = Some("p".into());
        });
    assert_eq!(listed_ports(&run), ["shell-7:4000", "shell-8:5000"]);
}

#[test]
fn bot_history_follows_its_home_until_status_opens() {
    let mut d = of_window();
    d.shown.open = true;
    d.shown.bot = Some(("p".into(), "b".into()));
    d.shown.worktree = Some("/bot".into());
    assert_eq!(d.shown.subject(), Subject::Bot);
    assert_eq!(history_sight(&d).unwrap().dir, d.shown.worktree);
    let _ = show_tab(&mut d, 1);
    assert!(history_sight(&d).is_none());
}

#[test]
fn a_project_requests_ports_while_its_overview_is_visible() {
    let mut d = of_window();
    d.shown.open = true;
    d.shown.project = Some("p".into());
    assert_eq!(d.shown.subject(), Subject::Project);
    assert!(sight(&d).all_ports);
    assert!(!lists_profiles(&d));
}

#[test]
fn status_subscribes_to_all_ports_only_while_selected() {
    let mut d = ports_run(vec![]).state().details.clone();
    assert!(!sight(&d).all_ports);
    assert!(!sight(&d).host_processes);
    let _ = show_tab(&mut d, 1);
    assert!(sight(&d).all_ports);
    assert!(sight(&d).host_processes);
    assert!(lists_profiles(&d));
    assert!(meters(&d).is_some());
    let _ = step_tab(&mut d, 1);
    assert!(!lists_profiles(&d));
    assert!(!sight(&d).all_ports);
    assert!(!sight(&d).host_processes);
}

#[test]
fn the_ports_a_session_listens_on_are_listed_under_a_heading_of_their_own() {
    let run = ports_run(vec![
        listening(3000, "localhost"),
        listening(5173, "localhost"),
    ]);
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        panic!("no entries");
    };
    let ports: Vec<_> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Port(p) => Some(p.port),
            _ => None,
        })
        .collect();
    assert_eq!(ports, [3000, 5173]);
    assert!(entries.iter().any(|e| matches!(
        e,
        Entry::Heading {
            group: Group::Ports,
            count: 2,
            ..
        }
    )));
    // Ports are not what runs: the Running group does not count them.
    assert!(!entries.iter().any(|e| matches!(
        e,
        Entry::Heading {
            group: Group::Running,
            ..
        }
    )));
}
