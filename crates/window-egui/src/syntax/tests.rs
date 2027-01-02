use super::*;
use tsumugi_term::Palette as Terminal;

const LONG: Limit = Limit {
    bytes: usize::MAX,
    time: Duration::from_secs(20),
};

/// `code` as it is coloured where no Neovim is installed.
fn without(code: &str, language: &str) -> Lines {
    coloured(code, language, true, &LONG, |_| None)
}

fn span(range: Range<usize>, role: Role) -> Span {
    Span { range, role }
}

#[test]
fn a_comment_over_two_lines_is_a_span_of_each() {
    let lines = without("let a; /* b\r\n c */ 1\n", "rs");
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains(&span(7..11, Role::Comment)));
    assert_eq!(lines[1][0], span(0..5, Role::Comment));
}

#[test]
fn pieces_become_spans_of_lines_without_their_ends() {
    let code = "ab\n\ncd\r\nef";
    let pieces = vec![
        (0..1, Role::Plain),
        (1..6, Role::String),
        (6..9, Role::Type),
        (9..10, Role::Number),
    ];
    assert_eq!(
        lines(code, pieces, MAX_LINE),
        [
            vec![span(1..2, Role::String)],
            vec![],
            vec![span(0..2, Role::String)],
            vec![span(0..1, Role::Type), span(1..2, Role::Number)],
        ]
    );
}

#[test]
fn a_line_too_long_is_left_plain_and_the_others_are_not() {
    let code = format!("a\n{}\nb\n", "x".repeat(MAX_LINE + 1));
    let end = code.len();
    let lines = lines(&code, vec![(0..end, Role::String)], MAX_LINE);
    let counts: Vec<_> = lines.iter().map(Vec::len).collect();
    assert_eq!(counts, [1, 0, 1]);
}

#[test]
fn what_has_no_colour_has_no_lines() {
    assert!(without("one\ntwo\n", "unheard").is_empty());
    assert!(without("one\ntwo\n", "../rust").is_empty());
    assert!(without("", "rust").is_empty());
}

#[test]
fn turned_off_only_a_diff_is_coloured() {
    let off = |code, language| coloured(code, language, false, &LONG, |_| panic!("asked"));
    assert!(off("fn f() {}\n", "rust").is_empty());
    for word in ["diff", "patch"] {
        let lines = off("+a\n-b\n c\n", word);
        assert_eq!(lines[0], [span(0..2, Role::Added)]);
        assert_eq!(lines[1], [span(0..2, Role::Removed)]);
        assert!(lines[2].is_empty());
    }
}

#[test]
fn a_text_over_the_limit_asks_for_no_parser() {
    let few = Limit { bytes: 4, ..LONG };
    let lines = coloured("fn f() {}\n", "rust", true, &few, |_| panic!("asked"));
    assert_eq!(lines[0][0], span(0..2, Role::Keyword));
    let huge = "fn f() {}\n".repeat(30_000);
    assert!(coloured(&huge, "rust", true, &IN_BACKGROUND, |_| panic!("asked")).is_empty());
}

#[test]
fn the_lexer_knows_the_languages_it_stands_in_for() {
    for (word, code) in [
        ("c_sharp", "return 1"),
        ("cpp", "return 1"),
        ("shell", "if true"),
        ("make", "if 'a'"),
        ("gitignore", "# a"),
        ("git_config", "# a"),
        ("jsonc", "true"),
        ("tf", "true"),
        ("svg", "\"a\""),
    ] {
        assert!(!without(code, word).is_empty(), "{word}");
    }
}

#[test]
fn a_parser_that_loads_later_changes_the_revision() {
    let ctx = egui::Context::default();
    let slot: &'static Slot = Box::leak(Box::default());
    let before = rev();
    slot.ask("rust", &ctx);
    if slot.load("rust").is_none() {
        return;
    }
    for _ in 0..1000 {
        if rev() != before {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(rev(), before);
    let run = span(3..6, Role::Function);
    for lines in [
        coloured("fn run() {}\n", "rs", true, &LONG, |name| {
            slot.ask(name, &ctx)
        }),
        coloured("fn run() {}\n", "rs", true, &LONG, |name| slot.load(name)),
    ] {
        assert!(lines[0].contains(&run));
    }
}

#[test]
fn every_role_can_be_read_in_every_theme_tsumugi_comes_with() {
    let themes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/themes");
    let mut count = 0;
    for entry in std::fs::read_dir(themes).unwrap() {
        let path = entry.unwrap().path();
        let Some(terminal) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| Terminal::from_ghostty(&text).ok())
        else {
            continue;
        };
        count += 1;
        let theme = Theme::apply(&egui::Context::default(), &terminal);
        let rgb = |c: Color32| Rgb::new(c.r(), c.g(), c.b());
        let [side, text] = ["--side", "--text"].map(|name| rgb(theme.var(name)));
        for colour in palette(&theme).map(rgb) {
            // Drawn no further toward the text: it stands out already.
            assert_eq!(themes::legible(colour, side, text), colour, "{path:?}");
        }
    }
    assert!(count > 20, "{count} themes");
}

#[test]
fn a_theme_that_can_be_read_keeps_its_own_colours() {
    let theme = Theme::apply(&egui::Context::default(), &Terminal::default());
    let palette = palette(&theme);
    for (role, name) in [
        (Role::Plain, "--text"),
        (Role::Comment, "--text-3"),
        (Role::Keyword, "--coord"),
        (Role::Function, "--run"),
        (Role::Type, "--hue-issue"),
        (Role::String, "--done"),
        (Role::Number, "--usage-cpu"),
        (Role::Attribute, "--hue-project"),
        (Role::Punctuation, "--text-2"),
        (Role::Heading, "--run"),
        (Role::Added, "--done"),
        (Role::Removed, "--fail"),
    ] {
        assert_eq!(palette[role as usize], theme.var(name), "{name}");
    }
}
