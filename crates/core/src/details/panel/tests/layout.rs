use super::*;

#[test]
fn a_tab_of_the_user_s_lists_the_rows_of_its_components_in_their_order() {
    let run =
        laid_out("[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"links\", \"files\"]\n");
    assert_eq!(
        keys(entries_of(&run)),
        ["Links", "https://a.dev", "Files", "/w/a.rs"]
    );
}

#[test]
fn the_conversations_kept_in_the_worktree_shown_are_listed_under_history_as_the_host_ordered_them()
{
    let run = history_in(vec![kept("c2", "second", 20), kept("c1", "first", 10)]);
    assert_eq!(
        keys(entries_of(&run))[0],
        "History",
        "{:?}",
        keys(entries_of(&run))
    );
    let ids: Vec<_> = past_rows(&run).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["c2", "c1"]);
}

#[test]
fn a_conversation_a_running_session_holds_says_which_session() {
    let mut held = kept("a-conversation", "held", 30);
    held.id = "a-conversation".into();
    let run = history_in(vec![held, kept("c1", "gone", 10)]);
    assert_eq!(
        past_rows(&run),
        [
            ("a-conversation".to_string(), Some("a".to_string())),
            ("c1".to_string(), None)
        ]
    );
}

#[test]
fn conversations_listed_for_another_directory_are_not_history() {
    let sight = tsumugi_protocol::PastSight {
        dir: Some("/elsewhere".into()),
    };
    let run = Scenario::new()
        .event(crate::config::testing::configured(HISTORY_TAB))
        .event(
            work(read("a", file_and_url()))
                .with(|w| w.past.listed = Some((sight, vec![kept("c1", "x", 1)]))),
        )
        .send(shown(Some("a"), Some("/w")));
    assert_eq!(past_rows(&run), []);
}

#[test]
fn history_asks_the_host_for_the_worktree_s_conversations_only_while_it_is_in_sight() {
    let run = history_in(vec![]);
    let asked = sight(&run.state().details).past;
    assert_eq!(
        asked,
        Some(tsumugi_protocol::PastSight {
            dir: Some("/w".into())
        })
    );
    // What the host is told to watch is the panel's.
    assert_eq!(run.state().hosts.own().watched.past, asked);
    let elsewhere = run.send(Msg::DetailsTab(1));
    assert_eq!(sight(&elsewhere.state().details).past, None);
    assert_eq!(elsewhere.state().hosts.own().watched.past, None);
}

#[test]
fn opening_a_conversation_shows_the_session_holding_it_or_resumes_it_in_a_new_one() {
    let held = kept("a-conversation", "held", 30);
    let gone = kept("c1", "gone", 10);
    let open = |keys: &[Key]| {
        let run = history_in(vec![held.clone(), gone.clone()]);
        local(&run.send_all(keys.iter().copied().map(Msg::DetailsKey)))
    };
    assert_eq!(
        open(&[Key::Down, Key::Open]),
        [Effect::ShowSession(here(), "a".into())]
    );
    assert_eq!(
        open(&[Key::Down, Key::Down, Key::Open]),
        [Effect::Resume {
            environment: here(),
            past: gone.clone()
        }]
    );
    assert_eq!(
        open(&[Key::Down, Key::Down, Key::Copy]),
        [Effect::Copy {
            text: "claude --resume c1".into(),
            done: "Copied the resume command".into()
        }]
    );
}

