use super::*;

#[test]
fn a_session_that_listens_on_nothing_has_no_ports_heading() {
    let run = ports_run(Vec::new());
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        return;
    };
    assert!(!entries.iter().any(|e| matches!(
        e,
        Entry::Heading {
            group: Group::Ports,
            ..
        }
    )));
}

#[test]
fn a_port_opens_as_a_page_of_its_work_machine_and_copies_its_address() {
    // Rows: the Ports heading, then the port.
    let pressed = |key| {
        local(
            &ports_run(vec![listening(3000, "localhost")])
                .send(Msg::DetailsSelect(1))
                .send(Msg::DetailsKey(key)),
        )
    };
    assert_eq!(
        pressed(Key::Open),
        [Effect::OpenPort {
            environment: here(),
            port: 3000,
            url: "http://localhost:3000".into(),
        }]
    );
    assert_eq!(
        pressed(Key::Copy),
        [Effect::Copy {
            text: "localhost:3000".into(),
            done: "Copied localhost:3000".into(),
        }]
    );
    assert_eq!(pressed(Key::Reveal), []);
}

#[test]
fn resources_list_drawn_images_of_the_session_shown_after_its_artifacts() {
    let links = Links {
        artifacts: vec![link(LinkKind::Artifact, "https://claude.ai/artifact/a")],
        urls: vec![link(LinkKind::Url, "https://a.dev")],
        ..Default::default()
    };
    let run = scenario()
        .event(work(read("s1", with_links(links))))
        .send_all([
            shown(Some("s1"), None),
            Msg::DetailsShowComponent(Component::Files),
            told(Told {
                drawn: vec![Shot::console(1, 1, 1, 5, None)],
            }),
        ]);
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        panic!("no entries");
    };
    let groups: Vec<_> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Heading { group, .. } => Some(*group),
            _ => None,
        })
        .collect();
    assert_eq!(groups, [Group::Artifacts, Group::Images, Group::Links]);
}

#[test]
fn resources_show_the_image_files_they_have_small_copies_of_newest_first() {
    let image = |path: &str, at_ms: u64| tsumugi_model::links::ImageFile {
        path: path.into(),
        touch: Touch::Read,
        at_ms: Some(at_ms),
    };
    let thumb: Arc<str> = "data:image/png;base64,AA==".into();
    let read_now = SessionRead {
        links: Some(Links {
            images: vec![
                image("/w/a.png", 1),
                image("/w/b.png", 3),
                image("/w/c.png", 4),
            ],
            ..Default::default()
        }),
        thumbs: BTreeMap::from([
            ("/w/a.png".to_string(), Some(thumb.clone())),
            ("/w/b.png".to_string(), None),
        ]),
        ..Default::default()
    };
    let got = shots(
        &[Shot::console(9, 2, 2, 2, None)],
        read_now.links.as_ref().unwrap(),
        Some(&read_now),
    );
    assert_eq!(
        got.iter()
            .map(|s| (s.at_ms, s.thumb.clone()))
            .collect::<Vec<_>>(),
        [(Some(3), None), (Some(2), None), (Some(1), Some(thumb))]
    );
}

#[test]
fn the_console_s_images_and_the_files_run_newest_first_together() {
    let file = |path: &str, at_ms: Option<u64>| tsumugi_model::links::ImageFile {
        path: path.into(),
        touch: Touch::Read,
        at_ms,
    };
    let thumb: Arc<str> = "data:image/png;base64,AA==".into();
    // A file gone has no small copy, and is not listed.
    let read_now = SessionRead {
        links: Some(Links {
            images: vec![file("/w/a.png", Some(9)), file("/w/b.png", None)],
            ..Default::default()
        }),
        thumbs: BTreeMap::from([("/w/a.png".to_string(), Some(thumb))]),
        ..Default::default()
    };
    let got = shots(
        &[Shot::console(1, 2, 2, 5, None)],
        read_now.links.as_ref().unwrap(),
        Some(&read_now),
    );
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].at_ms, Some(9));
    assert_eq!(got[1].at_ms, Some(5));
}

#[test]
fn resources_list_links_only_for_the_session_they_were_read_for() {
    let links = Links {
        urls: vec![link(LinkKind::Url, "https://a.dev")],
        ..Default::default()
    };
    let resources =
        |id: Option<&str>| [shown(id, None), Msg::DetailsShowComponent(Component::Files)];
    let run = scenario().event(work(read("s1", with_links(links))));
    assert!(entries_of(&run.send_all(resources(Some("s1")))).is_some());
    let run = scenario().event(work(read(
        "s1",
        with_links(Links {
            urls: vec![link(LinkKind::Url, "https://a.dev")],
            ..Default::default()
        }),
    )));
    assert!(entries_of(&run.send_all(resources(Some("s2")))).is_none());
    let run = scenario().event(work(read("s1", SessionRead::default())));
    let Some(Listing::Entries(rows)) = entries_of(&run.send_all(resources(None))) else {
        panic!("missing Status")
    };
    assert!(matches!(
        rows.as_slice(),
        [Entry::Heading {
            group: Group::Profiles,
            ..
        }]
    ));
}

