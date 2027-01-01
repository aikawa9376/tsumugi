use super::*;

#[test]
fn effort_follows_model_and_prefers_the_latest_observation() {
    let mut s = session("a").model("m").effort("low").build();
    let mut stats = tsumugi_model::ConversationStats::default();
    let facts = |s: &Session, stats: &tsumugi_model::ConversationStats| {
        overview_facts(s, stats, None, 0, None)
    };
    assert_eq!(
        &facts(&s, &stats)[..2],
        &[
            Fact::plain("Model", "m".into()),
            Fact::plain("Effort", "low".into())
        ]
    );
    stats.effort = Some("high".into());
    assert_eq!(facts(&s, &stats)[1].value, "high");
    stats.effort = None;
    stats.note_model("first", Some("high"));
    stats.note_model("second", None);
    assert!(facts(&s, &stats).iter().all(|f| f.label != "Effort"));
    s.effort = None;
    assert!(facts(&s, &stats).iter().all(|f| f.label != "Effort"));
}

#[test]
fn the_line_that_folds_a_group_says_how_many_rows_it_has_and_the_first_of_them() {
    let file = |path: &str| {
        Entry::Link(Link {
            kind: LinkKind::File(Touch::Edited),
            target: path.into(),
            title: None,
            line: None,
        })
    };
    assert_eq!(
        said(
            Group::Files,
            &[file("/w/src/login.rs"), file("/w/README.md")]
        ),
        "2 files · login.rs, README.md"
    );
    let a = [
        agent("toolu_1", "Survey", Standing::Running),
        agent("toolu_2", "Fix", Standing::Done),
        agent("toolu_3", "Doc", Standing::Done),
    ];
    let rows: Vec<Entry> = a.iter().cloned().map(Entry::Agent).collect();
    assert_eq!(said(Group::Agents, &rows), "1 running · 2 done");
}

#[test]
fn a_folded_running_says_how_many_of_each_kind_run_leaving_out_those_none_do() {
    let s = RunningSummary {
        sessions: 0,
        agents: 1,
        processes: 2,
    };
    assert_eq!(s.said(), "1 subagent · 2 processes");
}

#[test]
fn running_lists_the_live_sessions_subagents_and_processes_under_one_heading() {
    let r = [
        tied("lead", Some("1"), &[Tie::OpenedBy]),
        tied("gone", None, &[Tie::Sent]),
    ];
    let a = [
        agent("toolu_1", "Survey", Standing::Running),
        agent("toolu_2", "Fix", Standing::Done),
    ];
    let p = [process(1)];
    let none = HashSet::new();
    let entries = running(&r, &a, &p, &none, &none, 5);
    assert_eq!(
        entries,
        [
            heading(Group::Running, 3, false),
            Entry::Session(r[0].clone()),
            Entry::Agent(a[0].clone()),
            Entry::Process(p[0].clone()),
        ]
    );
    let list = Listing::Entries(entries);
    assert_eq!(list.group_at(2), Some(Group::Running));
    assert_eq!(list.group_at(9), None);
    assert_eq!(
        running(&r, &a, &p, &HashSet::from([Group::Running]), &none, 5),
        [heading(Group::Running, 3, true)]
    );
    assert!(running(&r[1..], &a[1..], &[], &none, &none, 5).is_empty());
}

#[test]
fn running_shows_its_first_few_and_opens_a_process_and_back_to_it() {
    let rows: Vec<_> = (1..=3).map(process).collect();
    let none = HashSet::new();
    let entries = running(&[], &[], &rows, &none, &none, 1);
    assert_eq!(
        entries,
        [
            heading(Group::Running, 3, false),
            Entry::Process(rows[0].clone()),
            Entry::More {
                group: Group::Running,
                hidden: 2
            },
        ]
    );
    let list = Listing::Entries(entries);
    let mut drill = Drill::new(OVERVIEW);
    assert!(drill.open_at(&list, 1));
    assert_eq!(drill.process(), Some("process-1"));
    assert!(drill.shows_row());
    assert!(drill.back());
    assert_eq!(drill.selected(&list), Some(1));
    let opened = HashSet::from([Group::Running]);
    assert_eq!(running(&[], &[], &rows, &none, &opened, 1).len(), 4);
}

