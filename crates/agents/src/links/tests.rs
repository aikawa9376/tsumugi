use super::*;

use serde_json::json;

#[test]
fn the_summary_of_a_compacted_conversation_folds_in_as_a_notice_and_is_not_a_prompt() {
    let mut c = Collector::new("/w", "/home/me");
    for line in [
        json!({"type":"user","isCompactSummary":true,"uuid":"s1",
            "message":{"role":"user","content":"This session is being continued from a previous conversation.\nSummary: ..."}})
        .to_string(),
        user(json!("Go on")),
    ] {
        c.feed(&line, &|_| false);
    }
    let messages = c.messages();
    assert_eq!(
        messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        ["", "Go on"]
    );
    let summary = messages[0].tool.as_ref().expect("the summary folds in");
    assert_eq!(summary.name, tsumugi_model::conversation::tools::NOTICE);
    assert!(
        summary
            .output
            .as_deref()
            .unwrap_or_default()
            .contains("Summary: ...")
    );
    assert_eq!(c.links().prompts.len(), 1);
}

#[test]
fn a_background_task_s_notice_in_the_user_s_turn_folds_in_as_a_call_and_is_not_a_prompt() {
    let mut c = Collector::new("/w", "/home/me");
    let notice = "<task-notification>\n<task-id>k1</task-id>\n<status>completed</status>\n</task-notification>";
    for line in [
        json!({"type":"user","promptSource":"system",
            "origin":{"kind":"task-notification"},
            "message":{"role":"user","content":notice}})
        .to_string(),
        user(json!("Go on")),
    ] {
        c.feed(&line, &|_| false);
    }
    let messages = c.messages();
    assert_eq!(
        messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        ["", "Go on"]
    );
    let notice = messages[0]
        .tool
        .as_ref()
        .expect("the notice folds in as a call");
    assert_eq!(notice.name, tsumugi_model::conversation::tools::NOTICE);
    assert_eq!(notice.id, "k1");
    assert_eq!(
        messages[0].role,
        tsumugi_model::conversation::Role::Assistant
    );
    assert_eq!(c.links().prompts.len(), 1);
}

#[test]
fn a_follow_up_delivered_in_the_middle_of_a_turn_is_the_user_s_message_in_its_place() {
    let mut c = Collector::new("/w", "/home/me");
    let queued = |prompt: Value, origin: &str| {
        json!({"type":"attachment","timestamp":"2026-12-06T00:23:54.070Z",
            "attachment":{"type":"queued_command","commandMode":"prompt",
                "origin":{"kind":origin},"prompt":prompt}})
        .to_string()
    };
    for line in [
        user(json!("Start")),
        said("Working."),
        queued(json!("Also this"), "human"),
        // A task's notice is queued the same way, and read where it is
        // recorded as a turn of the user's own.
        queued(
            json!("<task-notification>\n<task-id>k1</task-id>\n</task-notification>"),
            "task-notification",
        ),
        queued(
            json!([{"type":"text","text":"[Image #1] and this"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}]),
            "human",
        ),
        said("Done."),
    ] {
        c.feed(&line, &|_| false);
    }
    let messages = c.messages();
    assert_eq!(
        messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        [
            "Start",
            "Working.",
            "Also this",
            "[Image #1] and this",
            "Done."
        ]
    );
    assert_eq!(messages[2].role, tsumugi_model::conversation::Role::User);
    assert_eq!(c.links().prompts.len(), 3);
}

#[test]
fn the_images_of_a_user_s_message_are_kept_by_message_apart_from_its_words() {
    let mut c = Collector::new("/w", "/home/me");
    let image = |data: &str, mime: &str| json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}});
    for line in [
        user(json!("no picture")),
        user(json!([
            {"type":"text","text":"[Image #1] [Image #2] look"},
            image("AAAA", "image/png"),
            image("BBBB", "image/jpeg"),
        ])),
        // The same picture sent twice is kept once and shown twice.
        user(json!([{"type":"text","text":"[Image #3]"}, image("AAAA", "image/png")])),
    ] {
        c.feed(&line, &|_| false);
    }
    let messages = c.messages();
    assert_eq!(messages.len(), 3);
    let pictures = c.pictures();
    assert_eq!(pictures.by_message.len(), 2);
    let (message, names) = &pictures.by_message[0];
    assert_eq!(*message, 1);
    assert_eq!(names.len(), 2);
    assert!(
        names[0].ends_with(".png") && names[1].ends_with(".jpg"),
        "{names:?}"
    );
    assert_ne!(names[0], names[1]);
    assert_eq!(pictures.by_message[1], (2, vec![names[0].clone()]));
    // What was not kept before is handed over once.
    assert_eq!(pictures.fresh.len(), 2);
    assert_eq!(pictures.fresh[0].data, "AAAA");
    assert!(c.pictures().fresh.is_empty());
    c.clear();
    assert!(c.pictures().by_message.is_empty());
}

