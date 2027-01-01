use super::document::*;

#[test]
fn a_backwards_selection_spans_unpainted_messages_and_preserves_unicode() {
    let rows = ["aあ", "🦊", "b終"];
    assert_eq!(copy(3, (2, 1), (0, 1), |i| rows[i].into()), "あ\n🦊\nb");
}

#[test]
fn selecting_everything_includes_the_unseen_middle() {
    let text = copy(20001, (0, 0), (20000, usize::MAX), |i| i.to_string());
    assert_eq!(text.lines().count(), 20001);
    assert!(text.ends_with("20000"));
}

#[test]
fn markdown_preserves_code_and_separates_cells() {
    let doc = parse("# Hello\n\n|A|B|\n|-|-|\n|あ|い|\n\n```\n# literal\n```");
    assert_eq!(doc.text, "Hello\nA\tB\nあ\tい\n# literal");
}

#[test]
fn recalling_prompts_restores_the_unfinished_draft() {
    let mut history = super::prompt::History::default();
    history.sent("first".into());
    let mut draft = "unfinished".to_string();
    history.move_by(&mut draft, true);
    assert_eq!(draft, "first");
    history.move_by(&mut draft, false);
    assert_eq!(draft, "unfinished");
}

#[test]
fn failed_sends_keep_the_text_and_images() {
    use super::prompt::Editor;
    let mut e = Editor::default();
    e.text = "retry".into();
    e.images.push("a.png".into());
    e.finish(tsumugi_protocol::Answer::Failed {
        text: "offline".into(),
    });
    assert_eq!(e.text, "retry");
    assert_eq!(e.images.len(), 1);
    e.finish(tsumugi_protocol::Answer::Done);
    assert!(e.text.is_empty() && e.images.is_empty());
}

#[test]
fn replacing_an_image_changes_its_layout_key() {
    use tsumugi_protocol::MessagePictures;
    let path = std::path::PathBuf::from("x.png");
    let mut p = MessagePictures {
        message: 4,
        paths: vec![path.clone()],
        stamps: Default::default(),
    };
    let old = super::thumb::keys(std::slice::from_ref(&p), 4);
    p.stamps.insert(path, 7);
    assert_ne!(old, super::thumb::keys(&[p], 4));
}

#[test]
fn select_all_requests_the_omitted_prefix_once() {
    assert_eq!(super::view::whole(19801, 200), Some(20001));
    assert_eq!(super::view::whole(0, 20001), None);
}

#[test]
fn a_fresh_project_history_still_restores_the_draft() {
    let mut e = super::prompt::Editor::default();
    e.text = "draft".into();
    e.recall(true, vec!["old".into(), "last".into()]);
    assert_eq!(e.text, "last");
    e.recall(false, vec!["old".into(), "last".into()]);
    assert_eq!(e.text, "draft");
}

#[test]
fn conversation_motion_does_not_take_modified_letters() {
    use eframe::egui::{Key, Modifiers};
    assert!(super::motion(Key::J, Modifiers::NONE));
    assert!(super::motion(Key::K, Modifiers::NONE));
    assert!(!super::motion(Key::J, Modifiers::CTRL));
}

#[test]
fn core_prompt_focus_holds_keys_after_a_click_blurs_the_field() {
    use tsumugi_core::content::Area;
    assert!(super::holds(Area::Prompt, false));
    assert!(super::holds(Area::Console, true));
    assert!(!super::holds(Area::Console, false));
}
fn pressed(key: eframe::egui::Key) -> eframe::egui::Event {
    eframe::egui::Event::Key {
        key,
        physical_key: None,
        modifiers: Default::default(),
        pressed: true,
        repeat: false,
    }
}

#[test]
fn escape_leaves_the_prompt_even_when_egui_has_already_blurred() {
    use tsumugi_core::content::Area;
    let escape = pressed(eframe::egui::Key::Escape);
    assert!(super::leave(Area::Prompt, &escape));
    assert!(!super::leave(Area::Console, &escape));
}
#[test]
fn confirming_preedit_never_submits_even_if_enter_leads_the_batch() {
    use eframe::egui::{Event, ImeEvent, Key};
    let mut guard = crate::input::Input::default();
    let now = std::time::Instant::now();
    let enter = pressed(Key::Enter);
    let preedit = Event::Ime(ImeEvent::Preedit {
        text: "かんじ".into(),
        active_range_chars: None,
    });
    let mut batch = vec![enter.clone(), preedit.clone()];
    guard.guard(&mut batch, now);
    assert_eq!(batch, [preedit]);
    let mut next = vec![enter.clone()];
    guard.guard(&mut next, now);
    assert!(next.is_empty());
    let commit = Event::Ime(ImeEvent::Commit("漢字".into()));
    let mut last = vec![commit.clone(), enter];
    guard.guard(&mut last, now);
    assert_eq!(last, [commit]);
}

