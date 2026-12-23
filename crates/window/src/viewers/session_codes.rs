//! Session codes in rendered Markdown made links. Which words are a session's
//! code is [`code_mentions`]' to say; this finds the words in the HTML.

use tsumugi_model::{CodeStanding, KnownCodes, Run, RunKind, code_mentions};

/// The elements that stand within a line of text; any other ends it.
const INLINE: [&str; 24] = [
    "a", "abbr", "b", "bdi", "cite", "code", "del", "dfn", "em", "i", "ins", "kbd", "mark", "q",
    "s", "samp", "small", "span", "strong", "sub", "sup", "u", "var", "wbr",
];

/// The elements whose text is left as it is.
const KEPT: [&str; 8] = [
    "a", "pre", "script", "style", "svg", "math", "button", "textarea",
];

/// A stretch of text between two tags.
struct Text {
    /// Where it starts in the HTML.
    at: usize,
    plain: String,
    /// Where each byte of `plain` was read from, counted from `at`, and the
    /// end.
    from: Vec<usize>,
    kind: RunKind,
}

/// `html`, a post rendered from Markdown, with the codes of the sessions
/// `known` in it as links to them.
pub(super) fn link_codes(html: String, known: &KnownCodes) -> String {
    if known.is_empty() {
        return html;
    }
    let mut out = String::with_capacity(html.len());
    let mut written = 0;
    let mut line: Vec<Text> = Vec::new();
    // The elements now open that keep their text or are code.
    let mut open: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < html.len() {
        if !html[at..].starts_with('<') {
            let end = html[at..].find('<').map_or(html.len(), |len| at + len);
            let kind = match open.last() {
                Some(&"code") if open.iter().all(|name| *name == "code") => RunKind::Code,
                Some(_) => RunKind::Kept,
                None => RunKind::Prose,
            };
            line.push(text(at, &html[at..end], kind));
            at = end;
            continue;
        }
        let end = at + tag_end(&html[at..]);
        let tag = &html[at..end];
        let closes = tag.starts_with("</");
        let name = tag.trim_start_matches(['<', '/']);
        let name = &name[..name
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(name.len())];
        // A formula is drawn by a script from the text of its element.
        let kept =
            name == "code" || KEPT.contains(&name) || tag.contains("class=\"preprocessed-math");
        if closes {
            if let Some(last) = open.iter().rposition(|open| *open == name) {
                open.truncate(last);
            }
        } else if kept && !tag.ends_with("/>") {
            open.push(name);
        }
        if !INLINE.contains(&name) {
            write_line(&html, &mut line, known, &mut out, &mut written);
        }
        at = end;
    }
    write_line(&html, &mut line, known, &mut out, &mut written);
    out.push_str(&html[written..]);
    out
}

/// Where the tag or the comment `html` starts with ends.
fn tag_end(html: &str) -> usize {
    if html.starts_with("<!--") {
        return html.find("-->").map_or(html.len(), |end| end + 3);
    }
    let mut quote = None;
    for (at, c) in html.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return at + 1,
            (Some(open), c) if c == open => quote = None,
            _ => {}
        }
    }
    html.len()
}

fn text(at: usize, raw: &str, kind: RunKind) -> Text {
    let mut plain = String::with_capacity(raw.len());
    let mut from = Vec::with_capacity(raw.len() + 1);
    let mut next = 0;
    while let Some(c) = raw[next..].chars().next() {
        let entity = (c == '&')
            .then(|| raw[next..].find(';'))
            .flatten()
            .filter(|len| *len <= 10);
        let (c, len) = match entity {
            Some(end) => (named(&raw[next..=next + end]), end + 1),
            None => (c, c.len_utf8()),
        };
        plain.push(c);
        from.resize(plain.len(), next);
        next += len;
    }
    from.push(raw.len());
    Text {
        at,
        plain,
        from,
        kind,
    }
}

/// The character `entity` stands for, where one matters to where a word ends.
fn named(entity: &str) -> char {
    match entity {
        "&amp;" => '&',
        "&lt;" => '<',
        "&gt;" => '>',
        "&quot;" => '"',
        "&#39;" | "&#x27;" | "&apos;" => '\'',
        "&#x2F;" | "&#47;" => '/',
        "&nbsp;" => '\u{a0}',
        _ => '\u{fffc}',
    }
}

