use super::*;

#[test]
fn the_phone_keeps_the_full_turn_error_beside_its_preview() {
    let mut m = said(Role::Assistant, "bad\nbody");
    m.turn_error = true;
    assert!(matches!(read(&[m], false).as_slice(),
            [ConversationPart::TurnError { index: 0, preview, text }]
            if preview == "bad…" && text == "bad\nbody"));
}

fn said(role: Role, text: &str) -> Message {
    Message {
        role,
        text: text.into(),
        at_ms: Some(7),
        thinking: false,
        incoming: None,
        turn_error: false,
        narration: false,
        tool: None,
    }
}

fn thought(text: &str) -> Message {
    Message {
        thinking: true,
        ..said(Role::Assistant, text)
    }
}

fn progress(text: &str) -> Message {
    Message {
        narration: true,
        ..thought(text)
    }
}

fn called(name: &str, input: &str, output: Option<&str>, failed: bool) -> Message {
    Message {
        tool: Some(Tool {
            id: name.into(),
            name: name.into(),
            summary: serde_json::from_str::<serde_json::Value>(input)
                .ok()
                .and_then(|v| {
                    v.as_object()?
                        .values()
                        .find_map(|v| v.as_str().and_then(|s| s.lines().next().map(String::from)))
                })
                .unwrap_or_default(),
            input: input.into(),
            output: output.map(Into::into),
            failed,
            lines: None,
        }),
        ..said(Role::Assistant, "")
    }
}

fn work(part: &ConversationPart) -> (Option<&RunHeading>, &[RunItem]) {
    match part {
        ConversationPart::Work { heading, items, .. } => (heading.as_ref(), items),
        other => panic!("not work: {other:?}"),
    }
}

fn line(item: &RunItem) -> &CallLine {
    match item {
        RunItem::Call { call } => call,
        other => panic!("not a call: {other:?}"),
    }
}

const WAY: &str = r#"{"questions":[{"header":"Way","question":"Which way?","multiSelect":false,
    "options":[{"label":"Fast","description":"quick"},{"label":"Slow","description":""}]}]}"#;