#[test]
fn the_images_a_call_returned_are_kept_by_its_message() {
    let mut c = Collector::new("/w", "/home/me");
    let claude =
        json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}});
    c.called("script", "exec", &json!("run"), None);
    c.called("read", "Read", &json!({"file_path":"/w/a.png"}), None);
    c.called("shot", "mcp__web__screenshot", &json!({}), None);
    c.called("view", "view_image", &json!({"path":"/w/c.webp"}), None);
    c.returned("read", &json!([claude]), false);
    c.returned(
        "shot",
        &json!([{"type":"text","text":"Taken"}, {"type":"image","mimeType":"image/jpeg","data":"BBBB"}]),
        false,
    );
    c.returned(
        "view",
        &json!([{"type":"input_image","image_url":"data:image/webp;base64,CCCC"},
            {"type":"input_image","image_url":"https://example.org/d.png"}]),
        false,
    );
    // A call left out takes its place with it.
    c.forget("script");
    let pictures = c.pictures();
    let kept: Vec<_> = pictures
        .by_message
        .iter()
        .map(|(at, names)| (*at, names.len(), names[0].rsplit('.').next().unwrap()))
        .collect();
    assert_eq!(kept, [(0, 1, "png"), (1, 1, "jpg"), (2, 1, "webp")]);
    assert_eq!(pictures.fresh.len(), 3);
    let output = c.messages()[1].tool.clone().unwrap().output;
    assert_eq!(output.as_deref(), Some("Taken"));
}

#[test]
fn what_waits_in_claude_code_s_queue_is_what_the_user_typed_and_has_not_been_taken_in() {
    let mut c = Collector::new("/w", "/home/me");
    let op = |operation: &str, content: Option<&str>| {
        let mut record = json!({"type":"queue-operation","operation":operation});
        if let Some(content) = content {
            record["content"] = json!(content);
        }
        record.to_string()
    };
    let notice = "<task-notification>\n<task-id>k1</task-id>\n</task-notification>";
    for line in [
        op("enqueue", Some(notice)),
        op("enqueue", Some("first")),
        op("enqueue", Some("second")),
    ] {
        c.feed(&line, &|_| false);
    }
    assert_eq!(c.queued(), ["first", "second"]);
    // Taken in in the middle of a turn, by what it said.
    c.feed(&op("remove", Some("first")), &|_| false);
    assert_eq!(c.queued(), ["second"]);
    // Taken in as the next turn: what was typed goes before a notice.
    c.feed(&op("dequeue", None), &|_| false);
    assert!(c.queued().is_empty());
    c.feed(&user(json!([{"type":"text","text":"second"}])), &|_| false);
    c.feed(&op("remove", Some(notice)), &|_| false);
    assert!(c.queued().is_empty());

    // The turn that follows says what left when it was not the oldest; what
    // was passed over never leaves, and two of the same words are two.
    for text in ["lost", "again", "again", "last"] {
        c.feed(&op("enqueue", Some(text)), &|_| false);
    }
    c.feed(&op("dequeue", None), &|_| false);
    c.feed(&user(json!("again")), &|_| false);
    assert_eq!(c.queued(), ["again", "last"]);
    c.feed(&op("dequeue", None), &|_| false);
    c.feed(&user(json!("again")), &|_| false);
    assert_eq!(c.queued(), ["last"]);
    c.clear();
    c.feed(&op("enqueue", Some("again")), &|_| false);
    c.clear();
    assert!(c.queued().is_empty());
}

#[test]
fn claude_code_removes_each_message_recalled_from_the_queue_into_its_prompt() {
    let mut c = Collector::new("/w", "/home/me");
    let first = "Hold this message. Reply only QUEUE_HELD_CHORD.";
    let second = "This second message stays in the queue. Reply only QUEUE_SECOND.";
    let op = |operation, content| json!({"type":"queue-operation","operation":operation,"content":content});
    for text in [first, second] {
        c.take(&op("enqueue", text), &|_| false);
    }
    assert_eq!(c.queued(), [first, second]);
    c.take(&op("popAll", first), &|_| false);
    assert_eq!(c.queued(), [second]);
    c.take(&op("popAll", second), &|_| false);
    assert!(c.queued().is_empty());
}

#[test]
fn text_pasted_into_the_prompt_reads_without_the_tags_claude_code_wraps_it_in() {
    let mut c = Collector::new("/w", "/home/me");
    let pasted = "\n\n<pasted_content id=\"1666\">\nfirst line\n\nsecond line\n</pasted_content id=\"1666\">\n";
    c.feed(&user(json!(pasted)), &|_| false);
    c.feed(
        &user(json!(
            "before <pasted_content id=\"7\">\nmiddle\n</pasted_content id=\"7\"> after"
        )),
        &|_| false,
    );
    let said: Vec<_> = c.messages().into_iter().map(|m| m.text).collect();
    assert_eq!(said, ["first line\n\nsecond line", "before middle after"]);
}

