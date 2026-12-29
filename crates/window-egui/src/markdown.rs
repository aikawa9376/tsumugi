//! Markdown away from a conversation: issues, notes, reports, GitHub's threads
//! and files. It is read once while it is shown, and laid out only where it is
//! in view.
use crate::{
    conversation::{
        document::{self, Span, Target},
        inline::Ink,
    },
    emoji,
    sidebar::Draw,
    theme,
};
use eframe::egui::{
    self, Align2, Color32, FontId, Galley, Pos2, Rect, Sense, StrokeKind, Ui, cache::ComputerMut,
    cache::FrameCache, pos2, text::CCursor, text_selection::LabelSelectionState, vec2,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::sync::{Arc, Mutex};
use tsumugi_core::{icons::Icon, msg::Msg};

/// How wide a line of prose gets.
const MEASURE: f32 = 860.;
const LIST: f32 = 22.;
const QUOTE: f32 = 14.;

#[derive(Default)]
struct Line {
    text: String,
    spans: Vec<Span>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Mark {
    Dot,
    Number(u64),
    Task(bool),
}

enum Kind {
    Prose(Line),
    Heading(u8, Line),
    Code(String),
    /// Its rows, the first of which is its head.
    Table(Vec<Vec<Line>>),
    Rule,
}

struct Block {
    kind: Kind,
    /// How many quotes and lists it stands in, and the mark before it.
    quote: usize,
    list: usize,
    mark: Option<Mark>,
}

/// How high each block came out, for a width, size and scale.
type Heights = ((u32, u32, u32), Vec<Option<f32>>);

#[derive(Default)]
struct Doc {
    blocks: Vec<Block>,
    heights: Mutex<Heights>,
}

#[derive(Default)]
struct Read;
impl ComputerMut<&str, Arc<Doc>> for Read {
    fn compute(&mut self, source: &str) -> Arc<Doc> {
        Arc::new(Doc {
            blocks: parse(source),
            ..Doc::default()
        })
    }
}

fn parse(source: &str) -> Vec<Block> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut blocks: Vec<Block> = Vec::new();
    let mut line = Line::default();
    let (mut quote, mut bold) = (0usize, 0usize);
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut mark = None;
    let mut url: Option<String> = None;
    let mut heading = 0;
    let mut code: Option<String> = None;
    let mut table: Vec<Vec<Line>> = Vec::new();
    for event in Parser::new_ext(source, options) {
        let mut done = None;
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                }
            }
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(kind)) => {
                // Its language is not told: nothing is coloured by it yet.
                let (CodeBlockKind::Fenced(_) | CodeBlockKind::Indented) = kind;
                code = Some(String::new())
            }
            Event::End(TagEnd::CodeBlock) => {
                let text = code.take().unwrap_or_default();
                done = Some(Kind::Code(text.trim_end_matches('\n').to_owned()));
            }
            Event::Start(Tag::List(first)) => {
                // A tight item's own words end where a list in it begins.
                if !line.text.is_empty() {
                    done = Some(Kind::Prose(std::mem::take(&mut line)));
                }
                if let Some(kind) = done.take() {
                    blocks.push(Block {
                        kind,
                        quote,
                        list: lists.len(),
                        mark: mark.take(),
                    });
                }
                lists.push(first)
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                mark = Some(match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        Mark::Number(*n - 1)
                    }
                    _ => Mark::Dot,
                })
            }
            Event::TaskListMarker(on) => mark = Some(Mark::Task(on)),
            Event::Start(Tag::Table(_)) => table.clear(),
            Event::Start(Tag::TableHead | Tag::TableRow) => table.push(Vec::new()),
            Event::End(TagEnd::TableCell) => {
                if let Some(row) = table.last_mut() {
                    row.push(std::mem::take(&mut line))
                }
            }
            Event::End(TagEnd::Table) => done = Some(Kind::Table(std::mem::take(&mut table))),
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                url = Some(dest_url.to_string())
            }
            Event::End(TagEnd::Link | TagEnd::Image) => url = None,
            Event::Rule => done = Some(Kind::Rule),
            Event::SoftBreak => line.text.push(' '),
            Event::HardBreak => line.text.push('\n'),
            Event::Code(t) => span(&mut line, &t, bold > 0, true, url.clone()),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => match &mut code {
                Some(code) => code.push_str(&t),
                None => span(&mut line, &t, bold > 0, false, url.clone()),
            },
            Event::End(TagEnd::Heading(_)) => {
                done = Some(Kind::Heading(heading, std::mem::take(&mut line)))
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::HtmlBlock)
                if !line.text.trim().is_empty() =>
            {
                done = Some(Kind::Prose(std::mem::take(&mut line)))
            }
            _ => {}
        }
        if let Some(kind) = done {
            blocks.push(Block {
                kind,
                quote,
                list: lists.len(),
                mark: mark.take(),
            });
        }
    }
    blocks
}

