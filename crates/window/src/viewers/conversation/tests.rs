use super::*;

#[test]
fn a_turn_error_folds_escaped_text_and_copies_the_original() {
    let mut m = said(Role::Assistant, "bad\n<tag>", false);
    m.turn_error = true;
    let html = drawn(&[m]);
    assert!(html.contains("<summary>Turn error: bad…</summary>"));
    assert!(html.contains("data-conversation-copy=\"bad\n&lt;tag&gt;\""));
    assert!(!html.contains("<tag>"));
}

/// The conversation of a session whose turn ended.
fn drawn(messages: &[Message]) -> String {
    conversation_fragment(
        messages,
        false,
        &KnownCodes::default(),
        &[],
        &Default::default(),
    )
}

fn said(role: Role, text: &str, thinking: bool) -> Message {
    Message {
        role,
        text: text.into(),
        at_ms: None,
        thinking,
        incoming: None,
        turn_error: false,
        narration: false,
        tool: None,
    }
}

fn progress(text: &str) -> Message {
    Message {
        narration: true,
        ..said(Role::Assistant, text, true)
    }
}

fn called(name: &str, input: &str, output: Option<&str>, failed: bool) -> Message {
    Message {
        tool: Some(Tool {
            id: name.into(),
            name: name.into(),
            summary: tools_summary(input),
            input: input.into(),
            output: output.map(Into::into),
            failed,
            lines: None,
        }),
        ..said(Role::Assistant, "", false)
    }
}

/// The summary the agents' readers give, near enough: the first line of
/// the input's first string.
fn tools_summary(input: &str) -> String {
    serde_json::from_str::<serde_json::Value>(input)
        .ok()
        .and_then(|v| {
            v.as_object()?
                .values()
                .find_map(|v| v.as_str().map(String::from))
        })
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_default()
}

#[test]
fn every_reply_addressed_to_the_user_stays_visible_and_the_user_s_words_are_bubbles() {
    let html = drawn(&[
        said(Role::User, "Fix it", false),
        said(Role::Assistant, "Checking", false),
        said(Role::Assistant, "Done **now**", false),
        said(Role::User, "Next", false),
        said(Role::Assistant, "Still working", false),
    ]);
    assert!(!html.contains("<details"));
    assert!(html.find("Checking").unwrap() < html.find("Done <strong>now</strong>").unwrap());
    assert!(html.contains("Still working"));
    assert!(html.find("Fix it").unwrap() < html.find("Next").unwrap());
    assert_eq!(html.matches("conversation-bubble").count(), 2);
}

#[test]
fn a_message_tells_when_it_was_said_for_the_page_to_put_in_the_reader_s_time() {
    let html = drawn(&[Message {
        at_ms: Some(1_700_000_000_000),
        ..said(Role::User, "Fix it", false)
    }]);
    assert!(html.contains("<time data-at=\"1700000000000\"></time>"));
}

#[test]
fn a_lone_call_is_one_line_saying_what_it_did_to_what() {
    let html = drawn(&[
        said(Role::User, "Look", false),
        called(
            "Read",
            "{\"file_path\":\"/r/a/src/main.rs\"}",
            Some("fn main"),
            false,
        ),
        said(Role::Assistant, "Seen", false),
    ]);
    assert!(!html.contains("conversation-run"));
    assert!(html.contains("<span class=\"conversation-tool-verb\">Read</span>"));
    assert!(html.contains("<span class=\"conversation-tool-target\">main.rs</span>"));
    assert!(html.contains("title=\"/r/a/src/main.rs\""));
}

#[test]
fn the_work_between_replies_folds_into_one_line_telling_what_it_did() {
    let html = drawn(&[
        said(Role::User, "Fix it", false),
        said(Role::Assistant, "Let me think", true),
        called("Read", "{\"file_path\":\"/a.rs\"}", Some("x"), false),
        called("Read", "{\"file_path\":\"/b.rs\"}", Some("x"), false),
        called("Bash", "{\"command\":\"cargo test\"}", Some("ok"), false),
        said(Role::Assistant, "Fixed", false),
    ]);
    assert_eq!(html.matches("class=\"conversation-run ").count(), 1);
    assert!(html.contains("Thought, read 2 files and ran 1 command"));
    assert!(html.contains("data-progress=\"run-1\""));
    assert!(html.contains("data-progress=\"thought-1\""));
    assert!(html.contains("data-progress=\"tool-4\""));
    assert!(!html.contains(" open"));
    assert!(html.rfind("</details>").unwrap() < html.find("Fixed").unwrap());
}

