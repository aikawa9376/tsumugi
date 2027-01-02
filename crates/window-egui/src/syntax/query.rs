//! Neovim's highlight queries: what they inherit, the predicates Tree-sitter
//! leaves to its users, and which of several captures a word is drawn by.

use super::{lua, role::Role};
use regex::Regex;
use std::{
    cell::Cell,
    cmp::Reverse,
    collections::BinaryHeap,
    ops::{ControlFlow, Range},
    path::Path,
    time::{Duration, Instant},
};
use tree_sitter::{
    Language, Node, ParseOptions, Parser, Query, QueryCursor, QueryCursorOptions, QueryMatch,
    QueryPredicate, QueryPredicateArg as Arg, StreamingIterator,
};

/// Neovim's priority of a capture that names none.
const PRIORITY: i32 = 100;
/// The most matches a query may keep open at once.
const MAX_OPEN: u32 = 1024;

/// The highlight query of `name` in a folder of queries, after those it
/// inherits.
pub(crate) fn source(queries: &Path, name: &str) -> Option<String> {
    let mut out = String::new();
    gather(queries, name, &mut vec![], &mut out).then_some(out)
}

fn gather(queries: &Path, name: &str, seen: &mut Vec<String>, out: &mut String) -> bool {
    if seen.iter().any(|s| s == name) {
        return true;
    }
    let Ok(text) = std::fs::read_to_string(queries.join(name).join("highlights.scm")) else {
        return false;
    };
    let direct = seen.is_empty();
    seen.push(name.to_owned());
    for parent in text
        .lines()
        .take_while(|line| line.starts_with(';'))
        .filter_map(inherits)
        .flat_map(|list| list.split(','))
    {
        // One in brackets is not handed on to what inherits this query.
        let inner = parent.strip_prefix('(').and_then(|p| p.strip_suffix(')'));
        if inner.is_none() || direct {
            gather(queries, inner.unwrap_or(parent), seen, out);
        }
    }
    out.push_str(&text);
    out.push('\n');
    true
}

/// The languages a line as `; inherits: a,b` names.
fn inherits(line: &str) -> Option<&str> {
    let list = line
        .trim_start_matches(';')
        .trim_start()
        .strip_prefix("inherits")?;
    let list = list.trim_start();
    let list = list.strip_prefix(':').unwrap_or(list).trim();
    let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ',' | '(' | ')');
    (!list.is_empty() && list.chars().all(name)).then_some(list)
}

/// A language ready to colour code.
pub(crate) struct Grammar {
    language: Language,
    query: Query,
    /// By the index of the capture.
    roles: Vec<Option<Role>>,
    /// By the index of the pattern.
    patterns: Vec<Pattern>,
}

#[derive(Default)]
struct Pattern {
    checks: Vec<Check>,
    priority: Option<i32>,
    priorities: Vec<(u32, i32)>,
    offsets: Vec<(u32, [i32; 4])>,
}

struct Check {
    capture: u32,
    test: Test,
    /// One node that passes is enough, rather than each.
    any: bool,
    not: bool,
}

enum Test {
    Match(Regex),
    Contains(Vec<String>),
    Ancestor(Vec<String>),
    Parent(Vec<String>),
}

impl Grammar {
    /// None when the query does not fit the parser.
    pub fn new(language: Language, source: &str) -> Option<Self> {
        // The binding reads these itself, but refuses the whole query for a
        // regular expression only Vim knows or for a second capture in
        // `set!`. By another name it hands them over.
        let source = source
            .replace("#set!", "#vim-set!")
            .replace("#match?", "#vim-match?")
            .replace("#not-match?", "#not-vim-match?")
            .replace("#any-match?", "#any-vim-match?");
        let mut query = Query::new(&language, &source).ok()?;
        let mut patterns = Vec::with_capacity(query.pattern_count());
        for index in 0..query.pattern_count() {
            let mut pattern = Pattern::default();
            let read = query
                .general_predicates(index)
                .iter()
                .all(|p| pattern.read(p).is_some());
            if !read {
                query.disable_pattern(index);
            }
            patterns.push(pattern);
        }
        let roles = query
            .capture_names()
            .iter()
            .map(|name| Role::of_capture(name))
            .collect();
        Some(Self {
            language,
            query,
            roles,
            patterns,
        })
    }