fn span(line: &mut Line, text: &str, bold: bool, code: bool, url: Option<String>) {
    let start = line.text.len();
    line.text.push_str(text);
    if bold || code || url.is_some() {
        line.spans.push(Span {
            bytes: start..line.text.len(),
            bold,
            code,
            math: false,
            url,
        });
    }
}

/// Draws `source` from the top left of what `ui` has left, its prose `size`
/// high. A link opens as the settings say.
pub fn show(ui: &mut Ui, source: &str, size: f32, draw: &mut Draw<'_>) {
    let doc = ui.memory_mut(|m| {
        let cache = m.caches.cache::<FrameCache<Arc<Doc>, Read>>();
        cache.get(source).clone()
    });
    let width = ui.available_width().clamp(40., MEASURE);
    let scale = ui.ctx().pixels_per_point();
    let key = (width.to_bits(), size.to_bits(), scale.to_bits());
    let mut heights = match doc.heights.lock() {
        Ok(kept) if kept.0 == key => kept.1.clone(),
        _ => Vec::new(),
    };
    heights.resize(doc.blocks.len(), None);
    let id = ui.next_auto_id();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for (at, block) in doc.blocks.iter().enumerate() {
            let above = space(&doc.blocks, at, size);
            ui.add_space(above);
            let left = block.quote as f32 * QUOTE + block.list as f32 * LIST;
            let top = ui.cursor().min;
            if let Some(height) = heights[at] {
                let rect = Rect::from_min_size(top, vec2(width, height));
                if !ui.clip_rect().intersects(rect) {
                    ui.allocate_space(rect.size());
                    continue;
                }
            }
            let origin = pos2(top.x + left, top.y);
            let room = (width - left).max(40.);
            let height = paint(ui, id.with(at), block, origin, room, size, draw);
            bars(ui, block, top, above, height, draw);
            heights[at] = Some(height);
            ui.allocate_space(vec2(width, height));
        }
    });
    if let Ok(mut kept) = doc.heights.lock() {
        *kept = (key, heights);
    }
}

/// The room above a block: little between the items of a list, more above a
/// heading.
fn space(blocks: &[Block], at: usize, size: f32) -> f32 {
    let Some(before) = at.checked_sub(1).map(|i| &blocks[i]) else {
        return 0.;
    };
    let block = &blocks[at];
    match block.kind {
        Kind::Heading(..) => size * 1.2,
        _ if block.list > 0 && before.list > 0 && block.mark.is_some() => size * 0.25,
        _ => size * 0.65,
    }
}

fn bars(ui: &Ui, block: &Block, top: Pos2, above: f32, height: f32, draw: &Draw<'_>) {
    for quote in 0..block.quote {
        let x = top.x + quote as f32 * QUOTE;
        let from = pos2(x, top.y - above * 0.5);
        let bar = Rect::from_min_max(from, pos2(x + 3., top.y + height));
        ui.painter()
            .rect_filled(bar, 1., draw.theme.var("--line-strong"));
    }
}