#[test]
fn a_task_or_an_issue_selected_in_the_tree_shows_its_own_overview_and_status() {
    use crate::tree::nav::Item;
    for item in [
        Item::Task(here(), "t1".into()),
        Item::LocalIssue(here(), "/tasks/t1".into(), "t1".into()),
    ] {
        let run = Scenario::new()
            .event(crate::config::testing::configured(HISTORY_TAB))
            .event(
                work(read("a", file_and_url()))
                    .with(|w| w.tree.local_issues = vec![issue_in("t1", "/tasks/t1")]),
            )
            .with_state(|s| s.tree.selected = Some(item.clone()))
            .send(Msg::Focus(crate::content::Area::Sidebar));
        let shown = &run.state().details.shown;
        assert_eq!(shown.subject(), Subject::LocalIssue);
        let surface = shown.surface();
        assert_eq!(surface.tabs[0].title, "Overview");
        assert_eq!(surface.tabs[1].title, "Status");
        let work = run.state().hosts.own().work.as_ref().unwrap();
        assert_eq!(shown.issue(work).unwrap().record.id, "t1");
        assert_eq!(
            run.state().details.shown.worktree.as_deref(),
            Some(Path::new("/tasks/t1")),
            "{item:?}"
        );
    }
}

#[test]
fn the_resources_of_the_shown_project_are_listed_under_pinned_and_those_of_others_are_not() {
    let run = pinned_in(
        PINNED_TAB,
        vec![
            resource("/w", "https://a.dev/doc"),
            resource("/elsewhere", "https://b.dev"),
            resource("/w", "/etc/a.conf"),
        ],
    );
    assert_eq!(
        keys(entries_of(&run)),
        [
            "Pinned",
            "pinned https://a.dev/doc",
            "pinned /etc/a.conf",
            "Files",
            "/w/a.rs"
        ]
    );
}

#[test]
fn a_project_that_keeps_nothing_lists_no_pinned_heading() {
    let run = pinned_in(PINNED_TAB, vec![resource("/elsewhere", "https://b.dev")]);
    assert_eq!(keys(entries_of(&run)), ["Files", "/w/a.rs"]);
}

#[test]
fn a_pinned_address_opens_in_a_page_and_a_pinned_path_in_its_file_tab_and_either_copies() {
    let pressed = |keys: &[Key]| {
        let run = pinned_in(
            PINNED_TAB,
            vec![
                resource("/w", "https://a.dev/doc"),
                resource("/w", "/etc/a.conf"),
            ],
        );
        local(&run.send_all(keys.iter().copied().map(Msg::DetailsKey)))
    };
    assert_eq!(
        pressed(&[Key::Down, Key::Open]),
        [Effect::OpenAddress {
            environment: here(),
            worktree: "/w".into(),
            url: "https://a.dev/doc".into(),
            how: Opening::Existing,
        }]
    );
    assert_eq!(
        pressed(&[Key::Down, Key::Down, Key::Open]),
        [Effect::OpenFile {
            environment: here(),
            path: "/etc/a.conf".into(),
            how: Opening::Existing,
        }]
    );
    assert_eq!(pressed(&[Key::Down, Key::Reveal]), []);
    assert_eq!(
        pressed(&[Key::Down, Key::Down, Key::Reveal]),
        [Effect::Reveal {
            environment: here(),
            path: "/etc/a.conf".into()
        }]
    );
    assert_eq!(
        pressed(&[Key::Down, Key::Copy]),
        [Effect::Copy {
            text: "https://a.dev/doc".into(),
            done: "Copied https://a.dev/doc".into()
        }]
    );
}

#[test]
fn a_pinned_address_the_browser_does_not_take_is_left_to_the_system() {
    let run = pinned_in(PINNED_TAB, vec![resource("/w", "ssh://host/repo")]);
    let opened = run.send_all([Msg::DetailsKey(Key::Down), Msg::DetailsKey(Key::Open)]);
    assert_eq!(
        local(&opened),
        [Effect::Open {
            environment: here(),
            target: "ssh://host/repo".into()
        }]
    );
}

#[test]
fn a_pinned_resource_opens_in_a_tab_or_a_split_as_the_keys_say() {
    let run = pinned_in(PINNED_TAB, vec![resource("/w", "/etc/a.conf")]);
    let tab = run.send_all([
        Msg::DetailsKey(Key::Down),
        Msg::DetailsKey(Key::OpenIn(Opening::Tab)),
    ]);
    assert_eq!(
        local(&tab),
        [Effect::OpenFile {
            environment: here(),
            path: "/etc/a.conf".into(),
            how: Opening::Tab,
        }]
    );
}

