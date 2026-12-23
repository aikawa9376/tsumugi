//! Session codes met in what is said: which words are one, and which of them
//! lead to a session. The window and the phone draw the links; what is a link
//! is decided here for both.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::SessionCode;
use crate::local_issue::url_prefix;

/// How a stretch of a block's text is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    Prose,
    /// Inline code, whole.
    Code,
    /// A link, or anything else that is left as it is.
    Kept,
}

/// A stretch of one block's text in one style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run<'a> {
    pub text: &'a str,
    pub kind: RunKind,
}

/// A code met in the runs of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeMention {
    pub run: usize,
    /// Where it stands in its run's text.
    pub range: Range<usize>,
    pub code: SessionCode,
    /// Whether it is all that a stretch of inline code holds.
    pub alone: bool,
}

/// The session codes a client knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownCodes {
    pub running: BTreeSet<SessionCode>,
    pub ended: BTreeSet<SessionCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeStanding {
    Running,
    Ended,
}

impl KnownCodes {
    pub fn is_empty(&self) -> bool {
        self.running.is_empty() && self.ended.is_empty()
    }

    /// How the session a mention leads to stands; none when it leads to none.
    /// Codes read as ordinary words, and ever more sessions have ended, so an
    /// ended one is taken only where it is quoted alone.
    pub fn standing(&self, mention: &CodeMention) -> Option<CodeStanding> {
        if self.running.contains(&mention.code) {
            Some(CodeStanding::Running)
        } else if mention.alone && self.ended.contains(&mention.code) {
            Some(CodeStanding::Ended)
        } else {
            None
        }
    }
}

/// What may be a session's code in the runs of one block, in order. Words are
/// judged across the runs, so formatting neither makes nor splits one.
pub fn code_mentions(runs: &[Run]) -> Vec<CodeMention> {
    let text: String = runs.iter().map(|run| run.text).collect();
    let mut words = code_words(&text).peekable();
    let mut found = Vec::new();
    let mut start = 0;
    for (at, run) in runs.iter().enumerate() {
        let end = start + run.text.len();
        let alone = (run.kind == RunKind::Code)
            .then(|| run.text.parse().ok())
            .flatten();
        if let Some(code) = alone {
            found.push(CodeMention {
                run: at,
                range: 0..run.text.len(),
                code,
                alone: true,
            });
        }
        while let Some((range, _)) = words.peek()
            && range.start < end
        {
            let (range, code) = words.next().unwrap();
            let whole = found.last().is_some_and(|m| m.run == at && m.alone);
            if range.end <= end && run.kind != RunKind::Kept && !whole {
                found.push(CodeMention {
                    run: at,
                    range: range.start - start..range.end - start,
                    code,
                    alone: false,
                });
            }
        }
        start = end;
    }
    found
}

/// The words of `text` that read as a code, with where each stands.
fn code_words(text: &str) -> impl Iterator<Item = (Range<usize>, SessionCode)> {
    text.split_inclusive(char::is_whitespace)
        .scan(0, |start, word| {
            let at = *start;
            *start += word.len();
            Some((at, word))
        })
        .filter(|(_, word)| !url_prefix(word))
        .flat_map(|(at, word)| {
            // What follows a scheme is an address to the end of the word.
            let prose = word.find("://").map_or(word, |scheme| &word[..scheme]);
            words(prose).filter_map(move |range| {
                let code = prose[range.clone()].parse().ok()?;
                (starts_a_word(&word[..range.start]) && ends_a_word(&word[range.end..]))
                    .then_some((at + range.start..at + range.end, code))
            })
        })
}

/// The unbroken stretches of letters and digits in `text`.
fn words(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + text[at..].find(word_char)?;
        let end = text[start..]
            .find(|c| !word_char(c))
            .map_or(text.len(), |len| start + len);
        at = end;
        Some(start..end)
    })
}

/// Letters of scripts written without spaces do not join a word: a code stands
/// by itself in `f9vuを見る`.
fn word_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric() && c < '\u{250}'
}

/// Whether a word may begin after `before`: not within a path, an option, a
/// file name, a variable, a tag or a path of names in code.
fn starts_a_word(before: &str) -> bool {
    !before.ends_with(['/', '\\', '.', '-', '#', '@', '$', '=', '&', '%', '~', '+'])
        && !before.ends_with("::")
}

fn ends_a_word(after: &str) -> bool {
    let mut rest = after.chars();
    match rest.next() {
        Some('/' | '\\' | '-' | '@' | '=' | '+') => false,
        // `card.rs` and `test:unit`, but not the end of a sentence.
        Some('.' | ':') => !rest.next().is_some_and(|c| word_char(c) || c == ':'),
        _ => true,
    }
}