fn paint(
    ui: &mut Ui,
    id: egui::Id,
    block: &Block,
    origin: Pos2,
    room: f32,
    size: f32,
    draw: &mut Draw<'_>,
) -> f32 {
    let theme = draw.theme;
    if let Some(mark) = block.mark {
        let ink = theme.var("--text-3");
        let y = origin.y + size * 0.75;
        match mark {
            Mark::Dot => {
                ui.painter()
                    .circle_filled(pos2(origin.x - 10., y), size * 0.15, ink);
            }
            Mark::Number(n) => {
                let font = FontId::proportional(size);
                let at = pos2(origin.x - 6., y);
                ui.painter()
                    .text(at, Align2::RIGHT_CENTER, format!("{n}."), font, ink);
            }
            Mark::Task(on) => {
                let center = pos2(origin.x - 12., y).round();
                let square = Rect::from_center_size(center, vec2(13., 13.));
                let edge = if on { theme.accent } else { ink };
                if on {
                    ui.painter().rect_filled(square, 3., theme.accent);
                    let ink = theme.var("--on-accent");
                    let check = square.shrink(1.);
                    draw.pictures.icon(ui, Icon::Check, check, ink);
                }
                ui.painter()
                    .rect_stroke(square, 3., (1., edge), StrokeKind::Inside);
            }
        }
    }
    match &block.kind {
        Kind::Prose(line) => {
            let ink = theme.var(if block.quote > 0 {
                "--text-2"
            } else {
                "--text"
            });
            text(
                ui,
                id,
                line,
                FontId::proportional(size),
                origin,
                room,
                ink,
                draw,
            )
            .y
        }
        Kind::Heading(level, line) => {
            let font = theme::bold(size * [1.5, 1.28, 1.12, 1.][usize::from(*level) - 1]);
            let ink = theme.var("--text");
            let height = text(ui, id, line, font, origin, room, ink, draw).y;
            if *level > 2 {
                return height;
            }
            let y = (origin.y + height + 5.).round();
            let line = theme.var("--divider");
            ui.painter()
                .hline(origin.x..=origin.x + room, y, (1., line));
            height + 6.
        }
        Kind::Rule => {
            let y = (origin.y + 4.).round();
            let line = theme.var("--line-strong");
            ui.painter()
                .hline(origin.x..=origin.x + room, y, (1., line));
            8.
        }
        Kind::Code(code) => code_block(ui, id, code, origin, room, size, draw),
        Kind::Table(rows) => table(ui, id, rows, origin, room, size, draw),
    }
}

fn code_block(
    ui: &mut Ui,
    id: egui::Id,
    code: &str,
    origin: Pos2,
    room: f32,
    size: f32,
    draw: &mut Draw<'_>,
) -> f32 {
    let theme = draw.theme;
    let ink = theme.var("--text");
    let font = FontId::monospace((size * 0.88).round());
    let galley = ui
        .painter()
        .layout(emoji::gapped(code).0.into_owned(), font, ink, room - 24.);
    let height = galley.size().y + 20.;
    let ground = Rect::from_min_size(origin, vec2(room, height));
    ui.painter().rect_filled(ground, 6., theme.var("--raised"));
    let at = origin + vec2(12., 10.);
    let r = ui.interact(ground, id, Sense::click_and_drag());
    let pictures = emoji::gapped(code).1;
    glyphs(ui, &r, at, galley, pictures, ink, size, draw);
    if ui.rect_contains_pointer(ground) {
        let button = Rect::from_min_size(ground.right_top() + vec2(-58., 4.), vec2(54., 24.));
        let copy = egui::Button::new(egui::RichText::new("Copy").size(12.));
        if ui.put(button, copy).clicked() {
            ui.copy_text(code.to_owned())
        }
    }
    height
}

