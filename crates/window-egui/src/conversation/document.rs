use crate::diagrams::{Kind as DiagramKind, math};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Component, Path, PathBuf},
};
use tsumugi_model::conversation::Message;

pub type Point = (usize, usize);

pub fn copy(n: usize, a: Point, b: Point, mut row: impl FnMut(usize) -> String) -> String {
    let (a, b) = (a.min(b), a.max(b));
    let mut out = String::new();
    for i in a.0..=b.0.min(n.saturating_sub(1)) {
        if i >= n {
            break;
        }
        if i > a.0 {
            out.push('\n')
        }
        let text = row(i);
        let bound = |p: usize| text.floor_char_boundary(p.min(text.len()));
        let start = if i == a.0 { bound(a.1) } else { 0 };
        let end = if i == b.0 { bound(b.1) } else { text.len() };
        out.push_str(&text[start..end]);
    }
    out
}

#[derive(Default)]
pub struct Document {
    pub spans: Vec<Span>,
    pub text: String,
    pub rows: Vec<(Range<usize>, Style)>,
    /// The rows in lists: how deep, and the bytes of the mark before the text.
    pub lists: HashMap<usize, (usize, usize)>,
}
pub struct Span {
    pub bytes: Range<usize>,
    pub bold: bool,
    pub code: bool,
    pub math: bool,
    pub url: Option<String>,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    #[default]
    Body,
    Heading,
    Code,
    Mermaid,
    Math,
    Quote,
    Table,
}

impl Document {
    /// Has the numbers of `issues` in the text open them, code blocks apart.
    pub fn link_issues(&mut self, issues: &HashSet<u64>) {
        if issues.is_empty() || !self.text.contains('#') {
            return;
        }
        for (range, number) in tsumugi_model::issue_references(&self.text) {
            let inside = |r: &Range<usize>| r.start <= range.start && range.end <= r.end;
            if !issues.contains(&number)
                || self.rows.iter().any(|(r, style)| {
                    matches!(style, Style::Code | Style::Mermaid | Style::Math) && inside(r)
                })
            {
                continue;
            }
            let at = self.spans.partition_point(|s| s.bytes.end <= range.start);
            let around = match self.spans.get(at) {
                Some(s) if s.bytes.start < range.end => {
                    if s.url.is_some() || s.math || !inside(&s.bytes) {
                        continue;
                    }
                    self.spans.remove(at)
                }
                _ => Span {
                    bytes: range.clone(),
                    bold: false,
                    code: false,
                    math: false,
                    url: None,
                },
            };
            let part = |bytes: Range<usize>, url| Span {
                bytes,
                bold: around.bold,
                code: around.code,
                math: around.math,
                url,
            };
            let parts = [
                part(around.bytes.start..range.start, None),
                part(range.clone(), Some(format!("{ISSUE}{number}"))),
                part(range.end..around.bytes.end, None),
            ];
            self.spans
                .splice(at..at, parts.into_iter().filter(|s| !s.bytes.is_empty()));
        }
    }
    /// The next row stands in a list so deep, `mark` bytes of it its bullet.
    fn item(&mut self, depth: usize, mark: &mut usize) {
        let mark = std::mem::take(mark);
        if depth > 0 {
            self.lists.insert(self.rows.len(), (depth, mark));
        }
    }
    fn line(&mut self, text: &str, style: Style) {
        if !self.rows.is_empty() {
            self.text.push('\n')
        }
        let start = self.text.len();
        self.text.push_str(text);
        self.rows.push((start..self.text.len(), style));
    }
}

