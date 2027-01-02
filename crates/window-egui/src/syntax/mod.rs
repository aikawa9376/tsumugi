//! Code coloured by what its words are. Files, Markdown and conversations share
//! these roles and one palette.
//!
//! Where the user's Neovim has a parser and a query of the language, these tell
//! the words apart; otherwise the simple lexer of `tsumugi_model` does.

mod language;
mod lua;
mod parsers;
mod query;
mod role;
mod scope;

pub(crate) use role::Role;
pub(crate) use scope::Scope;

use crate::theme::{self, Theme};
use eframe::egui::{self, Color32};
use query::Grammar;
use std::{
    collections::HashMap,
    ops::Range,
    path::Path,
    sync::{
        LazyLock, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tsumugi_model::highlight::{self, TokenKind};
use tsumugi_term::Rgb;
use tsumugi_window_shared::themes;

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

/// How much code a parser is given, in bytes, and how long it may take.
struct Limit {
    bytes: usize,
    time: Duration,
}

const IN_BACKGROUND: Limit = Limit {
    bytes: 256 * 1024,
    time: Duration::from_millis(250),
};
const AT_ONCE: Limit = Limit {
    bytes: 32 * 1024,
    time: Duration::from_millis(20),
};
/// The longest a line may be, in bytes, to be coloured by a parser; minified
/// code is one line of tens of thousands.
const MAX_LINE: usize = 2_000;

static ENABLED: AtomicBool = AtomicBool::new(true);
static REV: AtomicU64 = AtomicU64::new(0);

/// The language of a file by its name, where it is code.
pub(crate) fn of_path(path: &Path) -> Option<String> {
    language::of_path(path).map(str::to_owned)
}

/// Colours `code`, written in what a fence or `of_path` names `language`.
/// It may load a parser from disk: call it away from the UI thread.
pub(crate) fn highlight(code: &str, language: &str) -> Lines {
    let on = ENABLED.load(Ordering::Relaxed);
    coloured(code, language, on, &IN_BACKGROUND, |name| {
        Slot::of(name).load(name)
    })
}

/// Like `highlight`, with the named parts of the file, each before those
/// inside it; none where no parser reads it.
pub(crate) fn highlight_with_scopes(code: &str, language: &str) -> (Lines, Vec<Scope>) {
    let on = ENABLED.load(Ordering::Relaxed);
    read(code, language, on, &IN_BACKGROUND, true, |name| {
        Slot::of(name).load(name)
    })
}

/// Like `highlight`, for a short text on the UI thread. While the language's
/// parser is loaded in the background it answers from the simple lexer; then
/// `rev` changes and `ctx` repaints.
pub(crate) fn at_once(code: &str, language: &str, ctx: &egui::Context) -> Lines {
    let on = ENABLED.load(Ordering::Relaxed);
    coloured(code, language, on, &AT_ONCE, |name| {
        Slot::of(name).ask(name, ctx)
    })
}

/// Changes when text coloured before would be coloured differently now: part
/// of the key of everything that keeps coloured text.
pub(crate) fn rev() -> u64 {
    REV.load(Ordering::Relaxed)
}

/// Whether code is coloured at all.
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Follows the setting. Off, everything but a diff is left plain.
pub(crate) fn set_enabled(on: bool) {
    if ENABLED.swap(on, Ordering::Relaxed) != on {
        REV.fetch_add(1, Ordering::Relaxed);
    }
}

/// A language's grammar, None inside once it is known that there is none.
#[derive(Default)]
struct Slot {
    grammar: OnceLock<Option<Grammar>>,
    asked: AtomicBool,
}

impl Slot {
    /// The one slot of `name`, kept for good as the parser in it is.
    fn of(name: &str) -> &'static Self {
        static SLOTS: LazyLock<Mutex<HashMap<String, &'static Slot>>> =
            LazyLock::new(Default::default);
        let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = slots.get(name) {
            return slot;
        }
        let slot = Box::leak(Box::default());
        slots.insert(name.to_owned(), slot);
        slot
    }

    fn load(&self, name: &str) -> Option<&Grammar> {
        static ROOTS: LazyLock<Vec<parsers::Root>> =
            LazyLock::new(|| parsers::roots(|name| std::env::var_os(name)));
        self.grammar
            .get_or_init(|| parsers::load(&ROOTS, name))
            .as_ref()
    }

    /// The grammar if it is there, else None while a thread loads it.
    fn ask(&'static self, name: &str, ctx: &egui::Context) -> Option<&'static Grammar> {
        if let Some(grammar) = self.grammar.get() {
            return grammar.as_ref();
        }
        if !self.asked.swap(true, Ordering::Relaxed) {
            let (name, ctx) = (name.to_owned(), ctx.clone());
            std::thread::spawn(move || {
                if self.load(&name).is_some() {
                    REV.fetch_add(1, Ordering::Relaxed);
                    ctx.request_repaint();
                }
            });
        }
        None
    }
}

fn coloured<'a>(
    code: &str,
    word: &str,
    on: bool,
    limit: &Limit,
    grammar: impl Fn(&str) -> Option<&'a Grammar>,
) -> Lines {
    read(code, word, on, limit, false, grammar).0
}

fn read<'a>(
    code: &str,
    word: &str,
    on: bool,
    limit: &Limit,
    scoped: bool,
    grammar: impl Fn(&str) -> Option<&'a Grammar>,
) -> (Lines, Vec<Scope>) {
    let Some(name) = language::named(word) else {
        return Default::default();
    };
    // A diff is told by its lines whatever the setting.
    if name != "diff" {
        if !on {
            return Default::default();
        }
        if code.len() <= limit.bytes
            && let Some(read) =
                grammar(&name).and_then(|g| g.read(code, limit.time, scoped, &grammar))
        {
            return (lines(code, read.pieces, MAX_LINE), read.scopes);
        }
    }
    let pieces = lexed(code, language::for_lexer(&name));
    (lines(code, pieces, usize::MAX), vec![])
}