#[test]
fn a_component_alone_in_its_tab_lists_its_rows_without_a_heading() {
    let run = laid_out(
        "[[panel.session.tabs]]\ntitle = \"Files\"\ncomponents = [\"files\"]\n\
             [[panel.session.tabs]]\ntitle = \"Both\"\ncomponents = [\"files\", \"links\"]\n",
    );
    assert_eq!(keys(entries_of(&run)), ["/w/a.rs"]);
    let both = run.send(Msg::DetailsTab(1));
    assert_eq!(keys(entries_of(&both))[0], "Files");
}

#[test]
fn a_component_placed_folded_starts_folded_until_its_heading_is_opened() {
    let run = laid_out(
        "[[panel.session.tabs]]\ntitle = \"T\"\n\
             components = [\"files\", { component = \"links\", folded = true }]\n",
    );
    assert_eq!(
        keys(entries_of(&run)),
        ["Files", "/w/a.rs", "Links (folded)"]
    );
    let opened = run.send(Msg::DetailsClick(2));
    assert_eq!(
        keys(entries_of(&opened)),
        ["Files", "/w/a.rs", "Links", "https://a.dev"]
    );
    let shut = opened.send(Msg::DetailsClick(2));
    assert!(shut.state().details.toggled.is_empty());
}

#[test]
fn a_component_placed_to_show_fewer_shows_its_first_and_a_row_for_the_rest() {
    let links = Links {
        files: (0..4)
            .map(|i| link(LinkKind::File(Touch::Read), &format!("/w/{i}.rs")))
            .collect(),
        ..Default::default()
    };
    let run = scenario()
        .event(crate::config::testing::configured(
            "[[panel.session.tabs]]\ntitle = \"T\"\n\
                 components = [\"links\", { component = \"files\", shown = 1 }]\n",
        ))
        .event(work(read("a", with_links(links))))
        .send(shown(Some("a"), None));
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        panic!("rows listed");
    };
    assert!(matches!(
        entries.as_slice(),
        [
            Entry::Heading { .. },
            Entry::Link(_),
            Entry::More { hidden: 3, .. }
        ]
    ));
}

#[test]
fn the_host_reads_only_what_the_components_in_sight_need() {
    let sight = |panel: &str| {
        watched(&laid_out(panel))
            .last()
            .cloned()
            .expect("the host is asked")
    };
    let machine = sight(
        "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"M\"\ncomponents = [\"cpu\", \"gpu\", \"memory\", \"storage\"]\n",
    );
    assert!(!machine.overview);
    assert!(machine.repositories.is_empty());
    assert_eq!(machine.usage, None);
    assert_eq!(machine.system, Some(UsageSettings::default()));
    let repository = sight(
        "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"R\"\ncomponents = [\"log\", \"changes\"]\n",
    );
    let spots: Vec<Spot> = repository
        .repositories
        .into_iter()
        .map(|r| r.spot)
        .collect();
    assert_eq!(
        spots,
        [Spot::Files(Rev::WorkingCopy), Spot::Branch, Spot::Log]
    );
    assert_eq!(repository.system, Some(UsageSettings::NONE));
    let head = sight(
        "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"H\"\ncomponents = [\"session\"]\n",
    );
    let spots: Vec<Spot> = head.repositories.into_iter().map(|r| r.spot).collect();
    assert_eq!(
        spots,
        [Spot::Branch],
        "the head says where the branch stands"
    );
    let links = sight(
        "[panel.session]\nfoot = []\n[[panel.session.tabs]]\ntitle = \"L\"\ncomponents = [\"links\"]\n",
    );
    assert!(links.overview);
}