fn table(
    ui: &mut Ui,
    id: egui::Id,
    rows: &[Vec<Line>],
    origin: Pos2,
    room: f32,
    size: f32,
    draw: &mut Draw<'_>,
) -> f32 {
    let theme = draw.theme;
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let font = |head: bool| {
        if head {
            theme::bold(size * 0.93)
        } else {
            FontId::proportional(size * 0.93)
        }
    };
    // As wide as its words, and all shrunk alike where that is too much.
    let mut wide = vec![24f32; columns];
    for (at, row) in rows.iter().enumerate() {
        for (cell, wide) in row.iter().zip(&mut wide) {
            let text = emoji::gapped(&cell.text).0.into_owned();
            let galley = ui
                .painter()
                .layout_no_wrap(text, font(at == 0), Color32::WHITE);
            // Room for the edges of pieces of code.
            let code = cell.spans.iter().filter(|s| s.code).count() as f32 * 14.;
            *wide = wide.max(galley.size().x + code + 22.);
        }
    }
    let total: f32 = wide.iter().sum();
    if total > room {
        let least = (room / columns as f32).min(72.);
        let spare: f32 = wide.iter().map(|w| (w - least).max(0.)).sum();
        let over = total - room;
        for w in &mut wide {
            *w -= (*w - least).max(0.) / spare.max(1.) * over;
        }
    }
    let total: f32 = wide.iter().sum();
    let line = theme.var("--line-strong");
    let mut y = origin.y;
    for (at, row) in rows.iter().enumerate() {
        let ground = ui.painter().add(egui::Shape::Noop);
        let mut height = size * 1.5;
        let mut x = origin.x;
        for (col, (cell, wide)) in row.iter().zip(&wide).enumerate() {
            let from = pos2(x + 10., y + 5.);
            let ink = theme.var("--text");
            let id = id.with((at, col));
            let shown = text(ui, id, cell, font(at == 0), from, wide - 16., ink, draw);
            height = height.max(shown.y);
            x += wide;
        }
        height += 10.;
        let rect = Rect::from_min_size(pos2(origin.x, y), vec2(total, height));
        if at == 0 {
            let fill = theme.var("--raised");
            ui.painter()
                .set(ground, egui::Shape::rect_filled(rect, 0., fill));
        }
        y += height;
        ui.painter()
            .hline(rect.x_range(), rect.bottom().round(), (1., line));
    }
    let whole = Rect::from_min_max(origin, pos2(origin.x + total, y));
    ui.painter()
        .rect_stroke(whole, 0., (1., line), StrokeKind::Inside);
    let mut x = origin.x;
    for wide in &wide[..columns - 1] {
        x += wide;
        ui.painter().vline(x.round(), whole.y_range(), (1., line));
    }
    y - origin.y
}

/// Draws a line of prose, wrapped at `room`, and tells how large it came out.
#[allow(clippy::too_many_arguments)]
fn text(
    ui: &mut Ui,
    id: egui::Id,
    line: &Line,
    font: FontId,
    origin: Pos2,
    room: f32,
    ink: Color32,
    draw: &mut Draw<'_>,
) -> egui::Vec2 {
    let size = font.size;
    let link = Ink {
        link: draw.theme.accent,
    };
    let (galley, links, codes) = link.layout(ui, &line.text, 0, &line.spans, font, room);
    let bytes = crate::conversation::bytes(&line.text, 0);
    let scale = ui.ctx().pixels_per_point();
    let origin = ((origin.to_vec2() * scale).round() / scale).to_pos2();
    for chip in codes
        .iter()
        .flat_map(|code| crate::conversation::chips(&galley, &bytes, code))
    {
        let edge = (1., draw.theme.var("--line"));
        ui.painter().rect(
            chip.translate(origin.to_vec2()),
            5,
            draw.theme.var("--raised"),
            edge,
            StrokeKind::Inside,
        );
    }
    let rect = Rect::from_min_size(origin, galley.size());
    let r = ui.interact(rect, id, Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &line.text));
    let over = r.hover_pos().and_then(|p| {
        let at = *bytes.get(galley.cursor_from_pos(p - origin).index.0)?;
        links.iter().find(|(range, _)| range.contains(&at))
    });
    if let Some((range, url)) = over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let a = bytes.partition_point(|b| *b < range.start);
        let b = bytes.partition_point(|b| *b < range.end);
        for k in a..b.min(bytes.len() - 1) {
            let from = galley.pos_from_cursor(CCursor::new(k)).left_bottom();
            let to = galley.pos_from_cursor(CCursor::new(k + 1)).left_bottom();
            if from.y == to.y {
                let line = [origin + from.to_vec2(), origin + to.to_vec2()];
                ui.painter().line_segment(line, (1., link.link));
            }
        }
        if r.clicked() {
            open(ui, url, draw)
        }
    }
    let extent = galley.size();
    let pictures = emoji::gapped(&line.text).1;
    glyphs(ui, &r, origin, galley, pictures, ink, size, draw);
    extent
}