#[test]
fn the_latest_run_says_what_it_is_doing_while_a_call_runs_and_an_old_one_does_not() {
    let running = [
        said(Role::User, "Test it", false),
        called("Read", "{\"file_path\":\"/a.rs\"}", Some("x"), false),
        called("Bash", "{\"command\":\"cargo test\"}", None, false),
    ];
    let html = conversation_fragment(
        &running,
        true,
        &KnownCodes::default(),
        &[],
        &Default::default(),
    );
    assert!(html.contains("conversation-run running"));
    assert!(
        !drawn(&running).contains("running"),
        "a turn ended runs nothing"
    );
    assert!(html.contains("Running cargo test"));
    let mut settled = running.to_vec();
    settled.push(said(Role::Assistant, "Interrupted", false));
    let html = drawn(&settled);
    assert!(!html.contains("running"));
    assert!(html.contains("Read 1 file and ran 1 command"));
}

#[test]
fn a_failed_call_is_marked_and_counted_on_its_run() {
    let html = drawn(&[
        called("Bash", "{\"command\":\"false\"}", Some("exit 1"), true),
        called("Grep", "{\"pattern\":\"x\"}", Some(""), false),
        said(Role::Assistant, "Hm", false),
    ]);
    assert!(html.contains("conversation-run failed"));
    assert!(html.contains("1 failed"));
    assert!(html.contains("conversation-tool failed"));
    assert!(html.contains("Tried to run"));
    assert!(html.contains("<b>Error</b>"));
}

#[test]
fn an_edit_opens_to_its_diff_and_counts_its_lines() {
    let input = serde_json::json!({
        "file_path": "/r/a/lib.rs",
        "old_string": "fn a() {\n    1\n}",
        "new_string": "fn a() {\n    2\n    3\n}",
    })
    .to_string();
    let html = drawn(&[called("Edit", &input, Some("ok"), false)]);
    assert!(html.contains("<span class=\"added\">+2</span><span class=\"removed\">−1</span>"));
    assert!(
        html.contains(
            "<div class=\"removed\"><span class=\"mark\">−</span><pre><code class=\"language-rust\">    1</code></pre></div>"
        )
    );
    assert!(
        html.contains("<div class=\"added\"><span class=\"mark\">+</span><pre><code class=\"language-rust\">    3</code></pre></div>")
    );
    assert!(
        html.contains(
            "<div class=\"same\"><span class=\"mark\"> </span><pre><code class=\"language-rust\">fn a() {</code></pre></div>"
        )
    );
    assert!(html.contains(">lib.rs<"));
}

#[test]
fn a_codex_patch_is_read_as_a_diff_of_the_file_it_names() {
    let patch = "*** Begin Patch\n*** Update File: src/x.rs\n@@\n-old\n+new\n*** End Patch";
    let html = drawn(&[called("apply_patch", patch, Some("Done"), false)]);
    assert!(html.contains(">x.rs<"));
    assert!(html.contains("<span class=\"added\">+1</span><span class=\"removed\">−1</span>"));
    assert!(
        html.contains("<div class=\"gap\"><span class=\"mark\"></span><span>src/x.rs</span></div>")
    );
}

#[test]
fn each_file_a_patch_names_colours_its_lines_in_its_own_language() {
    let patch = "*** Begin Patch\n*** Update File: src/x.rs\n@@\n-old\n*** Add File: web/y.ts\n+new\n*** Add File: notes\n+plain\n*** End Patch";
    let html = drawn(&[called("apply_patch", patch, Some("Done"), false)]);
    assert!(html.contains("<pre><code class=\"language-rust\">old</code></pre>"));
    assert!(html.contains("<pre><code class=\"language-typescript\">new</code></pre>"));
    // A file of no language known is left plain, not guessed at line by line.
    assert!(html.contains("<span class=\"mark\">+</span><span>plain</span>"));
}

#[test]
fn a_call_s_line_is_coloured_by_the_kind_of_work_it_did() {
    let html = drawn(&[called("Bash", "{\"command\":\"ls\"}", Some("a"), false)]);
    assert!(html.contains("class=\"conversation-tool done command\""));
    let html = drawn(&[called(
        "Read",
        "{\"file_path\":\"/a.rs\"}",
        Some("a"),
        false,
    )]);
    assert!(html.contains("class=\"conversation-tool done read\""));
}

