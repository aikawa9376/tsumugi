use super::*;

#[test]
fn each_row_opened_asks_for_what_it_shows_and_the_top_for_nothing() {
    let wc = Rev::WorkingCopy;
    let at = |id: &str| Rev::Commit(format!("{id}-full"));
    let mut changes = Drill::new(CHANGES);
    assert_eq!(changes.spot(), None);
    assert!(changes.open(&files(&["a.rs", "b.rs"])));
    assert_eq!(changes.spot(), Some(Spot::Diff(wc, change("M", "a.rs"))));

    let mut stack = Drill::new(LOG);
    assert_eq!(stack.spot(), None);
    stack.step(&log(&["x", "y"]), 1);
    assert!(stack.open(&log(&["x", "y"])));
    assert_eq!(stack.spot(), Some(Spot::Files(at("y"))));
    assert!(stack.open(&files(&["c.rs"])));
    assert_eq!(stack.spot(), Some(Spot::Diff(at("y"), change("M", "c.rs"))));

    assert_eq!(Drill::new(OVERVIEW).spot(), None);
}

#[test]
fn a_diff_opens_nothing_further_and_the_top_has_nothing_to_go_back_to() {
    let mut d = Drill::new(CHANGES);
    assert!(!d.back());
    assert!(d.open(&files(&["a.rs"])));
    assert!(!d.open(&diff()));
    assert!(!d.open(&Listing::Error("gone".into())));
    assert!(d.back());
    assert!(!d.back());
}

#[test]
fn going_back_selects_the_row_that_was_opened() {
    let list = log(&["x", "y", "z"]);
    let mut d = Drill::new(LOG);
    d.step(&list, 2);
    assert!(d.open(&list));
    assert!(d.open(&files(&["a.rs", "b.rs"])));
    assert!(d.back());
    assert_eq!(d.selected(&files(&["a.rs", "b.rs"])), Some(0));
    assert!(d.back());
    assert_eq!(d.selected(&list), Some(2));
}

#[test]
fn the_selection_starts_on_the_first_row_and_stops_at_either_end() {
    let list = files(&["a", "b", "c"]);
    let mut d = Drill::new(CHANGES);
    assert_eq!(d.selected(&list), Some(0));
    for (delta, want) in [(1, 1), (1, 2), (1, 2), (-5, 0), (-1, 0)] {
        d.step(&list, delta);
        assert_eq!(d.selected(&list), Some(want), "after {delta}");
    }
    d.last(&list);
    assert_eq!(d.selected(&list), Some(2));
    d.first(&list);
    assert_eq!(d.selected(&list), Some(0));
    assert_eq!(d.selected(&files(&[])), None);
    assert_eq!(d.selected(&diff()), None);
}

#[test]
fn a_row_clicked_opens_at_once() {
    let mut d = Drill::new(CHANGES);
    assert!(d.open_at(&files(&["a.rs", "b.rs"]), 1));
    assert_eq!(
        d.spot(),
        Some(Spot::Diff(Rev::WorkingCopy, change("M", "b.rs")))
    );
    assert!(!Drill::new(CHANGES).open_at(&files(&["a.rs"]), 3));
}

#[test]
fn a_refreshed_list_keeps_the_selected_row_or_the_place_it_was_at() {
    let mut d = Drill::new(CHANGES);
    d.step(&files(&["a", "b", "c"]), 1);
    // `b` moved down: it stays selected.
    let moved = files(&["new", "a", "b", "c"]);
    assert!(!d.refreshed(&moved));
    assert_eq!(d.selected(&moved), Some(2));
    // `b` is gone: the row now where it was is selected.
    let gone = files(&["new", "a", "c"]);
    assert!(!d.refreshed(&gone));
    assert_eq!(d.selected(&gone), Some(2));
    // Rows fewer than where it was: the last one.
    let fewer = files(&["new"]);
    assert!(!d.refreshed(&fewer));
    assert_eq!(d.selected(&fewer), Some(0));
}