/// `code` as the simple lexer tells it apart.
fn lexed(code: &str, language: &str) -> Vec<(Range<usize>, Role)> {
    let mut at = 0;
    highlight::highlight(code.to_owned(), Some(language.to_owned()))
        .into_iter()
        .map(|token| {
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
            let start = at;
            at += token.text.len();
            (start..at, role)
        })
        .collect()
}

/// Pieces of the whole `code`, in order, as spans of its lines. A line longer
/// than `longest` is left plain.
fn lines(code: &str, pieces: Vec<(Range<usize>, Role)>, longest: usize) -> Lines {
    let mut pieces = pieces
        .into_iter()
        .filter(|(_, role)| *role != Role::Plain)
        .peekable();
    let mut start = 0;
    let lines: Lines = code
        .split_inclusive('\n')
        .map(|line| {
            let next = start + line.len();
            let end = start + line.trim_end_matches(['\r', '\n']).len();
            let mut spans = vec![];
            while let Some((range, role)) = pieces.peek().cloned() {
                let (from, to) = (range.start.max(start), range.end.min(end));
                if from < to && end - start <= longest {
                    spans.push(Span {
                        range: from - start..to - start,
                        role,
                    });
                }
                // One that goes on is a span of the next line too.
                if range.end > next {
                    break;
                }
                pieces.next();
            }
            start = next;
            spans
        })
        .collect();
    if lines.iter().all(Vec::is_empty) {
        return vec![];
    }
    lines
}

/// Each role's colour, drawn toward the text where the theme's own is too
/// faint to read, as in many light ones.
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
    .map(|name| {
        let [colour, side, text] = [name, "--side", "--text"].map(|name| {
            let c = theme.var(name);
            Rgb::new(c.r(), c.g(), c.b())
        });
        theme::color(themes::legible(colour, side, text))
    })
}

#[cfg(test)]
mod tests;