#[test]
fn cursor_s_replacements_and_patches_are_edits_read_as_diffs() {
    let input = serde_json::json!({
        "path": "/r/a/lib.rs", "old_string": "1", "new_string": "2",
    })
    .to_string();
    let html = drawn(&[called("StrReplace", &input, Some(""), false)]);
    assert!(html.contains("Edited"));
    assert!(html.contains(">lib.rs<"));
    assert!(html.contains("<span class=\"added\">+1</span><span class=\"removed\">−1</span>"));
    let patch = "*** Begin Patch\n*** Update File: src/x.rs\n@@\n-old\n+new\n*** End Patch";
    let html = drawn(&[called("ApplyPatch", patch, Some(""), false)]);
    assert!(html.contains(">x.rs<"));
    assert!(html.contains("<span class=\"added\">+1</span><span class=\"removed\">−1</span>"));
}

#[test]
fn a_command_opens_to_the_whole_command_and_what_it_printed() {
    let html = drawn(&[called(
        "Bash",
        "{\"command\":\"cargo test \\\\\\n  -p core\"}",
        Some("ok"),
        false,
    )]);
    assert!(html.contains(
        "<pre class=\"conversation-command\"><code class=\"language-bash\">cargo test \\\n  -p core</code></pre>"
    ));
    assert!(html.contains("<b>Output</b><pre>ok</pre>"));
}

#[test]
fn a_plan_written_is_a_checklist_between_the_runs() {
    let input = serde_json::json!({"todos": [
        {"content": "Read", "status": "completed"},
        {"content": "Fix", "status": "in_progress"},
        {"content": "Test <it>", "status": "pending"},
    ]})
    .to_string();
    let html = drawn(&[
        called("Read", "{\"file_path\":\"/a\"}", Some(""), false),
        called("TodoWrite", &input, Some("ok"), false),
        called("Read", "{\"file_path\":\"/b\"}", Some(""), false),
    ]);
    assert!(html.contains("conversation-plan"));
    assert!(html.contains("1 of 3"));
    assert!(html.contains("<li class=\"done\">"));
    assert!(html.contains("<li class=\"doing\">"));
    assert!(html.contains("Test &lt;it&gt;"));
    assert!(html.find("title=\"/a\"").unwrap() < html.find("conversation-plan").unwrap());
    assert!(html.find("conversation-plan").unwrap() < html.find("title=\"/b\"").unwrap());
}

#[test]
fn what_a_call_was_given_and_returned_is_escaped_and_starts_folded() {
    let html = drawn(&[
        said(Role::Assistant, "Running", false),
        called(
            "Bash",
            "{\"command\":\"echo <b>\"}",
            Some("<script>x</script>"),
            true,
        ),
        called("mcp__github__get_issue", "{\"number\":\"1\"}", None, false),
    ]);
    assert!(html.contains("echo &lt;b&gt;"));
    assert!(html.contains("&lt;script&gt;x&lt;/script&gt;"));
    assert!(!html.contains("<script>"));
    assert!(!html.contains(" open"));
    assert!(html.contains("github · get_issue"));
    assert_eq!(html.matches("conversation-message").count(), 1);
}

#[test]
fn copy_preserves_markdown_and_cannot_escape_the_attribute() {
    let html = drawn(&[said(Role::User, "\" onmouseover=\"alert(1)\n`code`", false)]);
    assert!(html.contains("data-conversation-copy=\"&quot; onmouseover=&quot;alert(1)\n`code`\""));
    assert!(!html.contains(" onmouseover=\"alert"));
    assert!(drawn(&[]).contains("No conversation yet"));
}

#[test]
fn a_line_that_says_all_its_call_was_given_opens_to_what_it_returned_alone() {
    let html = drawn(&[
        called("Bash", "{\"command\":\"cargo test\"}", Some("ok"), false),
        called("Read", "{\"file_path\":\"/a.rs\"}", Some("fn a"), false),
        said(Role::Assistant, "Done", false),
    ]);
    assert!(!html.contains("conversation-command"));
    assert!(!html.contains("<b>Input</b>"));
    assert!(html.contains("<b>Output</b><pre>fn a</pre>"));
}