#[test]
fn the_change_line_tells_the_first_line_of_the_description_and_the_files_it_changes() {
    let view = |listing: Listing, description: Option<&str>| View {
        spot: Spot::Files(Rev::WorkingCopy),
        worktree: "/w".into(),
        listing,
        revision: description.map(|d| tsumugi_model::repository::Revision {
            author: String::new(),
            id: "wmmo-full".into(),
            short: "wmmo".into(),
            description: d.into(),
        }),
    };
    let line = |l, d| change_line(&view(l, d)).map(|c| (c.short, c.subject, c.files));
    assert_eq!(
        line(files(&["a.rs", "b.rs"]), Some("core: keep it\n\nWhy.")),
        Some(("wmmo".into(), "core: keep it".into(), "2 files".into()))
    );
    assert_eq!(
        line(files(&["a.rs"]), Some("")),
        Some(("wmmo".into(), "(no description)".into(), "1 file".into()))
    );
    assert_eq!(line(files(&[]), Some("x")).unwrap().2, "no changes");
    assert_eq!(line(files(&["a.rs"]), None), None);
    assert_eq!(
        line(Listing::Error("not a repository".into()), Some("x")),
        None
    );
}

#[test]
fn a_drilled_level_whose_item_is_gone_steps_back() {
    for (gone, why) in [
        (Listing::Error("no such revision".into()), "an error"),
        (Listing::Diff(Vec::new()), "an empty diff"),
    ] {
        let mut d = Drill::new(LOG);
        assert!(d.open(&log(&["x"])));
        assert!(d.open(&files(&["a.rs"])));
        assert!(d.refreshed(&gone), "{why}");
        assert!(matches!(d.spot(), Some(Spot::Files(_))), "{why}");
    }
}

#[test]
fn an_empty_change_s_file_list_and_the_top_level_stay_put() {
    let mut d = Drill::new(LOG);
    assert!(d.open(&log(&["x"])));
    assert!(!d.refreshed(&files(&[])));
    assert!(matches!(d.spot(), Some(Spot::Files(_))));
    let mut top = Drill::new(CHANGES);
    assert!(!top.refreshed(&Listing::Error("not a repository".into())));
    assert_eq!(top.spot(), None);
}

#[test]
fn the_crumbs_name_each_opened_level() {
    let mut d = Drill::new(LOG);
    assert!(d.crumbs().is_empty());
    assert!(d.open(&Listing::Log(vec![commit("wmmo", "keep the reader")])));
    let mut renamed = change("R", "new.rs");
    renamed.from = Some("old.rs".into());
    assert!(d.open(&Listing::Files(vec![renamed])));
    assert_eq!(d.crumbs(), ["wmmo keep the reader", "old.rs -> new.rs"]);
    let mut bare = Drill::new(LOG);
    assert!(bare.open(&Listing::Log(vec![commit("zzzz", "")])));
    assert_eq!(bare.crumbs(), ["zzzz (no description)"]);
}

#[test]
fn a_link_shows_its_title_or_address_and_its_host() {
    let row = |l: &Link| shown_link(l, Path::new("/w"), Path::new("/home/me"));
    assert_eq!(
        row(&link(LinkKind::Url, "https://a.dev/x?q=1", None, None)),
        ("a.dev/x?q=1".to_string(), "a.dev".to_string())
    );
    assert_eq!(
        row(&link(
            LinkKind::Url,
            "http://a.dev/x",
            Some("The guide"),
            None
        )),
        ("The guide".to_string(), "a.dev".to_string())
    );
}

#[test]
fn an_artifact_shows_its_title_or_else_its_id() {
    let row = |l: &Link| shown_link(l, Path::new("/w"), Path::new("/home/me"));
    let url = "https://claude.ai/code/artifact/abc-1";
    assert_eq!(
        row(&link(LinkKind::Artifact, url, Some("Report"), None)),
        ("Report".to_string(), "abc-1".to_string())
    );
    assert_eq!(
        row(&link(LinkKind::Artifact, url, None, None)),
        ("abc-1".to_string(), String::new())
    );
}

#[test]
fn a_file_shows_its_path_from_the_worktree_or_home_and_how_it_was_touched() {
    let row = |l: &Link| shown_link(l, Path::new("/w"), Path::new("/home/me"));
    let file = |t, p, line| link(LinkKind::File(t), p, None, line);
    assert_eq!(
        row(&file(Touch::Edited, "/w/src/a.rs", None)),
        ("src/a.rs".to_string(), "edited".to_string())
    );
    assert_eq!(
        row(&file(Touch::Mentioned, "/home/me/n.md", Some(3))),
        ("~/n.md:3".to_string(), "mentioned".to_string())
    );
    assert_eq!(
        row(&file(Touch::Read, "/etc/hosts", None)),
        ("/etc/hosts".to_string(), "read".to_string())
    );
}