pub fn parse(source: &str) -> Document {
    let mut doc = Document::default();
    let mut line = String::new();
    let mut style = Style::Body;
    let mut quote = 0usize;
    let mut lists = Vec::new();
    let mut cell = 0;
    let mut bold = 0usize;
    let mut url = None;
    let mut mark = 0;

    let prepared = math::prepare(source);
    let options = Options::ENABLE_TABLES | Options::ENABLE_MATH;
    for e in Parser::new_ext(&prepared, options) {
        match e {
            Event::Start(Tag::Heading { .. }) => style = Style::Heading,
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(kind)) => {
                style = match kind {
                    CodeBlockKind::Fenced(info) => match math::fenced_kind(&info) {
                        Some(DiagramKind::Mermaid) => Style::Mermaid,
                        Some(DiagramKind::DisplayMath) => Style::Math,
                        _ => Style::Code,
                    },
                    CodeBlockKind::Indented => Style::Code,
                };
            }
            Event::Start(Tag::List(n)) => lists.push(n),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                if !line.is_empty() {
                    doc.item(lists.len() - 1, &mut mark);
                    doc.line(&line, style);
                    line.clear()
                }
                line.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                if let Some(Some(n)) = lists.last_mut() {
                    line.push_str(&format!("{n}. "));
                    *n += 1
                } else {
                    line.push_str(if lists.len() > 1 { "◦ " } else { "• " })
                }
                mark = line.len();
            }
            Event::Start(Tag::TableRow | Tag::TableHead) => {
                cell = 0;
                style = Style::Table
            }
            Event::Start(Tag::TableCell) => {
                if cell > 0 {
                    line.push('\t')
                }
                cell += 1
            }
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => {
                url = (!dest_url.starts_with("file:")).then(|| dest_url.to_string());
            }
            Event::End(TagEnd::Link) => url = None,
            event @ (Event::Text(_) | Event::Code(_) | Event::Html(_) | Event::InlineHtml(_)) => {
                let code = matches!(event, Event::Code(_));
                let t = match event {
                    Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t) => t,
                    _ => unreachable!(),
                };
                if code || bold > 0 || url.is_some() {
                    let start = doc.text.len() + usize::from(!doc.rows.is_empty()) + line.len();
                    doc.spans.push(Span {
                        bytes: start..start + t.len(),
                        bold: bold > 0,
                        code,
                        math: false,
                        url: url.clone(),
                    });
                }
                line.push_str(&t)
            }
            Event::InlineMath(t) => {
                let start = doc.text.len() + usize::from(!doc.rows.is_empty()) + line.len();
                doc.spans.push(Span {
                    bytes: start..start + t.len(),
                    bold: false,
                    code: false,
                    math: true,
                    url: None,
                });
                line.push_str(&t);
            }
            Event::DisplayMath(t) => {
                if !line.is_empty() {
                    doc.item(lists.len(), &mut mark);
                    doc.line(
                        line.trim_end_matches('\n'),
                        if quote > 0 { Style::Quote } else { style },
                    );
                    line.clear();
                }
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    doc.item(lists.len(), &mut mark);
                    doc.line(trimmed, Style::Math);
                }
            }
            Event::HardBreak | Event::SoftBreak => line.push('\n'),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::TableRow
                | TagEnd::TableHead,
            ) => {
                if !line.is_empty() {
                    doc.item(lists.len(), &mut mark);
                    let row_style = if matches!(style, Style::Mermaid | Style::Math) {
                        style
                    } else if quote > 0 {
                        Style::Quote
                    } else {
                        style
                    };
                    doc.line(line.trim_end_matches('\n'), row_style);
                    line.clear()
                }
                style = Style::Body;
            }
            _ => {}
        }
    }
    if !line.is_empty() {
        doc.line(&line, style)
    }
    doc
}

pub fn message(m: &Message, expanded: bool) -> Document {
    if let Some(tool) = &m.tool {
        let mut doc = Document::default();
        let title = m.incoming.as_ref().map_or(&tool.name, |s| &s.sender);
        doc.line(&format!("{title} · {}", tool.summary), Style::Heading);
        if expanded || m.incoming.is_some() {
            if !tool.input.is_empty() {
                doc.line(&tool.input, Style::Code)
            }
            if let Some(output) = &tool.output {
                doc.line(output, Style::Body)
            }
        }
        doc
    } else if m.thinking && !m.narration && !expanded {
        parse("Thinking…")
    } else {
        parse(&m.text)
    }
}

/// What starts the link of an issue's number.
const ISSUE: &str = "issue:";

#[derive(Debug, PartialEq)]
pub enum Target {
    Web(String),
    File(PathBuf),
    Issue(u64),
}
/// What a link opens: a page, an issue, or a file within `dir`. An agent
/// writes the links, so a file elsewhere is not opened.
pub fn target(url: &str, dir: &Path) -> Option<Target> {
    if url.starts_with("http://") || url.starts_with("https://") {
        return Some(Target::Web(url.to_owned()));
    }
    if let Some(number) = url.strip_prefix(ISSUE) {
        return number.parse().ok().map(Target::Issue);
    }
    let path = url.split('#').next().unwrap_or_default();
    let line = |c: char| c.is_ascii_digit() || c == ':';
    let path = match path.find(':') {
        Some(at) if path[at..].chars().all(line) => &path[..at],
        Some(_) => return None,
        None => path,
    };
    let whole = dir.join(path);
    (!path.is_empty()
        && dir.is_absolute()
        && whole.starts_with(dir)
        && !whole.components().any(|c| c == Component::ParentDir))
    .then_some(Target::File(whole))
}