#[test]
fn about_is_a_group_of_facts_that_opens_nothing() {
    let facts = [fact("Worktree", "/w"), fact("Conversation", "c-1")];
    assert_eq!(
        about(&facts, &HashSet::from([Group::About])),
        [heading(Group::About, 2, true)]
    );
    let list = Listing::Entries(about(&facts, &HashSet::new()));
    assert_eq!(
        list,
        Listing::Entries(vec![
            heading(Group::About, 2, false),
            Entry::Fact(facts[0].clone()),
            Entry::Fact(facts[1].clone()),
        ])
    );
    let mut d = Drill::new(OVERVIEW);
    d.select(&list, 2);
    assert_eq!(d.selected(&list), Some(2));
    assert!(!d.open(&list));
    assert_eq!(list.group_at(2), Some(Group::About));
    assert!(about(&[], &HashSet::new()).is_empty());
}

#[test]
fn the_last_input_is_the_latest_user_operation() {
    let s = session("s").build();
    let input = |last: Option<u64>, stats: &tsumugi_model::ConversationStats, now| {
        overview_facts(&s, stats, last, now, None)
            .into_iter()
            .find(|f| f.label == "Last input")
            .map(|f| f.value)
    };
    assert_eq!(
        input(Some(5000), &stats(), 17000).as_deref(),
        Some("12 s ago")
    );
    assert_eq!(
        input(Some(20000), &stats(), 17000).as_deref(),
        Some("0 s ago")
    );
    let none = tsumugi_model::ConversationStats::default();
    assert_eq!(input(None, &none, 0), None);
}

#[test]
fn conversation_totals_are_the_tokens_and_the_counts() {
    assert_eq!(
        conversation_totals(&stats()),
        [
            (
                "Tokens used",
                "12.3M in · 45.2k out · 10.1M cache read · 250k cache write".to_string()
            ),
            ("Activity", "12 prompts · 340 tools".to_string()),
        ]
    );
    assert!(conversation_totals(&tsumugi_model::ConversationStats::default()).is_empty());
}

#[test]
fn a_priced_model_s_conversation_shows_its_estimated_cost_as_inferred() {
    let priced = tsumugi_model::ConversationStats {
        model: Some("claude-opus-4-7-20260101".into()),
        tokens: Some(tsumugi_model::Tokens {
            input: 1_000_000,
            output: 100_000,
            cached: None,
            cache_write: None,
        }),
        ..Default::default()
    };
    assert!(
        conversation_totals(&priced)
            .contains(&("Estimated cost", "$7.50 · inferred pricing".to_string()))
    );
    assert!(
        !conversation_totals(&stats())
            .iter()
            .any(|(k, _)| *k == "Estimated cost"),
        "a model the table does not hold is not priced"
    );
}

#[test]
fn a_task_marks_the_token_and_price_totals_that_are_partial() {
    let usage = tsumugi_model::TaskUsage {
        tokens: Some(tsumugi_model::Tokens {
            input: 50,
            output: 5,
            ..Default::default()
        }),
        estimated_cost: Some(2.0),
        without_tokens: 1,
        unpriced: 2,
    };
    assert_eq!(
        task_usage_facts(&usage),
        [
            ("Tokens used (partial)", "50 in · 5 out".into()),
            (
                "Estimated cost (partial)",
                "$2.00 · inferred pricing".into()
            ),
            (
                "Coverage",
                "1 session with no token records · 2 sessions without pricing".into()
            ),
        ]
    );
}

#[test]
fn context_utilization_is_a_usage_gauge_when_the_window_is_reported() {
    let gauge = context_gauge(&stats()).expect("reported window");
    assert_eq!(gauge.label, "Context");
    assert!(gauge.context());
    assert_eq!(gauge.used, 22);
    assert_eq!(gauge.left, "78% left");
    assert_eq!(gauge.note, "22% used · 219k / 1M tokens");
    let windowless = tsumugi_model::ConversationStats {
        context: Some((500, 0)),
        ..stats()
    };
    assert!(context_gauge(&windowless).is_none());
    assert!(context_gauge(&tsumugi_model::ConversationStats::default()).is_none());
}

