use super::*;
use serde_json::json;

const RATE_LIMIT: &str = include_str!("../../tests/screens/codex-rate-limit.txt");

fn screen(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

#[test]
fn a_codex_rate_limit_choice_yields_the_title_question_and_all_three_options() {
    let read = find(Agent::Codex, &[], &screen(RATE_LIMIT)).unwrap();
    assert_eq!(read.active.source, Source::CodexRateLimit);
    let question = &read.active.questions[0];
    assert_eq!(question.header, "Approaching rate limits");
    assert_eq!(
        question.text,
        "Switch to gpt-6-luna for lower credit usage?"
    );
    assert!(!question.allows_own);
    assert!(!question.multiple);
    assert_eq!(
        question.options,
        [
            option(
                "Switch to gpt-6-luna",
                "Fast and affordable model for easier tasks."
            ),
            option("Keep current model", ""),
            option(
                "Keep current model (never show again)",
                "Hide future rate limit reminders about switching models",
            ),
        ]
    );
    let moved = RATE_LIMIT.replace("› 1.", "  1.").replace("  3.", "› 3.");
    assert_eq!(
        find(Agent::Codex, &[], &screen(&moved)).unwrap().active,
        read.active
    );
    let wrapped = RATE_LIMIT
        .replace(
            "for easier tasks.",
            "for easier\n                                  tasks.",
        )
        .replace(
            "reminders about switching models",
            "reminders\n                                           about switching models",
        );
    assert_eq!(
        find(Agent::Codex, &[], &screen(&wrapped)).unwrap().active,
        read.active
    );
}

#[test]
fn a_list_in_the_transcript_an_unrelated_picker_and_a_partial_dialog_yield_no_question() {
    for text in [
        "The following are examples:\n1. First\n2. Second\n3. Third\n\n› ",
        "Select Model and Effort\n› 1. Fast\n  2. Slow\n\nenter select · esc back",
        "Approaching rate limits\n› 1. Switch to gpt-6-luna\n  2. Keep current model",
        "Approaching rate limits\nSwitch to gpt-6-luna for lower credit usage?\n\n  1. Switch to gpt-6-luna\n  2. Keep current model\n  3. Keep current model (never show again)\n\nenter select · esc back",
        &format!("{RATE_LIMIT}\n› Normal composer"),
        &RATE_LIMIT.replace("  2.", "  4."),
        &RATE_LIMIT.replace(
            "enter select · esc back",
            "enter select · esc back\nSome other content",
        ),
    ] {
        assert!(find(Agent::Codex, &[], &screen(text)).is_none(), "{text}");
    }
    assert!(find(Agent::Pi, &[], &screen(RATE_LIMIT)).is_none());
}

fn tool_screen() -> Vec<String> {
    screen(
        "  Question 1/1 (1 unanswered)\n  Which way?\n\n    1. Fast  Quickly\n  › 2. Slow  Carefully\n    3. None of the above  Optionally, add details in notes (tab)\n\n  tab to add notes | enter to submit answer | esc to interrupt",
    )
}

fn codex_call() -> Message {
    tsumugi_agents::links::call_message(
        "call_1",
        "request_user_input",
        &json!({"questions": [{"id":"way","header":"Route","question":"Which way?",
            "options":[{"label":"Fast","description":"Quickly"}, {"label":"Slow","description":"Carefully"}]}]}),
        None,
    )
}

#[test]
fn a_codex_tool_question_matches_the_visible_question_and_choices_to_its_pending_call() {
    let mut call = codex_call();
    let lines = tool_screen();
    assert!(find(Agent::Codex, &[], &lines).is_none());
    let read = find(Agent::Codex, std::slice::from_ref(&call), &lines).unwrap();
    assert_eq!(read.active.source, Source::CodexCall("call_1".into()));
    assert_eq!(read.selected, Some(2));
    assert_eq!(read.active.questions[0].header, "Route");
    assert!(read.active.questions[0].allows_own);
    assert_eq!(
        read.active.questions[0].options[0],
        option("Fast", "Quickly")
    );

    let mut changed = lines.clone();
    changed[4] = "  › 2. Different  Carefully".into();
    assert!(find(Agent::Codex, std::slice::from_ref(&call), &changed).is_none());

    call.tool.as_mut().unwrap().output = Some("answered".into());
    assert!(find(Agent::Codex, &[call], &lines).is_none());
}

#[test]
fn codex_rate_limit_accepts_by_number_and_tool_questions_move_and_submit() {
    let choose = |number, options| QuestionReply {
        multiple: false,
        options,
        picked: vec![number],
        own: None,
    };
    let rate = find(Agent::Codex, &[], &screen(RATE_LIMIT)).unwrap();
    let tool = find(Agent::Codex, &[codex_call()], &tool_screen()).unwrap();
    assert_eq!(typing(&rate, &[choose(3, 3)]).unwrap(), [key("3")]);
    assert_eq!(
        typing(&tool, &[choose(1, 2)]).unwrap(),
        [key("ArrowUp"), key("Enter")]
    );
    assert!(typing(&rate, &[choose(4, 3)]).is_err());
    assert!(
        typing(
            &rate,
            &[QuestionReply {
                own: Some("other".into()),
                picked: vec![],
                ..choose(3, 3)
            }]
        )
        .is_err()
    );
}

#[test]
fn a_codex_tool_question_takes_words_of_its_own_in_the_extra_row_after_the_listed_options() {
    let tool = find(Agent::Codex, &[codex_call()], &tool_screen()).unwrap();
    let own = |text: &str| QuestionReply {
        multiple: false,
        options: 2,
        picked: vec![],
        own: Some(text.into()),
    };
    // The dialog selects the second row; the extra row is the third.
    assert_eq!(
        typing(&tool, &[own("something else")]).unwrap(),
        [
            key("ArrowDown"),
            key("Enter"),
            Typing::Pause { ms: 400 },
            Typing::Paste {
                text: "something else".into()
            },
            key("Enter"),
        ]
    );
    assert!(typing(&tool, &[own("  ")]).is_err());
    let both = QuestionReply {
        picked: vec![1],
        ..own("x")
    };
    assert!(typing(&tool, &[both]).is_err());
}

#[test]
fn each_page_of_a_codex_tool_question_must_match_the_same_call_and_remaining_count() {
    let mut call = codex_call();
    let tool = call.tool.as_mut().unwrap();
    let mut input: serde_json::Value = serde_json::from_str(&tool.input).unwrap();
    input["questions"].as_array_mut().unwrap().push(json!({
        "id": "time", "header": "Time", "question": "When?",
        "options": [{"label": "Now", "description": "Immediately"},
            {"label": "Later", "description": "Afterwards"}]
    }));
    tool.input = input.to_string();
    let mut first = tool_screen();
    first[0] = "  Question 1/2 (2 unanswered)".into();
    first[7] = "  tab to add notes | enter to submit answer | ←/→ to navigate questions | esc to interrupt".into();
    let live = find(Agent::Codex, &[call], &first).unwrap();
    assert_eq!(live.active.questions.len(), 2);

    let last = "  Question 2/2 (1 unanswered)\n  When?\n\n  › 1. Now  Immediately\n    2. Later  Afterwards\n    3. None of the above  Optionally, add details in notes (tab)\n\n  tab to add notes | enter to submit all | ←/→ to navigate questions | esc to interrupt";
    assert_eq!(
        codex::page(&live.active.questions, 1, &screen(last)),
        Some(1)
    );
    assert!(codex::page(&live.active.questions, 1, &first).is_none());
    assert!(
        codex::page(
            &live.active.questions,
            1,
            &screen(&last.replace("1 unanswered", "2 unanswered"))
        )
        .is_none()
    );
    assert!(
        codex::page(
            &live.active.questions,
            1,
            &screen(&last.replace("When?", "Something else?"))
        )
        .is_none()
    );
}

#[test]
fn claude_confirms_the_structured_question_in_the_open_dialog() {
    let call = tsumugi_agents::links::call_message(
        "toolu_question",
        "AskUserQuestion",
        &json!({"questions":[{"header":"Way","question":"Which way?","multiSelect":false,
            "options":[{"label":"Fast","description":"Quickly"},{"label":"Slow","description":"Carefully"}]}]}),
        None,
    );
    let beside = tsumugi_agents::links::call_message(
        "toolu_beside",
        "mcp__tsumugi__await_reply",
        &json!({}),
        None,
    );
    // A call made beside the question in the same turn hides it no longer.
    assert!(find(Agent::Claude, &[call.clone(), beside], &[]).is_some());
    let live = find(Agent::Claude, &[call], &[]).unwrap();
    let separator = "─".repeat(45);
    let actual = format!(
        "{separator}\n  Which way?\n\n❯ 1. Fast\n  2. Slow\n  3. Type something\n\n  Enter to select · Esc to cancel"
    );
    assert!(claude_visible(&live, &screen(&actual)));

    let old_dialog = format!(
        "{actual}\n\n{separator}\n  Select a model\n\n❯ 1. Opus\n  2. Sonnet\n\n  Enter to set as default · Esc to cancel"
    );
    assert!(!claude_visible(&live, &screen(&old_dialog)));
    assert!(!claude_visible(
        &live,
        &screen(&actual.replace("Slow", "Sometimes"))
    ));
}

#[test]
fn claude_confirms_a_question_wrapped_inside_a_word() {
    let call = tsumugi_agents::links::call_message(
        "toolu_question",
        "AskUserQuestion",
        &json!({"questions":[{"header":"マージ","question":"検証が終わりました。main を取り込んでマージしますか？","multiSelect":false,
            "options":[{"label":"マージする","description":"main にマージする"},{"label":"まだしない","description":"残す"}]}]}),
        None,
    );
    let live = find(Agent::Claude, &[call], &[]).unwrap();
    let separator = "─".repeat(45);
    let wrapped = format!(
        "{separator}\n  検証が終わりました。main を取り込\n  んでマージしますか？\n\n❯ 1. マージする\n     main にマージする\n  2. まだしない\n     残す\n  3. Type something\n\n  Enter to select · Esc to cancel"
    );
    assert!(claude_visible(&live, &screen(&wrapped)));
    assert!(!claude_visible(
        &live,
        &screen(&wrapped.replace("まだしない", "あとで"))
    ));
}

#[test]
fn claude_confirms_a_question_drawn_behind_a_quote_bar() {
    // Claude Code 2.1.341 draws the question behind `│`, wrapped inside a word.
    let call = tsumugi_agents::links::call_message(
        "toolu_question",
        "AskUserQuestion",
        &json!({"questions":[{"header":"確認","question":"スマホから質問に答えられるかの確認です。長い日本語の質問は画面の端で単語の途中から折り返されますが、修正後はそれでも照合が通るはずです。この質問はわざと長くして、何行かに折り返されるようにしています。","multiSelect":false,
            "options":[{"label":"はい","description":"答えられた"},{"label":"いいえ","description":"拒否された"}]}]}),
        None,
    );
    let live = find(Agent::Claude, &[call], &[]).unwrap();
    let actual = "────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────\n  Ask · 確認\n\n  │ スマホから質問に答えられるかの確認です。長い日本語の質問は画面の端で単語の途中から折り返されますが、修正後はそれで\n  │ も照合が通るはずです。この質問はわざと長くして、何行かに折り返されるようにしています。\n  ❯ 1. はい\n       答えられた\n    2. いいえ\n       拒否された\n    3. Type something else\n\n  ↑/↓ to navigate · enter to select · esc to cancel\n──────────────────────────────────────────────────────────────────────────────────────────────────────────────── qtest ─";
    assert!(claude_visible(&live, &screen(actual)));
    assert!(!claude_visible(
        &live,
        &screen(&actual.replace("いいえ", "あとで"))
    ));
}

fn an_approval() -> tsumugi_protocol::ChoiceQuestion {
    ChoiceQuestion {
        header: "Google Workspace (google_drive)".into(),
        text: "Allow claude-code to use trash_file?".into(),
        options: vec![option("Allow once", ""), option("Don't allow", "")],
        multiple: false,
        allows_own: false,
    }
}

fn reply(options: u8, picked: &[u8]) -> QuestionReply {
    QuestionReply {
        multiple: false,
        options,
        picked: picked.to_vec(),
        own: None,
    }
}

#[tokio::test]
async fn a_session_of_any_agent_that_takes_connectors_asks_what_its_proxy_waits_on() {
    for agent in [
        Agent::Claude,
        Agent::Codex,
        Agent::OpenCode,
        Agent::Antigravity,
    ] {
        assert!(reads(agent), "{agent:?}");
        let id = format!("question-approval-{agent:?}");
        let session = tsumugi_model::testing::session(&id)
            .agent(agent)
            .state(State::Waiting(Wait::Input))
            .build();
        let (guard, _answer) = crate::approvals::hold(&id, an_approval(), || {});
        let active = read(&session).await.expect("the proxy's question");
        assert!(matches!(active.source, Source::ConnectorProxy(_)));
        assert_eq!(active.questions, [an_approval()]);
        // Only while the session stands as waiting for an answer.
        let working = tsumugi_model::testing::session(&id)
            .agent(agent)
            .state(State::Working)
            .build();
        assert!(read(&working).await.is_none());
        drop(guard);
        assert!(read(&session).await.is_none());
    }
    for agent in [Agent::Pi, Agent::Cursor, Agent::Generic] {
        assert!(!reads(agent), "{agent:?}");
    }
}

#[tokio::test]
async fn the_answer_to_a_proxy_s_question_is_one_of_its_options_and_reaches_the_proxy_not_the_terminal()
 {
    let id = "question-approval-route";
    let session = tsumugi_model::testing::session(id)
        .agent(Agent::Antigravity)
        .state(State::Waiting(Wait::Input))
        .build();
    let (_guard, mut answered) = crate::approvals::hold(id, an_approval(), || {});
    // No terminal host runs here: the question is read from the proxy's own
    // request, and a session the listing does not show yet is still answered.
    let live = confirm(session, 0)
        .await
        .expect("the question is confirmed");
    let (question, number) = live.approval_pick(&[reply(2, &[2])]).unwrap();
    assert_eq!(number, 2);
    crate::approvals::answer(id, &question, number).unwrap();
    assert_eq!(answered.try_recv().unwrap(), 2);
}

#[test]
fn an_answer_that_does_not_match_the_options_a_proxy_asked_is_refused() {
    let live = Live {
        active: Active {
            source: Source::ConnectorProxy("connector-1".into()),
            questions: vec![an_approval()],
        },
        selected: None,
    };
    assert!(live.approval_pick(&[reply(2, &[1])]).is_ok());
    for refused in [
        vec![],
        vec![reply(2, &[])],
        vec![reply(2, &[3])],
        vec![reply(2, &[0])],
        vec![reply(2, &[1, 2])],
        vec![reply(3, &[1])],
        vec![reply(2, &[1]), reply(2, &[1])],
        vec![QuestionReply {
            multiple: false,
            options: 2,
            picked: Vec::new(),
            own: Some("never".into()),
        }],
    ] {
        assert!(live.approval_pick(&refused).is_err(), "{refused:?}");
    }
    // A dialog's question is not answered as a proxy's.
    let dialog = Live {
        active: Active {
            source: Source::ClaudeCall("call".into()),
            questions: vec![an_approval()],
        },
        selected: None,
    };
    assert!(dialog.approval_pick(&[reply(2, &[1])]).is_err());
}