/// Draws laid out text that can be selected, and the emoji in its gaps.
#[allow(clippy::too_many_arguments)]
fn glyphs(
    ui: &Ui,
    r: &egui::Response,
    origin: Pos2,
    galley: Arc<Galley>,
    pictures: Vec<Option<char>>,
    ink: Color32,
    size: f32,
    draw: &mut Draw<'_>,
) {
    let mut pictures = pictures.into_iter();
    if pictures.len() > 0 {
        for row in &galley.rows {
            for g in &row.row.glyphs {
                if g.chr == '\u{3000}'
                    && let Some(Some(c)) = pictures.next()
                {
                    let middle = vec2(g.pos.x + g.advance_width / 2., row.row.height() / 2.);
                    let at = origin + row.pos.to_vec2() + middle;
                    let emoji = &mut draw.pictures.emoji;
                    emoji.alone(ui.painter(), at, &c.to_string(), size);
                }
            }
        }
    }
    LabelSelectionState::label_text_selection(ui, r, origin, galley, ink, egui::Stroke::NONE);
}

fn open(ui: &Ui, url: &str, draw: &mut Draw<'_>) {
    let environment = draw.state.view.hosts.environment.clone();
    if let Some(Target::Web(url)) = document::target(url, std::path::Path::new("")) {
        draw.out.push(Msg::OpenLink {
            environment,
            url,
            modifier: ui.input(|i| i.modifiers.command || i.modifiers.shift),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(source: &str) -> Vec<String> {
        parse(source)
            .iter()
            .map(|block| {
                let words = match &block.kind {
                    Kind::Prose(line) => line.text.clone(),
                    Kind::Heading(level, line) => format!("h{level} {}", line.text),
                    Kind::Code(code) => format!("code {code}"),
                    Kind::Table(rows) => rows
                        .iter()
                        .map(|row| {
                            let cells: Vec<_> = row.iter().map(|c| c.text.as_str()).collect();
                            cells.join("|")
                        })
                        .collect::<Vec<_>>()
                        .join("/"),
                    Kind::Rule => "rule".into(),
                };
                format!("{}{}{:?} {words}", block.quote, block.list, block.mark)
            })
            .collect()
    }

    #[test]
    fn a_document_keeps_its_blocks_marks_and_depths() {
        let source =
            "# A\n\ntext `x`\nmore\n\n> said\n\n- one\n- two\n  1. deep\n- [x] ok\n\n---\n";
        let expected = [
            "00None h1 A",
            "00None text x more",
            "10None said",
            "01Some(Dot) one",
            "01Some(Dot) two",
            "02Some(Number(1)) deep",
            "01Some(Task(true)) ok",
            "00None rule",
        ];
        assert_eq!(told(source), expected);
        assert_eq!(
            told("|a|b|\n|-|-|\n|1|**2**|\n\n```rust\nfn x() {}\n```"),
            ["00None a|b/1|2", "00None code fn x() {}"]
        );
    }

    #[test]
    fn spans_name_the_bytes_they_cover() {
        let blocks = parse("日 **太字** [l](https://e.x)");
        let Kind::Prose(line) = &blocks[0].kind else {
            panic!()
        };
        let covered: Vec<_> = (line.spans.iter())
            .map(|s| &line.text[s.bytes.clone()])
            .collect();
        assert_eq!(covered, ["太字", "l"]);
        assert_eq!(line.spans[1].url.as_deref(), Some("https://e.x"));
    }
}
