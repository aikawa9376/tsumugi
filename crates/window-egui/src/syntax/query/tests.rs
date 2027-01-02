use super::*;
use crate::syntax::parsers;
use std::fs;

const LONG: Duration = Duration::from_secs(20);

/// Queries of these languages in a folder.
fn queries(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        fs::create_dir(dir.path().join(name)).unwrap();
        fs::write(dir.path().join(name).join("highlights.scm"), text).unwrap();
    }
    dir
}

#[test]
fn what_a_query_inherits_comes_before_it_and_once() {
    let dir = queries(&[
        ("tsx", "; inherits: typescript,jsx\n(tsx)"),
        ("typescript", ";; inherits ecma\n(ts)"),
        ("jsx", "(jsx)"),
        ("ecma", "; inherits: tsx,missing\n(ecma)"),
    ]);
    let source = source(dir.path(), "tsx").unwrap();
    let own: Vec<_> = source.lines().filter(|l| l.starts_with('(')).collect();
    assert_eq!(own, ["(ecma)", "(ts)", "(jsx)", "(tsx)"]);
}

#[test]
fn a_language_in_brackets_is_not_inherited_further() {
    let dir = queries(&[
        ("a", "; inherits: (c)\n(a)"),
        ("b", "; inherits: a\n(b)"),
        ("c", "(c)"),
    ]);
    let holds = |name| {
        source(dir.path(), name)
            .unwrap()
            .lines()
            .any(|l| l == "(c)")
    };
    assert!(holds("a"));
    assert!(!holds("b"));
}

#[test]
fn only_the_lines_at_the_top_say_what_is_inherited() {
    let dir = queries(&[("a", "; Inherits from C\n(a)\n; inherits: c"), ("c", "(c)")]);
    let text = source(dir.path(), "a").unwrap();
    assert!(!text.starts_with("(c)") && !text.contains("\n(c)"));
    assert!(source(dir.path(), "none").is_none());
}

#[test]
fn a_range_covers_those_before_it_and_gives_way_where_it_ends() {
    use Role::*;
    let pieces = flat(
        [
            (0..10, String),
            (2..4, Number),
            (4..6, Number),
            (3..5, Type),
            (12..13, Plain),
        ]
        .into_iter(),
    );
    assert_eq!(
        pieces,
        [
            (0..2, String),
            (2..3, Number),
            (3..5, Type),
            (5..6, Number),
            (6..10, String),
            (12..13, Plain)
        ]
    );
}

/// The language of this machine's Neovim, where it has one.
fn language(name: &str) -> Option<Language> {
    Some(parsers::load(&parsers::roots(|v| std::env::var_os(v)), name)?.language)
}

/// What `query` makes of `code`, piece by piece.
fn drawn(language: &Language, query: &str, code: &str) -> Vec<(String, Role)> {
    let grammar = Grammar::new(language.clone(), query).expect("the query fits");
    let pieces = grammar.pieces(code, LONG).unwrap();
    pieces
        .into_iter()
        .map(|(range, role)| (code[range].to_owned(), role))
        .collect()
}

