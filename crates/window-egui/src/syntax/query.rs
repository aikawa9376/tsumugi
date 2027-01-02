//! Neovim's highlight queries: what they inherit, the predicates Tree-sitter
//! leaves to its users, and which of several captures a word is drawn by.

use super::{language, lua, role::Role, scope};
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
    Language, Node, ParseOptions, Parser, Point, Query, QueryCursor, QueryCursorOptions,
    QueryMatch, QueryPredicate, QueryPredicateArg as Arg, StreamingIterator, Tree,
};

/// Neovim's priority of a capture that names none.
const PRIORITY: i32 = 100;
/// The most matches a query may keep open at once.
const MAX_OPEN: u32 = 1024;
/// How deep languages may lie in one another: a macro of a macro's code is
/// code again.
const MAX_DEPTH: usize = 3;

/// What colours code, and what says where other languages are in it.
pub(crate) const HIGHLIGHTS: &str = "highlights.scm";
pub(crate) const INJECTIONS: &str = "injections.scm";

/// The query `file` of `name` in a folder of queries, after those it inherits.
pub(crate) fn source(queries: &Path, name: &str, file: &str) -> Option<String> {
    let mut out = String::new();
    gather(queries, name, file, &mut vec![], &mut out).then_some(out)
}

fn gather(
    queries: &Path,
    name: &str,
    file: &str,
    seen: &mut Vec<String>,
    out: &mut String,
) -> bool {
    if seen.iter().any(|s| s == name) {
        return true;
    }
    let Ok(text) = std::fs::read_to_string(queries.join(name).join(file)) else {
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
            gather(queries, inner.unwrap_or(parent), file, seen, out);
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
    highlights: Rules,
    /// By the index of the capture.
    roles: Vec<Option<Role>>,
    /// Where other languages are in this one.
    injections: Option<Rules>,
    /// By the number of a node's kind, whether it is a part with a name.
    scopes: Vec<bool>,
}

/// A query and what its patterns leave to its users.
struct Rules {
    query: Query,
    /// By the index of the pattern.
    patterns: Vec<Pattern>,
}

/// What was read of a piece of code.
pub(crate) struct Read {
    /// The coloured pieces in order, in bytes.
    pub pieces: Vec<(Range<usize>, Role)>,
    /// Empty unless asked for.
    pub scopes: Vec<scope::Scope>,
}

#[derive(Default)]
struct Pattern {
    checks: Vec<Check>,
    priority: Option<i32>,
    priorities: Vec<(u32, i32)>,
    offsets: Vec<(u32, [i32; 4])>,
    /// The language an injection is of, where the query says it.
    language: Option<String>,
    /// It is of the language it stands in.
    itself: bool,
    /// What is inside the node is of the other language too.
    whole: bool,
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

impl Rules {
    /// None when the query does not fit the parser.
    fn new(language: &Language, source: &str) -> Option<Self> {
        // The binding reads these itself, but refuses the whole query for a
        // regular expression only Vim knows or for a second capture in
        // `set!`. By another name it hands them over.
        let source = source
            .replace("#set!", "#vim-set!")
            .replace("#match?", "#vim-match?")
            .replace("#not-match?", "#not-vim-match?")
            .replace("#any-match?", "#any-vim-match?");
        let mut query = Query::new(language, &source).ok()?;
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
        Some(Self { query, patterns })
    }
}

impl Grammar {
    /// None when the query of highlights does not fit the parser; one of
    /// injections that does not is left out.
    pub fn new(language: Language, highlights: &str, injections: Option<&str>) -> Option<Self> {
        let highlights = Rules::new(&language, highlights)?;
        let roles = highlights
            .query
            .capture_names()
            .iter()
            .map(|name| Role::of_capture(name))
            .collect();
        Some(Self {
            roles,
            injections: injections.and_then(|source| Rules::new(&language, source)),
            scopes: scope::kinds(&language),
            highlights,
            language,
        })
    }

    /// Reads `code`, or None when that takes longer than `limit`. `others`
    /// gives the grammars of the languages inside it; those not read in time
    /// are left as this one colours them.
    pub fn read<'g>(
        &'g self,
        code: &str,
        limit: Duration,
        scoped: bool,
        others: &dyn Fn(&str) -> Option<&'g Grammar>,
    ) -> Option<Read> {
        let ends = code.match_indices('\n').map(|(at, _)| at + 1);
        let mut reader = Reader {
            code,
            starts: std::iter::once(0).chain(ends).collect(),
            others,
            until: Cell::new(Instant::now() + limit),
            late: Cell::new(false),
            captures: vec![],
        };
        let tree = reader.parse(self, &[])?;
        reader.colour(self, &tree, 0);
        if reader.late.get() {
            return None;
        }
        let scopes = match scoped {
            true => scope::scopes(&tree, code, &self.scopes),
            false => vec![],
        };
        reader.inject(self, &tree, 0);
        let mut captures = reader.captures;
        captures.sort_unstable_by_key(|(order, ..)| *order);
        let ranges = captures.into_iter().map(|(_, range, role)| (range, role));
        Some(Read {
            pieces: flat(ranges),
            scopes,
        })
    }
}

/// What a capture is drawn by: its priority, how deep its language lies, where
/// it starts and ends, and its place in the query. Matches come as they end,
/// not as they are to be drawn. At one priority a language inside another
/// covers it, as a node inside another does, and a later pattern an earlier
/// one on the same node.
type Order = (i32, usize, usize, Reverse<usize>, usize, usize);

/// One reading of some code in all its languages.
struct Reader<'r, 'g> {
    code: &'r str,
    /// Where its lines start.
    starts: Vec<usize>,
    others: &'r dyn Fn(&str) -> Option<&'g Grammar>,
    until: Cell<Instant>,
    late: Cell<bool>,
    captures: Vec<(Order, Range<usize>, Role)>,
}

impl<'g> Reader<'_, 'g> {
    fn go_on(&self) -> ControlFlow<()> {
        if Instant::now() < self.until.get() {
            return ControlFlow::Continue(());
        }
        self.late.set(true);
        ControlFlow::Break(())
    }

    /// The tree of what lies in `ranges`, or of all the code without any.
    fn parse(&self, grammar: &Grammar, ranges: &[tree_sitter::Range]) -> Option<Tree> {
        let mut parser = Parser::new();
        parser.set_language(&grammar.language).ok()?;
        parser.set_included_ranges(ranges).ok()?;
        let bytes = self.code.as_bytes();
        parser.parse_with_options(
            &mut |at, _| bytes.get(at..).unwrap_or_default(),
            None,
            Some(ParseOptions::new().progress_callback(&mut |_| self.go_on())),
        )
    }

    /// Hands each match of `rules` in `tree` that passes its checks to `take`.
    fn matches(&self, rules: &Rules, tree: &Tree, mut take: impl FnMut(&QueryMatch, &Pattern)) {
        let root = tree.root_node();
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(MAX_OPEN);
        let mut on_query = |_: &_| self.go_on();
        let mut matches = cursor.matches_with_options(
            &rules.query,
            root,
            self.code.as_bytes(),
            QueryCursorOptions::new().progress_callback(&mut on_query),
        );
        while let Some(m) = matches.next() {
            let pattern = &rules.patterns[m.pattern_index];
            if pattern.checks.iter().all(|c| c.passes(m, root, self.code)) {
                take(m, pattern);
            }
        }
    }

    fn colour(&mut self, grammar: &Grammar, tree: &Tree, depth: usize) {
        let mut captures = vec![];
        self.matches(&grammar.highlights, tree, |m, pattern| {
            for (nth, capture) in m.captures().iter().enumerate() {
                let Some(role) = grammar.roles[capture.index as usize] else {
                    continue;
                };
                let node = capture.node.byte_range();
                let order = (
                    pattern.priority(capture.index),
                    depth,
                    node.start,
                    Reverse(node.end),
                    m.pattern_index,
                    nth,
                );
                let range = self.moved(pattern, capture.index, capture.node);
                let range = range.unwrap_or(node);
                if !range.is_empty() {
                    captures.push((order, range, role));
                }
            }
        });
        self.captures.append(&mut captures);
    }

    /// Colours the other languages in `tree`, which lies `depth` deep.
    fn inject(&mut self, grammar: &'g Grammar, tree: &Tree, depth: usize) {
        let Some(rules) = grammar.injections.as_ref().filter(|_| depth < MAX_DEPTH) else {
            return;
        };
        let names = rules.query.capture_names();
        let mut found: Vec<(Option<String>, Vec<Range<usize>>)> = vec![];
        self.matches(rules, tree, |m, pattern| {
            let mut language = pattern.language.clone();
            let mut ranges = vec![];
            for capture in m.captures() {
                match names[capture.index as usize] {
                    "injection.language" if language.is_none() => {
                        let word = self.code.get(capture.node.byte_range());
                        // A script's is called `text/javascript`.
                        let word = word.and_then(|word| word.rsplit('/').next());
                        language = word.map(str::to_owned);
                    }
                    "injection.content" => match self.moved(pattern, capture.index, capture.node) {
                        Some(range) => ranges.push(range),
                        None if pattern.whole => ranges.push(capture.node.byte_range()),
                        None => own(capture.node, &mut ranges),
                    },
                    _ => {}
                }
            }
            ranges.retain(|range| !range.is_empty());
            if !ranges.is_empty() && (pattern.itself || language.is_some()) {
                let language = language.filter(|_| !pattern.itself);
                found.push((language, ranges));
            }
        });
        for (language, ranges) in found {
            if self.late.get() {
                return;
            }
            let other = match language {
                None => Some(grammar),
                Some(word) => language::named(&word).and_then(|name| {
                    // Loading a parser is not reading the code.
                    let begun = Instant::now();
                    let other = (self.others)(&name);
                    self.until.set(self.until.get() + begun.elapsed());
                    other
                }),
            };
            let Some(other) = other else { continue };
            let Some(inner) = self.parse(other, &self.spots(ranges)) else {
                continue;
            };
            let before = self.captures.len();
            self.colour(other, &inner, depth + 1);
            if self.late.get() {
                // Half a text in its colours says less than none.
                self.captures.truncate(before);
                return;
            }
            self.inject(other, &inner, depth + 1);
        }
    }

    /// Where the capture `index` lies if its pattern moves its ends.
    fn moved(&self, pattern: &Pattern, index: u32, node: Node) -> Option<Range<usize>> {
        let (_, by) = pattern.offsets.iter().find(|(c, _)| *c == index)?;
        Some(moved(node, by, &self.starts, self.code))
    }

    /// `ranges` as a parser takes them: in order and apart.
    fn spots(&self, mut ranges: Vec<Range<usize>>) -> Vec<tree_sitter::Range> {
        ranges.sort_by_key(|range| range.start);
        let point = |at: usize| {
            let row = self.starts.partition_point(|&start| start <= at) - 1;
            Point::new(row, at - self.starts[row])
        };
        let mut end = 0;
        ranges.retain(|range| {
            let apart = range.start >= end;
            end = end.max(range.end);
            apart
        });
        ranges
            .into_iter()
            .map(|range| tree_sitter::Range {
                start_point: point(range.start),
                end_point: point(range.end),
                start_byte: range.start,
                end_byte: range.end,
            })
            .collect()
    }
}

/// What of `node` no named node inside it takes.
fn own(node: Node, out: &mut Vec<Range<usize>>) {
    let mut at = node.start_byte();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        out.push(at..child.start_byte().max(at));
        at = child.end_byte();
    }
    out.push(at..node.end_byte().max(at));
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
                    match text(key) {
                        Some("injection.language") => {
                            self.language = text(key + 1).map(str::to_owned);
                        }
                        Some("injection.self") => self.itself = true,
                        Some("injection.include-children") => self.whole = true,
                        _ => {}
                    }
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