#[test]
fn user_turns_use_the_reading_column_after_the_indent() {
    assert_eq!(super::rows::column(1320.), 912.);
    assert_eq!(super::rows::column(500.), 452.);
    assert_eq!(super::rows::user_width(500.), 484.);
    assert_eq!(super::rows::user_width(8.), 1.);
}
#[test]
fn tools_share_a_fold_until_the_assistant_speaks() {
    use tsumugi_model::conversation::{Message, Role, Tool};
    let mut m = Message {
        role: Role::Assistant,
        text: String::new(),
        at_ms: None,
        thinking: false,
        narration: false,
        turn_error: false,
        incoming: None,
        tool: Some(Tool {
            id: "x".into(),
            name: "Read".into(),
            summary: "b.png".into(),
            input: "{}".into(),
            output: Some("ok".into()),
            failed: false,
            lines: None,
        }),
    };
    let call = m.clone();
    m.tool = None;
    m.text = "done".into();
    let messages = [call.clone(), call.clone(), m, call];
    let mut groups = super::rows::Groups::default();
    assert_eq!(groups.at(&messages, 1, false).unwrap().range, 0..2);
    assert!(groups.at(&messages, 2, false).is_none());
    assert_eq!(groups.at(&messages, 3, false).unwrap().range, 3..4);
}

#[test]
fn inline_ranges_follow_list_markers_and_multibyte_text() {
    let d = parse(
        "- **太字** and `code`\n  - [詳細](https://example.org)\n  - [unsafe](file:///etc/passwd)",
    );
    assert!(d.text.contains("  ◦ 詳細"));
    assert!(
        d.spans
            .iter()
            .any(|s| s.bold && &d.text[s.bytes.clone()] == "太字")
    );
    assert!(
        d.spans
            .iter()
            .any(|s| s.code && &d.text[s.bytes.clone()] == "code")
    );
    assert_eq!(
        d.spans
            .iter()
            .filter_map(|s| s.url.as_deref())
            .collect::<Vec<_>>(),
        ["https://example.org"]
    );
}

#[test]
fn the_prompt_grows_from_its_configured_minimum_to_its_limit() {
    assert_eq!(super::prompt::rows(1, 3, 12), 3);
    assert_eq!(super::prompt::rows(6, 3, 12), 6);
    assert_eq!(super::prompt::rows(30, 3, 12), 12);
}

#[test]
fn completion_keeps_the_words_before_a_mention() {
    assert_eq!(
        super::complete::token("日本語 @src"),
        Some(("日本語 ", "@src"))
    );
    assert_eq!(super::complete::token("/review"), Some(("", "/review")));
    assert_eq!(super::complete::token("email@host"), None);
    assert_eq!(super::complete::token("see #12"), Some(("see ", "#12")));
    assert_eq!(super::complete::token("# "), None);
    assert_eq!(super::complete::token("##"), None);
}

#[test]
fn digits_choose_answers_only_without_modifiers() {
    use eframe::egui::{Key, Modifiers};
    assert_eq!(super::prompt::digit(Key::Num2, Modifiers::NONE), Some(2));
    assert_eq!(super::prompt::digit(Key::Num2, Modifiers::CTRL), None);
    assert_eq!(super::prompt::digit(Key::Num0, Modifiers::NONE), None);
}