#[test]
fn conversation_keeps_only_human_text_and_replies_in_order() {
    let mut c = Collector::new("/w", "/home/me");
    for line in [
        user(json!(
            "# AGENTS.md instructions for /w\n<INSTRUCTIONS>internal</INSTRUCTIONS>"
        )),
        user(json!("<environment_context>internal</environment_context>")),
        user(json!(
            "Fix this.<system-reminder>internal</system-reminder>"
        )),
        said("I will check."),
        tool("t", "Read", json!({"file_path":"/w/file"})),
        result("t", json!("tool output")),
        json!({"type":"user","isMeta":true,"message":{"content":"injected"}}).to_string(),
        user(json!("[message] from other session:\ninternal")),
        said("Fixed.\n\n```rust\nlet x = 1;\n```"),
        user(json!("Thanks")),
    ] {
        c.feed(&line, &|_| false);
    }
    let messages: Vec<_> = c
        .messages()
        .into_iter()
        .filter(|m| m.tool.is_none())
        .collect();
    assert_eq!(
        messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        [
            "Fix this.",
            "I will check.",
            "Fixed.\n\n```rust\nlet x = 1;\n```",
            "Thanks"
        ]
    );
    assert_eq!(messages[0].role, tsumugi_model::conversation::Role::User);
    assert_eq!(
        messages[1].role,
        tsumugi_model::conversation::Role::Assistant
    );
    c.clear();
    assert!(c.messages().is_empty());
}

#[test]
fn conversation_records_each_tool_call_in_order_with_what_it_returned() {
    let mut c = Collector::new("/w", "/home/me");
    for line in [
        said("Looking."),
        tool(
            "a",
            "Bash",
            json!({"command":"ls -la\nwc","description":"list"}),
        ),
        tool("b", "Read", json!({"file_path":"/w/file"})),
        result("a", json!([{"type":"text","text":"total 0"}])),
        user(
            json!([{"type":"tool_result","tool_use_id":"b","is_error":true,
            "content":"no such file"}]),
        ),
        result("unknown", json!("ignored")),
        said("Done."),
    ] {
        c.feed(&line, &|_| false);
    }
    let messages = c.messages();
    assert_eq!(messages.len(), 4);
    let first = messages[1].tool.as_ref().unwrap();
    assert_eq!(
        (first.name.as_str(), first.summary.as_str()),
        ("Bash", "ls -la")
    );
    assert_eq!(first.output.as_deref(), Some("total 0"));
    assert!(!first.failed);
    let second = messages[2].tool.as_ref().unwrap();
    assert_eq!(second.summary, "/w/file");
    assert!(second.failed);
    assert_eq!(second.output.as_deref(), Some("no such file"));
    assert_eq!(messages[3].text, "Done.");
}

#[test]
fn a_long_tool_output_is_cut_and_says_so() {
    let mut c = Collector::new("/w", "/home/me");
    c.feed(&tool("a", "Bash", json!({"command":"cat big"})), &|_| false);
    c.feed(&result("a", json!("x".repeat(10_000))), &|_| false);
    let out = c.messages()[0].tool.clone().unwrap().output.unwrap();
    assert!(out.chars().count() < 4_100 && out.ends_with("… cut"));
}

#[test]
fn a_question_longer_than_a_tool_s_cut_is_kept_whole_with_its_answer() {
    let long = "w".repeat(6_000);
    let mut c = Collector::new("/w", "/home/me");
    c.feed(
        &tool(
            "q",
            "request_user_input",
            json!({"questions":[
                {"id":"a","question":long,"options":[{"label":"x","description":long}]},
                {"id":"b","question":"Second?","options":[{"label":"y","description":""}]}]}),
        ),
        &|_| false,
    );
    c.feed(
        &result(
            "q",
            json!(format!(r#"{{"answers":{{"a":{{"answers":["{long}"]}}}}}}"#)),
        ),
        &|_| false,
    );
    let asked = c.messages()[0].tool.clone().unwrap();
    let questions = asked
        .questions()
        .expect("the call still reads as questions");
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].text, long);
    assert_eq!(asked.answered(), [Some(long), None]);
}

#[test]
fn conversation_separates_thinking_from_user_facing_text_without_folding_progress() {
    let mut c = Collector::new("/w", "/home/me");
    for record in [
        json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"Consider https://thought.example"},
            {"type":"text","text":"I will check."},
            {"type":"thinking","thinking":"One more thought"},
            {"type":"text","text":"Found it."}],"stop_reason":"tool_use"}}),
        json!({"type":"assistant","message":{"phase":"commentary","content":"Checking"}}),
        json!({"type":"assistant","message":{"channel":"analysis","content":"https://analysis.example"}}),
    ] {
        c.take(&record, &|_| false);
    }
    let messages = c.messages();
    assert_eq!(
        messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        [
            "Consider https://thought.example",
            "I will check.",
            "One more thought",
            "Found it.",
            "Checking",
            "https://analysis.example",
        ]
    );
    assert_eq!(
        messages.iter().map(|m| m.thinking).collect::<Vec<_>>(),
        [true, false, true, false, false, true]
    );
    assert!(
        c.links().urls.is_empty(),
        "thoughts do not add conversation links"
    );
}

/// A thinking block's signature as Claude Code records it: protobuf whose
/// inner message carries a plain label, `thinking` or `narration`, among
/// bytes this test makes up.
fn signed(label: &str) -> String {
    use base64::Engine;
    let mut inner = vec![
        0x0a,
        0x04,
        1,
        2,
        3,
        4,
        0x18,
        0x02,
        0x38,
        0x01,
        0x42,
        label.len() as u8,
    ];
    inner.extend(label.bytes());
    inner.extend([0x12, 0x03, 9, 8, 7]);
    let mut outer = vec![0x08, 0x04, 0x12, inner.len() as u8];
    outer.extend(inner);
    outer.extend([0x18, 0x01]);
    base64::engine::general_purpose::STANDARD.encode(outer)
}