#[test]
fn parts_beside_each_other_share_a_line_and_lines_of_meters_or_of_gauges_are_drawn_together() {
    let part = |c, foot, beside| Part {
        placed: Placed {
            beside,
            ..Placed::new(c)
        },
        place: 0,
        at: 0,
        rows: Vec::new(),
        foot,
        said: None,
    };
    use Component as C;
    let runs = runs(vec![
        part(C::Cpu, false, false),
        part(C::Gpu, false, true),
        part(C::Memory, false, false),
        part(C::Session, false, false),
        part(C::Files, false, true),
        part(C::Storage, false, false),
        part(C::Gpu, true, true),
        part(C::Context, true, false),
        part(C::WeekLimit, true, false),
        part(C::Cpu, true, false),
    ]);
    let names: Vec<Vec<Vec<&str>>> = runs
        .iter()
        .map(|r| {
            r.iter()
                .map(|l| l.iter().map(|p| p.placed.component.name()).collect())
                .collect()
        })
        .collect();
    assert_eq!(
        names,
        [
            vec![vec!["cpu", "gpu"], vec!["memory"]],
            vec![vec!["session", "files"]],
            vec![vec!["storage"]],
            vec![vec!["gpu"]],
            vec![vec!["context"], vec!["week-limit"]],
            vec![vec!["cpu"]],
        ]
    );
}

#[test]
fn the_account_s_usage_is_asked_only_while_one_of_its_limits_is_in_sight() {
    let mut details = of_window();
    details.shown.usage = Some(tsumugi_protocol::Account {
        agent: tsumugi_model::Agent::Claude,
        home: None,
    });
    let mut layout = DetailsLayout::default();
    let mut only = |components: &[Component]| {
        let mut s = Surface::session();
        s.foot = components.iter().copied().map(Placed::new).collect();
        layout.set(Subject::Session, s);
        let settings = details.shown.settings.clone();
        follow_settings(&mut details, true, &settings, &layout);
        sight(&details).usage.is_some()
    };
    assert!(!only(&[Component::Context, Component::Cpu]));
    assert!(only(&[Component::WeekLimit]));

    details.shown.usage_limits = ShownLimits {
        session: true,
        week: false,
        models: false,
    };
    let mut only_filtered = |components: &[Component]| {
        let mut s = Surface::session();
        s.foot = components.iter().copied().map(Placed::new).collect();
        layout.set(Subject::Session, s);
        let settings = details.shown.settings.clone();
        follow_settings(&mut details, true, &settings, &layout);
        sight(&details).usage.is_some()
    };
    assert!(!only_filtered(&[
        Component::WeekLimit,
        Component::ModelLimits
    ]));
    assert!(only_filtered(&[Component::SessionLimit]));
}

#[test]
fn the_machine_s_meters_sampled_are_those_its_components_in_sight_name_together() {
    let run = laid_out(
        "[panel.session]\n\
             foot = [\"memory\"]\n\
             [[panel.session.tabs]]\ntitle = \"M\"\n\
             components = [\"cpu\"]\n\
             [[panel.session.tabs]]\ntitle = \"N\"\n\
             components = [\"storage\"]\n",
    );
    let system = watched(&run).last().and_then(|s| s.system);
    assert_eq!(
        system,
        Some(UsageSettings {
            cpu: true,
            memory: true,
            ..UsageSettings::NONE
        })
    );
}

#[test]
fn showing_a_component_shows_the_tab_shown_when_it_holds_it_or_else_the_first_that_does() {
    let run = scenario()
        .send(shown(Some("a"), Some("/w")))
        .send(Msg::DetailsShowComponent(Component::Changes));
    assert_eq!(run.state().details.drill.tab(), CHANGES);
    let laid = laid_out(
        "[[panel.session.tabs]]\ntitle = \"A\"\ncomponents = [\"files\"]\n\
             [[panel.session.tabs]]\ntitle = \"B\"\ncomponents = [\"changes\"]\n\
             [[panel.session.tabs]]\ntitle = \"C\"\ncomponents = [\"changes\", \"log\"]\n",
    );
    let first = laid.send(Msg::DetailsShowComponent(Component::Changes));
    assert_eq!(first.state().details.drill.tab(), 1);
    let kept = first
        .send(Msg::DetailsTab(2))
        .send(Msg::DetailsShowComponent(Component::Changes));
    assert_eq!(kept.state().details.drill.tab(), 2);
    let none = kept.send(Msg::DetailsShowComponent(Component::Timeline));
    assert_eq!(none.state().details.drill.tab(), 2);
}