#[test]
fn what_is_read_again_steps_back_from_a_file_no_longer_changed() {
    let file = tsumugi_model::repository::Change {
        status: " M".into(),
        path: "a.rs".into(),
        from: None,
    };
    let files = RepositoryRead {
        spot: Spot::Files(Rev::WorkingCopy),
        listing: Ok(Read::Files(vec![file.clone()])),
        revision: None,
    };
    let diff = |lines: Vec<DiffLine>| DetailsChange::Repository {
        worktree: "/w".into(),
        read: RepositoryRead {
            spot: Spot::Diff(Rev::WorkingCopy, file.clone()),
            listing: Ok(Read::Diff(lines)),
            revision: None,
        },
    };
    let opened = scenario()
        .event(work(DetailsWork::default()))
        .send_all([
            shown(Some("a"), Some("/w")),
            shown(None, Some("/w")),
            Msg::DetailsTab(CHANGES),
        ])
        .event(patch(2).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: files,
        }))
        .send(Msg::DetailsClick(0));
    let diffing = Some(Spot::Diff(Rev::WorkingCopy, file.clone()));
    assert_eq!(opened.state().details.drill.spot(), diffing);
    let changed = opened.event(patch(3).change(diff(vec![DiffLine {
        kind: DiffKind::Added,
        text: "+x".into(),
    }])));
    assert_eq!(changed.state().details.drill.spot(), diffing);
    let unchanged = changed.event(patch(4).change(diff(vec![])));
    assert_eq!(unchanged.state().details.drill.spot(), None);
}

#[test]
fn a_subagent_gone_from_the_entries_is_gone_back_from() {
    let agent = Subagent {
        call: "toolu_1".into(),
        id: None,
        description: "Look around".into(),
        title: None,
        kind: None,
        prompt: "look".into(),
        standing: Standing::Running,
        started_ms: None,
        ended_ms: None,
        steps: Vec::new(),
    };
    let links = Links {
        agents: vec![agent],
        ..Default::default()
    };
    let opened = scenario()
        .event(work(read("a", with_links(links))))
        .send(shown(Some("a"), None))
        .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
    assert_eq!(opened.state().details.drill.agent(), Some("toolu_1"));
    assert!(opened_agent(&opened.state().details, opened.state().hosts.own_work()).is_some());
    let scrolled = opened.send(Msg::DetailsKey(Key::Down));
    assert_eq!(local(&scrolled), [Effect::ScrollDetails(Scroll::Down)]);
    let gone = scrolled.event(patch(2).change(DetailsChange::Links {
        session: "a".into(),
        links: Links::default(),
    }));
    assert_eq!(gone.state().details.drill.agent(), None);
}

#[test]
fn the_keys_that_go_back_leave_a_message_opened_for_its_list() {
    let note = Note {
        id: "n1".into(),
        outgoing: false,
        other: "leader".into(),
        body: "Look around".into(),
        sent_ms: 0,
    };
    let opened = scenario()
        .event(work(read(
            "a",
            SessionRead {
                links: Some(Links::default()),
                notes: Some(vec![note]),
                ..Default::default()
            },
        )))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(AGENTS)])
        .send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
    assert_eq!(opened.state().details.drill.message(), Some("n1"));
    let scrolled = opened.send(Msg::DetailsKey(Key::Down));
    assert_eq!(local(&scrolled), [Effect::ScrollDetails(Scroll::Down)]);
    let back = scrolled.send(Msg::DetailsKey(Key::Fold));
    assert_eq!(back.state().details.drill.message(), None);
    let Some(ref l @ Listing::Entries(ref entries)) = entries_of(&back) else {
        panic!("the entries are shown");
    };
    let at = back.state().details.drill.selected(l).unwrap();
    assert!(matches!(&entries[at], Entry::Message(n) if n.id == "n1"));
}

#[test]
fn a_task_of_the_timeline_opens_its_history_and_the_keys_that_go_back_leave_it_for_its_tree() {
    let shown_tree = scenario()
        .event(work(read("a", working())))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
    assert_eq!(timeline_rows(&shown_tree), 4);
    let opened = shown_tree.send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Open),
    ]);
    assert_eq!(opened.state().details.drill.task(), Some("b"));
    let detail = opened_task(&opened.state().details, opened.state().hosts.own_work()).unwrap();
    assert_eq!(
        (detail.tree.as_str(), detail.task.title.as_str()),
        ("Goal", "B")
    );
    let back = opened.send(Msg::DetailsKey(Key::Fold));
    assert_eq!(back.state().details.drill.task(), None);
    assert_eq!(selected_key(&back).as_deref(), Some("b"));
}