#[test]
fn a_run_totals_the_lines_its_edits_changed_and_marks_a_failure() {
    let edit = |old: &str, new: &str| {
        serde_json::json!({"file_path": "/a.rs", "old_string": old, "new_string": new}).to_string()
    };
    let html = drawn(&[
        called("Edit", &edit("a", "b\nc"), Some("ok"), false),
        called("Edit", &edit("d", "e"), Some("ok"), false),
        called("Bash", "{\"command\":\"false\"}", Some("1"), true),
        said(Role::Assistant, "Hm", false),
    ]);
    let heading = &html[..html.find("conversation-run-lines").unwrap()];
    assert!(heading.contains("<span class=\"added\">+3</span><span class=\"removed\">−2</span>"));
    assert!(heading.contains(&icon(Icon::AlertTriangle)));
}

fn at(ms: u64, m: Message) -> Message {
    Message {
        at_ms: Some(ms),
        ..m
    }
}

#[test]
fn a_turn_that_ended_tells_how_long_it_worked() {
    let turns = [
        at(1_000, said(Role::User, "Fix it", false)),
        at(
            5_000,
            called("Read", "{\"file_path\":\"/a\"}", Some(""), false),
        ),
        at(134_000, said(Role::Assistant, "Fixed", false)),
        at(200_000, said(Role::User, "Again", false)),
        at(209_000, said(Role::Assistant, "Done", false)),
    ];
    let html = drawn(&turns);
    assert!(html.contains("Worked for 2m 13s"));
    assert!(html.contains("Worked for 9s"));
    assert!(html.find("Worked for 2m 13s").unwrap() < html.find("Again").unwrap());
    let html = conversation_fragment(
        &turns,
        true,
        &KnownCodes::default(),
        &[],
        &Default::default(),
    );
    assert!(html.contains("Worked for 2m 13s"));
    assert!(
        !html.contains("Worked for 9s"),
        "the turn under way has no time yet"
    );
    let unrecorded = [
        said(Role::User, "Fix it", false),
        said(Role::Assistant, "Fixed", false),
    ];
    assert!(!drawn(&unrecorded).contains("Worked for"));
}

fn asked(output: Option<&str>, failed: bool) -> Message {
    let input = serde_json::json!({"questions": [{
        "header": "Approach",
        "question": "Which way?",
        "multiSelect": false,
        "options": [
            {"label": "Fast <one>", "description": "Quick but rough"},
            {"label": "Careful", "description": "Slow and sure"},
        ],
    }]})
    .to_string();
    called("AskUserQuestion", &input, output, failed)
}

#[test]
fn a_question_is_a_card_of_numbered_options_that_waits_for_a_number() {
    let html = conversation_fragment(
        &[said(Role::User, "Go", false), asked(None, false)],
        true,
        &KnownCodes::default(),
        &[],
        &Default::default(),
    );
    assert!(html.contains("conversation-question waiting"));
    assert!(html.contains("Which way?"));
    assert!(html.contains("<span class=\"conversation-option-number\">2</span>"));
    assert!(html.contains("Fast &lt;one&gt;"));
    assert!(html.contains("Slow and sure"));
    assert!(html.contains("Press 1–2 to answer"));
    assert!(!html.contains("conversation-tool"));
}

#[test]
fn an_answered_question_keeps_the_answer_and_one_never_answered_says_so() {
    let answered = drawn(&[asked(
        Some("User has answered your questions: \"Which way?\"=\"Careful\". You can now continue."),
        false,
    )]);
    assert!(answered.contains("conversation-question answered"));
    assert!(
        answered
            .contains("<li class=\"picked\"><span class=\"conversation-option-number\">2</span>")
    );
    assert!(!answered.contains("Press 1"));
    let own = drawn(&[asked(Some("\"Which way?\"=\"Neither\""), false)]);
    assert!(own.contains("<p class=\"conversation-question-own\">Neither</p>"));
    assert!(!own.contains("<li class=\"picked\""));
    assert!(!answered.contains("conversation-question-own"));
    let dismissed = drawn(&[asked(Some("rejected"), true)]);
    assert!(dismissed.contains("conversation-question dismissed"));
    assert!(drawn(&[asked(None, false)]).contains("Not answered"));
}

#[test]
fn words_written_beside_the_options_picked_are_drawn_under_them() {
    let html = drawn(&[called(
        "AskUserQuestion",
        r#"{"questions":[{"question":"Which?","multiSelect":true,
        "options":[{"label":"A"},{"label":"B"},{"label":"C"}]}]}"#,
        Some("Your questions have been answered: \"Which?\"=\"A, C, not <now>, but\nlater\"."),
        false,
    )]);
    assert_eq!(html.matches("<li class=\"picked\"").count(), 2);
    assert!(
        html.contains("<p class=\"conversation-question-own\">not &lt;now&gt;, but\nlater</p>")
    );
}