    /// The coloured pieces of `code` in order, in bytes, or None when they
    /// take longer than `limit`.
    pub fn pieces(&self, code: &str, limit: Duration) -> Option<Vec<(Range<usize>, Role)>> {
        let until = Instant::now() + limit;
        let late = Cell::new(false);
        let go_on = || {
            if Instant::now() < until {
                return ControlFlow::Continue(());
            }
            late.set(true);
            ControlFlow::Break(())
        };
        let mut parser = Parser::new();
        parser.set_language(&self.language).ok()?;
        let bytes = code.as_bytes();
        let tree = parser.parse_with_options(
            &mut |at, _| bytes.get(at..).unwrap_or_default(),
            None,
            Some(ParseOptions::new().progress_callback(&mut |_| go_on())),
        )?;
        let root = tree.root_node();
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(MAX_OPEN);
        let mut on_query = |_: &_| go_on();
        let mut matches = cursor.matches_with_options(
            &self.query,
            root,
            bytes,
            QueryCursorOptions::new().progress_callback(&mut on_query),
        );
        let starts = self.line_starts(code);
        let mut captures = vec![];
        while let Some(m) = matches.next() {
            let pattern = &self.patterns[m.pattern_index];
            if !pattern.checks.iter().all(|c| c.passes(m, root, code)) {
                continue;
            }
            for (nth, capture) in m.captures().iter().enumerate() {
                let Some(role) = self.roles[capture.index as usize] else {
                    continue;
                };
                let node = capture.node.byte_range();
                // Matches come as they end, not as they are to be drawn. At
                // one priority a node inside another covers it, and a later
                // pattern an earlier one on the same node.
                let order = (
                    pattern.priority(capture.index),
                    node.start,
                    Reverse(node.end),
                    m.pattern_index,
                    nth,
                );
                let range = match pattern.offsets.iter().find(|(c, _)| *c == capture.index) {
                    Some((_, by)) => moved(capture.node, by, &starts, code),
                    None => node,
                };
                if !range.is_empty() {
                    captures.push((order, range, role));
                }
            }
        }
        drop(matches);
        if late.get() {
            return None;
        }
        captures.sort_unstable_by_key(|(order, ..)| *order);
        Some(flat(
            captures.into_iter().map(|(_, range, role)| (range, role)),
        ))
    }

    /// Where the lines of `code` start, if a pattern moves by lines.
    fn line_starts(&self, code: &str) -> Vec<usize> {
        if self.patterns.iter().all(|p| p.offsets.is_empty()) {
            return vec![];
        }
        let ends = code.match_indices('\n').map(|(at, _)| at + 1);
        std::iter::once(0).chain(ends).collect()
    }
}

impl Pattern {
    /// Takes in a predicate or directive; None for a predicate that cannot be
    /// told, whose pattern is to match nothing.
    fn read(&mut self, predicate: &QueryPredicate) -> Option<()> {
        let args = &predicate.args;
        let text = |i: usize| match args.get(i) {
            Some(Arg::String(s)) => Some(&**s),
            _ => None,
        };
        let capture = match args.first() {
            Some(Arg::Capture(c)) => Some(*c),
            _ => None,
        };
        let Some(name) = predicate.operator.strip_suffix('?') else {
            match &*predicate.operator {
                "vim-set!" => {
                    let key = usize::from(capture.is_some());
                    if text(key) == Some("priority")
                        && let Some(n) = text(key + 1).and_then(|n| n.parse().ok())
                    {
                        match capture {
                            Some(c) => self.priorities.push((c, n)),
                            None => self.priority = Some(n),
                        }
                    }
                }
                "offset!" => {
                    let by = [1, 2, 3, 4].map(|i| text(i).and_then(|n| n.parse().ok()));
                    self.offsets.push((capture?, by.map(|n| n.unwrap_or(0))));
                }
                _ => {}
            }
            return Some(());
        };
        let (not, name) = match name.strip_prefix("not-") {
            Some(name) => (true, name),
            None => (false, name),
        };
        let (any, name) = match name.strip_prefix("any-") {
            Some(name) => (true, name),
            None => (false, name),
        };
        let words = || (1..args.len()).filter_map(|i| Some(text(i)?.to_owned()));
        let (test, any) = match name {
            "lua-match" => (Test::Match(lua::regex(text(1)?)?), any),
            "match" | "vim-match" => (Test::Match(vim_regex(text(1)?)?), any),
            "contains" => (Test::Contains(words().collect()), any),
            "has-ancestor" => (Test::Ancestor(words().collect()), true),
            "has-parent" => (Test::Parent(words().collect()), true),
            _ => return None,
        };
        self.checks.push(Check {
            capture: capture?,
            test,
            any,
            not,
        });
        Some(())
    }

