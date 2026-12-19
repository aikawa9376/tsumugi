use super::*;

fn colour(text: &str, language: &str) -> Vec<(TokenKind, String)> {
    highlight(text.into(), Some(language.into()))
        .into_iter()
        .map(|t| (t.kind, t.text))
        .collect()
}

fn of(kind: TokenKind, text: &str) -> (TokenKind, String) {
    (kind, text.into())
}

#[test]
fn a_code_block_is_coloured_by_comments_strings_numbers_and_keywords_of_its_language() {
    assert_eq!(
        colour("let x = \"a\"; // note\nfn y() -> Foo { 42 }", "rust"),
        [
            of(TokenKind::Keyword, "let"),
            of(TokenKind::Plain, " x = "),
            of(TokenKind::String, "\"a\""),
            of(TokenKind::Plain, "; "),
            of(TokenKind::Comment, "// note"),
            of(TokenKind::Plain, "\n"),
            of(TokenKind::Keyword, "fn"),
            of(TokenKind::Plain, " y() -> "),
            of(TokenKind::Type, "Foo"),
            of(TokenKind::Plain, " { "),
            of(TokenKind::Number, "42"),
            of(TokenKind::Plain, " }"),
        ]
    );
    assert_eq!(
        colour("x = 1 # note\nif x:", "python")[1..],
        [
            of(TokenKind::Number, "1"),
            of(TokenKind::Plain, " "),
            of(TokenKind::Comment, "# note"),
            of(TokenKind::Plain, "\n"),
            of(TokenKind::Keyword, "if"),
            of(TokenKind::Plain, " x:"),
        ]
    );
}

#[test]
fn coloured_pieces_make_the_code_again() {
    for (language, code) in [
        ("rust", "fn f<'a>(x: &'a str) -> char { 'c' } /* open"),
        ("json", "{\"a\": [1, 2.5, true, null], \"b\": \"x\\\"y\"}"),
        ("sql", "SELECT a FROM t WHERE b = 'x' -- end"),
        ("html", "<!-- c --><a href=\"x\">é</a>"),
        ("bash", "echo \"unterminated\nnext"),
    ] {
        let joined: String = highlight(code.into(), Some(language.into()))
            .into_iter()
            .map(|t| t.text)
            .collect();
        assert_eq!(joined, code, "{language}");
    }
}

#[test]
fn a_rust_lifetime_is_not_a_string_but_a_character_is() {
    let tokens = colour("&'a str 'c'", "rust");
    assert!(tokens.contains(&of(TokenKind::String, "'c'")));
    assert!(
        !tokens
            .iter()
            .any(|(k, t)| *k == TokenKind::String && t.contains("a str"))
    );
}

#[test]
fn a_block_comment_and_a_string_with_an_escaped_quote_are_each_one_piece() {
    assert_eq!(
        colour("/* a\nb */ \"q\\\"q\"", "c"),
        [
            of(TokenKind::Comment, "/* a\nb */"),
            of(TokenKind::Plain, " "),
            of(TokenKind::String, "\"q\\\"q\""),
        ]
    );
}

#[test]
fn sql_keywords_are_found_in_any_case() {
    assert_eq!(
        colour("select 1", "sql")[0],
        of(TokenKind::Keyword, "select")
    );
    assert_eq!(
        colour("SELECT 1", "sql")[0],
        of(TokenKind::Keyword, "SELECT")
    );
}

#[test]
fn a_diff_is_coloured_by_the_lines_it_adds_and_removes() {
    assert_eq!(
        colour("--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n kept", "diff"),
        [
            of(TokenKind::Comment, "--- a\n+++ b\n"),
            of(TokenKind::Keyword, "@@ -1 +1 @@\n"),
            of(TokenKind::Removed, "-old\n"),
            of(TokenKind::Added, "+new\n"),
            of(TokenKind::Plain, " kept"),
        ]
    );
}

#[test]
fn a_language_not_known_is_left_plain() {
    for language in [Some("brainfuck"), None] {
        let tokens = highlight("let x = 1".into(), language.map(Into::into));
        assert_eq!(
            tokens,
            [Token {
                kind: TokenKind::Plain,
                text: "let x = 1".into()
            }]
        );
    }
    assert!(highlight(String::new(), Some("rust".into())).is_empty());
}

fn joined(text: &str, language: &str) -> String {
    highlight(text.into(), Some(language.into()))
        .into_iter()
        .map(|t| t.text)
        .collect()
}

