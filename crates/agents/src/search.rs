//! The words searched for in the conversations the agents kept, read from
//! the files they keep them in. A line is turned into a turn only once its
//! bytes hold the words, so a search costs about what reading the file does,
//! and only what the user and the agent said is matched, never what tools
//! printed.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use regex::{Regex, RegexBuilder, bytes};
use serde_json::Value;
use tsumugi_model::Turn;

/// The fewest characters searched for.
const FEWEST: usize = 2;
/// How many characters of what was said are kept before the words.
const BEFORE: usize = 40;
/// How many characters of what was said are kept from the words on.
const FROM: usize = 160;

/// What is searched for: the words as typed, a letter's case ignored unless
/// one is typed in upper case.
#[derive(Debug, Clone)]
pub struct Words {
    /// Matched against a file's lines, as their bytes are, before they are
    /// read as records.
    line: bytes::Regex,
    /// Matched against what a turn says.
    text: Regex,
}

impl Words {
    /// The words `typed` asks for, its ends trimmed; none for fewer than
    /// [`FEWEST`] characters.
    pub fn new(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        if typed.chars().count() < FEWEST {
            return None;
        }
        let folded = !typed.chars().any(char::is_uppercase);
        // A record writes what JSON escapes escaped, so a line is looked
        // through for either spelling.
        let quoted = serde_json::to_string(typed).ok()?;
        let escaped = &quoted[1..quoted.len() - 1];
        let mut spellings = vec![regex::escape(typed)];
        if escaped != typed {
            spellings.push(regex::escape(escaped));
        }
        Some(Self {
            line: bytes::RegexBuilder::new(&spellings.join("|"))
                .case_insensitive(folded)
                .build()
                .ok()?,
            text: RegexBuilder::new(&regex::escape(typed))
                .case_insensitive(folded)
                .build()
                .ok()?,
        })
    }
}

/// The first turn of the file at `path` that holds `words`, cut around
/// them, and how many of its turns do, `turn` telling the turns from the
/// file's records; none when no turn does or the file cannot be read.
pub(crate) fn read(
    path: &Path,
    words: &Words,
    turn: impl Fn(&Value) -> Option<Turn>,
) -> Option<(Turn, usize)> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let mut line = Vec::new();
    let mut first = None;
    let mut turns = 0;
    loop {
        line.clear();
        match file.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if !words.line.is_match(&line) {
            continue;
        }
        let Some(said) = serde_json::from_slice::<Value>(&line)
            .ok()
            .and_then(|v| turn(&v))
        else {
            continue;
        };
        let Some(at) = words.text.find(&said.text) else {
            continue;
        };
        turns += 1;
        if first.is_none() {
            first = Some(Turn {
                text: around(&said.text, at.start(), at.end()),
                ..said
            });
        }
    }
    Some((first?, turns))
}

/// What `text` says around the bytes `start..end`, on one line, marked
/// where it was cut.
fn around(text: &str, start: usize, end: usize) -> String {
    let before: Vec<char> = text[..start].chars().collect();
    let cut_before = before.len() > BEFORE;
    let before: String = before[before.len().saturating_sub(BEFORE)..]
        .iter()
        .collect();
    let rest = &text[start..];
    let words = end - start;
    let kept = rest
        .char_indices()
        .nth(FROM.max(rest[..words].chars().count()))
        .map_or(rest.len(), |(at, _)| at);
    let mut out = String::new();
    if cut_before {
        out.push('…');
    }
    out.push_str(&before);
    out.push_str(&rest[..kept]);
    if kept < rest.len() {
        out.push('…');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tsumugi_model::Speaker;

    use super::*;

    fn turn(v: &Value) -> Option<Turn> {
        let speaker = match v["role"].as_str()? {
            "user" => Speaker::User,
            "agent" => Speaker::Agent,
            _ => return None,
        };
        Some(Turn {
            speaker,
            text: v["text"].as_str()?.into(),
        })
    }

    fn file(lines: &[Value]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(file.path(), text).unwrap();
        file
    }

    fn found(lines: &[Value], typed: &str) -> Option<(Turn, usize)> {
        let file = file(lines);
        read(file.path(), &Words::new(typed).unwrap(), turn)
    }

    #[test]
    fn fewer_than_two_characters_are_not_searched_for() {
        assert!(Words::new(" a ").is_none());
        assert!(Words::new("あ").is_none());
        assert!(Words::new("ab").is_some());
        assert!(Words::new("検索").is_some());
    }

    #[test]
    fn the_first_turn_holding_the_words_is_found_with_how_many_do() {
        let got = found(
            &[
                json!({"role": "user", "text": "fix the login form"}),
                json!({"role": "agent", "text": "the login form is fixed"}),
                json!({"role": "user", "text": "thanks"}),
            ],
            "login",
        );
        assert_eq!(
            got,
            Some((
                Turn {
                    speaker: Speaker::User,
                    text: "fix the login form".into()
                },
                2
            ))
        );
    }

    #[test]
    fn what_tools_printed_is_not_searched() {
        let got = found(
            &[
                json!({"role": "tool", "text": "login.rs"}),
                json!({"role": "user", "text": "{\"login\": 1}", "other": "x"}),
            ],
            "login",
        );
        assert_eq!(got.map(|(_, n)| n), Some(1));
        let got = found(
            &[json!({"role": "user", "text": "hi", "output": "login"})],
            "login",
        );
        assert_eq!(got, None);
    }

    #[test]
    fn case_is_ignored_unless_a_letter_is_typed_in_upper_case() {
        let lines = [json!({"role": "user", "text": "Fix the Login"})];
        assert!(found(&lines, "login").is_some());
        assert!(found(&lines, "Login").is_some());
        assert!(found(&lines, "LOGIN").is_none());
    }

    #[test]
    fn words_that_json_escapes_are_found() {
        let lines = [json!({"role": "user", "text": "say \"hello\" back\\now"})];
        assert!(found(&lines, "\"hello\"").is_some());
        assert!(found(&lines, "back\\now").is_some());
        assert!(
            found(
                &[json!({"role": "user", "text": "全文検索を足す"})],
                "全文検索"
            )
            .is_some()
        );
    }

    #[test]
    fn a_long_turn_is_cut_around_the_words_on_one_line() {
        let text = format!("{}\nneedle\n{}", "a ".repeat(100), "b ".repeat(200));
        let (turn, _) = found(&[json!({"role": "agent", "text": text})], "needle").unwrap();
        assert!(turn.text.starts_with('…'));
        assert!(turn.text.ends_with('…'));
        assert!(turn.text.contains("a needle b"));
        assert!(!turn.text.contains('\n'));
        assert!(turn.text.chars().count() < 220);
    }

    #[test]
    fn a_file_that_cannot_be_read_or_holds_no_turns_finds_nothing() {
        let words = Words::new("login").unwrap();
        assert_eq!(read(Path::new("/nowhere/at/all"), &words, turn), None);
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"login\n\x00\xff login\n").unwrap();
        assert_eq!(read(file.path(), &words, turn), None);
    }
}