    fn priority(&self, capture: u32) -> i32 {
        let own = self.priorities.iter().rev().find(|(c, _)| *c == capture);
        self.priority.or(own.map(|(_, n)| *n)).unwrap_or(PRIORITY)
    }
}

/// Neovim reads a pattern as very magic unless it says otherwise, which is
/// nearly how a regular expression is written here.
fn vim_regex(pattern: &str) -> Option<Regex> {
    Regex::new(pattern.strip_prefix("\\v").unwrap_or(pattern)).ok()
}

impl Check {
    fn passes(&self, m: &QueryMatch, root: Node, code: &str) -> bool {
        let mut nodes = m
            .captures()
            .iter()
            .filter(|c| c.index == self.capture)
            .map(|c| c.node)
            .peekable();
        let test = |node| self.test.passes(node, root, code);
        // A capture that took no node passes, before `not` is heeded.
        let passes = nodes.peek().is_none()
            || if self.any {
                nodes.any(test)
            } else {
                nodes.all(test)
            };
        passes != self.not
    }
}

impl Test {
    fn passes(&self, node: Node, root: Node, code: &str) -> bool {
        let text = || code.get(node.byte_range()).unwrap_or_default();
        let named = |kinds: &[String], node: Node| kinds.iter().any(|k| k == node.kind());
        match self {
            Self::Match(regex) => regex.is_match(text()),
            Self::Contains(words) => words.iter().any(|w| text().contains(&**w)),
            Self::Parent(kinds) => node.parent().is_some_and(|p| named(kinds, p)),
            // Down from the root: each step up would walk down from it anew.
            Self::Ancestor(kinds) => {
                let mut at = Some(root);
                while let Some(above) = at.filter(|n| *n != node) {
                    if named(kinds, above) {
                        return true;
                    }
                    at = above.child_with_descendant(node);
                }
                false
            }
        }
    }
}

/// Where `node` lies once its ends are moved by rows and columns.
fn moved(node: Node, by: &[i32; 4], starts: &[usize], code: &str) -> Range<usize> {
    let at = |point: tree_sitter::Point, rows: i32, columns: i32| {
        let row = point.row.saturating_add_signed(rows as isize);
        let start = starts.get(row).copied().unwrap_or(code.len());
        let at = start + point.column.saturating_add_signed(columns as isize);
        code.floor_char_boundary(at)
    };
    at(node.start_position(), by[0], by[1])..at(node.end_position(), by[2], by[3])
}

/// Ranges that lie over one another, each covering those before it, as pieces
/// side by side.
fn flat(ranges: impl Iterator<Item = (Range<usize>, Role)>) -> Vec<(Range<usize>, Role)> {
    let mut ranges: Vec<_> = ranges.enumerate().collect();
    ranges.sort_by_key(|(_, (range, _))| range.start);
    let mut ranges = ranges.into_iter().peekable();
    // Those begun and not yet found to have ended, the topmost first.
    let mut open = BinaryHeap::new();
    let mut out: Vec<(Range<usize>, Role)> = vec![];
    let mut at = 0;
    loop {
        while let Some((rank, (range, role))) = ranges.next_if(|(_, (r, _))| r.start <= at) {
            open.push((rank, range.end, role));
        }
        while open.peek().is_some_and(|(_, end, _)| *end <= at) {
            open.pop();
        }
        let next = ranges.peek().map(|(_, (range, _))| range.start);
        let Some((_, end, role)) = open.peek().copied() else {
            match next {
                Some(start) => at = start,
                None => return out,
            }
            continue;
        };
        let end = next.map_or(end, |start| start.min(end));
        match out.last_mut() {
            Some((last, r)) if *r == role && last.end == at => last.end = end,
            _ => out.push((at..end, role)),
        }
        at = end;
    }
}

#[cfg(test)]
mod tests;
