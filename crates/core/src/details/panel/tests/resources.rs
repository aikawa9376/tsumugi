use super::*;

#[test]
fn the_overview_lists_the_newest_trees_each_folding_on_its_own() {
    let overview = scenario()
        .event(work(read("a", planned())))
        .send(shown(Some("a"), None));
    assert_eq!(
        timeline_keys(&overview),
        [
            "tree t4", "t4a", "tree t3", "t3a", "tree t2", "t2a", "more 1"
        ]
    );
    assert_eq!(selected_key(&overview).as_deref(), Some("tree t4"));
    let folded = overview.send(Msg::DetailsKey(Key::Open));
    assert_eq!(
        timeline_keys(&folded),
        ["tree t4", "tree t3", "t3a", "tree t2", "t2a", "more 1"]
    );
    assert_eq!(selected_key(&folded).as_deref(), Some("tree t4"));
    let from_task = folded.send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Fold),
    ]);
    assert_eq!(
        timeline_keys(&from_task),
        ["tree t4", "tree t3", "tree t2", "t2a", "more 1"]
    );
    assert_eq!(selected_key(&from_task).as_deref(), Some("tree t3"));
}

#[test]
fn the_overview_s_row_past_its_trees_shows_them_all() {
    let overview = scenario()
        .event(work(read("a", planned())))
        .send(shown(Some("a"), None));
    let at = {
        let Some(Listing::Entries(entries)) = entries_of(&overview) else {
            panic!("the overview lists its rows");
        };
        entries
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Entry::More {
                        group: Group::Timeline,
                        ..
                    }
                )
            })
            .unwrap()
    };
    let all = overview.send(Msg::DetailsClick(at));
    assert_eq!(
        timeline_keys(&all),
        [
            "tree t4", "t4a", "tree t3", "t3a", "tree t2", "t2a", "tree t1", "t1a"
        ]
    );
}

#[test]
fn the_overview_says_nothing_of_a_timeline_its_agent_never_recorded() {
    let overview = scenario()
        .event(work(read(
            "a",
            SessionRead {
                links: Some(Links::default()),
                ..Default::default()
            },
        )))
        .send(shown(Some("a"), None));
    assert_eq!(timeline_keys(&overview), Vec::<String>::new());
}

#[test]
fn a_task_opened_that_is_removed_meanwhile_is_gone_back_from() {
    let opened = scenario()
        .event(work(read("a", working())))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)])
        .send_all([Msg::DetailsKey(Key::Last), Msg::DetailsKey(Key::Open)]);
    assert_eq!(opened.state().details.drill.task(), Some("c"));
    let mut entries = working().timeline.unwrap();
    entries.push(tsumugi_model::timeline::Entry {
        order: None,
        at_ms: 2,
        ops: serde_json::from_value(serde_json::json!([{"op": "remove", "id": "c"}])).unwrap(),
    });
    let gone = opened.event(patch(2).change(DetailsChange::Timeline {
        session: "a".into(),
        entries,
    }));
    assert_eq!(gone.state().details.drill.task(), None);
}

#[test]
fn a_sheet_without_a_list_scrolls() {
    let cases = [
        (Key::Down, Scroll::Down),
        (Key::Up, Scroll::Up),
        (Key::First, Scroll::Top),
        (Key::Last, Scroll::Bottom),
    ];
    for (key, scroll) in cases {
        let run = Scenario::new()
            .event(crate::config::testing::configured(
                "[[panel.environment.tabs]]\ntitle='Status'\ncomponents=['environment']",
            ))
            .send(Msg::DetailsKey(key));
        assert_eq!(local(&run), [Effect::ScrollDetails(scroll)], "{key:?}");
    }
}

#[test]
fn the_foot_shows_the_context_asked_for_only_while_its_conversation_goes_on() {
    let conversation = |id: &str| ConversationRead {
        id: id.into(),
        stats: ConversationStats::default(),
        queued: Vec::new(),
        queued_ids: Vec::new(),
    };
    let asked = |id: &str| ContextRead {
        conversation: id.into(),
        context: (50_000, 200_000),
    };
    let limits = vec![Limit {
        window: Window::Session,
        percent: 10.0,
        resets_ms: None,
        severity: Severity::Normal,
    }];
    // (conversation read, context asked of, usage shown, gauges, the
    // first a context's)
    let cases = [
        (
            "a-conversation",
            "a-conversation",
            Some(Agent::Claude),
            2,
            true,
        ),
        ("a-conversation", "old", Some(Agent::Claude), 1, false),
        ("old", "a-conversation", Some(Agent::Claude), 1, false),
        ("a-conversation", "a-conversation", None, 1, true),
    ];
    for (read_id, asked_id, usage_of, count, context) in cases {
        let mut details = read(
            "a",
            SessionRead {
                conversation: Some(conversation(read_id)),
                context: Some(asked(asked_id)),
                ..Default::default()
            },
        );
        details.usage.insert(
            Account {
                agent: Agent::Claude,
                home: None,
            },
            limits.clone(),
        );
        let run = scenario()
            .event(work(details).with(|w| w.agents = with_usage(Agent::Claude, usage_of.is_some())))
            .send(shown(Some("a"), None));
        let got = usage(&run.state().details, run.state().hosts.own_work(), 0);
        assert_eq!(
            (got.len(), got[0].context()),
            (count, context),
            "{read_id} {asked_id} {usage_of:?}"
        );
    }
}