#[test]
fn the_totals_leave_out_what_was_not_reported_and_count_in_the_singular() {
    let quiet = tsumugi_model::ConversationStats {
        tokens: Some(tsumugi_model::Tokens {
            input: 900,
            output: 20,
            cached: None,
            cache_write: None,
        }),
        user_turns: 1,
        tool_calls: 1,
        ..stats()
    };
    let got = conversation_totals(&quiet);
    assert!(got.contains(&("Tokens used", "900 in · 20 out".into())));
    assert!(got.contains(&("Activity", "1 prompt · 1 tool".into())));
    let silent = tsumugi_model::ConversationStats {
        tokens: None,
        user_turns: 0,
        tool_calls: 0,
        ..stats()
    };
    let got = conversation_totals(&silent);
    assert!(
        !got.iter()
            .any(|(k, _)| *k == "Tokens used" || *k == "Activity")
    );
}

#[test]
fn a_token_count_reads_in_thousands_or_millions() {
    assert_eq!(tokens(0), "0");
    assert_eq!(tokens(999), "999");
    assert_eq!(tokens(1_000), "1k");
    assert_eq!(tokens(1_260), "1.3k");
    assert_eq!(tokens(45_210), "45.2k");
    assert_eq!(tokens(218_868), "219k");
    assert_eq!(tokens(999_999), "1M");
    assert_eq!(tokens(1_000_000), "1M");
    assert_eq!(tokens(12_345_678), "12.3M");
    assert_eq!(tokens(150_000_000), "150M");
}

#[test]
fn the_overview_leads_with_the_model_then_the_state_as_a_badge() {
    let s = session("s")
        .name("demo/fix-x")
        .working()
        .started_ms(1_000_000)
        .build();
    let now = 1_000_000 + 12 * 60_000 + 5_000;
    let got = overview_facts(&s, &stats(), Some(now - 12_000), now, None);
    assert_eq!(labels(&got), ["Model", "State", "Started", "Last input"]);
    assert_eq!(got[0].value, "model-name");
    assert_eq!(got[0].tone, None);
    assert_eq!(got[1].value, "working");
    assert_eq!(got[1].tone, Some("run"));
    assert_eq!(got[2].value, "12 min ago");
}

#[test]
fn the_state_badge_is_worded_and_coloured_as_the_tree_marks_the_session() {
    let badge = |state: State, replies: Replies| {
        let s = session("s").state(state).build();
        let got = overview_facts(
            &s,
            &tsumugi_model::ConversationStats::default(),
            None,
            0,
            replies,
        );
        (got[0].value.clone(), got[0].tone)
    };
    let word = |word: &str, tone| (word.to_string(), Some(tone));
    assert_eq!(
        badge(State::Waiting(Wait::Permission), None),
        word("waiting", "wait")
    );
    assert_eq!(badge(State::Awaiting, None), word("idle", "idle"));
    assert_eq!(badge(State::Starting, None), word("starting", "run"));
    assert_eq!(badge(State::Working, None), word("working", "run"));
    assert_eq!(badge(State::Background, None), word("background", "run"));
    assert_eq!(badge(State::Idle, None), word("idle", "idle"));
    assert_eq!(badge(State::Failed, None), word("failed", "fail"));
}

#[test]
fn a_turn_that_ended_is_amber_while_it_waits_for_your_reply_and_idle_with_a_report() {
    let badge = |replies: Replies| {
        let s = session("s").state(State::Done).build();
        let got = overview_facts(
            &s,
            &tsumugi_model::ConversationStats::default(),
            None,
            0,
            replies,
        );
        (got[0].value.clone(), got[0].tone)
    };
    let asking: std::collections::BTreeSet<String> = ["s".to_owned()].into();
    let none = std::collections::BTreeSet::new();
    let word = |word: &str, tone| (word.to_string(), Some(tone));
    assert_eq!(badge(Some(&asking)), word("waiting", "wait"));
    assert_eq!(badge(None), word("waiting", "wait"));
    assert_eq!(badge(Some(&none)), word("idle", "idle"));
}