#[test]
fn a_tab_the_layout_does_not_have_is_not_shown_and_one_it_no_longer_has_gives_way_to_its_last() {
    let run = scenario()
        .send(shown(Some("a"), Some("/w")))
        .send(Msg::DetailsTab(TIMELINE));
    assert_eq!(run.state().details.drill.tab(), TIMELINE);
    assert_eq!(
        run.send(Msg::DetailsTab(8)).state().details.drill.tab(),
        TIMELINE
    );
    let mut details = of_window();
    let last = Surface::session().tabs.len() - 1;
    show_tab(&mut details, last);
    let mut layout = DetailsLayout::default();
    let mut two = Surface::session();
    two.tabs.truncate(2);
    layout.set(Subject::Session, two);
    let settings = details.shown.settings.clone();
    follow_settings(&mut details, true, &settings, &layout);
    assert_eq!(details.drill.tab(), 1);
}

#[test]
fn with_no_worktree_and_no_session_in_the_middle_the_panel_describes_the_environment() {
    let start = scenario();
    assert_eq!(start.state().details.shown.subject(), Subject::Environment);
    let at_log = start
        .send(shown(Some("a"), Some("/w")))
        .send(Msg::DetailsTab(LOG));
    assert_eq!(at_log.state().details.shown.subject(), Subject::Session);
    // With every window closed the middle stays at its worktree, which is
    // still described where it was left.
    let closed = at_log.send(shown(None, Some("/w")));
    assert_eq!(closed.state().details.shown.subject(), Subject::Session);
    assert_eq!(
        closed.state().details.shown.worktree,
        Some(PathBuf::from("/w"))
    );
    assert_eq!(closed.state().details.drill.tab(), LOG);
}

#[test]
fn each_thing_the_panel_describes_comes_back_to_the_tab_it_was_left_on() {
    let mut details = of_window();
    show_tab(&mut details, AGENTS);
    let pull = Item::GitHubItem(
        here(),
        "/r".into(),
        tsumugi_model::github::Listing::Pulls,
        1,
    );
    follow_selected(&mut details, Some(&pull));
    assert_eq!(details.shown.subject(), Subject::Github);
    assert_eq!(details.drill.tab(), 0);
    follow_selected(&mut details, Some(&Item::Session(here(), "a".into())));
    assert_eq!(details.shown.subject(), Subject::Session);
    assert_eq!(details.drill.tab(), AGENTS);
}

#[test]
fn the_pull_request_of_the_branch_shown_is_the_one_open_for_it() {
    let run = with_pulls(&[(3, "other"), (7, "main")]);
    let work = run.state().hosts.own().work.as_ref();
    assert_eq!(
        branch_pull(&run.state().details, work),
        Some(("/r".into(), 7))
    );
    let elsewhere = run.send(shown(Some("b"), Some("/v")));
    let work = elsewhere.state().hosts.own().work.as_ref();
    assert_eq!(branch_pull(&elsewhere.state().details, work), None);
}