#[test]
fn enter_is_a_new_line_and_ctrl_enter_or_ctrl_s_sends() {
    use eframe::egui::{Context, Event, Key, Modifiers, RawInput};
    let sends = |key, modifiers| {
        let ctx = Context::default();
        let mut sent = false;
        let mut output = ctx.run_ui(
            RawInput {
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ui| sent |= ui.ctx().input_mut(super::prompt::sends),
        );
        output.textures_delta.clear();
        sent
    };
    assert!(!sends(Key::Enter, Modifiers::NONE));
    assert!(!sends(Key::Enter, Modifiers::SHIFT));
    assert!(sends(Key::Enter, Modifiers::CTRL));
    assert!(sends(Key::S, Modifiers::CTRL));
}

#[test]
fn a_list_keeps_its_depth_and_mark_beside_the_text() {
    let doc = parse("1. one\n   - two `x`\n\nend");
    assert_eq!(doc.text, "1. one\n  ◦ two x\nend");
    assert_eq!(doc.lists.get(&0), Some(&(1, "1. ".len())));
    assert_eq!(doc.lists.get(&1), Some(&(2, "  ◦ ".len())));
    assert_eq!(doc.lists.get(&2), None);
}

#[test]
fn a_link_opens_a_page_or_a_file_and_nothing_else() {
    let dir = std::path::Path::new("/r");
    let file = |p: &str| Some(Target::File(p.into()));
    assert_eq!(
        target("https://a.b/c#d", dir),
        Some(Target::Web("https://a.b/c#d".into()))
    );
    assert_eq!(target("/r/a.rs:12", dir), file("/r/a.rs"));
    assert_eq!(target("/etc/passwd", dir), None);
    assert_eq!(target("../a.rs", dir), None);
    assert_eq!(target("issue:7", dir), Some(Target::Issue(7)));
    assert_eq!(target("src/a.rs#L3", dir), file("/r/src/a.rs"));
    assert_eq!(target("mailto:a@b", dir), None);
    assert_eq!(target("#part", dir), None);
}

#[test]
fn a_known_issue_s_number_is_a_link_also_in_code_but_not_in_a_block() {
    let mut doc = parse("#7 `#7` **see #7** #8 [#7](https://a.b)\n\n```\n#7\n```");
    doc.link_issues(&[7].into());
    let linked: Vec<_> = doc
        .spans
        .iter()
        .filter_map(|s| {
            Some((
                &doc.text[s.bytes.clone()],
                s.bold,
                s.code,
                s.url.as_deref()?,
            ))
        })
        .collect();
    assert_eq!(
        linked,
        [
            ("#7", false, false, "issue:7"),
            ("#7", false, true, "issue:7"),
            ("#7", true, false, "issue:7"),
            ("#7", false, false, "https://a.b"),
        ]
    );
    assert!(doc.spans.is_sorted_by_key(|s| s.bytes.start));
}

#[test]
fn attachments_keep_tab_and_enter_in_the_prompt() {
    let mut editor = super::prompt::Editor::default();
    editor.text = "   ".into();
    assert!(editor.empty());
    editor.images.push("photo.png".into());
    assert!(!editor.empty());
    editor.images.clear();
    editor.text = "@src".into();
    assert!(!editor.empty());
}

#[test]
fn attachments_keep_their_order_without_duplicates() {
    let mut editor = super::prompt::Editor::default();
    editor.attach(vec!["b.png".into(), "a.png".into(), "b.png".into()]);
    assert_eq!(
        editor.images,
        vec![std::path::PathBuf::from("b.png"), "a.png".into()]
    );
}

#[test]
fn a_side_chat_cannot_consume_later_edits() {
    let mut e = super::prompt::Editor::default();
    e.text.push_str("first");
    let taken = e.taken();
    e.text.push_str(" second");
    e.consume_side(taken);
    assert_eq!(e.text, "first second");
}

#[test]
fn writing_waits_for_the_new_tabs_first_frame() {
    let editors = super::Editors::default();
    let tab = tsumugi_core::content::Tab::Session(Default::default(), "new".into());
    editors.start(Some(&tab));
    assert!(editors.tabs.borrow()[&tab].start_writing);
}

#[test]
fn thread_padding_precedes_the_optional_earlier_control() {
    assert_eq!(super::view::prefix(0, 0), 24.);
    assert_eq!(super::view::prefix(100, 1), 0.);
    assert_eq!(super::view::prefix(100, 0), 66.);
}

#[test]
fn mermaid_and_formulas_parse_and_preserve_source_for_copy() {
    let source = concat!(
        "Energy $E = mc^2$ and \\(a + b\\).\n\n",
        "$$\n\\sum_{i=1}^n i\n$$\n\n",
        "\\[x^2 + y^2 = z^2\\]\n\n",
        "```mermaid\ngraph TD;\nA-->B;\n```\n",
    );
    let doc = parse(source);
    let math_spans: Vec<_> = doc
        .spans
        .iter()
        .filter(|s| s.math)
        .map(|s| &doc.text[s.bytes.clone()])
        .collect();
    assert_eq!(math_spans, ["E = mc^2", "a + b"]);
    let rows: Vec<_> = doc
        .rows
        .iter()
        .map(|(r, style)| (*style, &doc.text[r.clone()]))
        .collect();
    assert_eq!(
        rows,
        [
            (Style::Body, "Energy E = mc^2 and a + b."),
            (Style::Math, "\\sum_{i=1}^n i"),
            (Style::Math, "x^2 + y^2 = z^2"),
            (Style::Mermaid, "graph TD;\nA-->B;"),
        ]
    );
    // Copying a selection over the message returns the exact sources.
    let copied = copy(1, (0, 0), (0, usize::MAX), |_| doc.text.clone());
    assert!(copied.contains("E = mc^2"));
    assert!(copied.contains("\\sum_{i=1}^n i"));
    assert!(copied.contains("graph TD;\nA-->B;"));
}

#[test]
fn issue_numbers_inside_formulas_and_mermaid_are_not_linked() {
    let mut doc = parse("See #7 and $#7$ and:\n\n```mermaid\ngraph TD;\nA[#7]-->B;\n```");
    doc.link_issues(&[7].into());
    let linked: Vec<_> = doc
        .spans
        .iter()
        .filter_map(|s| s.url.as_deref().map(|u| (&doc.text[s.bytes.clone()], u)))
        .collect();
    assert_eq!(linked, [("#7", "issue:7")]);
}

#[test]
fn work_groups_keep_incoming_errors_plans_questions_and_progress_separate() {
    use tsumugi_model::conversation::{Message, Role, Tool, incoming};
    let tool = |name: &str, input: &str| Message {
        role: Role::Assistant,
        text: String::new(),
        at_ms: None,
        thinking: false,
        narration: false,
        turn_error: false,
        incoming: None,
        tool: Some(Tool {
            id: "1".into(),
            name: name.into(),
            summary: String::new(),
            input: input.into(),
            output: Some("ok".into()),
            failed: false,
            lines: None,
        }),
    };
    let read = tool("Read", r#"{"file_path":"a.rs"}"#);
    let plan = tool(
        "TodoWrite",
        r#"{"todos":[{"content":"Step 1","status":"completed"},{"content":"Step 2","status":"in_progress"}]}"#,
    );
    let asked = tool(
        "AskUserQuestion",
        r#"{"questions":[{"question":"Pick one?","header":"Choice","options":[{"label":"Yes","description":"go"}],"multiSelect":false}]}"#,
    );
    let notice = incoming::parse(&incoming::slack("alice", "hello"), None).unwrap();
    let mut err = Message {
        role: Role::Assistant,
        text: "rate limited".into(),
        at_ms: None,
        thinking: false,
        narration: false,
        turn_error: true,
        incoming: None,
        tool: None,
    };
    let mut progress = err.clone();
    progress.turn_error = false;
    progress.thinking = true;
    progress.narration = true;
    progress.text = "Checking files".into();
    err.text = "rate limited".into();

    let messages = [read.clone(), notice, err, plan, asked, progress, read];
    let mut groups = super::rows::Groups::default();
    assert_eq!(groups.at(&messages, 0, false).unwrap().range, 0..1);
    assert!(groups.at(&messages, 0, false).unwrap().single);
    for idx in 1..=5 {
        assert!(groups.at(&messages, idx, false).is_none(), "index {idx}");
    }
    assert_eq!(groups.at(&messages, 6, false).unwrap().range, 6..7);
}

#[test]
fn tool_detail_formats_edits_as_diff_rows_and_failed_output_as_error() {
    use tsumugi_model::conversation::Tool;
    let edit = Tool {
        id: "e".into(),
        name: "Edit".into(),
        summary: "src/lib.rs".into(),
        input: r#"{"file_path":"src/lib.rs","old_string":"old","new_string":"new"}"#.into(),
        output: Some("failed to apply".into()),
        failed: true,
        lines: None,
    };
    let doc = tool_detail(&edit, false);
    assert!(doc.rows.iter().any(|(_, s)| *s == Style::DiffRemoved));
    assert!(doc.rows.iter().any(|(_, s)| *s == Style::DiffAdded));
    assert!(
        doc.rows
            .iter()
            .any(|(r, s)| *s == Style::Label && &doc.text[r.clone()] == "Error")
    );
}

#[test]
fn incoming_doc_truncates_after_twelve_lines_until_expanded() {
    use tsumugi_model::conversation::incoming;
    let body = vec!["line"; 15].join("\n");
    let msg = incoming::parse(&incoming::slack("bob", &body), None).unwrap();
    let (short, has_more) = incoming_doc(&msg, false);
    assert!(has_more);
    assert_eq!(short.text.lines().count(), 12);
    let (full, has_more_full) = incoming_doc(&msg, true);
    assert!(has_more_full);
    assert_eq!(full.text.lines().count(), 15);
}

#[test]
fn secret_question_deny_picks_option_one_as_an_answer() {
    let read = tsumugi_protocol::QuestionRead {
        wait: 7,
        secrets: vec!["TOKEN".into()],
        questions: vec![tsumugi_protocol::ChoiceQuestion {
            header: String::new(),
            text: "Need secret".into(),
            multiple: false,
            allows_own: false,
            options: vec![tsumugi_protocol::ChoiceOption {
                label: "Deny".into(),
                about: String::new(),
            }],
        }],
    };
    let ask = super::prompt::test_deny_ask("s1", tsumugi_model::Agent::Generic, &read);
    assert!(matches!(
        ask,
        Some(tsumugi_protocol::Ask::AnswerQuestions {
            session,
            wait: 7,
            replies,
            ..
        }) if session == "s1" && replies.len() == 1 && replies[0].picked == [1]
    ));
}

#[test]
fn showing_a_prompt_preserves_the_draft_and_resets_recall() {
    use tsumugi_core::{content::Tab, effect::Effect, state::ViewState};
    let editors = super::Editors::default();
    let view = ViewState::default();
    let tab = Tab::Session(Default::default(), "a".into());
    editors.add(&tab, "draft");
    editors
        .tabs
        .borrow_mut()
        .get_mut(&tab)
        .unwrap()
        .recall(true, vec!["first".into(), "second".into()]);
    assert!(editors.effect(&view, &Effect::PromptShow(Some(tab.clone()))));
    let mut all = editors.tabs.borrow_mut();
    let e = all.get_mut(&tab).unwrap();
    assert_eq!(e.text, "second");
    e.recall(true, vec![]);
    assert_eq!(e.text, "second");
}

#[test]
fn completion_can_arrive_before_the_prompt_has_a_field() {
    use tsumugi_core::{content::Tab, effect::Effect, state::ViewState};
    let editors = super::Editors::default();
    let mut view = ViewState::default();
    let tab = Tab::Session(Default::default(), "a".into());
    view.content.windows.open_tab(tab.clone());
    for path in ["a", "b"] {
        assert!(editors.effect(&view, &Effect::PromptRoot(Some(path.into()))));
    }
    assert_eq!(editors.tabs.borrow()[&tab].completion.len(), 1);
}

#[test]
fn a_send_without_a_destination_retains_the_prompt() {
    use tsumugi_core::{effect::Effect, msg::Msg};
    let mut out = vec![];
    assert!(
        super::part()
            .effect(
                &crate::client::State::default(),
                Effect::SendPrompt(Default::default()),
                &mut out
            )
            .is_none()
    );
    assert!(matches!(out.as_slice(), [Msg::PromptRetained]));
}

#[test]
fn taking_an_absent_prompt_releases_the_send() {
    use tsumugi_core::{effect::Effect, msg::Msg};
    let mut out = vec![];
    assert!(
        super::part()
            .effect(
                &crate::client::State::default(),
                Effect::TakePrompt,
                &mut out
            )
            .is_none()
    );
    assert!(matches!(out.as_slice(), [Msg::PromptEmpty]));
}

/// Presses at `at` in a window that draws `show`, and gives what it asks for.
fn press_in(
    at: eframe::egui::Pos2,
    mut show: impl FnMut(&mut eframe::egui::Ui, &mut crate::sidebar::Draw<'_>),
) -> Vec<tsumugi_core::msg::Msg> {
    use eframe::egui::{Context, Event, Modifiers, PointerButton, RawInput, Rect, pos2};
    let (state, ctx) = (crate::client::State::default(), Context::default());
    let theme = crate::theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
    crate::theme::fonts(&ctx);
    let mut pictures = crate::pictures::Pictures::default();
    let mut out = Vec::new();
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for events in [
        vec![],
        vec![Event::PointerMoved(at)],
        vec![button(true)],
        vec![button(false)],
        vec![],
    ] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(pos2(0., 0.), pos2(800., 600.))),
            events,
            ..RawInput::default()
        };
        let mut drawn = ctx.run_ui(input, |ui| {
            let mut draw = crate::sidebar::Draw {
                state: &state,
                gpu: None,
                theme: &theme,
                pictures: &mut pictures,
                out: &mut out,
            };
            show(ui, &mut draw);
        });
        drawn.textures_delta.clear();
    }
    out
}