#[test]
fn a_tree_folds_from_its_card_and_from_its_tasks() {
    let shown_tree = scenario()
        .event(work(read("a", working())))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
    let folded = shown_tree.send(Msg::DetailsKey(Key::Open));
    assert_eq!(timeline_rows(&folded), 1);
    let unfolded = folded.send(Msg::DetailsKey(Key::Open));
    assert_eq!(timeline_rows(&unfolded), 4);
    let from_task = unfolded.send_all([Msg::DetailsKey(Key::Last), Msg::DetailsKey(Key::Fold)]);
    assert_eq!(timeline_rows(&from_task), 1);
    assert_eq!(selected_key(&from_task).as_deref(), Some("tree goal"));
    let clicked = from_task.send(Msg::DetailsClick(0));
    assert_eq!(timeline_rows(&clicked), 4);
}

#[test]
fn timeline_completed_group_opens_with_enter_and_closes_with_a_click() {
    let mut session = working();
    session.timeline = Some(journal(serde_json::json!([
        {"op":"add","id":"past","title":"Finished","status":"completed"}
    ])));
    let folded = scenario()
        .event(work(read("a", session)))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
    assert_eq!(timeline_rows(&folded), 1);
    let open = folded.send(Msg::DetailsKey(Key::Open));
    assert_eq!(timeline_keys(&open), ["tree past"]);
    assert_eq!(timeline_rows(&open.send(Msg::DetailsClick(0))), 1);
}

#[test]
fn timeline_worker_step_opens_its_own_history_even_with_an_identical_local_id() {
    let mut session = rolled();
    session.rollup.as_mut().unwrap().nodes[0].entries = journal(serde_json::json!([
        {"op":"add","id":"goal","title":"Worker"},
        {"op":"add","id":"a","parent":"goal","title":"Child","status":"blocked","note":"waiting"}
    ]));
    let opened = scenario().event(work(read("a", session))).send_all([
        shown(Some("a"), None),
        Msg::DetailsTab(TIMELINE),
        Msg::DetailsClick(6),
    ]);
    let detail = opened_task(&opened.state().details, opened.state().hosts.own_work()).unwrap();
    assert_eq!(detail.tree, "Worker");
    assert_eq!(detail.history[0].note.as_deref(), Some("waiting"));
}

#[test]
fn the_rollup_is_listed_after_the_session_s_own_trees() {
    assert_eq!(
        below_rows(&rollup_shown()),
        [
            "tree goal",
            "a",
            "b",
            "c",
            "summary",
            "RUN",
            "OLD",
            "WAIT +",
        ]
    );
    let plain = scenario()
        .event(work(read("a", working())))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
    assert_eq!(below_rows(&plain), ["tree goal", "a", "b", "c"]);
}

#[test]
fn workers_precede_completed_history_without_an_active_plan() {
    let mut session = rolled();
    session.timeline = Some(journal(serde_json::json!([
        {"op":"add","id":"past","title":"Finished","status":"completed"}
    ])));
    let page = scenario()
        .event(work(read("a", session)))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)]);
    let Some(Listing::Entries(entries)) = entries_of(&page) else {
        panic!("timeline entries")
    };
    assert!(matches!(
        entries.first(),
        Some(Entry::Below(Below::Summary(_)))
    ));
    assert!(matches!(
        entries.last(),
        Some(Entry::Completed {
            count: 1,
            open: false
        })
    ));
}

#[test]
fn enter_on_a_node_opens_its_session_and_a_waiting_task_opens_nothing() {
    let on_run = rollup_shown().send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
    ]);
    let opened = on_run.send(Msg::DetailsKey(Key::Open));
    assert_eq!(
        local(&opened),
        [Effect::ShowSession(here(), "s-run".into())]
    );
    assert_eq!(
        below_rows(&opened),
        [
            "tree goal",
            "a",
            "b",
            "c",
            "summary",
            "RUN",
            "OLD",
            "WAIT +",
        ]
    );
    let on_wait = opened.send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Down)]);
    assert_eq!(
        selected_key(&on_wait)
            .as_deref()
            .map(|k| k.contains("wait")),
        Some(true)
    );
    let waiting = on_wait.send(Msg::DetailsKey(Key::Open));
    assert_eq!(local(&waiting), []);
}