#[test]
fn a_conversation_reads_as_what_was_said_plans_questions_and_runs_of_work_between_them() {
    let parts = read(
        &[
            said(Role::User, "Fix it"),
            said(Role::Assistant, "  "),
            thought("hm"),
            called("Read", r#"{"file_path":"/r/a.rs"}"#, Some("x"), false),
            called("AskUserQuestion", WAY, None, false),
            called(
                "TodoWrite",
                r#"{"todos":[{"content":"Do","status":"completed"},{"content":"Next","status":"in_progress"},{"content":"Last","status":"pending"}]}"#,
                Some("ok"),
                false,
            ),
            said(Role::Assistant, "Done **now**"),
        ],
        false,
    );
    assert_eq!(parts.len(), 5);
    assert!(
        matches!(&parts[0], ConversationPart::Said { index: 0, user: true, text, at_ms: Some(7), .. } if text == "Fix it")
    );
    assert!(matches!(&parts[1], ConversationPart::Work { index: 2, .. }));
    let ConversationPart::Asked {
        index: 4,
        questions,
    } = &parts[2]
    else {
        panic!("{:?}", parts[2]);
    };
    assert_eq!(questions[0].options[0].about, "quick");
    let ConversationPart::Plan {
        steps,
        failed: false,
        ..
    } = &parts[3]
    else {
        panic!("{:?}", parts[3]);
    };
    assert_eq!(
        steps.iter().map(|s| s.state).collect::<Vec<_>>(),
        [StepState::Done, StepState::Doing, StepState::Pending]
    );
    assert!(
        matches!(&parts[4], ConversationPart::Said { user: false, text, .. } if text == "Done **now**")
    );
}

#[test]
fn a_summary_of_progress_is_a_part_of_its_own_that_divides_the_run_and_thinking_stays_folded() {
    let parts = read(
        &[
            thought("hm"),
            called("Read", r#"{"file_path":"/r/a.rs"}"#, Some("x"), false),
            progress("Reading the module"),
            called("Bash", r#"{"command":"ls"}"#, Some("a"), false),
            called("Grep", r#"{"pattern":"x"}"#, Some("b"), false),
        ],
        false,
    );
    assert_eq!(parts.len(), 3);
    assert!(matches!(&parts[0], ConversationPart::Work { items, .. } if items.len() == 2));
    assert!(matches!(
        &parts[1],
        ConversationPart::Progress { index: 2, text, at_ms: Some(7) } if text == "Reading the module"
    ));
    assert!(matches!(&parts[2], ConversationPart::Work { items, .. } if items.len() == 2));
}

#[test]
fn the_thinking_and_calls_between_two_things_said_are_one_run_and_a_lone_call_is_one_line() {
    let parts = read(
        &[
            said(Role::User, "Look"),
            called("Read", r#"{"file_path":"/r/a.rs"}"#, Some("x"), false),
            said(Role::Assistant, "Found it"),
            thought("one"),
            thought("two"),
            called("Bash", r#"{"command":"ls"}"#, Some("a"), false),
            called("Grep", r#"{"pattern":"x"}"#, Some("b"), false),
        ],
        false,
    );
    let (heading, items) = work(&parts[1]);
    assert!(heading.is_none());
    assert_eq!(items.len(), 1);
    let (heading, items) = work(&parts[3]);
    assert!(heading.is_some());
    assert_eq!(items.len(), 3);
    assert!(matches!(&items[0], RunItem::Thought { index: 3, text } if text == "one\n\ntwo"));
}

#[test]
fn a_run_is_headed_by_what_its_calls_did_or_by_what_the_latest_call_is_doing_while_it_runs() {
    let messages = [
        said(Role::User, "Go"),
        called("Read", r#"{"file_path":"/r/a.rs"}"#, Some("x"), false),
        called("Read", r#"{"file_path":"/r/b.rs"}"#, Some("x"), false),
        called("Bash", r#"{"command":"cargo test"}"#, None, false),
    ];
    let live = read(&messages, true);
    let heading = work(&live[1]).0.unwrap();
    assert_eq!(heading.state, WorkState::Running);
    assert_eq!(heading.text, "Running cargo test");
    let line = line(&work(&live[1]).1[2]);
    assert_eq!(line.state, WorkState::Running);

    let over = read(&messages, false);
    let heading = work(&over[1]).0.unwrap();
    assert_eq!(heading.state, WorkState::Done);
    assert_eq!(heading.text, "Read 2 files and ran 1 command");
    assert_eq!(heading.failed, 0);
}

#[test]
fn a_run_counts_the_lines_its_edits_added_and_removed_and_the_calls_that_failed() {
    let parts = read(
        &[
            called(
                "Edit",
                r#"{"file_path":"/r/a.rs","old_string":"a\nb","new_string":"a\nc\nd"}"#,
                Some("ok"),
                false,
            ),
            called("Bash", r#"{"command":"false"}"#, Some("boom"), true),
            called("Bash", r#"{"command":"nope"}"#, Some("boom"), true),
        ],
        false,
    );
    let heading = work(&parts[0]).0.unwrap();
    assert_eq!((heading.added, heading.removed), (2, 1));
    assert_eq!(heading.failed, 2);
    assert_eq!(heading.state, WorkState::Failed);
    assert_eq!(heading.text, "Edited 1 file and ran 2 commands");
}

#[test]
fn a_call_s_line_says_its_kind_its_verb_and_its_target_and_opens_to_what_it_was_given_and_returned()
{
    let parts = read(
        &[
            called(
                "Bash",
                r#"{"command":"cargo test -p tsumugi-mobile\n  --lib conversation","description":"Run the tests"}"#,
                Some("ok"),
                false,
            ),
            called("Read", r#"{"file_path":"/r/a.rs"}"#, Some(" "), false),
            called("mcp__x__y", r#"{"a":"1","b":"2"}"#, Some("fail"), true),
        ],
        false,
    );
    let (_, items) = work(&parts[0]);
    let command = line(&items[0]);
    assert_eq!(command.kind, CallKind::Command);
    assert_eq!(command.verb, "Ran");
    assert!(matches!(&command.given, Given::Command { text } if text.starts_with("cargo test")));
    assert_eq!(command.output.as_ref().unwrap().label, "Output");

    let read = line(&items[1]);
    assert_eq!(
        (read.kind, read.verb.as_str(), read.target.as_str()),
        (CallKind::Read, "Read", "a.rs")
    );
    assert_eq!(read.title, "/r/a.rs");
    assert_eq!(read.given, Given::Nothing);
    assert!(read.output.is_none(), "a blank output says nothing");

    let other = line(&items[2]);
    assert_eq!(other.state, WorkState::Failed);
    assert!(matches!(&other.given, Given::Input { .. }));
    assert_eq!(other.output.as_ref().unwrap().label, "Error");
}

#[test]
fn an_edit_opens_to_a_diff_whose_lines_carry_the_language_of_their_file() {
    let parts = read(
        &[called(
            "Edit",
            r#"{"file_path":"/r/a.rs","old_string":"a\nb","new_string":"a\nc"}"#,
            Some("ok"),
            false,
        )],
        false,
    );
    let call = line(&work(&parts[0]).1[0]);
    let Given::Diff { lines } = &call.given else {
        panic!("{:?}", call.given);
    };
    assert_eq!(
        lines
            .iter()
            .map(|l| (l.kind, l.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (DiffKind::Same, "a"),
            (DiffKind::Removed, "b"),
            (DiffKind::Added, "c")
        ]
    );
    assert!(lines.iter().all(|l| l.language.as_deref() == Some("rust")));
    assert_eq!((call.added, call.removed), (1, 1));
}

#[test]
fn a_patch_changes_the_language_where_it_names_another_file() {
    let patch = "*** Begin Patch\n*** Update File: a.py\n@@\n-x\n+y\n*** Update File: b.go\n-p\n+q\n*** End Patch";
    let input = serde_json::json!({ "input": patch }).to_string();
    let parts = read(&[called("apply_patch", &input, Some("ok"), false)], false);
    let Given::Diff { lines } = &line(&work(&parts[0]).1[0]).given else {
        panic!("not a diff");
    };
    let languages: Vec<_> = lines
        .iter()
        .filter(|l| l.kind != DiffKind::Gap)
        .map(|l| l.language.as_deref())
        .collect();
    assert_eq!(
        languages,
        [Some("python"), Some("python"), Some("go"), Some("go")]
    );
    assert!(
        lines
            .iter()
            .filter(|l| l.kind == DiffKind::Gap)
            .all(|l| l.language.is_none())
    );
}

#[test]
fn a_question_in_the_conversation_carries_its_options_and_the_answer_given() {
    let questions_of = |output: Option<&str>, failed: bool| match &read(
        &[called("AskUserQuestion", WAY, output, failed)],
        false,
    )[0]
    {
        ConversationPart::Asked { questions, .. } => questions.clone(),
        other => panic!("{other:?}"),
    };
    let asked = questions_of(None, false);
    assert_eq!(asked[0].options[0].about, "quick");
    assert_eq!(asked[0].answer, None);
    assert!(asked[0].picked.is_empty() && asked[0].own.is_none());
    assert!(!asked[0].dismissed);

    let given = questions_of(Some(r#"User has answered: "Which way?"="Neither"."#), false);
    assert_eq!(given[0].answer.as_deref(), Some("Neither"));
    assert_eq!(given[0].own.as_deref(), Some("Neither"));
    assert!(given[0].picked.is_empty());
    assert!(questions_of(None, true)[0].dismissed);
}

#[test]
fn a_question_codex_and_antigravity_ask_carries_its_answers_like_claude_code_s() {
    let part = |name: &str, input: &str, output: Option<&str>| match read(
        &[called(name, input, output, false)],
        false,
    )
    .into_iter()
    .next()
    .unwrap()
    {
        ConversationPart::Asked { questions, .. } => questions,
        other => panic!("{other:?}"),
    };
    let codex = r#"{"questions":[{"header":"Way","id":"way","question":"Which way?",
        "options":[{"label":"Fast","description":"quick"},{"label":"Slow","description":""}]}]}"#;
    assert_eq!(part("request_user_input", codex, None)[0].answer, None);
    let given = part(
        "request_user_input",
        codex,
        Some(r#"{"answers":{"way":{"answers":["Slow"]}}}"#),
    );
    assert_eq!(given[0].answer.as_deref(), Some("Slow"));
    assert!(!given[0].dismissed);
    let turned_away = part("request_user_input", codex, Some(r#"{"answers":{}}"#));
    assert!(turned_away[0].dismissed);

    let agy = r#"{"questions":[{"is_multi_select":true,"question":"Which?","options":["A","B"]},
        {"is_multi_select":false,"question":"And?","options":["C"]}]}"#;
    let given = part(
        "ask_question",
        agy,
        Some("Created At: 2026-12-08T14:01:17+09:00\nA1: A, B\nA2: C"),
    );
    assert_eq!(given[0].answer.as_deref(), Some("A, B"));
    assert_eq!(given[0].picked, ["A", "B"]);
    assert_eq!(given[0].own, None);
    assert_eq!(given[1].answer.as_deref(), Some("C"));
    assert!(given[0].multiple && given[0].options[0].about.is_empty());

    let given = part(
        "ask_question",
        agy,
        Some("A1: B, neither, really\nask again\nA2: C"),
    );
    assert_eq!(given[0].picked, ["B"]);
    assert_eq!(given[0].own.as_deref(), Some("neither, really\nask again"));
    assert_eq!((given[1].picked.len(), &given[1].own), (1, &None));
}

#[test]
fn a_long_edit_shows_the_start_of_its_diff_says_it_was_cut_and_counts_the_whole() {
    let body: String = (0..800).map(|i| format!("line {i}\n")).collect();
    let (input, lines) = tsumugi_model::conversation::given(
        "Write",
        &serde_json::json!({"file_path":"/r/a.rs", "content": body}),
    );
    let mut message = called("Write", &input, Some("ok"), false);
    message.tool.as_mut().unwrap().lines = lines;
    let parts = read(&[message], false);
    let (_, items) = work(&parts[0]);
    let call = line(&items[0]);
    assert_eq!((call.added, call.removed), (800, 0));
    let Given::Diff { lines } = &call.given else {
        panic!("not a diff: {:?}", call.given)
    };
    assert_eq!(lines[0].text, "line 0");
    assert!(lines.len() < 800);
    let last = lines.last().unwrap();
    assert_eq!((last.kind, last.text.as_str()), (DiffKind::Gap, CUT));
}

#[test]
fn assistant_pictures_follow_the_said_message() {
    let mut parts = read(
        &[
            said(Role::User, "show"),
            said(Role::Assistant, "![plot](plot.png)"),
        ],
        false,
    );
    with_pictures(
        &mut parts,
        &[tsumugi_protocol::MessagePictures {
            stamps: [("/plot.png".into(), 7)].into(),
            message: 1,
            paths: vec!["/plot.png".into()],
        }],
    );
    assert!(matches!(
        &parts[1],
        ConversationPart::Said { user: false, text, pictures, picture_stamps, .. }
            if text == "![plot](plot.png)" && pictures == &["/plot.png"] && picture_stamps["/plot.png"] == 7
    ));
}

#[test]
fn a_run_of_work_tells_the_pictures_its_calls_looked_at() {
    let look = |path: &str| {
        let input = serde_json::json!({"file_path": path}).to_string();
        called("Read", &input, Some(""), false)
    };
    let mut parts = read(
        &[
            said(Role::User, "look"),
            thought("hm"),
            look("/a.png"),
            look("/b.png"),
        ],
        false,
    );
    let told = [(0, "/mine.png"), (2, "/a.png"), (3, "/b.png")].map(|(message, path)| {
        tsumugi_protocol::MessagePictures {
            stamps: [(path.into(), 9)].into(),
            message,
            paths: vec![path.into()],
        }
    });
    with_pictures(&mut parts, &told);
    assert!(
        matches!(&parts[0], ConversationPart::Said { pictures, .. } if pictures == &["/mine.png"])
    );
    assert!(matches!(
        &parts[1],
        ConversationPart::Work { pictures, picture_stamps, .. } if picture_stamps.len() == 2 && pictures == &["/a.png", "/b.png"]
    ));
}

#[test]
fn incoming_cards_split_work_and_share_expansion() {
    use tsumugi_model::conversation::incoming::{parse, schedule, slack};
    let parts = read(
        &[
            thought("a"),
            parse(&schedule("daily"), None).unwrap(),
            thought("b"),
            parse(&slack("U", "hello"), None).unwrap(),
        ],
        false,
    );
    assert!(matches!(
        parts.as_slice(),
        [
            ConversationPart::Work { .. },
            ConversationPart::Incoming { open: false, .. },
            ConversationPart::Work { .. },
            ConversationPart::Incoming { open: true, .. }
        ]
    ));
}

#[test]
fn compaction_on_the_phone_starts_closed_and_has_no_preview_limit() {
    use tsumugi_model::conversation::incoming;
    let mut msg = incoming::parse(&incoming::schedule(&"line\n".repeat(20)), Some(7)).unwrap();
    msg.incoming.as_mut().unwrap().compaction = true;
    assert!(matches!(
        read(&[msg], false).as_slice(),
        [ConversationPart::Incoming {
            kind: IncomingKind::Compaction,
            open: false,
            preview: None,
            at_ms: Some(7),
            ..
        }]
    ));
}