#[test]
fn links_are_selected_by_their_address_and_open_nothing_inside() {
    let list = links(&["https://a.dev", "https://b.dev"]);
    let mut d = Drill::new(OVERVIEW);
    assert!(list.is_list());
    d.step(&list, 1);
    let moved = links(&["https://new.dev", "https://a.dev", "https://b.dev"]);
    assert_eq!(d.selected(&moved), Some(2));
    assert!(!d.open(&moved));
    assert_eq!(d.spot(), None);
    d.select(&moved, 0);
    assert_eq!(d.selected(&moved), Some(0));
}

#[test]
fn resources_head_each_group_and_leave_a_folded_one_its_heading_alone() {
    let all = [
        link(
            LinkKind::Artifact,
            "https://claude.ai/artifact/a",
            None,
            None,
        ),
        link(LinkKind::Url, "https://a.dev", None, None),
        link(LinkKind::Url, "https://b.dev", None, None),
        link(LinkKind::File(Touch::Edited), "/w/a.rs", None, None),
        link(LinkKind::File(Touch::Read), "/w/b.rs", None, None),
    ];
    let none = HashSet::new();
    let open = resources(&all, &[], &none, &none, usize::MAX);
    assert_eq!(
        open,
        [
            heading(Group::Artifacts, 1, false),
            Entry::Link(all[0].clone()),
            heading(Group::Links, 2, false),
            Entry::Link(all[1].clone()),
            Entry::Link(all[2].clone()),
            heading(Group::Files, 2, false),
            Entry::Link(all[3].clone()),
            Entry::Link(all[4].clone()),
        ]
    );
    let shut = HashSet::from([Group::Links, Group::Files]);
    let folded = resources(&all, &[], &shut, &none, usize::MAX);
    assert_eq!(
        folded,
        [
            heading(Group::Artifacts, 1, false),
            Entry::Link(all[0].clone()),
            heading(Group::Links, 2, true),
            heading(Group::Files, 2, true),
        ]
    );
    assert!(resources(&[], &[], &none, &none, usize::MAX).is_empty());
}

#[test]
fn a_heading_is_selected_apart_from_the_links_and_stays_selected_as_its_group_folds() {
    let all = [
        link(LinkKind::Url, "https://a.dev", None, None),
        link(LinkKind::File(Touch::Read), "/w/a.rs", None, None),
    ];
    let none = HashSet::new();
    let open = Listing::Entries(resources(&all, &[], &none, &none, usize::MAX));
    assert_eq!(open.heading(Group::Files), Some(2));
    assert_eq!(open.heading(Group::Artifacts), None);
    let mut d = Drill::new(OVERVIEW);
    d.select(&open, 2);
    let shut = HashSet::from([Group::Links]);
    let folded = Listing::Entries(resources(&all, &[], &shut, &none, usize::MAX));
    assert_eq!(d.selected(&folded), Some(1));
}

#[test]
fn the_sessions_a_leader_opened_show_how_each_stands_and_what_it_last_said() {
    let lead = live("1", "lead", "c-lead", "");
    let building = tsumugi_model::testing::session("2")
        .name("api")
        .delegation(record("c-api").unwrap())
        .parent(record("c-lead").unwrap())
        .working()
        .says("running the tests")
        .build();
    let all = [&lead, &building];
    assert_eq!(
        related(&lead, &all, &[]),
        [standing(
            tied("api", Some("2"), &[Tie::Opened]),
            "working",
            Some("running the tests")
        )]
    );
}

#[test]
fn a_worker_waiting_on_the_user_is_listed_before_the_workers_that_are_not() {
    let lead = live("1", "lead", "c-lead", "");
    let make = |id: &str, name: &str, own: &str| {
        tsumugi_model::testing::session(id)
            .name(name)
            .delegation(record(own).unwrap())
            .parent(record("c-lead").unwrap())
    };
    let building = make("2", "api", "c-api").working().build();
    let asking = make("3", "web", "c-web")
        .waiting(tsumugi_model::Wait::Input)
        .says("which of the two?")
        .build();
    let all = [&lead, &building, &asking];
    let listed: Vec<_> = related(&lead, &all, &[])
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(listed, ["web", "api"]);
}