#[test]
fn what_a_waiting_or_failed_program_says_follows_its_state_outside_the_badge() {
    let state = |state: State| {
        let s = session("s").state(state).says("Bash(rm -rf build)").build();
        let fact = overview_facts(
            &s,
            &tsumugi_model::ConversationStats::default(),
            None,
            0,
            None,
        )
        .remove(0);
        (fact.value, fact.note)
    };
    let said = Some("Bash(rm -rf build)".to_string());
    assert_eq!(
        state(State::Waiting(Wait::Permission)),
        (
            "waiting".to_string(),
            Some("permission prompt · Bash(rm -rf build)".to_string())
        )
    );
    assert_eq!(state(State::Failed), ("failed".to_string(), said));
    assert_eq!(state(State::Working), ("working".to_string(), None));
    assert_eq!(state(State::Idle), ("idle".to_string(), None));
}

#[test]
fn the_overview_uses_the_same_rest_word_as_session_rows() {
    for (rest, word, tone) in [
        (tsumugi_model::Rest::Exited, "exited", "fail"),
        (tsumugi_model::Rest::Hibernated, "hibernated", "idle"),
    ] {
        let s = session("s").rest(rest).state(State::Idle).build();
        let fact = overview_facts(
            &s,
            &tsumugi_model::ConversationStats::default(),
            None,
            0,
            None,
        )
        .remove(0);
        assert_eq!(fact.value, word);
        assert_eq!(fact.tone, Some(tone));
    }
}

#[test]
fn an_unknown_model_and_start_are_left_out() {
    let s = session("s")
        .name("demo/look")
        .permissions(tsumugi_model::AgentPermissions::ReadOnly)
        .state(State::Idle)
        .build();
    let got = overview_facts(
        &s,
        &tsumugi_model::ConversationStats::default(),
        None,
        0,
        None,
    );
    assert_eq!(labels(&got), ["State"]);
}

#[test]
fn the_head_says_the_branch_and_whether_it_is_a_worktree_or_the_main_checkout() {
    assert_eq!(
        head(&worktree_of_demo("fix-x"))[1..],
        [
            ("Branch", "fix-x".to_string()),
            ("Checkout", "worktree of demo".to_string()),
        ]
    );
    let main = Place {
        checkout: Checkout::Main {
            repo: "demo".into(),
        },
        head: Some(Head::Branch("main".into())),
        ..Place::default()
    };
    assert_eq!(
        head(&main)[1..],
        [
            ("Branch", "main".to_string()),
            ("Checkout", "main checkout of demo".to_string()),
        ]
    );
    let detached = Place {
        head: Some(Head::Detached("fd56e7d".into())),
        ..worktree_of_demo("")
    };
    assert_eq!(
        head(&detached)[1],
        ("Branch", "detached at fd56e7d".to_string())
    );
}

#[test]
fn outside_git_the_head_names_no_branch() {
    let plain = Place {
        checkout: Checkout::Plain,
        ..Place::default()
    };
    assert_eq!(head(&plain)[1..], [("Checkout", "outside git".to_string())]);
    let scratch = Place {
        checkout: Checkout::Scratch,
        ..Place::default()
    };
    assert_eq!(head(&scratch)[1..], [("Checkout", "scratch".to_string())]);
    assert_eq!(labels_of(&head(&Place::default())), ["State"]);
}

#[test]
fn the_head_says_how_the_branch_stands_against_its_base() {
    let standing = tsumugi_model::repository::Standing {
        merge_base: "abc".into(),
        ahead: 3,
        behind: 1,
        added: 120,
        removed: 40,
    };
    let based = Place {
        standing: Some(standing.clone()),
        base: Some("main".into()),
        ..worktree_of_demo("fix-x")
    };
    let base = |place: &Place| head(place).into_iter().find(|f| f.0 == "Base").map(|f| f.1);
    assert_eq!(base(&based).as_deref(), Some("↑3 ↓1 vs main · +120 −40"));
    let unnamed = Place {
        base: None,
        ..based.clone()
    };
    assert_eq!(base(&unnamed).as_deref(), Some("↑3 ↓1 · +120 −40"));
    let even = Place {
        standing: Some(tsumugi_model::repository::Standing {
            merge_base: "abc".into(),
            ..Default::default()
        }),
        ..based.clone()
    };
    assert_eq!(base(&even).as_deref(), Some("even with main"));
    assert_eq!(base(&worktree_of_demo("fix-x")), None);
}

