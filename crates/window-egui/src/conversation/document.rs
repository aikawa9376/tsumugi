use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;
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
}
pub struct Span {
    pub bytes: Range<usize>,
    pub bold: bool,
    pub code: bool,
    pub url: Option<String>,
}
#[derive(Default, Clone, Copy)]
pub enum Style {
    #[default]
    Body,
    Heading,
    Code,
    Quote,
    Table,
}

impl Document {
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

    for e in Parser::new_ext(source, Options::ENABLE_TABLES) {
        match e {
            Event::Start(Tag::Heading { .. }) => style = Style::Heading,
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => style = Style::Code,
            Event::Start(Tag::List(n)) => lists.push(n),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                if !line.is_empty() {
                    doc.line(&line, style);
                    line.clear()
                }
                line.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                if let Some(Some(n)) = lists.last_mut() {
                    line.push_str(&format!("{n}. "));
                    *n += 1
                } else {
                    line.push_str("• ")
                }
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
                url = (dest_url.starts_with("http://") || dest_url.starts_with("https://"))
                    .then(|| dest_url.to_string());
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
                        url: url.clone(),
                    });
                }
                line.push_str(&t)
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
                    doc.line(
                        line.trim_end_matches('\n'),
                        if quote > 0 { Style::Quote } else { style },
                    );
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
