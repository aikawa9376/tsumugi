use super::*;

#[test]
fn picture_keeps_its_proportions_at_fit_and_zoom() {
    let image = egui::vec2(800., 400.);
    let room = egui::vec2(600., 200.);
    assert_eq!(fit(image, room, Zoom::FIT), egui::vec2(400., 200.));
    assert_eq!(
        fit(image, room, Zoom::FIT.zoom_in()),
        egui::vec2(500., 250.)
    );
}

#[test]
fn log_opens_on_the_error_or_the_tail() {
    assert_eq!(log_offset(Some(10), 20., 100.), 150.);
    assert_eq!(log_offset(Some(1), 20., 100.), 0.);
    assert_eq!(log_offset(None, 20., 100.), f32::MAX);
}

#[test]
fn markdown_zoom_scales_body_text_within_bounds() {
    assert_eq!(markdown_size(Zoom::FIT), 15.);
    assert!(markdown_size(Zoom::FIT.zoom_in()) > 15.);
    assert!(markdown_size(Zoom::FIT.zoom_out()) < 15.);
}

#[test]
fn format_detection_distinguishes_svg_csv_notebook_pdf_and_video() {
    assert_eq!(Format::of(Path::new("diagram.svg")), Format::Svg);
    assert_eq!(Format::of(Path::new("data.csv")), Format::Csv(','));
    assert_eq!(Format::of(Path::new("data.tsv")), Format::Csv('\t'));
    assert_eq!(Format::of(Path::new("analysis.ipynb")), Format::Notebook);
    assert_eq!(Format::of(Path::new("paper.pdf")), Format::Pdf);
    assert_eq!(Format::of(Path::new("clip.mp4")), Format::Movie);
    assert_eq!(Format::of(Path::new("index.html")), Format::Html);
    assert_eq!(Format::of(Path::new("README.md")), Format::Markdown);
    assert_eq!(Format::of(Path::new("main.rs")), Format::Plain);
}

#[test]
fn csv_parser_handles_quotes_escapes_and_tsv() {
    let csv = "name,note\n\"Alice\",\"hello, \"\"world\"\"\"\nBob,plain\n";
    let rows = formats::parse_csv(csv, ',');
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0], vec!["name", "note"]);
    assert_eq!(rows[1], vec!["Alice", "hello, \"world\""]);
    assert_eq!(rows[2], vec!["Bob", "plain"]);

    let tsv = formats::parse_csv("a\tb\n1\t2\n", '\t');
    assert_eq!(tsv, vec![vec!["a", "b"], vec!["1", "2"]]);
}

#[test]
fn notebook_parser_reads_markdown_code_outputs_and_errors() {
    let raw = r##"{
        "cells": [
            {"cell_type": "markdown", "source": ["# Title"]},
            {
                "cell_type": "code",
                "execution_count": 3,
                "source": ["print(1 + 1)\n"],
                "outputs": [
                    {"output_type": "stream", "text": ["2\n"]},
                    {"output_type": "error", "ename": "ValueError", "evalue": "bad", "traceback": []}
                ]
            }
        ]
    }"##;
    let nb = formats::parse_notebook(raw).unwrap();
    assert_eq!(nb.cells.len(), 2);
    assert_eq!(nb.cells[0].kind, CellKind::Markdown);
    assert_eq!(nb.cells[1].kind, CellKind::Code);
    assert_eq!(nb.cells[1].execution, Some(3));
    assert_eq!(nb.cells[1].outputs.len(), 2);
}

#[test]
fn find_matches_uses_smart_case_and_parse_line_number_clamps() {
    let text = "Alpha\nbeta\nALPHA\n";
    let lines = index_lines(text);
    assert_eq!(formats::find_matches(text, &lines, "alpha"), vec![0, 2]);
    assert_eq!(formats::find_matches(text, &lines, "ALPHA"), vec![2]);
    assert_eq!(formats::parse_line_number("1", 10), Some(0));
    assert_eq!(formats::parse_line_number("99", 10), Some(9));
    assert_eq!(formats::parse_line_number("abc", 10), None);
}

#[test]
fn svg_renders_to_image_with_aspect_ratio() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="200" height="100" fill="red"/></svg>"#;
    let (img, _) = formats::render_svg(svg, 400).unwrap();
    assert_eq!(img.resolution(), [400, 200]);
}