#[test]
fn a_session_is_related_to_the_one_that_opened_it_and_those_it_opened() {
    let lead = live("1", "lead", "c-lead", "");
    let shown = live("2", "fix", "c-fix", "c-lead");
    let child = live("3", "tests", "c-tests", "c-fix");
    let other = live("4", "other", "c-other", "c-lead");
    let all = [&lead, &shown, &child, &other];
    assert_eq!(
        related(&shown, &all, &[]),
        [
            tied("lead", Some("1"), &[Tie::OpenedBy]),
            standing(tied("tests", Some("3"), &[Tie::Opened]), "idle", None),
        ]
    );
}

#[test]
fn a_peer_is_found_by_its_name_and_one_running_nowhere_is_kept_by_name() {
    let shown = live("2", "fix", "c-fix", "");
    let api = live("5", "api", "c-api", "");
    let all = [&shown, &api];
    assert_eq!(
        related(
            &shown,
            &all,
            &[peer("gone", true, false), peer("api", true, true)]
        ),
        [
            tied("gone", None, &[Tie::Sent]),
            tied("api", Some("5"), &[Tie::Sent, Tie::Received]),
        ]
    );
}

#[test]
fn a_session_both_opened_and_messaged_is_listed_once() {
    let shown = live("2", "fix", "c-fix", "");
    let child = live("3", "tests", "c-tests", "c-fix");
    let all = [&shown, &child];
    assert_eq!(
        related(&shown, &all, &[peer("tests", false, true)]),
        [standing(
            tied("tests", Some("3"), &[Tie::Opened, Tie::Received]),
            "idle",
            None
        )]
    );
}

#[test]
fn a_session_is_not_related_to_itself_and_one_tsumugi_keeps_no_record_of_to_none() {
    let shown = live("2", "fix", "", "");
    let stray = live("3", "stray", "c-stray", "");
    let all = [&shown, &stray];
    assert!(related(&shown, &all, &[peer("fix", true, false)]).is_empty());
}

#[test]
fn the_sessions_head_the_agents_sheet_and_fold_as_a_group() {
    let r = [tied("tests", Some("3"), &[Tie::Opened])];
    let none = HashSet::new();
    assert_eq!(
        agents(&r, &[], &[], &none, &none, usize::MAX),
        [
            heading(Group::Sessions, 1, false),
            Entry::Session(r[0].clone()),
        ]
    );
    let shut = HashSet::from([Group::Sessions]);
    assert_eq!(
        agents(&r, &[], &[], &shut, &none, usize::MAX),
        [heading(Group::Sessions, 1, true)]
    );
}

#[test]
fn each_group_of_links_keeps_its_newest_up_to_the_cap() {
    let all = [
        link(LinkKind::Url, "https://a.dev", None, None),
        link(LinkKind::Url, "https://b.dev", None, None),
        link(LinkKind::Url, "https://c.dev", None, None),
        link(LinkKind::File(Touch::Read), "/w/a.rs", None, None),
    ];
    let kept = capped(&all, 2);
    let kept: Vec<&str> = kept.iter().map(|l| l.target.as_str()).collect();
    assert_eq!(kept, ["https://a.dev", "https://b.dev", "/w/a.rs"]);
}

#[test]
fn a_group_of_links_shows_its_first_few_and_a_row_for_the_rest_until_opened() {
    let all: Vec<Link> = (0..7)
        .map(|i| link(LinkKind::Url, &format!("https://{i}.dev"), None, None))
        .collect();
    let none = HashSet::new();
    let rows = resources(&all, &[], &none, &none, 5);
    assert_eq!(rows.len(), 1 + 5 + 1);
    assert_eq!(
        rows[6],
        Entry::More {
            group: Group::Links,
            hidden: 2
        }
    );
    let opened = resources(&all, &[], &none, &HashSet::from([Group::Links]), 5);
    assert_eq!(opened.len(), 1 + 7);
    // No row for none left over, nor under a folded heading.
    assert_eq!(resources(&all[..5], &[], &none, &none, 5).len(), 6);
    assert_eq!(
        resources(&all, &[], &HashSet::from([Group::Links]), &none, 5).len(),
        1
    );
    // The row is selected apart from the links and the heading.
    let listing = Listing::Entries(rows);
    let mut d = Drill::new(OVERVIEW);
    d.select(&listing, 6);
    assert_eq!(d.selected(&listing), Some(6));
}