#[test]
fn usage_depends_only_on_the_console_agent() {
    for agent in [Agent::Claude, Agent::Codex] {
        let facts = with_usage(agent, true);
        let facts = facts.of(agent);
        let account = Account { agent, home: None };
        let usage = |tab: Option<&Tab>| {
            let mut details = Details::default();
            follow_usage(&mut details, tab, account.clone(), facts, ShownLimits::ALL);
            details.shown.usage
        };
        for tab in [
            Tab::Session(here(), "session".into()),
            Tab::Draft {
                environment: here(),
                worktree: "/project".into(),
                id: Default::default(),
            },
        ] {
            assert_eq!(usage(Some(&tab)), Some(account.clone()));
        }
        assert_eq!(usage(Some(&Tab::Terminal(here(), 1))), None);
        assert_eq!(usage(None), None);
    }
    let mut details = Details::default();
    let draft = Tab::draft(here(), "/project");
    let codex = Account {
        agent: Agent::Codex,
        home: None,
    };
    follow_usage(&mut details, Some(&draft), codex, None, ShownLimits::ALL);
    assert_eq!(details.shown.usage, None, "nothing told of the agent");
}

#[test]
fn usage_filters_account_limits_by_the_shown_profile_while_keeping_context() {
    let account = Account {
        agent: Agent::Claude,
        home: None,
    };
    let mut details_work = read(
        "a",
        SessionRead {
            conversation: Some(ConversationRead {
                id: "a-conversation".into(),
                stats: ConversationStats {
                    context: Some((50_000, 200_000)),
                    ..Default::default()
                },
                queued: Vec::new(),
                queued_ids: Vec::new(),
            }),
            ..Default::default()
        },
    );
    details_work.usage.insert(
        account.clone(),
        vec![
            Limit {
                window: Window::Session,
                percent: 10.0,
                resets_ms: None,
                severity: Severity::Normal,
            },
            Limit {
                window: Window::Week,
                percent: 25.0,
                resets_ms: None,
                severity: Severity::Normal,
            },
            Limit {
                window: Window::WeekOf("Opus".into()),
                percent: 40.0,
                resets_ms: None,
                severity: Severity::Normal,
            },
        ],
    );
    let mut run = scenario()
        .event(work(details_work).with(|w| w.agents = with_usage(Agent::Claude, true)))
        .send(shown(Some("a"), None));
    let facts = with_usage(Agent::Claude, true);
    let mut d = run.state().details.clone();
    follow_usage(
        &mut d,
        Some(&Tab::Session(here(), "a".into())),
        account.clone(),
        facts.of(Agent::Claude),
        ShownLimits {
            session: false,
            week: true,
            models: false,
        },
    );
    let got = usage(&d, run.state().hosts.own_work(), 0);
    let labels: Vec<_> = got.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, ["Context", "Week"]);
    d.shown.usage_limits.models = true;
    let gauges = usage(&d, run.state().hosts.own_work(), 0);
    let labels_for = |c| {
        gauges_for(c, &gauges)
            .map(|g| g.label.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(labels_for(Component::WeekLimit), ["Week"]);
    assert_eq!(labels_for(Component::ModelLimits), ["Week · Opus"]);
    assert!(labels_for(Component::SessionLimit).is_empty());

    follow_usage(
        &mut d,
        Some(&Tab::Terminal(here(), 1)),
        account,
        facts.of(Agent::Claude),
        ShownLimits {
            session: false,
            week: false,
            models: false,
        },
    );
    assert_eq!(d.shown.usage_limits, ShownLimits::ALL);
    let _ = &mut run;
}

#[test]
fn about_is_folded_until_unfolded_and_copies_the_fact_selected() {
    let run = scenario()
        .event(work(read("a", SessionRead::default())))
        .send(shown(Some("a"), Some("/w")));
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        panic!("no entries");
    };
    assert!(matches!(
        entries.as_slice(),
        [Entry::Heading {
            group: Group::About,
            folded: true,
            ..
        }]
    ));
    let unfolded = run.send(Msg::DetailsKey(Key::Open));
    let Some(Listing::Entries(entries)) = entries_of(&unfolded) else {
        panic!("no entries");
    };
    let directory = entries
        .iter()
        .position(|e| matches!(e, Entry::Fact(f) if f.label == "Directory"))
        .expect("the directory is told");
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, Entry::Fact(f) if matches!(f.label, "Worktree" | "Workspace")))
    );
    let copied = unfolded
        .send(Msg::DetailsSelect(directory))
        .send(Msg::DetailsKey(Key::Copy));
    assert_eq!(
        local(&copied),
        [Effect::Copy {
            text: "/w".into(),
            done: "Copied /w".into(),
        }]
    );
    let opened = copied.send(Msg::DetailsKey(Key::Open));
    assert_eq!(local(&opened), []);
    let switched = opened.send(shown(Some("b"), Some("/w")));
    assert!(!is_folded(&switched.state().details, Group::About));
}