#[test]
fn a_summary_claude_wrote_before_a_call_is_told_from_thinking_by_the_label_in_its_signature() {
    let mut c = Collector::new("/w", "/home/me");
    for record in [
        json!({"type":"assistant","thinkingDisplay":"updates","staysIfReplyIsCut":true,
            "message":{"content":[
                {"type":"thinking","thinking":"Reading the module first.","signature":signed("narration")}]}}),
        json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"","signature":signed("thinking")},
            {"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/w/a.rs"}}]}}),
        // Thinking whose words were kept is still thinking.
        json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"My own reasoning","signature":signed("thinking")}]}}),
        // Without a signature nothing says it is a summary.
        json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"Unsigned"}]}}),
        json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"Not base64","signature":"narration!"}]}}),
    ] {
        c.take(&record, &|_| false);
    }
    let messages = c.messages();
    let said: Vec<_> = messages
        .iter()
        .filter(|m| m.tool.is_none())
        .map(|m| (m.text.as_str(), m.thinking, m.narration))
        .collect();
    assert_eq!(
        said,
        [
            ("Reading the module first.", true, true),
            ("My own reasoning", true, false),
            ("Unsigned", true, false),
            ("Not base64", true, false),
        ]
    );
}

#[test]
fn a_summary_never_joins_the_thinking_next_to_it() {
    let mut c = Collector::new("/w", "/home/me");
    c.take(
        &json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"reasoning","signature":signed("thinking")},
            {"type":"thinking","thinking":"Checking the tests","signature":signed("narration")},
            {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}),
        &|_| false,
    );
    let messages = c.messages();
    assert_eq!(
        messages
            .iter()
            .map(|m| (m.thinking, m.narration))
            .collect::<Vec<_>>(),
        [(true, false), (true, true), (false, false)]
    );
}

#[test]
fn conversation_preserves_indented_code_and_trailing_newlines_for_reading_and_copying() {
    let mut c = Collector::new("/w", "/home/me");
    let text = "    let x = 1;\n    let y = 2;\n";
    c.feed(&user(json!(text)), &|_| false);
    c.feed(&said(text), &|_| false);
    assert_eq!(
        c.messages()
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        [text, text]
    );
}

fn assistant(content: serde_json::Value) -> String {
    json!({"type": "assistant", "message": {"role": "assistant", "content": content}}).to_string()
}

fn user(content: serde_json::Value) -> String {
    json!({"type": "user", "message": {"role": "user", "content": content}}).to_string()
}

pub(crate) fn said(text: &str) -> String {
    assistant(json!([{"type": "text", "text": text}]))
}

pub(crate) fn tool(id: &str, name: &str, input: serde_json::Value) -> String {
    assistant(json!([{"type": "tool_use", "id": id, "name": name, "input": input}]))
}

fn result(id: &str, content: serde_json::Value) -> String {
    user(json!([{"type": "tool_result", "tool_use_id": id, "content": content}]))
}

fn read(lines: &[String], on_disk: &[&str]) -> Links {
    let mut c = Collector::new("/w", "/home/me");
    for line in lines {
        c.feed(line, &|p| on_disk.iter().any(|d| Path::new(d) == p));
    }
    c.links()
}

pub(crate) fn targets(links: &[Link]) -> Vec<&str> {
    links.iter().map(|l| l.target.as_str()).collect()
}

fn file(path: &str, touch: Touch, line: Option<u32>) -> Link {
    Link {
        kind: Kind::File(touch),
        target: path.into(),
        title: None,
        line,
    }
}

#[test]
fn what_was_said_to_the_session_is_kept_newest_first_without_what_tsumugi_or_its_agent_put_there() {
    let got = read(
        &[
            user(json!("fix the login")),
            said("Done."),
            user(
                json!([{"type": "text", "text": "now <system-reminder>x</system-reminder>add a test"}]),
            ),
            result("t1", json!("tool output")),
            json!({"type": "user", "isMeta": true, "message": {"content": "Caveat: meta"}})
                .to_string(),
            user(json!("<command-name>/clear</command-name>")),
        ],
        &[],
    );
    let texts: Vec<(u64, &str)> = got
        .prompts
        .iter()
        .map(|p| (p.turn, p.text.as_str()))
        .collect();
    assert_eq!(texts, [(2, "now add a test"), (1, "fix the login")]);
}