#[test]
fn predicates_choose_among_the_nodes_of_a_pattern() {
    let Some(c) = language("c") else { return };
    let code = "int f(void) { return one + TWO + thr_ee; }\nint four;\n";
    for (predicate, words) in [
        (r#"(#eq? @type "one")"#, &["one"][..]),
        (r#"(#any-of? @type "one" "four")"#, &["one", "four"]),
        (
            r#"(#not-any-of? @type "one" "four" "f")"#,
            &["TWO", "thr_ee"],
        ),
        (r#"(#contains? @type "_" "W")"#, &["TWO", "thr_ee"]),
        (r#"(#not-contains? @type "o")"#, &["f", "TWO", "thr_ee"]),
        (r#"(#match? @type "^[A-Z]+$")"#, &["TWO"]),
        (r#"(#vim-match? @type "\\v^o")"#, &["one"]),
        (r#"(#not-match? @type "^[a-z]")"#, &["TWO"]),
        (r#"(#lua-match? @type "^%u+$")"#, &["TWO"]),
        (r#"(#not-lua-match? @type "^%l+$")"#, &["TWO", "thr_ee"]),
        (
            r#"(#has-ancestor? @type "return_statement")"#,
            &["one", "TWO", "thr_ee"],
        ),
        (
            r#"(#not-has-ancestor? @type function_definition)"#,
            &["four"],
        ),
        (r#"(#has-parent? @type declaration)"#, &["four"]),
        (
            r#"(#not-has-parent? @type binary_expression declaration)"#,
            &["f"],
        ),
        // What cannot be told matches nothing, and loses nothing else.
        (r#"(#lua-match? @type "%bxy")"#, &[]),
        (r#"(#not-lua-match? @type "%bxy")"#, &[]),
        (r#"(#match? @type "\\V(")"#, &[]),
        (r#"(#unheard? @type "x")"#, &[]),
    ] {
        let query = format!("(primitive_type) @keyword ((identifier) @type {predicate})");
        let mut found = drawn(&c, &query, code);
        found.retain(|(_, role)| *role != Role::Keyword);
        let found: Vec<_> = found.iter().map(|(word, _)| &**word).collect();
        assert_eq!(found, words, "{predicate}");
    }
}

#[test]
fn a_higher_priority_wins_then_the_inner_node_then_the_later_pattern() {
    let Some(c) = language("c") else { return };
    let role = |query: &str| {
        let pieces = drawn(&c, query, "int x = y;\n");
        pieces.into_iter().find(|(word, _)| word.contains('y'))
    };
    let y = |role| Some(("y".to_owned(), role));
    let later = "(identifier) @type (identifier) @constant";
    assert_eq!(role(later), y(Role::Number));
    let inner = "(identifier) @type (declaration) @comment";
    assert_eq!(role(inner), y(Role::Type));
    let higher = "((identifier) @type (#set! priority 101)) (identifier) @constant";
    assert_eq!(role(higher), y(Role::Type));
    let own = "((identifier) @type (#set! @type priority 101)) (identifier) @constant";
    assert_eq!(role(own), y(Role::Type));
    let lower = "(identifier) @type ((identifier) @constant (#set! \"priority\" 99))";
    assert_eq!(role(lower), y(Role::Type));
    let outer = "(identifier) @type ((declaration) @comment (#set! priority 105))";
    assert_eq!(role(outer).unwrap().1, Role::Comment);
    // A capture that is no highlight leaves the one below.
    let spell = "(identifier) @type (identifier) @spell (identifier) @_x";
    assert_eq!(role(spell), y(Role::Type));
}

#[test]
fn an_offset_moves_the_ends_of_what_is_coloured() {
    let Some(c) = language("c") else { return };
    let query = "((string_literal) @string (#offset! @string 0 1 0 -1))";
    let code = "char *a = \"日本\";\n";
    assert_eq!(drawn(&c, query, code), [("日本".into(), Role::String)]);
    // Ends past each other, in a character or past the text colour nothing.
    for by in ["0 9 0 -9", "9 0 9 0", "0 2 0 -2"] {
        let query = format!("((string_literal) @string (#offset! @string {by}))");
        for (word, _) in drawn(&c, &query, code) {
            assert!(code.contains(&word), "{by}");
        }
    }
}

#[test]
fn setting_what_is_no_priority_is_no_error() {
    let Some(c) = language("c") else { return };
    let query =
        r#"((identifier) @type (#set! @type url @type) (#set! conceal "") (#gsub! @type "a" "b"))"#;
    assert_eq!(drawn(&c, query, "int x;")[0], ("x".into(), Role::Type));
}

#[test]
fn a_query_for_another_parser_is_refused() {
    let Some(c) = language("c") else { return };
    assert!(Grammar::new(c, "(no_such_node) @type").is_none());
}

#[test]
fn code_that_takes_too_long_is_given_up() {
    let roots = parsers::roots(|v| std::env::var_os(v));
    let Some(c) = parsers::load(&roots, "c") else {
        return;
    };
    let code = "int f(void) { return 1; }\n".repeat(5000);
    assert!(c.pieces(&code, Duration::ZERO).is_none());
}

/// Colours real code with the real parser and query of a language.
#[track_caller]
fn check(name: &str, code: &str, words: &[(&str, Role)]) {
    let roots = parsers::roots(|v| std::env::var_os(v));
    let Some(grammar) = parsers::load(&roots, name) else {
        return;
    };
    let pieces = grammar.pieces(code, LONG).unwrap();
    for (word, role) in words {
        let at = code.find(word).unwrap();
        let found = pieces.iter().find(|(range, _)| range.contains(&at));
        assert_eq!(found.map(|(_, r)| *r), Some(*role), "{name}: {word}");
    }
}

#[test]
fn rust_is_coloured_by_its_grammar() {
    check(
        "rust",
        "// note\nfn run(s: &str) -> Option<u8> {\n    let t = \"text\\n\";\n    call(MAX, 42)\n}\n",
        &[
            ("// note", Role::Comment),
            ("fn", Role::Keyword),
            ("run", Role::Function),
            ("Option", Role::Type),
            ("\"text", Role::String),
            ("\\n\"", Role::Number),
            ("call", Role::Function),
            ("MAX", Role::Number),
            ("42", Role::Number),
            ("->", Role::Punctuation),
        ],
    );
}

#[test]
fn typescript_is_coloured_by_what_it_inherits_too() {
    for name in ["typescript", "tsx"] {
        check(
            name,
            "// note\nexport function run(a: Thing): string {\n  return call('text', 42);\n}\n",
            &[
                ("// note", Role::Comment),
                ("function", Role::Keyword),
                ("run", Role::Function),
                ("Thing", Role::Type),
                ("return", Role::Keyword),
                ("call", Role::Function),
                ("'text'", Role::String),
                ("42", Role::Number),
            ],
        );
    }
}