#[test]
fn a_press_beside_the_field_has_the_prompt_take_what_is_typed() {
    use tsumugi_core::{content::Area, msg::Msg};
    let tab = tsumugi_core::content::Tab::draft(tsumugi_model::EnvironmentId::default(), "/work");
    // The dock takes clicks right up to the bottom of the pane.
    let out = press_in(eframe::egui::pos2(400., 597.), |ui, draw| {
        super::prompt(ui, 1, &tab, draw);
    });
    assert!(out.iter().any(|m| matches!(m, Msg::Focus(Area::Prompt))));
}

#[test]
fn a_queue_is_counted_until_it_is_opened() {
    let queue = tsumugi_core::prompt::queue::QueueCard {
        queued: (0..30).map(|n| format!("message {n}\nand more")).collect(),
        take_ids: vec![],
        side_chats: vec![],
        send_now: true,
        note: "Taken in later.".into(),
        sending: false,
        failed: None,
    };
    let tab = tsumugi_core::content::Tab::Session(Default::default(), "s".into());
    let mut editor = super::prompt::Editor::default();
    let folded = editor.band_height();
    press_in(eframe::egui::pos2(60., 20.), |ui, draw| {
        editor.queue(ui, draw, &tab, queue.clone());
    });
    let open = editor.band_height();
    assert!(open > folded + 90. && open < folded + 140., "{open}");
}