#[test]
fn a_minified_line_is_left_plain_and_whole_while_its_neighbours_are_coloured() {
    let long = format!("var a=[{}];", "1,".repeat(MAX_LINE));
    let code = format!("let x = 1;\n{long}\nlet y = 2;");
    let tokens = highlight(code.clone(), Some("js".into()));
    assert_eq!(joined(&code, "js"), code);
    assert_eq!(
        tokens[0],
        Token {
            kind: TokenKind::Keyword,
            text: "let".into()
        }
    );
    assert!(tokens.contains(&Token {
        kind: TokenKind::Number,
        text: "2".into()
    }));
    assert!(
        !tokens
            .iter()
            .any(|t| t.kind != TokenKind::Plain && t.text.len() > 100)
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Plain && t.text.contains(&long))
    );
}

#[test]
fn a_text_over_the_limit_is_one_plain_piece() {
    let code = "let x = 1;\n".repeat(MAX_TEXT / 10);
    assert!(code.len() > MAX_TEXT);
    let tokens = highlight(code.clone(), Some("rust".into()));
    assert_eq!(
        tokens,
        [Token {
            kind: TokenKind::Plain,
            text: code
        }]
    );
    let diff = "+added line\n".repeat(MAX_DIFF / 10);
    assert!(diff.len() > MAX_DIFF);
    assert_eq!(highlight(diff.clone(), Some("diff".into())).len(), 1);
    assert_eq!(joined(&diff, "diff"), diff);
    let smaller = "+added line\n".repeat(MAX_TEXT / 10);
    assert_eq!(highlight(smaller, Some("diff".into())).len(), 1);
}

#[test]
fn a_long_line_of_multibyte_text_is_cut_on_no_character() {
    for unit in ["é", "日本語", "🦀", "\"日\" "] {
        for len in [
            MAX_LINE - 3,
            MAX_LINE - 1,
            MAX_LINE,
            MAX_LINE + 1,
            MAX_LINE + 4,
        ] {
            let line = unit.repeat(len / unit.len() + 1);
            let code = format!("// c\n{line}\nfn f() {{}}\n{line}");
            for language in ["rust", "json", "python", "html"] {
                assert_eq!(joined(&code, language), code, "{unit} {len} {language}");
            }
        }
    }
}

#[test]
fn a_text_with_very_many_pieces_leaves_the_rest_plain() {
    let code = "1 ".repeat(MAX_PIECES);
    assert!(code.len() <= MAX_TEXT);
    let tokens = highlight(code.clone(), Some("rust".into()));
    assert!(tokens.len() <= MAX_PIECES * 2 + 1);
    assert_eq!(joined(&code, "rust"), code);
}

#[test]
fn a_block_comment_holding_a_long_line_is_one_comment_and_what_follows_is_coloured() {
    let code = format!("/* a\n{}\n*/ let x = 1;", "z".repeat(MAX_LINE * 2));
    let tokens = colour(&code, "rust");
    assert_eq!(tokens[0].0, TokenKind::Comment);
    assert!(tokens.contains(&of(TokenKind::Keyword, "let")));
}

#[test]
fn aliases_of_a_language_are_coloured_as_it_is() {
    for (language, code, kind, text) in [
        ("cjs", "const a = 1;", TokenKind::Keyword, "const"),
        ("mts", "export const a = 1;", TokenKind::Keyword, "export"),
        ("cts", "// note", TokenKind::Comment, "// note"),
        (
            "svelte",
            "<!-- note -->",
            TokenKind::Comment,
            "<!-- note -->",
        ),
        ("astro", "<a href=\"x\">", TokenKind::String, "\"x\""),
        ("hcl", "resource \"a\" {}", TokenKind::Keyword, "resource"),
        ("tf", "variable \"a\" {}", TokenKind::Keyword, "variable"),
        (
            "terraform",
            "# note\nlocals {}",
            TokenKind::Comment,
            "# note",
        ),
        ("tf", "// note", TokenKind::Comment, "// note"),
        ("tf", "/* note */", TokenKind::Comment, "/* note */"),
        (
            "docker",
            "FROM x # note\nRUN a",
            TokenKind::Comment,
            "# note",
        ),
        ("Docker", "# note", TokenKind::Comment, "# note"),
    ] {
        assert!(
            colour(code, language).contains(&of(kind, text)),
            "{language}: {code}"
        );
    }
}