/// The codes `text`, written as Markdown, may quote alone in inline code:
/// every one it does, and some in blocks that a reader then passes over.
pub fn quoted_codes(text: &str) -> impl Iterator<Item = SessionCode> {
    text.match_indices('`').filter_map(|(at, _)| {
        let rest = &text[at + 1..];
        let code = rest.get(..SessionCode::LEN)?;
        rest[SessionCode::LEN..].starts_with('`').then_some(())?;
        code.parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(text: &str) -> Vec<String> {
        code_words(text)
            .map(|(range, _)| text[range].to_owned())
            .collect()
    }

    fn code(text: &str) -> SessionCode {
        text.parse().unwrap()
    }

    #[test]
    fn a_code_is_found_between_word_boundaries() {
        assert_eq!(
            prose("f9vu, (j2sd) \"k7f3\" abcd. efgh: m3n4\nワーカーはp5q6です a|r7s8|b x:t9u2"),
            [
                "f9vu", "j2sd", "k7f3", "abcd", "efgh", "m3n4", "p5q6", "r7s8", "t9u2"
            ]
        );
    }

    #[test]
    fn a_code_stays_out_of_longer_words_addresses_paths_and_options() {
        for text in [
            "tests f9vux xf9vu f9vu_a _f9vu testé F9VU f9v",
            "https://x.dev/a,test www.x.dev/,test mailto:a,test",
            "src/test/a ./test test/unit C:\\test test.rs card.toml .test",
            "--test -test test-unit a-test #abcd @test $test a=test test=1 &test=1 ~test",
            "test::unit model::test test:unit",
        ] {
            assert!(prose(text).is_empty(), "{text}: {:?}", prose(text));
        }
    }

    fn mentions(runs: &[(&str, RunKind)]) -> Vec<(usize, String, bool)> {
        let runs: Vec<Run> = runs
            .iter()
            .map(|(text, kind)| Run { text, kind: *kind })
            .collect();
        code_mentions(&runs)
            .into_iter()
            .map(|m| {
                assert_eq!(&runs[m.run].text[m.range.clone()], m.code.as_str());
                (m.run, m.code.to_string(), m.alone)
            })
            .collect()
    }

    #[test]
    fn formatting_neither_makes_nor_splits_a_code_and_a_link_keeps_its_own() {
        use RunKind::*;
        // `f9**vu**`, `f9vu**x**` and a link hold none.
        assert!(mentions(&[("f9", Prose), ("vu", Prose)]).is_empty());
        assert!(mentions(&[("f9vu", Prose), ("x", Prose)]).is_empty());
        assert!(mentions(&[("see ", Prose), ("f9vu", Kept)]).is_empty());
        assert_eq!(
            mentions(&[("see ", Prose), ("f9vu", Prose), (", j2sd", Prose)]),
            [(1, "f9vu".into(), false), (2, "j2sd".into(), false)]
        );
    }

    #[test]
    fn a_code_is_alone_only_where_inline_code_holds_nothing_else() {
        use RunKind::*;
        assert_eq!(
            mentions(&[
                ("f9vu", Code),
                ("/", Prose),
                ("j2sd", Code),
                (" or ", Prose),
                ("session show k7f3", Code),
            ]),
            [
                (0, "f9vu".into(), true),
                (2, "j2sd".into(), true),
                (4, "k7f3".into(), false)
            ]
        );
    }

    #[test]
    fn an_ended_session_is_known_only_by_its_code_alone_and_a_running_one_by_any() {
        let known = KnownCodes {
            running: BTreeSet::from([code("f9vu"), code("card")]),
            ended: BTreeSet::from([code("test"), code("card")]),
        };
        let standing = |word: &str, alone| {
            known.standing(&CodeMention {
                run: 0,
                range: 0..4,
                code: code(word),
                alone,
            })
        };
        assert_eq!(standing("f9vu", false), Some(CodeStanding::Running));
        assert_eq!(standing("f9vu", true), Some(CodeStanding::Running));
        assert_eq!(standing("test", false), None);
        assert_eq!(standing("test", true), Some(CodeStanding::Ended));
        assert_eq!(standing("card", true), Some(CodeStanding::Running));
        assert_eq!(standing("rust", true), None);
    }

    #[test]
    fn only_a_code_alone_between_backquotes_is_taken_for_a_quoted_one() {
        let quoted: Vec<String> = quoted_codes("`f9vu` test `test f9vu` `F9VU` |`j2sd`|`あ` `abc")
            .map(|code| code.to_string())
            .collect();
        assert_eq!(quoted, ["f9vu", "j2sd"]);
    }
}
