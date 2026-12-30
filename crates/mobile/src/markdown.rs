//! Markdown read into the blocks and spans the app draws.
//!
//! The blocks are flat: a list item or a quote is not a node holding blocks
//! but a mark on each block inside it, which keeps the records the app
//! receives free of recursion.

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Tag, TagEnd,
};
use tsumugi_model::{
    CodeStanding, KnownCodes, Run, RunKind, code_mentions, issue_references, math,
};

/// A run of text in one style.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Where tapping the text goes.
    pub link: Option<String>,
    /// A candidate number, linked only when the phone has its issue record.
    pub issue_number: Option<u64>,
    /// The session its code leads to, once [`session_links`] looked for one.
    #[uniffi(default = None)]
    pub session: Option<SessionLink>,
    #[uniffi(default = false)]
    pub math: bool,
}

/// A session's code said in a text, which a tap follows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionLink {
    pub code: String,
    /// Whether the session has ended, so that it leads to its summary and is
    /// drawn apart from the others.
    pub ended: bool,
}

/// The codes of the sessions the phone knows.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct SessionCodes {
    pub running: Vec<String>,
    pub ended: Vec<String>,
}

/// The spans of one block, with the codes in them of the sessions `known`
/// cut out and linked.
#[uniffi::export]
pub fn session_links(spans: Vec<Span>, known: SessionCodes) -> Vec<Span> {
    let codes = |codes: &[String]| codes.iter().filter_map(|c| c.parse().ok()).collect();
    let known = KnownCodes {
        running: codes(&known.running),
        ended: codes(&known.ended),
    };
    if known.is_empty() {
        return spans;
    }
    let runs: Vec<Run> = spans
        .iter()
        .map(|span| Run {
            text: &span.text,
            kind: match (&span.link, span.code) {
                _ if span.math => RunKind::Kept,
                (Some(_), _) => RunKind::Kept,
                (None, true) => RunKind::Code,
                (None, false) => RunKind::Prose,
            },
        })
        .collect();
    let mut found = code_mentions(&runs)
        .into_iter()
        .filter_map(|mention| Some((known.standing(&mention)?, mention)))
        .peekable();
    let mut out = Vec::with_capacity(spans.len());
    for (at, span) in spans.iter().enumerate() {
        let part = |range: std::ops::Range<usize>, session| Span {
            text: span.text[range].into(),
            session,
            ..span.clone()
        };
        let mut offset = 0;
        while let Some((standing, mention)) = found.next_if(|(_, mention)| mention.run == at) {
            if offset < mention.range.start {
                out.push(part(offset..mention.range.start, None));
            }
            offset = mention.range.end;
            out.push(part(
                mention.range,
                Some(SessionLink {
                    code: mention.code.to_string(),
                    ended: standing == CodeStanding::Ended,
                }),
            ));
        }
        if offset < span.text.len() || span.text.is_empty() {
            out.push(part(offset..span.text.len(), None));
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ColumnAlign {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TableCell {
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BlockKind {
    Paragraph {
        spans: Vec<Span>,
    },
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Code {
        /// The language its fence names, in lower case.
        language: Option<String>,
        text: String,
    },
    Table {
        align: Vec<ColumnAlign>,
        header: TableRow,
        rows: Vec<TableRow>,
    },
    Math {
        tex: String,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MarkdownAlert {
    pub kind: AlertKind,
    /// Number of consecutive blocks in the card, including this one.
    pub blocks: u64,
}

/// A block, and what it is inside of.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MarkdownBlock {
    /// How many quotes it is in.
    pub quote: u8,
    /// How many lists it is in.
    pub indent: u8,
    /// The bullet, number or check that begins the list item this block
    /// opens.
    pub marker: Option<String>,
    pub kind: BlockKind,
    #[uniffi(default = None)]
    pub checked: Option<bool>,
    #[uniffi(default = None)]
    pub alert: Option<MarkdownAlert>,
}

/// `text` read as Markdown.
#[uniffi::export]
pub fn markdown(text: String) -> Vec<MarkdownBlock> {
    let options = Options::ENABLE_GFM
        | Options::ENABLE_MATH
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut reader = Reader::default();
    let prepared = math::prepare(&text);
    for event in math::events(&prepared, options) {
        reader.take(event);
    }
    reader.finish()
}

#[derive(Default)]
struct Reader {
    blocks: Vec<MarkdownBlock>,
    quotes: Vec<(usize, Option<BlockQuoteKind>)>,
    items: Vec<Option<bool>>,
    /// Each open list: the number its next item takes, when it is ordered.
    lists: Vec<Option<u64>>,
    /// The marker of the item just opened, for the first block in it.
    marker: Option<String>,
    spans: Vec<Span>,
    bold: u32,
    italic: u32,
    strike: u32,
    links: Vec<String>,
    heading: Option<u8>,
    code: Option<(Option<String>, String)>,
    table: Option<Table>,
}

struct Table {
    align: Vec<ColumnAlign>,
    header: Option<TableRow>,
    rows: Vec<TableRow>,
    row: Vec<TableCell>,
    in_header: bool,
}

impl Reader {
    fn take(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.text(&text);
                }
            }
            Event::DisplayMath(tex) if self.table.is_none() => {
                self.flush();
                self.push(BlockKind::Math {
                    tex: tex.into_string(),
                });
            }
            Event::InlineMath(tex) | Event::DisplayMath(tex) => self.spans.push(Span {
                math: true,
                ..self.style(&tex)
            }),
            Event::Code(text) => self.spans.push(Span {
                code: true,
                ..self.style(&text)
            }),
            Event::Html(text) | Event::InlineHtml(text) => self.text(&text),
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.flush();
                self.push(BlockKind::Rule);
            }
            Event::TaskListMarker(checked) => {
                if let Some(task) = self.items.last_mut() {
                    *task = Some(checked);
                }
                self.marker = Some(if checked { "☑" } else { "☐" }.into());
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.quotes.push((self.blocks.len(), kind));
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
                        .next()
                        .filter(|word| !word.is_empty())
                        .map(str::to_ascii_lowercase),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                self.items.push(None);
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "•".into(),
                });
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.links.push(dest_url.into_string());
            }
            Tag::Table(align) => {
                self.flush();
                self.table = Some(Table {
                    align: align
                        .into_iter()
                        .map(|a| match a {
                            Alignment::Center => ColumnAlign::Center,
                            Alignment::Right => ColumnAlign::End,
                            Alignment::Left | Alignment::None => ColumnAlign::Start,
                        })
                        .collect(),
                    header: None,
                    rows: Vec::new(),
                    row: Vec::new(),
                    in_header: false,
                });
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.in_header = true;
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::Item => {
                self.flush();
                self.items.pop();
                self.marker = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if let Some((start, Some(kind))) = self.quotes.pop() {
                    if start == self.blocks.len() {
                        self.push(BlockKind::Paragraph { spans: Vec::new() });
                    }
                    let kind = match kind {
                        BlockQuoteKind::Note => AlertKind::Note,
                        BlockQuoteKind::Tip => AlertKind::Tip,
                        BlockQuoteKind::Important => AlertKind::Important,
                        BlockQuoteKind::Warning => AlertKind::Warning,
                        BlockQuoteKind::Caution => AlertKind::Caution,
                    };
                    self.blocks[start].alert = Some(MarkdownAlert {
                        kind,
                        blocks: (self.blocks.len() - start) as u64,
                    });
                }
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    while text.ends_with('\n') {
                        text.pop();
                    }
                    if language.as_deref().and_then(math::fenced_kind)
                        == Some(math::Kind::DisplayMath)
                    {
                        self.push(BlockKind::Math { tex: text });
                    } else {
                        self.push(BlockKind::Code { language, text });
                    }
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                self.links.pop();
            }
            TagEnd::TableCell => {
                let spans = with_issue_references(std::mem::take(&mut self.spans));
                if let Some(table) = &mut self.table {
                    table.row.push(TableCell { spans });
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.header = Some(TableRow {
                        cells: std::mem::take(&mut table.row),
                    });
                    table.in_header = false;
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let cells = std::mem::take(&mut table.row);
                    table.rows.push(TableRow { cells });
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.push(BlockKind::Table {
                        align: table.align,
                        header: table.header.unwrap_or(TableRow { cells: Vec::new() }),
                        rows: table.rows,
                    });
                }
            }
            _ => {}
        }
    }

    /// `text` in the style open now.
    fn style(&self, text: &str) -> Span {
        Span {
            text: text.into(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0 || self.items.last() == Some(&Some(true)),
            math: false,
            code: false,
            link: self.links.last().cloned(),
            issue_number: None,
            session: None,
        }
    }

    fn text(&mut self, text: &str) {
        if self.links.is_empty() {
            for (part, link) in linkify(text) {
                let span = Span {
                    link,
                    ..self.style(&part)
                };
                self.spans.push(span);
            }
        } else {
            let span = self.style(text);
            self.spans.push(span);
        }
    }

    /// Puts the text read so far down as the block it is in.
    fn flush(&mut self) {
        if self.table.is_some() || self.spans.is_empty() {
            return;
        }
        let spans = with_issue_references(std::mem::take(&mut self.spans));
        match self.heading.take() {
            Some(level) => self.push(BlockKind::Heading { level, spans }),
            None => self.push(BlockKind::Paragraph { spans }),
        }
    }

    fn push(&mut self, kind: BlockKind) {
        self.blocks.push(MarkdownBlock {
            quote: self.quotes.len().min(u8::MAX as usize) as u8,
            checked: self.items.last().copied().flatten(),
            alert: None,
            indent: self.lists.len().min(u8::MAX as usize) as u8,
            marker: self.marker.take(),
            kind,
        });
    }

    fn finish(mut self) -> Vec<MarkdownBlock> {
        self.flush();
        self.blocks
    }
}

/// Check boundaries in the rendered words, which may continue in another style.
fn with_issue_references(spans: Vec<Span>) -> Vec<Span> {
    let spans = merged(spans);
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    let mut numbers = issue_references(&text).peekable();
    let mut out = Vec::new();
    let mut start = 0;
    for span in spans {
        let end = start + span.text.len();
        let mut offset = start;
        while let Some((range, _)) = numbers.peek()
            && range.start < end
        {
            let (range, number) = numbers.next().unwrap();
            if range.end > end || span.math || span.link.is_some() {
                continue;
            }
            if offset < range.start {
                out.push(Span {
                    text: text[offset..range.start].into(),
                    ..span.clone()
                });
            }
            offset = range.end;
            out.push(Span {
                text: text[range].into(),
                issue_number: Some(number),
                ..span.clone()
            });
        }
        if offset < end {
            if offset == start {
                out.push(span);
            } else {
                out.push(Span {
                    text: text[offset..end].into(),
                    ..span
                });
            }
        }
        start = end;
    }
    out
}

/// Neighbouring spans of one style as one.
fn merged(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for span in spans {
        match out.last_mut() {
            Some(last) if same_style(last, &span) => last.text.push_str(&span.text),
            _ => out.push(span),
        }
    }
    out
}

fn same_style(a: &Span, b: &Span) -> bool {
    !a.math
        && !b.math
        && (a.bold, a.italic, a.strike, a.code, &a.link)
            == (b.bold, b.italic, b.strike, b.code, &b.link)
}

/// `text` cut at the web addresses in it, each with itself as its link.
fn linkify(text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((at, scheme)) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| Some((rest.find(scheme)?, scheme)))
        .min_by_key(|(at, _)| *at)
    {
        let before_ok = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let end = rest[at..]
            .find(char::is_whitespace)
            .map_or(rest.len(), |n| at + n);
        let address = address_of(&rest[at..end]);
        if !before_ok || address.len() <= scheme.len() {
            let skip = at + "http".len();
            out.push((rest[..skip].to_string(), None));
            rest = &rest[skip..];
            continue;
        }
        if at > 0 {
            out.push((rest[..at].to_string(), None));
        }
        out.push((address.to_string(), Some(address.to_string())));
        rest = &rest[at + address.len()..];
    }
    if !rest.is_empty() || out.is_empty() {
        out.push((rest.to_string(), None));
    }
    out
}

/// A web address without the punctuation a sentence puts after it.
fn address_of(word: &str) -> &str {
    let mut end = word.len();
    while let Some(last) = word[..end].chars().next_back() {
        let open = match last {
            ')' => Some('('),
            ']' => Some('['),
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' => None,
            _ => break,
        };
        if let Some(open) = open {
            let inside = &word[..end];
            if inside.matches(open).count() >= inside.matches(last).count() {
                break;
            }
        }
        end -= last.len_utf8();
    }
    &word[..end]
}

#[cfg(test)]
mod tests;
