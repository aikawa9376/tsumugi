use crate::diagrams::{Kind as DiagramKind, math};
use crate::markdown::{Alert, language};
use pulldown_cmark::{CodeBlockKind, Event, Options, Tag, TagEnd};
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
    pub headings: HashMap<usize, u8>,
    pub languages: HashMap<usize, String>,
    pub alerts: HashMap<usize, Alert>,
    pub alert_heads: HashSet<usize>,
    pub tasks: HashMap<usize, bool>,
    pub tables: HashMap<usize, (usize, bool)>,
    pub spans: Vec<Span>,
    pub text: String,
    pub rows: Vec<(Range<usize>, Style)>,
    /// The rows in lists: how deep, and the bytes of the mark before the text.
    pub lists: HashMap<usize, (usize, usize)>,
}
#[derive(Default)]
pub struct Span {
    pub italic: bool,
    pub strike: bool,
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
    Rule,
    Label,
    DiffAdded,
    DiffRemoved,
    DiffSame,
    DiffGap,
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
                    matches!(
                        style,
                        Style::Code
                            | Style::Mermaid
                            | Style::Math
                            | Style::DiffAdded
                            | Style::DiffRemoved
                            | Style::DiffSame
                            | Style::DiffGap
                    ) && inside(r)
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
                    italic: false,
                    strike: false,
                    bold: false,
                    code: false,
                    math: false,
                    url: None,
                },
            };
            let part = |bytes: Range<usize>, url| Span {
                bytes,
                italic: around.italic,
                strike: around.strike,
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
    let (mut italic, mut strike) = (0usize, 0usize);
    let mut table_row = 0;
    let mut alert_start = None;
    let mut url = None;
    let mut mark = 0;

    let prepared = math::prepare(source);
    let options = Options::ENABLE_GFM
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_MATH;
    for e in math::events(&prepared, options) {
        match e {
            Event::Start(Tag::Heading { level, .. }) => {
                doc.headings.insert(doc.rows.len(), level as u8);
                style = Style::Heading;
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                if let Some(kind) = kind {
                    alert_start = Some((doc.rows.len(), Alert::from(kind)));
                }
                quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                quote = quote.saturating_sub(1);
                if quote == 0
                    && let Some((start, alert)) = alert_start.take()
                {
                    if start < doc.rows.len() {
                        doc.alert_heads.insert(start);
                    }
                    for row in start..doc.rows.len() {
                        doc.alerts.insert(row, alert);
                    }
                }
            }
            Event::Rule => doc.line("", Style::Rule),
            Event::TaskListMarker(done) => {
                doc.tasks.insert(doc.rows.len(), done);
                line.clear();
                line.push_str(if done { "[x] " } else { "[ ] " });
                mark = line.len();
            }
            Event::Start(Tag::Table(_)) => table_row = 0,
            Event::End(TagEnd::Table) => {
                if let Some(row) = doc.tables.get_mut(&doc.rows.len().saturating_sub(1)) {
                    row.1 = true;
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                style = match kind {
                    CodeBlockKind::Fenced(info) => match math::fenced_kind(&info) {
                        Some(DiagramKind::Mermaid) => Style::Mermaid,
                        Some(DiagramKind::DisplayMath) => Style::Math,
                        _ => {
                            if let Some(lang) = language(&info) {
                                doc.languages.insert(doc.rows.len(), lang);
                            }
                            Style::Code
                        }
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
                doc.tables.insert(doc.rows.len(), (table_row, false));
                table_row += 1;
                style = Style::Table
            }
            Event::Start(Tag::TableCell) => {
                if cell > 0 {
                    line.push('\t')
                }
                cell += 1
            }
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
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
                if italic > 0
                    || strike > 0
                    || doc.tasks.get(&doc.rows.len()) == Some(&true)
                    || code
                    || bold > 0
                    || url.is_some()
                {
                    let start = doc.text.len() + usize::from(!doc.rows.is_empty()) + line.len();
                    doc.spans.push(Span {
                        bytes: start..start + t.len(),
                        italic: italic > 0,
                        strike: strike > 0 || doc.tasks.get(&doc.rows.len()) == Some(&true),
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
                    italic: false,
                    strike: false,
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
                    } else if quote > 0 && style == Style::Body {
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

/// Preserves single line breaks outside fenced blocks, matching `runs::parts`.
fn line_by_line(text: &str) -> String {
    let mut fenced = false;
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::with_capacity(text.len());
    for (at, line) in lines.iter().enumerate() {
        fenced ^= line.trim_start().starts_with("```");
        out.push_str(line);
        if let Some(next) = lines.get(at + 1) {
            if !fenced && !line.trim().is_empty() && !next.trim().is_empty() {
                out.push_str("  ");
            }
            out.push('\n');
        }
    }
    out
}

/// Renders an incoming card's body, keeping 12 lines until `show_all` is set.
/// Returns the parsed document and whether a longer body was truncated.
pub fn incoming_doc(m: &Message, show_all: bool) -> (Document, bool) {
    let Some(source) = &m.incoming else {
        return (Document::default(), false);
    };
    let raw = m
        .tool
        .as_ref()
        .and_then(|t| t.output.as_deref())
        .unwrap_or_default();
    if source.compaction {
        return (parse(raw), false);
    }
    let body = match source.kind {
        tsumugi_model::conversation::incoming::Kind::Message => raw.to_owned(),
        _ => line_by_line(raw),
    };
    let preview = body
        .match_indices('\n')
        .nth(11)
        .filter(|(at, _)| at + 1 < body.len())
        .map(|(at, _)| &body[..at]);
    let has_more = preview.is_some();
    let shown = if show_all {
        body.as_str()
    } else {
        preview.unwrap_or(body.as_str())
    };
    (parse(shown), has_more)
}

/// Renders a single tool call's details: colored edit diffs, full commands,
/// non-redundant input, and output/error.
pub fn tool_detail(tool: &tsumugi_model::conversation::Tool, live: bool) -> Document {
    use tsumugi_model::conversation::tools::{self, Change, Phase};
    let mut doc = Document::default();
    let phase = Phase::of(tool, live);
    let line = tools::line(tool, phase);
    if let Some(changes) = tools::edit(tool) {
        for change in changes {
            match change {
                Change::Added(t) => doc.line(&format!("+ {t}"), Style::DiffAdded),
                Change::Removed(t) => doc.line(&format!("− {t}"), Style::DiffRemoved),
                Change::Same(t) => doc.line(&format!("  {t}"), Style::DiffSame),
                Change::Gap(t) => doc.line(&t, Style::DiffGap),
            }
        }
    } else if let Some(command) = tools::command(tool) {
        if command.trim() != line.target {
            doc.line(&command, Style::Code);
        }
    } else if !tools::said_by_its_line(tool) && !tool.input.trim().is_empty() {
        doc.line("Input", Style::Label);
        doc.line(&tool.input, Style::Code);
    }
    if let Some(output) = tool.output.as_deref().filter(|s| !s.trim().is_empty()) {
        doc.line(
            if phase == Phase::Failed {
                "Error"
            } else {
                "Output"
            },
            Style::Label,
        );
        doc.line(output, Style::Code);
    }
    doc
}

/// Plain-text representation of a plan checklist for selection and copy.
pub fn plan_doc(steps: &[(tsumugi_model::conversation::tools::Step, String)]) -> Document {
    use tsumugi_model::conversation::tools::Step;
    let mut doc = Document::default();
    for (step, text) in steps {
        let mark = match step {
            Step::Done => "✓",
            Step::Doing => "→",
            Step::Pending => "○",
        };
        doc.line(&format!("{mark} {text}"), Style::Body);
    }
    doc
}

/// Plain-text representation of a question card for selection and copy.
pub fn asked_doc(
    tool: &tsumugi_model::conversation::Tool,
    asked: &[tsumugi_model::conversation::tools::Question],
) -> Document {
    let answers = tool.answered();
    let mut doc = Document::default();
    for (at, q) in asked.iter().enumerate() {
        if !q.header.is_empty() {
            doc.line(&q.header, Style::Label);
        }
        if !q.text.is_empty() {
            doc.line(&q.text, Style::Body);
        }
        let (chosen, own) = answers
            .get(at)
            .and_then(Option::as_deref)
            .map(|a| q.split_answer(a))
            .unwrap_or_default();
        for (n, (label, about)) in q.options.iter().enumerate() {
            let picked = if chosen.contains(label) { " ✓" } else { "" };
            let line = if about.is_empty() {
                format!("{}. {label}{picked}", n + 1)
            } else {
                format!("{}. {label} — {about}{picked}", n + 1)
            };
            doc.line(&line, Style::Body);
        }
        if let Some(own) = own {
            doc.line(&own, Style::Quote);
        }
    }
    doc
}

pub fn message(m: &Message, expanded: bool) -> Document {
    use tsumugi_model::conversation::{runs, tools};
    if let (Some(source), Some(tool)) = (&m.incoming, &m.tool) {
        let mut doc = Document::default();
        doc.line(
            &format!("{} · {}", source.sender, tool.summary),
            Style::Heading,
        );
        if expanded || source.kind.open() {
            let (body, _) = incoming_doc(m, true);
            if !body.text.is_empty() {
                doc.line(&body.text, Style::Body);
            }
        }
        return doc;
    }
    if m.turn_error {
        let mut doc = Document::default();
        doc.line(
            &format!("Turn error: {}", runs::error_preview(&m.text)),
            Style::Heading,
        );
        if expanded {
            doc.line(&m.text, Style::Code);
        }
        return doc;
    }
    if let Some(tool) = &m.tool {
        if let Some(steps) = tools::plan(tool) {
            return plan_doc(&steps);
        }
        if let Some(asked) = tools::questions(tool) {
            return asked_doc(tool, &asked);
        }
        let mut doc = Document::default();
        let line = tools::line(tool, tools::Phase::of(tool, false));
        doc.line(
            format!("{} {}", line.verb, line.target).trim(),
            Style::Heading,
        );
        if expanded {
            let detail = tool_detail(tool, false);
            for (range, style) in detail.rows {
                doc.line(&detail.text[range], style);
            }
        }
        doc
    } else if m.thinking && !m.narration && !expanded {
        parse("Thought")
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