#[test]
fn console_drop_reaches_above_the_prompt_but_stays_in_the_pane() {
    use eframe::egui::{Context, Event, RawInput, Rect, pos2};
    let ctx = Context::default();
    let mut output = ctx.run_ui(
        RawInput {
            events: vec![Event::PointerMoved(pos2(60., 50.))],
            ..Default::default()
        },
        |ui| {
            let pane = Rect::from_min_max(pos2(10., 10.), pos2(300., 400.));
            assert!(super::drop_target(ui, pane, false));
            assert!(!super::drop_target(ui, pane, true));
            assert!(!super::drop_target(ui, pane.with_min_y(300.), false));
        },
    );
    output.textures_delta.clear();
}

#[test]
fn the_empty_page_keeps_its_prompt_and_attachments_across_tab_changes() {
    use tsumugi_core::{content::Tab, effect::Effect};
    let mut state = crate::client::State::default();
    state.editors.editor(None).text = "unfinished".into();
    state.editors.attach(None, vec!["photo.png".into()]);
    let tab = Tab::Session(Default::default(), "other".into());
    state.view.content.windows.open_tab(tab.clone());
    state.editors.add(&tab, "separate");
    state.view.content.windows.close_tab();
    state
        .editors
        .effect(&state.view, &Effect::PromptRoot(Some("/scratch".into())));
    let editor = state.editors.editor(state.view.content.active());
    assert_eq!(editor.text, "unfinished");
    assert_eq!(editor.images, [std::path::PathBuf::from("photo.png")]);
    assert_eq!(editor.completion.len(), 1);
}