#[test]
fn an_unfinished_git_operation_follows_the_state_as_a_badge() {
    let s = session("s").state(State::Idle).build();
    let place = Place {
        operation: Some(Operation::Rebase),
        ..worktree_of_demo("fix-x")
    };
    let got = head_facts(
        &s,
        &tsumugi_model::ConversationStats::default(),
        None,
        place.operation,
    );
    assert_eq!(labels(&got), ["State", "Git"]);
    assert_eq!(got[1].value, "rebase in progress");
    assert_eq!(got[1].tone, Some("wait"));
}

#[test]
fn the_head_says_the_directory_the_session_runs_in_after_its_checkout() {
    let place = Place {
        directory: Some("~/src/demo/crates/core".into()),
        machine: Some("build-box".into()),
        ..worktree_of_demo("fix-x")
    };
    assert_eq!(
        head(&place)[1..4],
        [
            ("Branch", "fix-x".to_string()),
            ("Checkout", "worktree of demo".to_string()),
            ("Directory", "~/src/demo/crates/core".to_string()),
        ]
    );
}

#[test]
fn a_directory_is_drawn_with_home_as_a_tilde_only_where_home_is_known() {
    let cwd = Path::new("/home/me/src/demo");
    let home = Path::new("/home/me");
    assert_eq!(directory_drawn(cwd, Some(home)), "~/src/demo");
    assert_eq!(directory_drawn(home, Some(home)), "~");
    assert_eq!(directory_drawn(cwd, None), "/home/me/src/demo");
    assert_eq!(
        directory_drawn(Path::new("/srv/demo"), Some(home)),
        "/srv/demo"
    );
}

#[test]
fn the_head_names_the_work_machine_and_the_session_that_opened_it() {
    let place = Place {
        machine: Some("build-box".into()),
        opener: Some("lead".into()),
        ..worktree_of_demo("fix-x")
    };
    assert_eq!(
        head(&place)[3..],
        [
            ("Machine", "build-box".to_string()),
            ("Opened by", "lead".to_string()),
        ]
    );
}

#[test]
fn the_head_names_the_bot_a_session_runs_as_before_the_session_that_opened_it() {
    let place = Place {
        bot: Some("Planner".into()),
        opener: Some("lead".into()),
        ..worktree_of_demo("fix-x")
    };
    assert_eq!(
        head(&place)[3..],
        [
            ("Bot", "Planner".to_string()),
            ("Opened by", "lead".to_string()),
        ]
    );
    assert!(
        head(&worktree_of_demo("fix-x"))
            .iter()
            .all(|(l, _)| *l != "Bot")
    );
}

#[test]
fn the_overview_names_the_profile_and_the_login_a_session_started_from() {
    let settings = crate::settings::Settings::parse(
            "[[profiles]]\nid = \"claude\"\nagent = \"claude\"\n[[profiles]]\nid = \"claude-work\"\nname = \"Claude Work\"\nagent = \"claude\"\nhome = \"/w\"\n",
        )
        .unwrap();
    let shown = |s: &Session| -> Vec<(&str, String)> {
        started_from_facts(s, &settings)
            .into_iter()
            .map(|f| (f.label, f.value))
            .collect()
    };
    let work = session("s").profile("claude-work", Some("/w")).build();
    assert_eq!(
        shown(&work),
        [
            ("Agent setup", "Claude Code · Claude Work".to_string()),
            ("Login", "This profile's own".to_string())
        ]
    );
    let own = session("s").build();
    assert_eq!(
        shown(&own),
        [
            ("Agent setup", "Claude Code · claude".to_string()),
            ("Login", "Your terminal's".to_string())
        ]
    );
    // Its profile deleted since, by what it was called as it started.
    let gone = session("s")
        .profile("claude-old", Some("/o"))
        .profile_name("Claude Old")
        .build();
    assert_eq!(
        shown(&gone),
        [
            ("Agent setup", "Claude Code · Claude Old".to_string()),
            ("Login", "This profile's own".to_string())
        ]
    );
}

