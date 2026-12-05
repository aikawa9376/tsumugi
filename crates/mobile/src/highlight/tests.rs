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