#[test]
fn document_images_stay_under_the_worktree_after_resolving_links() {
    use super::markdown::markdown_path;
    let root = std::env::temp_dir().join(format!("tsumugi-md-{}", std::process::id()));
    let docs = root.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let picture = root.join("sample image.png");
    std::fs::write(&picture, []).unwrap();
    let file = docs.join("README.md");
    let relative = "../sample%20image.png#preview";
    assert_eq!(
        markdown_path(&file, &root, relative),
        picture.canonicalize().ok()
    );
    assert_eq!(markdown_path(&file, &docs, relative), None);
    assert_eq!(
        markdown_path(&file, &root, "https://example.org/a.png"),
        None
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&picture, docs.join("outside.png")).unwrap();
        assert_eq!(markdown_path(&file, &docs, "outside.png"), None);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn wheel_over_picture_zooms_in_the_scroll_direction() {
    assert!(matches!(wheel_zoom(1.), Some(Action::LightboxZoomIn)));
    assert!(matches!(wheel_zoom(-1.), Some(Action::LightboxZoomOut)));
    assert!(wheel_zoom(0.).is_none());
}

#[test]
fn jumping_to_the_bottom_keeps_the_last_table_row_visible() {
    let ctx = egui::Context::default();
    let mut end = 0;
    for offset in [Some(f32::MAX), None] {
        let output = ctx.run_ui(Default::default(), |ui| {
            ui.set_height(360.);
            let (area, go) = viewer_scroll(offset, 0.);
            area.show_rows(ui, 24., 5001, |ui, range| {
                go(ui);
                end = range.end;
            });
        });
        output.drop_without_applying_deltas();
    }
    assert_eq!(end, 5001);
}

#[test]
fn html_without_chromium_stays_readable_as_source() {
    assert_eq!(Format::of(Path::new("INDEX.HTM")), Format::Html);
    assert!(source_lines(Format::Html, false, false));
    assert!(!source_lines(Format::Html, false, true));
    assert!(source_lines(Format::Html, true, true));
}

#[test]
fn movies_fall_back_to_the_external_player_without_chromium() {
    for name in ["a.WEBM", "a.mp4", "a.mov", "a.m4v"] {
        let format = Format::of(Path::new(name));
        assert_eq!(format, Format::Movie);
        assert!(embedded(format, false, false));
        assert!(!embedded(format, false, true));
    }
}

#[test]
fn a_match_stands_over_the_colours_of_its_line_however_tabs_spread() {
    use crate::syntax::{Role, Span};
    let palette: crate::syntax::Palette = std::array::from_fn(|i| Color32::from_gray(i as u8 * 10));
    let colour = |role: Role| palette[role as usize];
    let span = |range, role| Span { range, role };
    let line = "\tlet é = \"é\"; // é";
    let spans = [
        span(1..4, Role::Keyword),
        span(10..14, Role::String),
        span(16..21, Role::Comment),
    ];
    let wait = Color32::from_rgb(200, 150, 0);
    for (current, strength) in [(true, 0.42), (false, 0.24)] {
        let job = formats::highlighted_line(
            line,
            &spans,
            "é",
            FontId::monospace(12.),
            &palette,
            wait,
            current,
        );
        let got: Vec<_> = (job.sections.iter())
            .map(|s| {
                let found = s.format.background == wait.gamma_multiply(strength);
                let bold = s.format.font_id.family == egui::FontFamily::Name("Bold Code".into());
                assert_eq!(found, bold);
                let text = &job.text[s.byte_range.start.0..s.byte_range.end.0];
                (text, s.format.color, found, s.format.italics)
            })
            .collect();
        let plain = |text| (text, colour(Role::Plain), false, false);
        let quote = ("\"", colour(Role::String), false, false);
        let found = ("é", colour(Role::Plain), true, false);
        assert_eq!(
            got,
            [
                plain("    "),
                ("let", colour(Role::Keyword), false, false),
                plain(" "),
                found,
                plain(" = "),
                quote,
                found,
                quote,
                plain("; "),
                ("// ", colour(Role::Comment), false, true),
                found,
            ]
        );
    }
    // Lower case of another length: no match is marked, the colours stay.
    let job = formats::highlighted_line(
        "İ x",
        &[span(3..4, Role::Keyword)],
        "x",
        FontId::monospace(12.),
        &palette,
        wait,
        true,
    );
    assert_eq!(job.sections.len(), 2);
    assert_eq!(job.sections[1].format.color, colour(Role::Keyword));
    assert_eq!(job.sections[1].format.background, Color32::TRANSPARENT);
}

#[test]
fn another_rev_asks_for_the_colours_again_and_keeps_the_old_until_then() {
    let ctx = egui::Context::default();
    let tab = Tab::Viewer(tsumugi_model::EnvironmentId::new("local"), "a.rs".into());
    let mut page = Page::new();
    page.text = Some("let a = 1;\n".into());
    page.colour(&tab, 1, &ctx, |work| work());
    assert!(page.colours.is_empty());
    let mut held = None;
    page.colour(&tab, 2, &ctx, |work| held = Some(work));
    let old = page.colours.clone();
    assert!(!old.is_empty() && held.is_some());
    page.colour(&tab, 3, &ctx, |_| panic!("one request at a time"));
    assert_eq!(page.colours, old);
    page.colours.clear();
    held.unwrap()();
    page.colour(&tab, 2, &ctx, |_| panic!("already asked for"));
    assert_eq!(page.colours, old);
}

#[test]
fn only_code_of_a_moderate_size_is_coloured() {
    let env = tsumugi_model::EnvironmentId::new("local");
    let language =
        |name: &str, text: &str| source_language(&Tab::Viewer(env.clone(), name.into()), text);
    assert!(language("a.rs", "x").is_some());
    assert_eq!(language("a.ipynb", "{}").as_deref(), Some("json"));
    for name in ["a.csv", "a.tsv", "a.txt", "a.LOG"] {
        assert_eq!(language(name, "x"), None, "{name}");
    }
    assert_eq!(language("a.rs", &"x".repeat(COLOURED + 1)), None);
}