#[test]
fn an_address_inside_a_file_written_read_or_searched_is_not_brought_up() {
    let got = read(
        &[
            tool(
                "t1",
                "Edit",
                json!({"file_path": "/w/a.rs", "old_string": "x", "new_string": "see https://claude.ai/artifact/fake"}),
            ),
            tool(
                "t2",
                "Write",
                json!({"file_path": "/w/b.md", "content": "https://written.dev"}),
            ),
            tool("t3", "Read", json!({"file_path": "/w/c.md"})),
            result("t3", json!("1\thttps://read.dev")),
            tool("t4", "Grep", json!({"pattern": "http"})),
            result("t4", json!("c.md:1:https://grepped.dev")),
            // What a command printed, a page summarised for the conversation and
            // what the session said are brought up.
            tool(
                "t5",
                "WebFetch",
                json!({"url": "https://fetched.dev/page", "prompt": "links"}),
            ),
            result("t5", json!("The page links https://inside.dev")),
            tool("t6", "Bash", json!({"command": "gh pr create"})),
            result("t6", json!("https://github.com/o/r/pull/1")),
            said("Published https://claude.ai/artifact/real"),
        ],
        &[],
    );
    assert_eq!(targets(&got.artifacts), ["https://claude.ai/artifact/real"]);
    assert_eq!(
        targets(&got.urls),
        [
            "https://github.com/o/r/pull/1",
            "https://inside.dev",
            "https://fetched.dev/page"
        ]
    );
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn a_file_written_or_edited_is_listed_as_edited() {
    let got = read(
        &[
            tool(
                "t1",
                "Write",
                json!({"file_path": "/w/src/a.rs", "content": ""}),
            ),
            tool("t2", "Edit", json!({"file_path": "src/b.rs"})),
            tool("t3", "NotebookEdit", json!({"notebook_path": "/w/n.ipynb"})),
        ],
        &[],
    );
    assert_eq!(
        got.files,
        [
            file("/w/n.ipynb", Touch::Edited, None),
            file("/w/src/b.rs", Touch::Edited, None),
            file("/w/src/a.rs", Touch::Edited, None),
        ]
    );
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn a_file_read_and_later_edited_is_listed_once_as_edited() {
    let got = read(
        &[
            tool("t1", "Edit", json!({"file_path": "/w/a.rs"})),
            tool("t2", "Read", json!({"file_path": "/w/a.rs"})),
            tool("t3", "Read", json!({"file_path": "/w/b.rs"})),
        ],
        &[],
    );
    assert_eq!(
        got.files,
        [
            file("/w/b.rs", Touch::Read, None),
            file("/w/a.rs", Touch::Edited, None),
        ]
    );
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn a_path_named_in_a_reply_is_listed_only_when_it_is_there() {
    let got = read(
        &[said(
            "See `crates/x/y.rs:12:3`, then nope/z.rs and ~/notes/a.md. Also /etc/hosts.",
        )],
        &["/w/crates/x/y.rs", "/home/me/notes/a.md", "/etc/hosts"],
    );
    assert_eq!(
        got.files,
        [
            file("/etc/hosts", Touch::Mentioned, None),
            file("/home/me/notes/a.md", Touch::Mentioned, None),
            file("/w/crates/x/y.rs", Touch::Mentioned, Some(12)),
        ]
    );
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn a_relative_path_is_taken_from_the_session_s_directory_dots_resolved() {
    let got = read(&[said("Look at ./src/../lib.rs.")], &["/w/lib.rs"]);
    assert_eq!(targets(&got.files), ["/w/lib.rs"]);
}

#[test]
fn a_path_only_the_user_or_a_tool_names_is_not_taken_as_mentioned() {
    let got = read(
        &[user(json!("open /w/a.rs")), result("t1", json!("/w/a.rs"))],
        &["/w/a.rs"],
    );
    assert!(got.files.is_empty());
}

#[test]
fn an_address_sheds_the_punctuation_and_brackets_around_it() {
    let got = read(
        &[said(
            "(see https://a.dev/x). <https://b.dev/y> `https://c.dev/z`, \
                 https://d.dev/w/Rust_(language) and \"https://e.dev/q?a=1\"!",
        )],
        &[],
    );
    assert_eq!(
        targets(&got.urls),
        [
            "https://e.dev/q?a=1",
            "https://d.dev/w/Rust_(language)",
            "https://c.dev/z",
            "https://b.dev/y",
            "https://a.dev/x",
        ]
    );
}

#[test]
fn a_markdown_link_is_titled_by_its_text() {
    let got = read(
        &[said(
            "Read [the guide](https://a.dev/guide) or [https://b.dev](https://b.dev).",
        )],
        &[],
    );
    let titles: Vec<_> = got.urls.iter().map(|l| l.title.as_deref()).collect();
    assert_eq!(targets(&got.urls), ["https://b.dev", "https://a.dev/guide"]);
    assert_eq!(titles, [None, Some("the guide")]);
}

#[test]
fn addresses_come_from_the_user_tool_inputs_and_tool_results_too() {
    let got = read(
        &[
            user(json!("look at https://u.dev")),
            tool(
                "t1",
                "WebFetch",
                json!({"url": "https://i.dev/a", "prompt": "x"}),
            ),
            result(
                "t1",
                json!([{"type": "text", "text": "moved to https://r.dev/b"}]),
            ),
        ],
        &[],
    );
    assert_eq!(
        targets(&got.urls),
        ["https://r.dev/b", "https://i.dev/a", "https://u.dev"]
    );
}

#[test]
fn an_artifact_is_its_own_group_titled_by_the_publish_that_made_it() {
    let got = read(
        &[
            tool(
                "t1",
                "Artifact",
                json!({"file_path": "/s/report.html", "title": "Weekly report"}),
            ),
            result(
                "t1",
                json!("Published https://claude.ai/code/artifact/abc-123"),
            ),
            tool("t2", "Artifact", json!({"file_path": "/s/board.html"})),
            result("t2", json!("Published https://claude.ai/code/artifact/def")),
            said("Also https://claude.ai/artifact/xyz?v=2"),
        ],
        &[],
    );
    assert!(got.urls.is_empty());
    let titles: Vec<_> = got.artifacts.iter().map(|l| l.title.as_deref()).collect();
    assert_eq!(
        targets(&got.artifacts),
        [
            "https://claude.ai/artifact/xyz?v=2",
            "https://claude.ai/code/artifact/def",
            "https://claude.ai/code/artifact/abc-123",
        ]
    );
    assert_eq!(titles, [None, Some("board"), Some("Weekly report")]);
}

#[test]
fn something_brought_up_again_moves_to_the_front_once() {
    let got = read(
        &[
            said("https://a.dev"),
            said("https://b.dev"),
            said("https://a.dev again"),
        ],
        &[],
    );
    assert_eq!(targets(&got.urls), ["https://a.dev", "https://b.dev"]);
}

#[test]
fn malformed_lines_other_records_injected_text_and_thinking_are_passed_over() {
    let got = read(
        &[
            "not json".into(),
            json!({"type": "summary", "summary": "https://s.dev"}).to_string(),
            json!({"type": "user", "isMeta": true, "message": {"content": "https://m.dev"}})
                .to_string(),
            user(json!(
                "<system-reminder>see https://r.dev</system-reminder>and https://kept.dev"
            )),
            assistant(json!([{"type": "thinking", "thinking": "https://t.dev"}])),
            assistant(json!("no array")),
        ],
        &[],
    );
    assert_eq!(targets(&got.urls), ["https://kept.dev"]);
}

#[test]
fn only_the_head_of_a_large_tool_result_is_read() {
    let big = format!("https://head.dev {} https://tail.dev", "x".repeat(SCANNED));
    let got = read(&[result("t1", json!(big))], &[]);
    assert_eq!(targets(&got.urls), ["https://head.dev"]);
}

#[test]
fn each_group_keeps_its_newest() {
    let lines: Vec<String> = (0..KEPT + 5)
        .map(|i| said(&format!("https://a.dev/{i}")))
        .collect();
    let got = read(&lines, &[]);
    assert_eq!(got.urls.len(), KEPT);
    assert_eq!(got.urls[0].target, format!("https://a.dev/{}", KEPT + 4));
}

#[test]
fn the_rows_run_artifacts_then_addresses_then_files() {
    let got = read(
        &[
            tool("t1", "Read", json!({"file_path": "/w/a.rs"})),
            said("https://a.dev https://claude.ai/artifact/x"),
        ],
        &[],
    );
    let kinds: Vec<_> = got.rows().map(|l| l.kind).collect();
    assert_eq!(kinds, [Kind::Artifact, Kind::Url, Kind::File(Touch::Read)]);
}
fn sent(id: &str, to: &str) -> String {
    tool(
        id,
        "SendMessage",
        json!({"to": to, "summary": "s", "message": "m"}),
    )
}

fn delivered(id: &str, outcome: serde_json::Value) -> String {
    json!({
        "type": "user",
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": id, "content": "delivered"}
        ]},
        "toolUseResult": outcome,
    })
    .to_string()
}

fn arrived(from: &str) -> String {
    json!({
        "type": "user",
        "isMeta": true,
        "message": {"role": "user", "content": "Another Claude session sent a message: …"},
        "origin": {"kind": "peer", "name": from, "body": "b"},
    })
    .to_string()
}

fn peer(name: &str, sent: bool, received: bool) -> Peer {
    Peer {
        name: name.into(),
        sent,
        received,
    }
}

#[test]
fn a_session_messaged_and_one_heard_from_are_its_peers_newest_first() {
    let links = read(
        &[
            sent("t1", "api-tests"),
            delivered("t1", json!({"success": true, "msg_id": "m1"})),
            arrived("review-api"),
        ],
        &[],
    );
    assert_eq!(
        links.peers,
        [
            peer("review-api", false, true),
            peer("api-tests", true, false)
        ]
    );
    assert!(!links.is_empty());
}

#[test]
fn a_peer_messaged_both_ways_is_listed_once() {
    let links = read(
        &[
            arrived("api-tests"),
            sent("t1", "api-tests"),
            delivered("t1", json!({"success": true, "msg_id": "m1"})),
        ],
        &[],
    );
    assert_eq!(links.peers, [peer("api-tests", true, true)]);
}

#[test]
fn a_peer_addressed_with_its_ref_goes_by_its_name() {
    let links = read(
        &[
            sent("t1", "api-tests [17b2f1]"),
            delivered("t1", json!({"success": true, "msg_id": "m1"})),
        ],
        &[],
    );
    assert_eq!(links.peers, [peer("api-tests", true, false)]);
}

#[test]
fn a_message_that_failed_or_went_to_an_agent_inside_the_session_makes_no_peer() {
    let links = read(
        &[
            sent("t1", "nobody"),
            delivered("t1", json!({"success": false})),
            sent("t2", "a1b2c3"),
            delivered(
                "t2",
                json!({"success": true, "pin": {"id": "a1b2c3", "name": "a1b2c3"}}),
            ),
            sent("t3", "never-answered"),
        ],
        &[],
    );
    assert!(links.peers.is_empty());
}

fn stamped(line: String, at: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(&line).unwrap();
    v["timestamp"] = json!(at);
    v.to_string()
}

fn image(path: &str, touch: Touch, at_ms: Option<u64>) -> ImageFile {
    ImageFile {
        path: path.into(),
        touch,
        at_ms,
    }
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn an_image_file_read_or_written_is_listed_apart_from_the_files_with_when() {
    let got = read(
        &[
            stamped(
                tool("t1", "Read", json!({"file_path": "/w/shot.png"})),
                "2026-10-20T00:00:01.000Z",
            ),
            tool("t2", "Read", json!({"file_path": "/w/a.rs"})),
            stamped(
                tool("t3", "Write", json!({"file_path": "plot.SVG"})),
                "2026-10-20T00:00:02.500Z",
            ),
        ],
        &[],
    );
    let at = |ms: u64| Some(1_792_454_400_000 + ms);
    assert_eq!(
        got.images,
        [
            image("/w/plot.SVG", Touch::Edited, at(2_500)),
            image("/w/shot.png", Touch::Read, at(1_000)),
        ]
    );
    assert_eq!(got.files, [file("/w/a.rs", Touch::Read, None)]);
    assert!(got.rows().all(|l| l.target != "/w/shot.png"));
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn an_image_named_in_a_reply_is_listed_when_it_is_there_and_last_brought_up_counts() {
    let got = read(
        &[
            stamped(
                tool("t1", "Read", json!({"file_path": "/w/a.jpg"})),
                "2026-10-20T00:00:01.000Z",
            ),
            stamped(said("See a.jpg and gone.png"), "2026-10-20T00:00:09.000Z"),
        ],
        &["/w/a.jpg"],
    );
    assert_eq!(
        got.images,
        [image("/w/a.jpg", Touch::Read, Some(1_792_454_409_000))]
    );
}

#[test]
fn an_image_is_told_by_its_extension_in_any_case() {
    for yes in [
        "a.png", "b.JPG", "c.jpeg", "d.gif", "e.webp", "f.bmp", "g.svg", "h.heic", "i.tiff",
    ] {
        assert!(is_image(yes), "{yes}");
    }
    for no in ["a.rs", "png", "/w/.png", "notes.md", "/w/dir.png/x"] {
        assert!(!is_image(no), "{no}");
    }
}

#[test]
fn a_record_said_is_taken_in_as_the_line_it_stands_for() {
    let mut c = Collector::new("/w", "/home/me");
    c.said(
        "assistant",
        &json!("2026-10-20T00:00:01.000Z"),
        json!([{"type": "text", "text": "see https://a.dev"}]),
        &|_| false,
    );
    c.said(
        "user",
        &Value::Null,
        json!([{"type": "text", "text": "and https://b.dev"}]),
        &|_| false,
    );
    assert_eq!(targets(&c.links().urls), ["https://b.dev", "https://a.dev"]);
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn an_agent_s_file_tools_are_called_as_claude_code_s_with_the_path_resolved() {
    let mut c = Collector::new("/w", "/home/me");
    let calls: Vec<Value> = [
        ("t1", "read", "src/a.rs"),
        ("t2", "edit", "~/notes/b.md"),
        ("t3", "write", "../c.txt"),
        ("t4", "read", "~"),
    ]
    .into_iter()
    .filter_map(|(id, name, path)| file_call(id, name, &Value::Null, Some(path)))
    .collect();
    c.said("assistant", &Value::Null, json!(calls), &|_| false);
    assert_eq!(
        c.links().files,
        [
            file("/w/~", Touch::Read, None),
            file("/c.txt", Touch::Edited, None),
            file("/home/me/notes/b.md", Touch::Edited, None),
            file("/w/src/a.rs", Touch::Read, None),
        ]
    );
}

#[test]
fn a_tool_that_is_not_a_file_tool_or_names_no_path_is_no_file_call() {
    assert_eq!(file_call("t1", "bash", &Value::Null, Some("/w/a")), None);
    assert_eq!(file_call("t1", "read", &Value::Null, None), None);
}

#[test]
fn an_agent_s_file_call_keeps_what_it_was_given_for_the_conversation_to_draw() {
    let given = json!({"path":"a.rs", "oldString":"1", "newString":"2"});
    let call = file_call("t1", "edit", &given, Some("a.rs")).unwrap();
    assert_eq!(call["name"], "Edit");
    assert_eq!(call["input"]["file_path"], "a.rs");
    assert_eq!(call["input"]["oldString"], "1");
    let mut c = Collector::new("/w", "/home/me");
    c.said("assistant", &Value::Null, json!([call]), &|_| false);
    let tool = c.messages().remove(0).tool.unwrap();
    assert_eq!(
        tsumugi_model::conversation::tools::edit(&tool)
            .map(|e| tsumugi_model::conversation::tools::counts(&e)),
        Some((1, 1))
    );
}

#[test]
fn an_unlinked_call_is_in_the_conversation_and_names_no_link() {
    let mut c = Collector::new("/w", "/home/me");
    let call = unlinked(json!({"type":"tool_use", "id":"t1", "name":"shell",
        "input":{"command":"curl https://given.example"}}));
    c.said("assistant", &Value::Null, json!([call]), &|_| false);
    c.said(
        "user",
        &Value::Null,
        json!([{"type":"tool_result", "tool_use_id":"t1",
            "content":[{"type":"text", "text":"https://printed.example"}]}]),
        &|_| false,
    );
    assert_eq!(targets(&c.links().urls), Vec::<&str>::new());
    let tool = c.messages().remove(0).tool.unwrap();
    assert_eq!(tool.name, "shell");
    assert_eq!(tool.output.as_deref(), Some("https://printed.example"));
}

fn numbered(n: usize, tag: &str) -> String {
    (0..n)
        .map(|i| format!("{tag} line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The diff a call opens to and the lines it counts, as a conversation view
/// reads them from the call it was sent.
fn drawn(call: &tsumugi_model::conversation::Tool) -> (Vec<tools::Change>, (usize, usize)) {
    let changes = tools::edit(call).expect("an edit");
    let counted = tools::counted(call, &changes);
    (changes, counted)
}

use tsumugi_model::conversation::{CUT, tools};

#[test]
fn a_long_claude_edit_and_write_keep_their_diff_and_exact_counts() {
    let mut c = Collector::new("/w", "/home/me");
    c.feed(
        &tool(
            "e",
            "Edit",
            json!({"file_path":"/w/a.rs", "old_string":numbered(500, "old"),
                "new_string":numbered(650, "new")}),
        ),
        &|_| false,
    );
    c.feed(
        &tool(
            "w",
            "Write",
            json!({"file_path":"/w/b.rs", "content":numbered(1200, "w")}),
        ),
        &|_| false,
    );
    let messages = c.messages();
    let edit = messages[0].tool.clone().unwrap();
    let write = messages[1].tool.clone().unwrap();
    for call in [&edit, &write] {
        assert!(call.input.chars().count() < 9_000, "the input is cut");
        serde_json::from_str::<serde_json::Value>(&call.input).expect("and still JSON");
        assert!(tools::edited_file(call).is_some());
    }
    let (changes, counted) = drawn(&edit);
    assert_eq!(counted, (650, 500));
    assert_eq!(changes.last(), Some(&tools::Change::Gap(CUT.into())));
    let (changes, counted) = drawn(&write);
    assert_eq!(counted, (1200, 0));
    assert_eq!(
        changes.first(),
        Some(&tools::Change::Added("w line 0".into()))
    );
    assert_eq!(changes.last(), Some(&tools::Change::Gap(CUT.into())));
}

#[test]
fn a_long_opencode_and_pi_edit_keep_their_diff_and_exact_counts() {
    let opencode = call_message(
        "o",
        "edit",
        &json!({"filePath":"/w/a.rs", "oldString":numbered(300, "o"),
            "newString":numbered(350, "p")}),
        None,
    );
    let pi = call_message(
        "p",
        "edit",
        &json!({"path":"/w/a.rs", "edits":[
            {"oldText":numbered(300, "o"), "newText":numbered(310, "p")},
            {"oldText":numbered(250, "q"), "newText":numbered(100, "r")}]}),
        None,
    );
    assert_eq!(drawn(&opencode.tool.unwrap()).1, (350, 300));
    assert_eq!(drawn(&pi.tool.unwrap()).1, (410, 550));
}

#[test]
fn an_edit_cut_short_is_still_a_diff_of_its_start() {
    let call = call_message(
        "e",
        "Edit",
        &json!({"file_path":"/w/a.rs", "old_string":numbered(400, "x"),
            "new_string":format!("{}\nadded", numbered(400, "x"))}),
        None,
    )
    .tool
    .unwrap();
    // The one line it adds lies past the cut, so the diff of its start has
    // none, while the count holds it.
    let (changes, counted) = drawn(&call);
    assert_eq!(counted, (1, 0));
    assert!(matches!(changes.first(), Some(tools::Change::Same(l)) if l == "x line 0"));
    assert_eq!(changes.last(), Some(&tools::Change::Gap(CUT.into())));
}

#[test]
fn compact_boundary_and_marked_summary_make_one_folded_card_with_the_full_text() {
    use tsumugi_model::conversation::runs::{self, Part};
    let mut c = Collector::new("/w", "/home/me");
    let body = "Summary of work so far.\n".repeat(300);
    c.take(
        &json!({"type":"system","subtype":"compact_boundary","content":"Conversation compacted",
        "compactMetadata":{"trigger":"auto","preTokens":381876,"postTokens":47963}}),
        &|_| false,
    );
    c.take(
        &json!({"type":"user","isCompactSummary":true,"isVisibleInTranscriptOnly":true,
        "timestamp":"2026-12-01T00:00:00.000Z","uuid":"s1",
        "message":{"role":"user","content":body}}),
        &|_| false,
    );
    c.feed(&user(json!(body)), &|_| false);
    let messages = c.messages();
    let parts = runs::parts(&messages);
    let [Part::Incoming(0, card), Part::Said(1, ordinary)] = parts.as_slice() else {
        panic!("only the marked summary should fold");
    };
    assert!(card.source.compaction);
    assert!(!card.source.kind.open());
    assert_eq!(card.source.sender, "Conversation compacted");
    assert_eq!(card.summary, "382k → 48k tokens");
    assert!(card.at_ms.is_some());
    assert!(card.preview.is_none());
    assert_eq!(card.body, body);
    assert_eq!(ordinary.text, body);
}