#[test]
fn a_scratch_send_moves_the_prompt_once_with_the_chosen_options() {
    use tsumugi_core::{
        content::{DraftOptions, Tab, options_of},
        msg::Msg,
    };
    let mut state = crate::client::State::default();
    state.view.config.scratch = "/scratch".into();
    let env = state.view.hosts.environment.clone();
    let options = DraftOptions {
        preset: None,
        profile: Some("codex".parse().unwrap()),
        model: Some("chosen".into()),
        effort: Some("high".into()),
        permissions: tsumugi_model::AgentPermissions::ReadOnly,
    };
    state
        .view
        .content
        .drafts
        .next
        .insert(env.clone(), options.clone());
    state.editors.editor(None).text = "go".into();
    state.editors.attach(None, vec!["notes.txt".into()]);
    tsumugi_core::update::step(&mut state.view, Msg::PromptSend);
    let taken = state.editors.editor(None).taken();
    state.dispatch(Msg::PromptTaken(Box::new(taken.clone())));
    let tab = state.view.content.active().cloned();
    assert!(
        matches!(&tab, Some(Tab::Draft { worktree, .. }) if worktree == &state.view.config.scratch)
    );
    assert_eq!(options_of(&state.view.content, &env, tab.as_ref()), options);
    assert!(state.editors.editor(None).empty());
    assert_eq!(state.editors.editor(tab.as_ref()).taken(), taken);
    state.dispatch(Msg::PromptTaken(Box::new(taken.clone())));
    assert_eq!(state.view.content.active(), tab.as_ref());
    assert!(state.view.prompt.is_sending());
    state.dispatch(Msg::ComposeLapsed(1));
    assert!(!state.view.prompt.is_sending());
    assert_eq!(state.editors.editor(tab.as_ref()).taken(), taken);
}