fn write_line(
    html: &str,
    line: &mut Vec<Text>,
    known: &KnownCodes,
    out: &mut String,
    written: &mut usize,
) {
    let runs: Vec<Run> = line
        .iter()
        .map(|text| Run {
            text: &text.plain,
            kind: text.kind,
        })
        .collect();
    for mention in code_mentions(&runs) {
        let (class, says) = match known.standing(&mention) {
            Some(CodeStanding::Running) => ("session-code", "Show session"),
            Some(CodeStanding::Ended) => ("session-code ended", "Session ended: show its summary"),
            None => continue,
        };
        let text = &line[mention.run];
        let start = text.at + text.from[mention.range.start];
        let end = text.at + text.from[mention.range.end];
        out.push_str(&html[*written..start]);
        // The code is letters and digits alone, so it needs no escaping.
        let code = &mention.code;
        out.push_str(&format!(
            "<a href=\"#session-{code}\" class=\"{class}\" data-session-code=\"{code}\" title=\"{says}\">{code}</a>"
        ));
        *written = end;
    }
    line.clear();
}

#[cfg(test)]
mod tests {
    use super::super::render_post;
    use super::*;

    fn known() -> KnownCodes {
        let codes = |codes: &[&str]| codes.iter().map(|c| c.parse().unwrap()).collect();
        KnownCodes {
            running: codes(&["f9vu", "test"]),
            ended: codes(&["j2sd", "card"]),
        }
    }

    /// The codes linked in `markdown`, an ended one's marked with `-`.
    fn linked(markdown: &str) -> Vec<String> {
        let html = link_codes(render_post(markdown), &known());
        html.split("<a href=\"#session-")
            .skip(1)
            .map(|rest| {
                let ended = rest.contains("class=\"session-code ended\"")
                    && rest.find("ended") < rest.find('>');
                format!("{}{}", if ended { "-" } else { "" }, &rest[..4])
            })
            .collect()
    }

    #[test]
    fn a_running_session_s_code_links_in_plain_words_and_in_inline_code() {
        assert_eq!(
            linked("Ask f9vu, `f9vu` or **f9vu**.\n\n- f9vu\n\n| a |\n|---|\n| f9vu |"),
            ["f9vu"; 5]
        );
        assert_eq!(linked("`session show f9vu`"), ["f9vu"]);
        assert_eq!(linked("rust and k7f3 are no session"), [""; 0]);
    }

    #[test]
    fn an_ended_session_s_code_links_only_alone_in_inline_code_and_is_marked() {
        assert_eq!(
            linked("j2sd, a card, `the card` and `j2sd` but f9vu"),
            ["-j2sd", "f9vu"]
        );
    }

    #[test]
    fn codes_in_blocks_links_addresses_and_paths_are_left_as_they_are() {
        for kept in [
            "```\nf9vu\n```",
            "```rust\nlet f9vu = 1;\n```",
            "    f9vu",
            "[f9vu](https://a.dev)",
            "https://a.dev/f9vu and www.a.dev/f9vu",
            "src/test/a.rs test.rs crates/f9vu `src/test/a.rs` `--test`",
            "<img alt=\"f9vu > f9vu\">",
            "test_f9vu a-test",
        ] {
            assert_eq!(linked(kept), [""; 0], "{kept}");
        }
        assert_eq!(linked("```\nf9vu\n```\n\nf9vu"), ["f9vu"]);
    }

    #[test]
    fn a_code_is_matched_across_the_formatting_around_it_but_never_split_by_it() {
        assert_eq!(linked("f9**vu** and x**f9vu**"), [""; 0]);
        assert_eq!(
            linked("\"**f9vu**\" & f9vu's <span>f9vu</span>"),
            ["f9vu"; 3]
        );
    }

    #[test]
    fn a_post_is_otherwise_the_same_and_one_with_no_known_code_is_untouched() {
        let html = render_post("A & B: **f9vu** <b>x</b>\n\n`j2sd` 日本語f9vuです");
        assert_eq!(link_codes(html.clone(), &KnownCodes::default()), html);
        let mut plain = link_codes(html.clone(), &known());
        while let Some(start) = plain.find("<a href=\"#session-") {
            let end = start + plain[start..].find('>').unwrap() + 1;
            plain.replace_range(start..end, "");
            let close = start + plain[start..].find("</a>").unwrap();
            plain.replace_range(close..close + 4, "");
        }
        assert_eq!(plain, html);
    }
}