#[test]
fn the_pull_requests_of_the_repository_shown_are_read_while_github_is_in_sight() {
    let reads = |panel: &str| {
        let run = scenario()
            .event(crate::config::testing::configured(panel))
            .event(snapshot().listed(listed().session(session("a").cwd("/r"))))
            .send(shown(Some("a"), Some("/r")));
        watched(&run).last().map(|s| s.tree.github.clone())
    };
    let pulls = std::collections::BTreeSet::from([(
        PathBuf::from("/r"),
        tsumugi_model::github::Listing::Pulls,
    )]);
    assert_eq!(
        reads("[[panel.session.tabs]]\ntitle = \"PR\"\ncomponents = [\"github\"]\n"),
        Some(pulls.clone())
    );
    assert_eq!(
        reads("[[panel.session.tabs]]\ntitle = \"C\"\ncomponents = [\"github-checks\"]\n"),
        Some(pulls.clone()),
        "any component of the branch's pull request reads them"
    );
    assert_eq!(
        reads("[[panel.session.tabs]]\ntitle = \"F\"\ncomponents = [\"files\"]\n"),
        Some(Default::default())
    );
}

#[test]
fn following_tasks_keeps_details_closed_and_the_child_returns_to_the_session() {
    let mut details = of_window();
    details.sidebar_tab = Some(None);
    for id in ["one", "two"] {
        follow_selected(&mut details, Some(&Item::Task(here(), id.into())));
        assert_eq!(details.shown.issue_id(), Some(id));
        assert!(!details.shown.open);
    }
    let child = Item::InTask("two".into(), Box::new(Item::Session(here(), "a".into())));
    follow_selected(&mut details, Some(&child));
    assert_eq!(details.shown.subject(), Subject::Session);
    assert_eq!(details.shown.issue_id(), None);
    details.sidebar_tab = None;
    follow_selected(&mut details, Some(&Item::Task(here(), "two".into())));
    assert_eq!(details.shown.subject(), Subject::Session);
}

#[test]
fn the_task_overview_resolves_its_session_and_dependencies_from_the_snapshot() {
    let run = Scenario::new().event(work(read("a", file_and_url())).with(|w| {
        let mut task = issue_in("task", "/w");
        task.state = tsumugi_model::LocalIssueState::Running;
        task.session = Some("a".into());
        task.after = vec!["done".into(), "open".into()];
        w.tree.local_issues = vec![
            task,
            issue_in("done", "/w"),
            crate::testing::open_issue("open", "/w"),
        ];
    }));
    let work = run.state().hosts.own().work.as_ref().unwrap();
    let shown = Shown {
        selected: Some(Item::Task(here(), "task".into())),
        ..Default::default()
    };
    let overview = shown.issue(work).unwrap();
    assert!(overview.live.agents[0].is_leader);
    assert_eq!(overview.after.len(), 2);
    assert!(!overview.after[0].holds_back());
    assert!(overview.after[1].holds_back());
}

#[test]
fn only_the_session_foot_has_agent_gauges_even_with_a_session_open() {
    use Component::*;
    let run = Scenario::new().send(shown(Some("a"), None));
    let mut d = run.state().details.clone();
    let lines = |d: &Details| {
        runs(parts(d, None))
            .into_iter()
            .flatten()
            .map(|line| {
                line.into_iter()
                    .filter(|p| {
                        p.foot
                            && (p.placed.component.gauge().is_some()
                                || p.placed.component.meter().is_some())
                    })
                    .map(|p| p.placed.component)
                    .collect::<Vec<_>>()
            })
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines(&d),
        [
            vec![Cpu, Memory],
            vec![Context],
            vec![SessionLimit, WeekLimit]
        ]
    );
    d.drill = Drill::new(d.shown.base().tabs.len());
    let machine = [vec![Cpu, Gpu], vec![Memory, Storage]];
    assert_eq!(lines(&d), machine);
    d.drill = Drill::new(0);
    d.shown.described = false;
    assert_eq!(lines(&d), machine);
    d.shown.selected = Some(Item::GitHubItem(
        here(),
        "/r".into(),
        tsumugi_model::github::Listing::Pulls,
        1,
    ));
    assert!(lines(&d).is_empty());
}