#[test]
fn a_card_whose_session_ended_opens_its_summary_by_its_title_and_by_its_key() {
    let mut read_now = rolled();
    let run = &mut read_now.rollup.as_mut().unwrap().nodes[0];
    (run.session, run.code) = (None, Some("f9vu".parse().unwrap()));
    let on_run = scenario().event(work(read("a", read_now))).send_all([
        shown(Some("a"), None),
        Msg::DetailsTab(TIMELINE),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
    ]);
    let summary = [Effect::ShowEnded(here(), "f9vu".parse().unwrap())];
    let by_key = on_run.send(Msg::DetailsKey(Key::Open));
    assert_eq!(local(&by_key), summary);
    assert_eq!(local(&by_key.send(Msg::DetailsJump(5))), summary);
}

#[test]
fn a_node_with_no_session_folds_and_unfolds_from_its_key() {
    let on_wait = rollup_shown().send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Open),
    ]);
    assert_eq!(
        below_rows(&on_wait),
        [
            "tree goal",
            "a",
            "b",
            "c",
            "summary",
            "RUN",
            "OLD",
            "WAIT",
            "2 more finished",
        ]
    );
    let again = on_wait.send(Msg::DetailsKey(Key::Open));
    assert_eq!(below_rows(&again)[7], "WAIT +");
}

#[test]
fn the_keys_that_fold_fold_a_node_and_the_node_a_row_is_under_and_unfold_a_folded_one() {
    let folded = rollup_shown().send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Fold),
    ]);
    assert_eq!(below_rows(&folded)[4..7], ["summary", "RUN +", "WAIT +"]);
    let unfolded = folded.send(Msg::DetailsKey(Key::Fold));
    assert_eq!(below_rows(&unfolded)[4..7], ["summary", "RUN", "OLD"]);
    let from_cut = unfolded.send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Open),
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::Fold),
    ]);
    assert_eq!(
        below_rows(&from_cut)[4..8],
        ["summary", "RUN", "OLD", "WAIT +"]
    );
    assert!(selected_key(&from_cut).unwrap().contains("wait"));
}

#[test]
fn a_click_on_a_card_folds_it_and_a_click_on_its_title_shows_its_session() {
    let on_run = rollup_shown();
    let folded = on_run.send(Msg::DetailsClick(5));
    assert_eq!(local(&folded), []);
    assert_eq!(below_rows(&folded)[4..7], ["summary", "RUN +", "WAIT +"]);
    let jumped = folded.send(Msg::DetailsJump(5));
    assert_eq!(
        local(&jumped),
        [Effect::ShowSession(here(), "s-run".into())]
    );
    let waiting = jumped.send(Msg::DetailsJump(6));
    assert_eq!(local(&waiting), []);
    let summary = waiting.send(Msg::DetailsClick(4));
    assert_eq!(below_rows(&summary)[4..7], ["summary", "RUN +", "WAIT +"]);
}

#[test]
fn what_a_user_folded_stays_while_another_session_is_shown() {
    let folded = rollup_shown().send(Msg::DetailsClick(5));
    let elsewhere = folded
        .send(shown(Some("b"), None))
        .send(shown(Some("a"), None));
    assert_eq!(below_rows(&elsewhere)[4..7], ["summary", "RUN +", "WAIT +"]);
}

#[test]
fn a_project_without_repositories_lists_no_repositories_in_its_overview() {
    use tsumugi_model::testing::project;
    let listed = |project: tsumugi_model::project::Project| {
        let mut work = snapshot().build();
        work.tree.projects = vec![project];
        let project = work.tree.projects[0].clone();
        crate::details::overview::project_rows(&project, &work, Group::ProjectRepositories, &here())
    };
    let none = crate::details::grouped(
        Group::ProjectRepositories,
        listed(project("p", "Home").build()),
        &Default::default(),
        &Default::default(),
        5,
    );
    assert!(none.is_empty(), "no heading of nothing");
    assert_eq!(listed(project("p", "Home").repo("/api").build()).len(), 1);
}

#[test]
fn merge_readiness_is_of_a_repository_or_a_task_s_folder_and_of_no_other_directory() {
    use tsumugi_model::testing::session;
    let mut work = snapshot()
        .listed(
            listed()
                .repo("/api")
                .found("/bots/b", None)
                .found("/tasks/one", None)
                .sessions([
                    session("repo").cwd("/api"),
                    session("home").cwd("/bots/b"),
                    session("lead").cwd("/tasks/one"),
                ]),
        )
        .build();
    let task = serde_json::json!({
        "id": "one", "number": 1, "dir": "/tasks/one", "title": "One", "body": "",
        "state": "running", "project": "p",
    });
    work.tree.local_issues = vec![serde_json::from_value(task).unwrap()];
    let judged = |path: &str| crate::details::has_readiness(Some(&work), path.as_ref());
    assert!(judged("/api") && judged("/tasks/one"));
    assert!(!judged("/bots/b") && !judged("/elsewhere"));
}