#[test]
fn a_question_codex_and_antigravity_ask_is_the_same_card_with_the_option_picked() {
    let codex = called(
        "request_user_input",
        r#"{"questions":[{"id":"way","question":"Which way?",
        "options":[{"label":"Fast","description":"quick"},{"label":"Slow","description":""}]}]}"#,
        Some(r#"{"answers":{"way":{"answers":["Slow"]}}}"#),
        false,
    );
    let html = drawn(&[codex]);
    assert!(html.contains("conversation-question answered"));
    assert!(
        html.contains("<li class=\"picked\"><span class=\"conversation-option-number\">2</span>")
    );

    let agy = |output: Option<&str>| {
        called(
            "ask_question",
            r#"{"questions":[{"is_multi_select":true,"question":"Which?","options":["A","B"]}]}"#,
            output,
            false,
        )
    };
    let html = conversation_fragment(
        &[agy(None)],
        true,
        &KnownCodes::default(),
        &[],
        &Default::default(),
    );
    assert!(html.contains("conversation-question waiting"));
    let html = drawn(&[agy(Some("Duration: 3s\nA1: A, B"))]);
    assert_eq!(html.matches("<li class=\"picked\"").count(), 2);
    assert!(drawn(&[agy(Some("nothing useful"))]).contains("conversation-question dismissed"));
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
    let html = drawn(&[message]);
    assert!(html.contains("<span class=\"added\">+800</span>"), "{html}");
    assert!(
        html.contains("<div class=\"gap\"><span class=\"mark\"></span><span>… cut</span></div>"),
        "{html}"
    );
    assert!(html.contains("line 0"));
    assert!(!html.contains("line 700"));
}