#[test]
fn a_disconnected_scratch_send_keeps_the_prompt_on_the_empty_page() {
    use tsumugi_core::msg::Msg;
    let mut state = crate::client::State::default();
    state.view.config.scratch = "/scratch".into();
    state.parts.get_mut().push(super::part());
    state.editors.editor(None).text = "retry".into();
    state.dispatch(Msg::PromptSend);
    assert!(state.view.content.active().is_none());
    assert!(!state.view.prompt.is_sending());
    assert_eq!(state.editors.editor(None).text, "retry");
}

#[test]
fn pressing_the_empty_page_dock_focuses_the_prompt() {
    use tsumugi_core::{content::Area, msg::Msg};
    let out = press_in(eframe::egui::pos2(400., 597.), |ui, draw| {
        super::scratch_prompt(ui, draw);
    });
    assert!(out.iter().any(|m| matches!(m, Msg::Focus(Area::Prompt))));
    assert!(!out.iter().any(|m| matches!(m, Msg::WindowFocus(_))));
}

#[test]
fn compaction_opens_in_full_without_a_second_expansion() {
    use tsumugi_model::conversation::incoming;
    let body = vec!["line"; 15].join("\n");
    let mut msg = incoming::parse(&incoming::schedule(&body), None).unwrap();
    msg.incoming.as_mut().unwrap().compaction = true;
    let (full, more) = incoming_doc(&msg, false);
    assert!(!more);
    assert!(full.text.contains("line"));
}

#[test]
fn refused_queued_edit_preserves_the_latest_text_in_the_draft() {
    use tsumugi_core::{content::Tab, msg::Msg};
    let tab = Tab::Session(Default::default(), "a".into());
    let messages = super::prompt::edited(
        tab.clone(),
        "new".into(),
        tsumugi_protocol::Answer::Failed {
            text: "already sent".into(),
        },
    );
    assert!(
        matches!(&messages[..],[Msg::Notice(_),Msg::AppendQueued(target,text)] if target==&tab && text=="new")
    );
    assert!(super::prompt::edited(tab, "new".into(), tsumugi_protocol::Answer::Done).is_empty());
}

#[test]
fn the_first_insert_key_waits_for_the_field_and_is_cancelled_on_leave() {
    let editors = super::Editors::default();
    let view = tsumugi_core::state::ViewState::default();
    let key = tsumugi_core::effect::Effect::PromptKey(tsumugi_model::Key::new("i"));
    assert!(editors.effect(&view, &key));
    assert_eq!(editors.editor(None).pending_keys, [key]);
    editors.stop(None);
    assert!(editors.editor(None).pending_keys.is_empty());
}

#[test]
fn a_press_on_a_shortened_line_finds_the_same_letter_in_the_whole_message() {
    let whole = "  直す\n\nthe  line";
    for (short, at) in [(0, 2), (1, 3), (2, 4), (3, 6), (7, 11), (11, 15), (99, 15)] {
        assert_eq!(super::prompt::unshortened(whole, short), at, "{short}");
    }
}

#[test]
fn inserting_an_issue_replaces_the_plain_fields_unicode_selection() {
    use eframe::egui::{
        self,
        text::{CCursor, CCursorRange},
    };
    let ctx = egui::Context::default();
    let id = egui::Id::unique("issue field");
    let mut state = egui::text_edit::TextEditState::default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(3), CCursor::new(1))));
    state.store(&ctx, id);
    let mut text = "前ab後".to_owned();
    super::insert_issue(&ctx, id, &mut text, "#12");
    assert_eq!(text, "前 #12 後");
}