#[test]
fn about_tells_the_totals_where_the_session_started_from_and_works_and_its_conversation() {
    let settings = crate::settings::Settings::default();
    let s = session("s").session_id("c-1").build();
    let got = about_facts(
        &s,
        &stats(),
        &settings,
        Some(Path::new("/w")),
        Some(Path::new("/w/.claude/worktrees/x")),
    );
    assert_eq!(
        labels(&got),
        [
            "Tokens used",
            "Activity",
            "Agent setup",
            "Login",
            "Workspace",
            "Worktree",
            "Conversation"
        ]
    );
    let value = |facts: &[Fact], label| {
        facts
            .iter()
            .find(|f| f.label == label)
            .map(|f| f.value.clone())
    };
    assert_eq!(value(&got, "Workspace").as_deref(), Some("/w"));
    assert_eq!(
        value(&got, "Worktree").as_deref(),
        Some("/w/.claude/worktrees/x")
    );
    assert_eq!(value(&got, "Conversation").as_deref(), Some("c-1"));
    assert!(got.iter().all(|f| f.tone.is_none()));
    // Nothing reported, no workspace and no conversation yet.
    let bare = about_facts(
        &session("s").session_id("").build(),
        &tsumugi_model::ConversationStats::default(),
        &settings,
        None,
        Some(Path::new("/w")),
    );
    assert_eq!(labels(&bare), ["Agent setup", "Login", "Worktree"]);
}

#[test]
fn a_limit_reads_as_what_is_left_with_what_is_used_and_when_it_resets() {
    let now = 1_000 * MIN;
    let got = gauges(
        &[limit(
            Window::Session,
            3.4,
            Some(now + 4 * 60 * MIN + 13 * MIN),
        )],
        now,
    );
    assert_eq!(
        got,
        [Gauge {
            label: "Session".into(),
            used: 3,
            left: "97% left".into(),
            note: "3% used · resets in 4 h 13 min".into(),
            kind: GaugeKind::Session,
            severity: Severity::Normal,
        }]
    );
}

#[test]
fn each_window_is_named_for_its_span_and_scope() {
    let got = gauges(
        &[
            limit(Window::Session, 0.0, None),
            limit(Window::Week, 0.0, None),
            limit(Window::WeekOf("Fable".into()), 0.0, None),
            limit(Window::Other("monthly_all".into()), 0.0, None),
        ],
        0,
    );
    let labels: Vec<_> = got.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, ["Session", "Week", "Week · Fable", "monthly all"]);
    let kinds: Vec<_> = got.iter().map(|g| g.kind).collect();
    assert_eq!(
        kinds,
        [
            GaugeKind::Session,
            GaugeKind::Week,
            GaugeKind::Other,
            GaugeKind::Other,
        ]
    );
}

#[test]
fn shown_gauges_keeps_only_the_enabled_limit_categories() {
    let all = [
        limit(Window::Session, 10.0, None),
        limit(Window::Week, 20.0, None),
        limit(Window::WeekOf("Fable".into()), 30.0, None),
        limit(Window::Other("monthly_all".into()), 40.0, None),
    ];
    let without_models = shown_gauges(
        &all,
        ShownLimits {
            session: true,
            week: true,
            models: false,
        },
        0,
    );
    let labels: Vec<_> = without_models.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, ["Session", "Week"]);

    let only_models = shown_gauges(
        &all,
        ShownLimits {
            session: false,
            week: false,
            models: true,
        },
        0,
    );
    let labels: Vec<_> = only_models.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, ["Week · Fable", "monthly all"]);
}

#[test]
fn a_passed_limit_fills_the_bar_and_leaves_nothing() {
    let got = gauges(&[limit(Window::Week, 104.0, None)], 0);
    assert_eq!(got[0].used, 100);
    assert_eq!(got[0].left, "0% left");
    assert_eq!(got[0].note, "104% used");
}

#[test]
fn a_window_whose_reset_has_passed_since_it_was_asked_is_unused() {
    let got = gauges(&[limit(Window::Session, 80.0, Some(5 * MIN))], 6 * MIN);
    assert_eq!(got[0].used, 0);
    assert_eq!(got[0].left, "100% left");
    assert_eq!(got[0].note, "reset");
}

#[test]
fn the_time_to_a_reset_reads_in_its_two_largest_units() {
    assert_eq!(until(30_000), "in under a minute");
    assert_eq!(until(MIN), "in 1 min");
    assert_eq!(until(59 * MIN + 59_000), "in 59 min");
    assert_eq!(until(3 * 60 * MIN), "in 3 h");
    assert_eq!(until(3 * 60 * MIN + 5 * MIN), "in 3 h 5 min");
    assert_eq!(until(24 * 60 * MIN), "in 1 day");
    assert_eq!(until(2 * 24 * 60 * MIN + 23 * 60 * MIN), "in 2 days 23 h");
}