#[test]
fn the_subagents_follow_the_sessions_and_messages_and_fold_as_a_group() {
    let r = [tied("tests", Some("3"), &[Tie::Opened])];
    let n = [Note {
        id: "n1".into(),
        outgoing: false,
        other: "tests".into(),
        body: "Done.".into(),
        sent_ms: 0,
    }];
    let a = [
        agent("toolu_1", "Survey", Standing::Running),
        agent("toolu_2", "Fix", Standing::Done),
    ];
    let none = HashSet::new();
    assert_eq!(
        agents(&r, &n, &a, &none, &none, usize::MAX),
        [
            heading(Group::Sessions, 1, false),
            Entry::Session(r[0].clone()),
            heading(Group::Messages, 1, false),
            Entry::Message(n[0].clone()),
            heading(Group::Agents, 2, false),
            Entry::Agent(a[0].clone()),
            Entry::Agent(a[1].clone()),
        ]
    );
    let shut = HashSet::from([Group::Agents]);
    assert_eq!(
        agents(&[], &[], &a, &shut, &none, usize::MAX),
        [heading(Group::Agents, 2, true)]
    );
    assert_eq!(
        agents(&r, &[], &[], &none, &none, usize::MAX),
        agents(&r, &[], &[], &none, &none, 0),
        "the sessions are not capped"
    );
}

#[test]
fn a_subagent_shows_its_description_and_how_long_it_ran() {
    let start = 1_000_000;
    let mut a = agent("toolu_1", "Survey", Standing::Running);
    assert_eq!(
        shown_agent(&a, start + 3 * 60_000 + 5_000),
        ("Survey".to_string(), "running 3 min".to_string())
    );
    assert_eq!(Entry::Agent(a.clone()).counts_from(), Some(start));
    a.standing = Standing::Done;
    a.ended_ms = Some(start + 75 * 60_000);
    assert_eq!(shown_agent(&a, 0).1, "done in 1 h 15 min");
    assert_eq!(Entry::Agent(a.clone()).counts_from(), None);
    a.standing = Standing::Failed;
    a.ended_ms = Some(start + 40_000);
    assert_eq!(shown_agent(&a, 0).1, "failed after 40 s");
    a.standing = Standing::Stopped;
    a.started_ms = None;
    assert_eq!(shown_agent(&a, 0).1, "stopped");
    a.description = String::new();
    assert_eq!(shown_agent(&a, 0).0, "subagent");
}

#[test]
fn a_subagent_titled_by_a_later_message_goes_by_that_title_also_when_opened() {
    let mut a = agent("toolu_1", "Persistent hover panel", Standing::Running);
    a.title = Some("Rename hover to detail".into());
    assert_eq!(shown_agent(&a, 0).0, "Rename hover to detail");
    let none = HashSet::new();
    let list = Listing::Entries(agents(&[], &[], &[a], &none, &none, usize::MAX));
    let mut d = Drill::new(OVERVIEW);
    assert!(d.open_at(&list, 1));
    assert_eq!(d.crumbs(), ["Rename hover to detail"]);
}

#[test]
fn how_long_reads_in_seconds_minutes_or_hours_and_minutes() {
    assert_eq!(lasted(9_400), "9 s");
    assert_eq!(lasted(60_000), "1 min");
    assert_eq!(lasted(59 * 60_000 + 59_000), "59 min");
    assert_eq!(lasted(2 * 3_600_000), "2 h");
    assert_eq!(lasted(2 * 3_600_000 + 5 * 60_000), "2 h 5 min");
}