#[test]
fn a_row_under_running_folds_running() {
    let processes = SessionRead {
        processes: Some(vec![Process {
            key: "process-1".into(),
            pid: 1,
            name: "server".into(),
            ..Default::default()
        }]),
        ..Default::default()
    };
    let run = scenario()
        .event(work(read("a", processes)))
        .send(shown(Some("a"), None))
        .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Fold)]);
    assert!(is_folded(&run.state().details, Group::Running));
    let listing = entries_of(&run).unwrap();
    assert_eq!(
        run.state().details.drill.selected(&listing),
        listing.heading(Group::Running)
    );
}

#[test]
fn the_overview_tells_the_change_the_worktree_is_on_from_its_files_read() {
    let files = RepositoryRead {
        spot: Spot::Files(Rev::WorkingCopy),
        listing: Ok(Read::Files(Vec::new())),
        revision: Some(tsumugi_model::repository::Revision {
            author: String::new(),
            id: "x-full".into(),
            short: "x".into(),
            description: "core: keep it\n\nWhy.".into(),
        }),
    };
    let run = scenario()
        .event(work(DetailsWork::default()))
        .send(shown(Some("a"), Some("/w")))
        .event(patch(2).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: files,
        }));
    let change = working_copy(&run.state().details, run.state().hosts.own_work());
    assert_eq!(
        change.and_then(|v| v.revision).map(|r| r.short),
        Some("x".into())
    );
    let log = run.send(Msg::DetailsTab(LOG));
    assert_eq!(
        watched(&log).last().unwrap().repositories[0].spot,
        Spot::Log
    );
}

#[test]
fn the_overview_branch_follows_host_reads_without_reselecting_the_session() {
    use tsumugi_model::repository::{Branch, Comparison, Head};
    let branch_read = |head| DetailsChange::Repository {
        worktree: "/w".into(),
        read: RepositoryRead {
            spot: Spot::Branch,
            listing: Ok(Read::Branch(Box::new(Branch {
                head,
                operation: None,
                chosen: None,
                comparison: Comparison {
                    status: tsumugi_model::repository::Compared::Ready,
                    base: None,
                    merge_base: None,
                    ahead: 0,
                    behind: 0,
                    added: 0,
                    removed: 0,
                    files: Vec::new(),
                },
            }))),
            revision: None,
        },
    };
    let run = scenario()
        .event(work(DetailsWork::default()))
        .send(shown(Some("a"), Some("/w")))
        .event(patch(2).change(branch_read(Head::Branch("first".into()))))
        .event(patch(3).change(branch_read(Head::Branch("second".into()))));
    let place = shown_place(
        &run.state().details,
        run.state().hosts.own_work(),
        None,
        None,
    );
    assert_eq!(place.head, Some(Head::Branch("second".into())));
    let detached = run.event(patch(4).change(branch_read(Head::Detached("abc123".into()))));
    let place = shown_place(
        &detached.state().details,
        detached.state().hosts.own_work(),
        None,
        None,
    );
    assert_eq!(place.head, Some(Head::Detached("abc123".into())));
}

#[test]
fn the_agents_and_resources_sheets_are_read_from_the_conversation_and_not_the_worktree() {
    for sheet in [AGENTS, RESOURCES] {
        let run = scenario().send_all([shown(Some("a"), Some("/w")), Msg::DetailsTab(sheet)]);
        let sight = watched(&run).last().cloned().unwrap();
        assert!(sight.overview, "{sheet:?}");
        assert!(sight.repositories.is_empty(), "{sheet:?}");
    }
}

#[test]
fn opening_an_image_looks_at_it_in_the_lightbox() {
    for (keys, thing) in [
        (vec![Key::Down, Key::Open], drawn_tab()),
        (
            vec![Key::Last, Key::Open],
            Tab::Viewer(here(), "/w/plot.png".into()),
        ),
    ] {
        let run = with_images().send_all(keys.iter().copied().map(Msg::DetailsKey));
        assert_eq!(local(&run), [Effect::Lightbox(thing)], "{keys:?}");
    }
}