#[test]
fn a_summary_of_progress_shows_dimmed_and_unfolded_between_the_runs_it_divides() {
    let html = drawn(&[
        said(Role::User, "Fix it", false),
        said(Role::Assistant, "plain thought", true),
        called("Read", r#"{"file_path":"/r/a.rs"}"#, Some("x"), false),
        progress("Reading the **module** first"),
        called("Bash", r#"{"command":"ls"}"#, Some("a"), false),
        called("Grep", r#"{"pattern":"x"}"#, Some("b"), false),
    ]);
    let note = html
        .find("conversation-progress")
        .expect("the note is drawn");
    assert!(html[note..].contains("Progress (summary)"));
    assert!(html.contains("Reading the <strong>module</strong> first"));
    // Not inside a folded run, nor the folded thinking.
    let before = &html[..note];
    assert!(before.matches("<details").count() == before.matches("</details>").count());
    // The thinking proper stays folded.
    assert!(html.contains("conversation-thought"));
    assert_eq!(html.matches("conversation-progress\"").count(), 1);
    assert!(html.find("Fix it").unwrap() < note);
}

#[test]
fn conversation_thumbnails_replace_broken_local_images() {
    let messages = [
        said(
            Role::Assistant,
            "![chart](/a.png) [chart](file:///a.png) ![missing](missing.png) ![file](file:///lost.png)",
            false,
        ),
        said(Role::User, "Here", false),
    ];
    let pictures = [
        tsumugi_protocol::MessagePictures {
            stamps: Default::default(),
            message: 0,
            paths: vec!["/a.png".into(), "/lost.png".into()],
        },
        tsumugi_protocol::MessagePictures {
            stamps: Default::default(),
            message: 1,
            paths: vec!["/b&c.png".into()],
        },
    ];
    let thumbs = std::collections::HashMap::from([
        ("/a.png".into(), Some("data:image/png;base64,AA".into())),
        ("/lost.png".into(), None),
        ("/b&c.png".into(), Some("data:image/png;base64,BB".into())),
    ]);
    let html = conversation_fragment(&messages, false, &KnownCodes::default(), &pictures, &thumbs);
    assert_eq!(html.matches("<img").count(), 2, "{html}");
    assert_eq!(
        html.matches("data-conversation-picture=\"/a.png\"").count(),
        1
    );
    assert!(html.contains("data-conversation-picture=\"/b&amp;c.png\""));
    assert!(html.contains("missing file</p>"), "{html}");
    assert!(
        drawn(&[said(
            Role::Assistant,
            "![remote](https://example.org/a.png)",
            false
        )])
        .contains("<img")
    );
}

#[test]
fn the_pictures_work_looked_at_show_under_its_line_while_it_is_folded() {
    let read = |path: &str| {
        let input = serde_json::json!({"file_path": path}).to_string();
        called("Read", &input, Some(""), false)
    };
    let messages = [
        said(Role::User, "Look", false),
        read("/a.png"),
        read("/b.png"),
        said(Role::Assistant, "Seen", false),
    ];
    let pictures =
        [(1, "/a.png"), (2, "/b.png")].map(|(message, path)| tsumugi_protocol::MessagePictures {
            stamps: Default::default(),
            message,
            paths: vec![path.into()],
        });
    let thumbs = ["/a.png", "/b.png"]
        .map(|path| (path.into(), Some("data:image/png;base64,AA".into())))
        .into();
    let html = conversation_fragment(&messages, false, &KnownCodes::default(), &pictures, &thumbs);
    let (_, shown) = html
        .split_once("</details><div class=\"conversation-looked-pictures\">")
        .expect("the pictures follow the folded line");
    let (row, after) = shown.split_once("</div></div>").unwrap();
    assert_eq!(row.matches("<img").count(), 2, "{row}");
    assert!(after.contains("Seen") && !after.contains("<img"));
}

#[test]
fn incoming_cards_link_the_sender_and_limit_long_bodies() {
    use tsumugi_model::conversation::incoming::{message, parse, schedule};
    let raw = message("Alex", "9tyv", "", "/w", &"hello\n".repeat(13));
    let known = KnownCodes {
        ended: ["9tyv".parse().unwrap()].into(),
        ..Default::default()
    };
    let html = conversation_fragment(
        &[
            parse(&raw, Some(42)).unwrap(),
            parse(&schedule("daily"), None).unwrap(),
        ],
        false,
        &known,
        &[],
        &Default::default(),
    );
    assert!(html.contains("session-code ended"), "{html}");
    assert_eq!(html.matches("class=\"conversation-incoming\"").count(), 2);
    assert_eq!(html.matches(" open").count(), 1);
    for expected in ["Alex", "9tyv", "data-at=\"42\"", "Show more", "daily"] {
        assert!(html.contains(expected), "{html}");
    }
    assert!(!html.contains("working in"));
}

#[test]
fn incremental_parts_match_a_fresh_fragment_and_drop_removed_history() {
    use tsumugi_model::conversation::incoming::{parse, schedule};
    let mut error = said(Role::Assistant, "oops", false);
    error.turn_error = true;
    let mut messages = vec![
        at(1, said(Role::User, "hello", false)),
        parse(&schedule("daily"), None).unwrap(),
        called("Read", "{}", None, false),
        called(
            "TodoWrite",
            r#"{"todos":[{"content":"Read","status":"completed"}]}"#,
            Some("ok"),
            false,
        ),
        progress("checking"),
        error,
        at(9000, asked(None, false)),
    ];
    let pictures = [MessagePictures {
        stamps: Default::default(),
        message: 0,
        paths: vec!["/a".into()],
    }];
    let thumbs = HashMap::from([(
        PathBuf::from("/a"),
        Some(Arc::<str>::from("data:image/png;base64,AA")),
    )]);
    let mut cache = ConversationRenderer::default();
    let mut check = |id: &str,
                     messages: &[Message],
                     working,
                     known: &KnownCodes,
                     thumbs: &HashMap<PathBuf, Option<Arc<str>>>,
                     count| {
        let before = cache.draws;
        assert_eq!(
            cache.render(id, messages, working, known, &pictures, thumbs),
            conversation_fragment(messages, working, known, &pictures, thumbs)
        );
        assert_eq!(cache.draws - before, count);
        assert_eq!(cache.parts.len(), runs::parts(messages).len());
    };
    let mut known = KnownCodes::default();
    check("a", &messages, true, &known, &HashMap::new(), 7);
    check("a", &messages, true, &known, &thumbs, 1);
    check("a", &messages, false, &known, &thumbs, 1);
    messages.push(said(Role::Assistant, "9tyv", false));
    check("a", &messages, false, &known, &thumbs, 1);
    messages.last_mut().unwrap().text.push_str(" done");
    check("a", &messages, false, &known, &thumbs, 1);
    known.running.insert("9tyv".parse().unwrap());
    check("a", &messages, false, &known, &thumbs, 8);
    check("b", &messages, false, &known, &thumbs, 8);
    check("b", &messages[..2], false, &known, &thumbs, 0);
    check("b", &[], false, &known, &thumbs, 0);
}