#[test]
fn latest_context_is_a_plain_fact_only_without_a_window() {
    let s = session("s").build();
    let facts = |stats: &tsumugi_model::ConversationStats| {
        head_facts(&s, stats, None, None)
            .into_iter()
            .find(|f| f.label == "Context")
    };
    let mut reading = tsumugi_model::ConversationStats {
        context_used: Some(98_500),
        ..stats()
    };
    assert!(facts(&reading).is_none());
    reading.context = None;
    assert!(context_gauge(&reading).is_none());
    let fact = facts(&reading).unwrap();
    assert_eq!(fact.value, "98.5k tokens");
    assert!(fact.note.unwrap().contains("limit"));
}

#[test]
fn an_issue_says_how_it_stands_and_when_it_was_saved_and_edited() {
    use tsumugi_model::{IssueTimes, LocalIssueState, Priority};
    let zone = jiff::tz::TimeZone::UTC;
    let at = |text: &str| tsumugi_model::time::parse_utc(text).unwrap();
    let now = at("2026-12-30T12:00:00Z");
    let created = at("2026-12-28T09:05:00Z");
    let mut issue = crate::testing::open_issue("i", "/home/me/repo");
    issue.times = IssueTimes {
        created_ms: Some(created),
        edited_ms: None,
        state_ms: Some(created),
    };
    let home = std::path::Path::new("/home/me");
    let told = |issue: &tsumugi_model::LocalIssue| {
        issue_facts_in(issue, None, Some(home), now, &zone)
            .into_iter()
            .map(|f| (f.label, f.value, f.tone, f.note))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        told(&issue),
        [
            ("State", "open".into(), Some("idle"), None),
            ("Priority", "Normal".into(), None, None),
            ("Created", "12-28 09:05 · 2 days ago".into(), None, None),
            (
                "Folder",
                "~/repo".into(),
                None,
                Some("/home/me/repo".into())
            ),
        ]
    );

    issue.state = LocalIssueState::Done;
    issue.priority = Priority::High;
    issue.times.edited_ms = Some(at("2026-12-30T08:00:00Z"));
    issue.times.state_ms = Some(at("2026-12-30T11:18:00Z"));
    let done = told(&issue);
    assert_eq!(done[0].3.as_deref(), Some("11:18 · 42 min ago"));
    assert_eq!((done[1].1.as_str(), done[1].2), ("High", Some("wait")));
    assert_eq!(done[3].0, "Edited");
    assert_eq!(done[3].1, "08:00 · 4 h ago");

    // One whose times no host kept says none.
    issue.times = IssueTimes::default();
    let old = told(&issue);
    assert_eq!(old[0].3, None);
    assert!(!old.iter().any(|f| matches!(f.0, "Created" | "Edited")));
}

#[test]
fn session_details_keep_distinct_roots_and_only_a_different_bot_name() {
    let s = session("s").name("Review").cwd("/w/sub").build();
    let facts = |bot: &str, root: &str| {
        let place = Place {
            directory: Some("~/sub".into()),
            bot: Some(bot.into()),
            ..Default::default()
        };
        place_facts(
            &s,
            &place,
            Some(Path::new("/w")),
            Some(Path::new(root)),
            None,
        )
    };
    let home = facts("Review", "/w");
    assert_eq!(home[0].note.as_deref(), Some("/w/sub"));
    assert_eq!(home[1].note.as_deref(), Some("/w"));
    assert!(!labels(&home).contains(&"Bot"));
    assert!(!labels(&home).contains(&"Workspace"));
    let linked = facts("Reviewer", "/linked");
    assert_eq!(
        &labels(&linked)[..4],
        ["Directory", "Worktree", "Workspace", "Bot"]
    );
}

#[test]
fn the_compact_head_keeps_effort_immediately_below_model() {
    let s = session("s").started_ms(100).build();
    let mut observed = stats();
    observed.effort = Some("high".into());
    let head = head_facts(&s, &observed, None, Some(Operation::Rebase));
    assert_eq!(labels(&head), ["State", "Git", "Model", "Effort"]);
}
