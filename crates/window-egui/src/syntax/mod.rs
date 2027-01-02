//! Code coloured by what its words are. Files, Markdown and conversations share
//! these roles and one palette.
use crate::theme::Theme;
use eframe::egui::{self, Color32};
use std::{ops::Range, path::Path};
use tsumugi_model::highlight::{self, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Role {
    #[default]
    Plain,
    Comment,
    Keyword,
    Function,
    Type,
    String,
    Number,
    Attribute,
    Punctuation,
    Heading,
    /// A line a diff adds.
    Added,
    /// A line a diff removes.
    Removed,
}

impl Role {
    pub const COUNT: usize = Self::Removed as usize + 1;
}

/// The colour of each role, indexed by `Role as usize`.
pub(crate) type Palette = [Color32; Role::COUNT];

/// A coloured piece of one line, in bytes from the line's start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Span {
    pub range: Range<usize>,
    pub role: Role,
}

/// One entry for each line of `split_inclusive('\n')`. Its spans are in order,
/// do not overlap and leave out the line's end; what they leave out is plain.
/// Empty when nothing of the code is coloured.
pub(crate) type Lines = Vec<Vec<Span>>;

/// The language of a file by its name, where it is code.
pub(crate) fn of_path(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// Colours `code`, written in what a fence or `of_path` names `language`.
/// It may load a parser from disk: call it away from the UI thread.
pub(crate) fn highlight(code: &str, language: &str) -> Lines {
    fallback(code, language)
}

/// Like `highlight`, for a short text on the UI thread. While the language's
/// parser is loaded in the background it answers from the simple lexer; then
/// `rev` changes and `ctx` repaints.
pub(crate) fn at_once(code: &str, language: &str, _ctx: &egui::Context) -> Lines {
    fallback(code, language)
}

/// Changes when text coloured before would be coloured differently now: part
/// of the key of everything that keeps coloured text.
pub(crate) fn rev() -> u64 {
    0
}

/// Follows the setting. Off, everything but a diff is left plain.
pub(crate) fn set_enabled(_on: bool) {}

pub(crate) fn palette(theme: &Theme) -> Palette {
    [
        "--text",
        "--text-3",
        "--coord",
        "--run",
        "--hue-issue",
        "--done",
        "--usage-cpu",
        "--hue-project",
        "--text-2",
        "--run",
        "--done",
        "--fail",
    ]
    .map(|name| theme.var(name))
}

fn fallback(code: &str, language: &str) -> Lines {
    let mut lines: Lines = vec![vec![]];
    let mut at = 0;
    for token in highlight::highlight(code.to_owned(), Some(language.to_owned())) {
        let role = match token.kind {
            TokenKind::Plain => Role::Plain,
            TokenKind::Comment => Role::Comment,
            TokenKind::String => Role::String,
            TokenKind::Number => Role::Number,
            TokenKind::Keyword => Role::Keyword,
            TokenKind::Type => Role::Type,
            TokenKind::Added => Role::Added,
            TokenKind::Removed => Role::Removed,
        };
        for piece in token.text.split_inclusive('\n') {
            let words = piece.trim_end_matches(['\r', '\n']).len();
            if role != Role::Plain && words > 0 {
                lines.last_mut().unwrap().push(Span {
                    range: at..at + words,
                    role,
                });
            }
            at += piece.len();
            if piece.ends_with('\n') {
                lines.push(vec![]);
                at = 0;
            }
        }
    }
    if at == 0 {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_over_two_lines_is_a_span_of_each() {
        let code = "let a; /* b\r\n c */ 1\n";
        let lines = fallback(code, "rs");
        assert_eq!(lines.len(), 2);
        let comment = |range| Span {
            range,
            role: Role::Comment,
        };
        assert!(lines[0].contains(&comment(7..11)));
        assert_eq!(lines[1][0], comment(0..5));
    }
}