#[test]
fn a_subagent_opens_to_its_own_level_and_back_selects_it() {
    let a = [
        agent("toolu_1", "Survey", Standing::Running),
        agent("toolu_2", "Fix", Standing::Done),
    ];
    let none = HashSet::new();
    let list = Listing::Entries(agents(&[], &[], &a, &none, &none, usize::MAX));
    let mut d = Drill::new(OVERVIEW);
    assert_eq!(d.agent(), None);
    assert!(!d.open(&list), "its heading opens nothing");
    assert!(!d.shows_row());
    d.step(&list, 2);
    assert!(d.open(&list));
    assert!(d.shows_row());
    assert_eq!(d.agent(), Some("toolu_2"));
    assert_eq!(d.crumbs(), ["Fix"]);
    assert_eq!(d.spot(), None, "the entries are not read through git");
    assert!(d.back());
    assert_eq!(d.agent(), None);
    assert_eq!(d.selected(&list), Some(2));
    assert!(d.open_at(&list, 1));
    assert_eq!(d.agent(), Some("toolu_1"));
}

#[test]
fn images_run_newest_first_and_those_of_unknown_time_last() {
    let got = newest_first(vec![
        image_file("/w/old.png", Some(1)),
        image_file("/w/when.png", None),
        drawn(7, 5),
        image_file("/w/new.png", Some(9)),
    ]);
    let keys: Vec<_> = got.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "/w/new.png",
            drawn(7, 0).key.as_str(),
            "/w/old.png",
            "/w/when.png"
        ]
    );
}

#[test]
fn an_image_shows_its_path_or_its_size_and_how_it_came_up() {
    let row = |s: &Shot| shown_shot(s, Path::new("/w"), Path::new("/home/me"));
    assert_eq!(
        row(&Shot::file("/w/out/plot.png", Touch::Edited, None, None)),
        ("out/plot.png".to_string(), "edited".to_string())
    );
    assert_eq!(
        row(&Shot::file("/home/me/a.jpg", Touch::Mentioned, None, None)),
        ("~/a.jpg".to_string(), "mentioned".to_string())
    );
    assert_eq!(
        row(&drawn(1, 0)),
        ("Image 64 × 32".to_string(), "drawn".to_string())
    );
}

#[test]
fn the_images_follow_the_artifacts_and_show_their_first_few_until_opened() {
    let l = [
        link(
            LinkKind::Artifact,
            "https://claude.ai/artifact/a",
            None,
            None,
        ),
        link(LinkKind::Url, "https://a.dev", None, None),
    ];
    let shots: Vec<Shot> = (0..3).map(|i| drawn(i, 10 - i)).collect();
    let none = HashSet::new();
    assert_eq!(
        resources(&l, &shots, &none, &none, 2),
        [
            heading(Group::Artifacts, 1, false),
            Entry::Link(l[0].clone()),
            heading(Group::Images, 3, false),
            Entry::Image(shots[0].clone()),
            Entry::Image(shots[1].clone()),
            Entry::More {
                group: Group::Images,
                hidden: 1
            },
            heading(Group::Links, 1, false),
            Entry::Link(l[1].clone()),
        ]
    );
    let opened = HashSet::from([Group::Images]);
    let shown = resources(&l, &shots, &none, &opened, 2);
    assert_eq!(
        shown
            .iter()
            .filter(|e| matches!(e, Entry::Image(_)))
            .count(),
        3
    );
    let shut = HashSet::from([Group::Images]);
    assert_eq!(
        resources(&[], &shots, &shut, &none, 2),
        [heading(Group::Images, 3, true)]
    );
    assert_eq!(
        resources(&l, &[], &none, &none, 2),
        [
            heading(Group::Artifacts, 1, false),
            Entry::Link(l[0].clone()),
            heading(Group::Links, 1, false),
            Entry::Link(l[1].clone()),
        ]
    );
}

#[test]
fn an_image_is_selected_apart_from_its_heading_and_opens_nothing_inside() {
    let shots = [drawn(1, 2), image_file("/w/a.png", Some(1))];
    let none = HashSet::new();
    let list = Listing::Entries(resources(&[], &shots, &none, &none, 5));
    assert_eq!(list.heading(Group::Images), Some(0));
    let mut d = Drill::new(OVERVIEW);
    d.step(&list, 2);
    assert_eq!(d.selected(&list), Some(2));
    assert!(!d.open(&list));
    assert_eq!(d.spot(), None);
    let moved = Listing::Entries(resources(
        &[],
        &[drawn(9, 3), shots[0].clone(), shots[1].clone()],
        &none,
        &none,
        5,
    ));
    assert_eq!(d.selected(&moved), Some(3));
}