#[test]
fn issue_agents_follow_both_edges_once_without_collecting_a_shared_repository() {
    use tsumugi_model::{Rest, SessionId, State, Wait};
    let a = SessionId::new();
    let b = SessionId::new();
    let run = Scenario::new().event(crate::testing::listing([
        session("leader")
            .delegation(a)
            .requested_by("child", Some(b)),
        session("child").cwd("/w/sub").parent(a).delegation(b),
        session("nested").requested_by("child", Some(b)),
        session("other").cwd("/w").state(State::Idle),
        session("bad").cwd("/w").state(State::Failed),
        session("ask").cwd("/w").waiting(Wait::Input),
        session("busy").cwd("/w").state(State::Working),
        session("gone").cwd("/w").rest(Rest::Exited),
        session("sleep").cwd("/w").rest(Rest::Hibernated),
    ]));
    let work = run.state().hosts.own().work.as_ref().unwrap();
    let mut issue = issue_in("task", "/w");
    issue.session = Some("leader".into());
    let rows = |issue: &tsumugi_model::LocalIssue| {
        IssueAgents::of(issue, work)
            .agents
            .into_iter()
            .map(|s| (s.session_id, s.depth))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(&issue),
        [
            ("leader", 0),
            ("child", 1),
            ("nested", 2),
            ("ask", 0),
            ("bad", 0),
            ("busy", 0),
            ("other", 0),
            ("sleep", 0)
        ]
    );
    issue.project = None;
    assert_eq!(rows(&issue), [("leader", 0), ("child", 1), ("nested", 2)]);
}

#[test]
fn issue_agents_keep_urgent_paths_even_over_budget() {
    use tsumugi_model::{SessionId, State, Wait};
    let p = SessionId::new();
    let mut sessions = vec![
        session("parent").cwd("/w").delegation(p).state(State::Idle),
        session("bad").parent(p).state(State::Failed),
        session("quiet").cwd("/w").state(State::Idle),
    ];
    sessions.extend((0..6).map(|n| session(format!("ask{n}")).parent(p).waiting(Wait::Input)));
    let run = Scenario::new().event(crate::testing::listing(sessions));
    let live = IssueAgents::of(
        &issue_in("task", "/w"),
        run.state().hosts.own().work.as_ref().unwrap(),
    );
    let short = live.visible(false);
    assert_eq!(short.len(), 8);
    assert!(short.iter().all(|s| s.session_id != "quiet"));
    assert_eq!(live.visible(true).len(), 9);
}

#[test]
fn issue_agents_use_attempts_and_keep_the_live_requester_in_facts() {
    use tsumugi_model::{Attempt, LocalIssueState, Requester, SessionId, State};
    let holder = SessionId::new();
    let run = Scenario::new().event(crate::testing::listing([
        session("owner")
            .cwd("/w/attempt")
            .delegation(holder)
            .code("abcd"),
        session("attempt").cwd("/elsewhere").state(State::Working),
        session("inside").cwd("/w/attempt/src").state(State::Idle),
        session("outside").cwd("/w/other"),
    ]));
    let work = run.state().hosts.own().work.as_ref().unwrap();
    let mut issue = issue_in("task", "/w");
    issue.project = None;
    issue.requester = Some(Requester {
        session: holder,
        holder: Some(holder),
        name: "Owner".into(),
        bot: None,
    });
    issue.attempts.push(Attempt {
        number: 1,
        tried_as: Default::default(),
        state: LocalIssueState::Running,
        record: None,
        session: Some("attempt".into()),
        worktree: Some("/w/attempt".into()),
        base: String::new(),
        error: None,
    });
    let live = IssueAgents::of(&issue, work);
    assert_eq!(live.requester_live.unwrap().code, Some("abcd"));
    assert_eq!(
        live.agents.iter().map(|s| s.session_id).collect::<Vec<_>>(),
        ["attempt", "inside"]
    );
    issue.project = Some("p".into());
    issue.dir.clear();
    assert_eq!(IssueAgents::of(&issue, work).agents.len(), 1);
}