#[test]
fn opening_an_image_in_a_split_or_a_tab_shows_it_in_the_content() {
    let (drawn, file) = (drawn_tab(), Tab::Viewer(here(), "/w/plot.png".into()));
    // (keys, what is shown, how)
    let cases = [
        (
            vec![Key::Down, Key::OpenIn(Opening::Split(Axis::Row))],
            &drawn,
            Opening::Split(Axis::Row),
        ),
        (
            vec![Key::Last, Key::OpenIn(Opening::Tab)],
            &file,
            Opening::Tab,
        ),
        (
            vec![Key::Last, Key::OpenIn(Opening::Split(Axis::Column))],
            &file,
            Opening::Split(Axis::Column),
        ),
    ];
    for (keys, thing, how) in cases {
        let run = with_images().send_all(keys.iter().copied().map(Msg::DetailsKey));
        assert_eq!(
            local(&run),
            [Effect::Show {
                thing: thing.clone(),
                how
            }],
            "{keys:?}"
        );
    }
}

#[test]
fn a_click_on_an_image_looks_at_it_in_the_lightbox() {
    let (drawn, file) = (drawn_tab(), Tab::Viewer(here(), "/w/plot.png".into()));
    for (at, thing) in [(1, drawn), (2, file)] {
        let run = with_images().send(Msg::DetailsClick(at));
        assert_eq!(local(&run), [Effect::Lightbox(thing.clone())], "{thing:?}");
    }
}

#[test]
fn the_lightbox_holds_the_images_of_resources_in_their_order() {
    let file = Tab::Viewer(here(), "/w/plot.png".into());
    let run = with_images();
    let work = run.state().hosts.whole(&here());
    assert_eq!(
        images(&run.state().details, work, true),
        [drawn_tab(), file]
    );
    // A work machine's files are read on this computer by no viewer.
    assert_eq!(images(&run.state().details, work, false), [drawn_tab()]);
}

#[test]
fn only_an_image_opens_in_a_split_or_a_tab() {
    let links = Links {
        urls: vec![link(LinkKind::Url, "https://a.dev")],
        ..Default::default()
    };
    // (key on the address, effects)
    let cases = [
        (Key::OpenIn(Opening::Split(Axis::Row)), vec![]),
        (Key::OpenIn(Opening::Tab), vec![]),
    ];
    for (key, want) in cases {
        let run = scenario()
            .event(work(read("a", with_links(links.clone()))))
            .send_all([
                shown(Some("a"), None),
                Msg::DetailsShowComponent(Component::Files),
            ])
            .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(key)]);
        assert_eq!(local(&run), want, "{key:?}");
    }
}

#[test]
fn the_panel_stays_on_the_session_while_one_of_its_images_is_shown() {
    for thing in [drawn_tab(), Tab::Viewer(here(), "/w/plot.png".into())] {
        // The keys are in the panel the image is picked from, not on a row
        // of the sidebar, which would be told of in its place.
        let run = with_images()
            .send(Msg::Focus(crate::content::Area::Details))
            .send(Msg::Show {
                thing: thing.clone(),
                place: None,
                how: Some(Opening::Existing),
            });
        assert_eq!(
            run.state().details.shown.session.as_deref(),
            Some("a"),
            "{thing:?}"
        );
        assert!(entries_of(&run).is_some(), "{thing:?}");
    }
}

#[test]
fn a_file_shown_in_another_worktree_describes_no_session() {
    let run = with_images().send(Msg::Show {
        thing: Tab::Viewer(here(), "/elsewhere/a.png".into()),
        place: Some(Place::at(&here(), "/elsewhere")),
        how: None,
    });
    assert_eq!(run.state().details.shown.session, None);
}

#[test]
fn a_session_alone_keeps_its_toggle_but_a_checkout_has_no_drawer() {
    let run = laid_out("[[panel.session.tabs]]\ntitle='Mine'\ncomponents=['session']");
    let mut d = run.state().details.clone();
    let work = run.state().hosts.own_work();
    let body = parts(&d, work);
    assert_eq!(body[0].placed.component, Component::Session);
    assert!(body[0].said.is_none());
    assert!(matches!(
        body[0].rows.as_slice(),
        [Entry::Heading {
            group: Group::About,
            folded: true,
            ..
        }]
    ));
    d.shown.session = None;
    assert!(parts(&d, work)[0].rows.is_empty());
}

#[test]
fn copying_an_abbreviated_directory_uses_the_full_path() {
    let mut path = Fact::plain("Directory", "~/src".into());
    path.note = Some("/home/me/src".into());
    assert!(
        matches!(used(&Details::default(), &Entry::Fact(path), Use::Copy).as_slice(), [Effect::Copy { text, .. }] if text == "/home/me/src")
    );
}
