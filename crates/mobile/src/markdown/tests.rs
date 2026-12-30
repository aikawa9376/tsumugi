use super::*;

fn blocks(text: &str) -> Vec<MarkdownBlock> {
    markdown(text.into())
}

fn spans(block: &MarkdownBlock) -> &[Span] {
    match &block.kind {
        BlockKind::Paragraph { spans } | BlockKind::Heading { spans, .. } => spans,
        other => panic!("not text: {other:?}"),
    }
}

fn plain(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

#[test]
fn markdown_is_read_into_headings_paragraphs_lists_quotes_tables_rules_and_code_blocks() {
    let read = blocks(
        "# Title\n\nSome words.\n\n- a\n- b\n\n> quoted\n\n---\n\n```rust\nfn main() {}\n```\n\n| h |\n|---|\n| c |\n",
    );
    let kinds: Vec<&str> = read
        .iter()
        .map(|b| match b.kind {
            BlockKind::Heading { .. } => "heading",
            BlockKind::Paragraph { .. } => "paragraph",
            BlockKind::Code { .. } => "code",
            BlockKind::Table { .. } => "table",
            BlockKind::Math { .. } => "math",
            BlockKind::Rule => "rule",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "heading",
            "paragraph",
            "paragraph",
            "paragraph",
            "paragraph",
            "rule",
            "code",
            "table"
        ]
    );
    assert!(matches!(read[0].kind, BlockKind::Heading { level: 1, .. }));
    assert_eq!(read[4].quote, 1);
    let BlockKind::Code { language, text } = &read[6].kind else {
        panic!();
    };
    assert_eq!(
        (language.as_deref(), text.as_str()),
        (Some("rust"), "fn main() {}")
    );
}

#[test]
fn emphasis_strong_text_strikethrough_inline_code_and_links_keep_their_style_in_a_span() {
    let read = blocks("a **b** *c* ~~d~~ `e` [f](https://x.dev/y) ***g***");
    let spans = spans(&read[0]);
    let by = |text: &str| {
        spans
            .iter()
            .find(|s| s.text == text)
            .unwrap_or_else(|| panic!("{text}: {spans:?}"))
    };
    assert_eq!(spans[0], plain("a "));
    assert!(by("b").bold && !by("b").italic);
    assert!(by("c").italic && !by("c").bold);
    assert!(by("d").strike);
    assert!(by("e").code);
    assert_eq!(by("f").link.as_deref(), Some("https://x.dev/y"));
    assert!(by("g").bold && by("g").italic);
}

#[test]
fn a_list_item_keeps_its_marker_and_its_depth_a_task_item_its_check_and_a_quote_its_depth() {
    let read = blocks("1. one\n2. two\n   - inner\n\n- [x] done\n- [ ] todo\n\n> a\n>\n> > b\n");
    let marks: Vec<(Option<&str>, u8, u8, String)> = read
        .iter()
        .map(|b| {
            (
                b.marker.as_deref(),
                b.indent,
                b.quote,
                spans(b).iter().map(|s| s.text.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        marks,
        [
            (Some("1."), 1, 0, "one".into()),
            (Some("2."), 1, 0, "two".into()),
            (Some("•"), 2, 0, "inner".into()),
            (Some("☑"), 1, 0, "done".into()),
            (Some("☐"), 1, 0, "todo".into()),
            (None, 0, 1, "a".into()),
            (None, 0, 2, "b".into()),
        ]
    );
}

#[test]
fn a_second_paragraph_in_an_item_has_no_marker_and_a_code_block_in_one_keeps_its_depth() {
    let read = blocks("- first\n\n  second\n\n  ```sh\n  ls\n  ```\n- next\n");
    assert_eq!(
        read.iter()
            .map(|b| (b.marker.as_deref(), b.indent))
            .collect::<Vec<_>>(),
        [(Some("•"), 1), (None, 1), (None, 1), (Some("•"), 1)]
    );
}

#[test]
fn a_table_keeps_its_alignment_header_and_rows() {
    let read = blocks("| a | b | c |\n|:--|:-:|--:|\n| 1 | **2** | 3 |\n| 4 | 5 | 6 |\n");
    let BlockKind::Table {
        align,
        header,
        rows,
    } = &read[0].kind
    else {
        panic!("{:?}", read[0]);
    };
    assert_eq!(
        align,
        &[ColumnAlign::Start, ColumnAlign::Center, ColumnAlign::End]
    );
    assert_eq!(header.cells.len(), 3);
    assert_eq!(header.cells[1].spans, [plain("b")]);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].cells[1].spans[0].bold);
}

#[test]
fn text_that_is_not_markdown_stays_as_written() {
    assert_eq!(blocks(""), []);
    let read = blocks("just words\nover two lines");
    assert_eq!(spans(&read[0]), [plain("just words over two lines")]);
    let read = blocks("a <b>tag</b> & 1 < 2");
    assert_eq!(
        spans(&read[0])
            .iter()
            .map(|s| s.text.as_str())
            .collect::<String>(),
        "a <b>tag</b> & 1 < 2"
    );
}

#[test]
fn a_bare_web_address_in_text_is_a_link() {
    let read =
        blocks("See https://example.com/a?b=1, and (http://x.dev/y). Not xhttps://no or https://");
    let spans = spans(&read[0]);
    let links: Vec<_> = spans.iter().filter_map(|s| s.link.as_deref()).collect();
    assert_eq!(links, ["https://example.com/a?b=1", "http://x.dev/y"]);
    assert_eq!(
        spans.iter().map(|s| s.text.as_str()).collect::<String>(),
        "See https://example.com/a?b=1, and (http://x.dev/y). Not xhttps://no or https://"
    );
}

#[test]
fn an_address_inside_a_link_or_code_is_not_linked_again() {
    let read = blocks("[https://a.dev](https://b.dev) and `https://c.dev`");
    let spans = spans(&read[0]);
    assert_eq!(spans[0].link.as_deref(), Some("https://b.dev"));
    assert!(spans.iter().find(|s| s.code).unwrap().link.is_none());
}

#[test]
fn issue_numbers_survive_inline_styles_but_stay_out_of_code_blocks_and_links() {
    let blocks = markdown(
        "**#12** or `#19`, but **foo**#12 or https://x/#12 or [#19](https://x).\n\n```\n#19\n```"
            .into(),
    );
    let BlockKind::Paragraph { spans } = &blocks[0].kind else {
        panic!("expected a paragraph");
    };
    let found: Vec<_> = spans
        .iter()
        .filter_map(|span| span.issue_number.map(|n| (n, span.bold, span.code)))
        .collect();
    assert_eq!(found, [(12, true, false), (19, false, true)]);
    assert!(matches!(&blocks[1].kind, BlockKind::Code { text, .. } if text.trim() == "#19"));
}

/// The codes linked in the one paragraph `text` is, an ended one's marked
/// with `-`; the words themselves are never changed.
fn sessions(text: &str) -> Vec<String> {
    let known = SessionCodes {
        running: vec!["f9vu".into(), "test".into()],
        ended: vec!["j2sd".into(), "card".into()],
    };
    markdown(text.into())
        .into_iter()
        .flat_map(|block| match block.kind {
            BlockKind::Paragraph { spans } => {
                let words =
                    |spans: &[Span]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
                let linked = session_links(spans.clone(), known.clone());
                assert_eq!(words(&linked), words(&spans));
                linked
            }
            _ => Vec::new(),
        })
        .filter_map(|span| {
            let link = span.session?;
            assert_eq!(link.code, span.text);
            Some(format!(
                "{}{}",
                if link.ended { "-" } else { "" },
                link.code
            ))
        })
        .collect()
}

#[test]
fn a_running_session_s_code_links_wherever_it_is_said_and_an_ended_one_s_only_alone_in_code() {
    assert_eq!(
        sessions("Ask f9vu, `f9vu`, **f9vu** or `session show f9vu`"),
        ["f9vu"; 4]
    );
    assert_eq!(
        sessions("j2sd, a card, `the card` and `j2sd` but f9vu"),
        ["-j2sd", "f9vu"]
    );
}

#[test]
fn words_links_addresses_paths_and_code_blocks_are_no_session() {
    for text in [
        "rust and k7f3 are no session",
        "```\nf9vu\n```",
        "[f9vu](https://a.dev)",
        "https://a.dev/f9vu and www.a.dev/f9vu",
        "src/test/a.rs test.rs `src/test/a.rs` `--test`",
        "f9**vu** and x**f9vu**",
    ] {
        assert_eq!(sessions(text), [""; 0], "{text}");
    }
    let spans = vec![Span::default()];
    assert_eq!(session_links(spans.clone(), SessionCodes::default()), spans);
}

#[test]
fn alerts_cover_the_whole_quote_and_stop_at_its_end() {
    for (name, kind) in [
        ("NOTE", AlertKind::Note),
        ("TIP", AlertKind::Tip),
        ("IMPORTANT", AlertKind::Important),
        ("WARNING", AlertKind::Warning),
        ("CAUTION", AlertKind::Caution),
    ] {
        let read = blocks(&format!("> [!{name}]\n> first\n>\n> second\n\noutside"));
        assert_eq!(read[0].alert, Some(MarkdownAlert { kind, blocks: 2 }));
        assert_eq!(spans(&read[0]), &[plain("first")]);
        assert!(read[1..].iter().all(|block| block.alert.is_none()));
    }
    assert!(blocks("> [!OTHER]\n> text")[0].alert.is_none());
}

#[test]
fn checked_tasks_strike_their_prose_without_crossing_into_nested_items() {
    let read = blocks("- [x] **done**\n  - [ ] pending\n- ordinary");
    assert_eq!(read[0].checked, Some(true));
    assert!(spans(&read[0])[0].strike);
    assert_eq!(read[1].checked, Some(false));
    assert!(!spans(&read[1])[0].strike);
    assert_eq!(read[2].checked, None);
}

#[test]
fn formulas_stay_whole_and_display_math_splits_prose() {
    let read = blocks(r"see \(x #12\) then $$y$$ here");
    let formula = &spans(&read[0])[1];
    assert!(formula.math);
    assert_eq!(formula.text, "x #12");
    assert_eq!(formula.issue_number, None);
    assert!(matches!(&read[1].kind, BlockKind::Math { tex } if tex == "y"));
    assert_eq!(spans(&read[2])[0].text, " here");
    assert!(matches!(&blocks("```math\nz\n```")[0].kind, BlockKind::Math { tex } if tex == "z"));
}
