//! Markdown away from a conversation: issues, notes, reports, GitHub's threads
//! and files. It is read once while it is shown, and laid out only where it is
//! in view.
use crate::{
    conversation::{
        document::{self, Span, Target},
        inline::Ink,
    },
    diagrams::{self, Kind as DiagramKind, Picture as DiagramPicture, State as DiagramState, math},
    emoji,
    sidebar::Draw,
    theme,
};
use eframe::egui::{
    self, Align2, Color32, FontId, Galley, Pos2, Rect, Sense, StrokeKind, Ui, cache::ComputerMut,
    cache::FrameCache, pos2, text::CCursor, text::LayoutJob, text::TextFormat,
    text_selection::LabelSelectionState, vec2,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Tag, TagEnd};
use std::ops::Range;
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
    Picture(egui::TextureHandle, egui::Vec2, String),
    Prose(Line),
    Heading(u8, Line),
    Code(String),
    Mermaid(String),
    Math(String),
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

/// How high each block came out, for a width, size, scale and diagram revision.
type Heights = ((u32, u32, u32, u64), Vec<Option<f32>>);

#[derive(Default)]
pub(crate) struct Doc {
    blocks: Vec<Block>,
    heights: Mutex<Heights>,
}

#[derive(Default)]
struct Read;
impl ComputerMut<(&str, &[u64]), Arc<Doc>> for Read {
    fn compute(&mut self, (source, numbers): (&str, &[u64])) -> Arc<Doc> {
        let mut blocks = parse(source);
        if !numbers.is_empty() {
            let known = numbers.iter().copied().collect();
            let link = |line: &mut Line| {
                let mut doc = document::Document {
                    text: std::mem::take(&mut line.text),
                    spans: std::mem::take(&mut line.spans),
                    ..Default::default()
                };
                doc.link_issues(&known);
                line.text = doc.text;
                line.spans = doc.spans;
            };
            for block in &mut blocks {
                match &mut block.kind {
                    Kind::Heading(_, line) | Kind::Prose(line) => link(line),
                    Kind::Table(rows) => rows.iter_mut().flatten().for_each(link),
                    _ => {}
                }
            }
        }
        Arc::new(Doc {
            blocks,
            ..Doc::default()
        })
    }
}

fn parse(source: &str) -> Vec<Block> {
    parse_with(source, |_| None)
}

type LocalImage = (egui::TextureHandle, egui::Vec2);

pub(crate) fn file(source: &str, load: impl FnMut(&str) -> Option<LocalImage>) -> Doc {
    Doc {
        blocks: parse_with(source, load),
        ..Default::default()
    }
}

fn parse_with(source: &str, mut load: impl FnMut(&str) -> Option<LocalImage>) -> Vec<Block> {
    let prepared = math::prepare(source);
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_MATH;
    let mut blocks: Vec<Block> = Vec::new();
    let mut line = Line::default();
    let (mut quote, mut bold) = (0usize, 0usize);
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut mark = None;
    let mut url: Option<String> = None;
    let mut heading = 0;
    let mut code: Option<(Option<DiagramKind>, String)> = None;
    let mut table: Vec<Vec<Line>> = Vec::new();
    let mut events = math::events(&prepared, options);
    while let Some(event) = events.next() {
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
                let diagram = match kind {
                    CodeBlockKind::Fenced(info) => math::fenced_kind(&info),
                    CodeBlockKind::Indented => None,
                };
                code = Some((diagram, String::new()))
            }
            Event::End(TagEnd::CodeBlock) => {
                let (diagram, text) = code.take().unwrap_or_default();
                let trimmed = text.trim_end_matches('\n').to_owned();
                done = Some(match diagram {
                    Some(DiagramKind::Mermaid) => Kind::Mermaid(trimmed),
                    Some(DiagramKind::DisplayMath) => Kind::Math(trimmed),
                    _ => Kind::Code(trimmed),
                });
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
            Event::Start(Tag::Image { dest_url, .. }) if table.is_empty() => {
                if let Some((texture, size)) = load(&dest_url) {
                    if !line.text.trim().is_empty() {
                        blocks.push(Block {
                            kind: Kind::Prose(std::mem::take(&mut line)),
                            quote,
                            list: lists.len(),
                            mark: mark.take(),
                        });
                    }
                    let mut alt = String::new();
                    for event in events.by_ref() {
                        match event {
                            Event::End(TagEnd::Image) => break,
                            Event::Text(t) | Event::Code(t) => alt.push_str(&t),
                            _ => {}
                        }
                    }
                    done = Some(Kind::Picture(texture, size, alt));
                } else {
                    url = Some(dest_url.to_string());
                }
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                url = Some(dest_url.to_string())
            }
            Event::End(TagEnd::Link | TagEnd::Image) => url = None,
            Event::Rule => done = Some(Kind::Rule),
            Event::SoftBreak => line.text.push(' '),
            Event::HardBreak => line.text.push('\n'),
            Event::Code(t) => span(&mut line, &t, bold > 0, true, false, url.clone()),
            Event::InlineMath(t) => span(&mut line, &t, false, false, true, None),
            Event::DisplayMath(t) => {
                if !line.text.trim().is_empty() {
                    blocks.push(Block {
                        kind: Kind::Prose(std::mem::take(&mut line)),
                        quote,
                        list: lists.len(),
                        mark: mark.take(),
                    });
                }
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    done = Some(Kind::Math(trimmed.to_owned()));
                }
            }
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => match &mut code {
                Some((_, code)) => code.push_str(&t),
                None => span(&mut line, &t, bold > 0, false, false, url.clone()),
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

fn span(line: &mut Line, text: &str, bold: bool, code: bool, math: bool, url: Option<String>) {
    let start = line.text.len();
    line.text.push_str(text);
    if bold || code || math || url.is_some() {
        line.spans.push(Span {
            bytes: start..line.text.len(),
            bold,
            code,
            math,
            url,
        });
    }
}

/// Draws `source` from the top left of what `ui` has left, its prose `size`
/// high. A link opens as the settings say.
pub fn show(ui: &mut Ui, source: &str, size: f32, draw: &mut Draw<'_>) {
    render(ui, source, size, &[], None, draw)
}

pub fn issue(ui: &mut Ui, source: &str, env: &tsumugi_model::EnvironmentId, draw: &mut Draw<'_>) {
    let all = tsumugi_core::tree::listed_issues(draw.state.view.hosts.work(env));
    let numbers: Vec<_> = all.iter().map(|i| i.number).collect();
    render(ui, source, 14.5, &numbers, Some(env), draw)
}

fn render(
    ui: &mut Ui,
    source: &str,
    size: f32,
    numbers: &[u64],
    env: Option<&tsumugi_model::EnvironmentId>,
    draw: &mut Draw<'_>,
) {
    let doc = ui.memory_mut(|m| {
        let cache = m.caches.cache::<FrameCache<Arc<Doc>, Read>>();
        cache.get((source, numbers)).clone()
    });
    display(ui, &doc, size, env, draw)
}

pub(crate) fn display(
    ui: &mut Ui,
    doc: &Doc,
    size: f32,
    env: Option<&tsumugi_model::EnvironmentId>,
    draw: &mut Draw<'_>,
) {
    let diagrams_rev = diagrams::poll(ui.ctx());
    let width = ui.available_width().clamp(40., MEASURE);
    let scale = ui.ctx().pixels_per_point();
    let key = (
        width.to_bits(),
        size.to_bits(),
        scale.to_bits(),
        diagrams_rev,
    );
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
            let height = paint(ui, id.with(at), block, origin, room, size, env, draw);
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

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &mut Ui,
    id: egui::Id,
    block: &Block,
    origin: Pos2,
    room: f32,
    size: f32,
    env: Option<&tsumugi_model::EnvironmentId>,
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
        Kind::Picture(texture, natural, alt) => {
            let scaled = *natural * (size / 15.);
            let rect = Rect::from_min_size(origin, scaled * (room / scaled.x).min(1.));
            let response = ui.interact(rect, id, Sense::hover());
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, alt.as_str()));
            ui.painter().image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            rect.height()
        }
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
                env,
                draw,
            )
            .y
        }
        Kind::Heading(level, line) => {
            let font = theme::bold(size * [1.5, 1.28, 1.12, 1.][usize::from(*level) - 1]);
            let ink = theme.var("--text");
            let height = text(ui, id, line, font, origin, room, ink, env, draw).y;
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
        Kind::Code(code) => code_block(ui, id, code, None, origin, room, size, draw),
        Kind::Mermaid(code) => diagram_block(
            ui,
            id,
            DiagramKind::Mermaid,
            "Diagram",
            code,
            origin,
            room,
            size,
            draw,
        ),
        Kind::Math(code) => diagram_block(
            ui,
            id,
            DiagramKind::DisplayMath,
            "Formula",
            code,
            origin,
            room,
            size,
            draw,
        ),
        Kind::Table(rows) => table(ui, id, rows, origin, room, size, env, draw),
    }
}

#[allow(clippy::too_many_arguments)]
fn diagram_block(
    ui: &mut Ui,
    id: egui::Id,
    kind: DiagramKind,
    label: &str,
    code: &str,
    origin: Pos2,
    room: f32,
    size: f32,
    draw: &mut Draw<'_>,
) -> f32 {
    let scale = ui.ctx().pixels_per_point();
    match diagrams::get(ui.ctx(), kind, code, &draw.theme.palette, size, scale) {
        DiagramState::Ready(picture) => {
            let fitted = diagrams::fit(picture.size, (room - 16.).max(40.));
            let height = (fitted.y + 16.).max(28.);
            let ground = Rect::from_min_size(origin, vec2(room, height));
            // Keep an invisible selectable galley of the source so dragging a
            // selection across the block copies the exact source.
            let source_galley = ui.painter().layout(
                code.to_owned(),
                FontId::monospace(1.0),
                Color32::TRANSPARENT,
                (room - 8.).max(1.),
            );
            let r = ui.interact(ground, id, Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label));
            LabelSelectionState::label_text_selection(
                ui,
                &r,
                origin + vec2(4., 4.),
                source_galley,
                Color32::TRANSPARENT,
                egui::Stroke::NONE,
            );
            let img_min = pos2(origin.x + ((room - fitted.x) * 0.5).max(0.), origin.y + 8.);
            let snapped = ((img_min.to_vec2() * scale).round() / scale).to_pos2();
            let img_rect = Rect::from_min_size(snapped, fitted);
            ui.painter().image(
                picture.texture.id(),
                img_rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            if ui.rect_contains_pointer(ground) {
                let button =
                    Rect::from_min_size(ground.right_top() + vec2(-58., 4.), vec2(54., 24.));
                let copy = egui::Button::new(egui::RichText::new("Copy").size(12.));
                if ui.put(button, copy).clicked() {
                    ui.copy_text(code.to_owned())
                }
            }
            height
        }
        DiagramState::Pending => code_block(ui, id, code, None, origin, room, size, draw),
        DiagramState::Failed(note) => {
            let text = format!("{label} not rendered: {note}");
            code_block(ui, id, code, Some(&text), origin, room, size, draw)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn code_block(
    ui: &mut Ui,
    id: egui::Id,
    code: &str,
    note: Option<&str>,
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
    let extra = if note.is_some() { 18. } else { 0. };
    let height = galley.size().y + 20. + extra;
    let ground = Rect::from_min_size(origin, vec2(room, height));
    ui.painter().rect_filled(ground, 6., theme.var("--raised"));
    let at = origin + vec2(12., 10.);
    let r = ui.interact(ground, id, Sense::click_and_drag());
    let pictures = emoji::gapped(code).1;
    glyphs(ui, &r, at, galley, pictures, ink, size, draw);
    if let Some(note) = note {
        let note_galley = theme::line(
            ui.painter(),
            note,
            FontId::proportional(11.5),
            theme.quiet,
            (room - 24.).max(1.),
        );
        ui.painter().galley(
            pos2(ground.left() + 12., ground.bottom() - 16.),
            note_galley,
            theme.quiet,
        );
    }
    if ui.rect_contains_pointer(ground) {
        let button = Rect::from_min_size(ground.right_top() + vec2(-58., 4.), vec2(54., 24.));
        let copy = egui::Button::new(egui::RichText::new("Copy").size(12.));
        if ui.put(button, copy).clicked() {
            ui.copy_text(code.to_owned())
        }
    }
    height
}

#[allow(clippy::too_many_arguments)]
fn table(
    ui: &mut Ui,
    id: egui::Id,
    rows: &[Vec<Line>],
    origin: Pos2,
    room: f32,
    size: f32,
    env: Option<&tsumugi_model::EnvironmentId>,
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
            let shown = text(
                ui,
                id,
                cell,
                font(at == 0),
                from,
                wide - 16.,
                ink,
                env,
                draw,
            );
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
    env: Option<&tsumugi_model::EnvironmentId>,
    draw: &mut Draw<'_>,
) -> egui::Vec2 {
    let size = font.size;
    let scale = ui.ctx().pixels_per_point();
    let link = Ink {
        link: draw.theme.accent,
    };
    let mut ready_formulas: Vec<(Range<usize>, DiagramPicture, egui::Vec2)> = Vec::new();
    let mut failed_formulas: Vec<(Range<usize>, String)> = Vec::new();
    let (galley, links, codes) = if line.spans.iter().any(|s| s.math) {
        layout_line_with_math(
            ui,
            line,
            font,
            room,
            ink,
            link.link,
            draw,
            &mut ready_formulas,
            &mut failed_formulas,
        )
    } else {
        link.layout(ui, &line.text, 0, &line.spans, font, room)
    };
    let bytes = crate::conversation::bytes(&line.text, 0);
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
        match document::target(url, std::path::Path::new("")) {
            Some(Target::Issue(number)) => {
                if let Some(env) = env
                    && let Some(issue) = crate::chrome::issue::named(&draw.state.view, env, number)
                {
                    r.clone().on_hover_text(&issue.title);
                    if r.clicked() {
                        draw.out
                            .push(Msg::LocalIssueShow(env.clone(), issue.id.clone()));
                    }
                }
            }
            Some(Target::Web(url)) if r.clicked() => {
                draw.out.push(Msg::OpenLink {
                    environment: draw.state.view.hosts.environment.clone(),
                    url,
                    modifier: ui.input(|i| i.modifiers.command || i.modifiers.shift),
                });
            }
            _ => {}
        }
    }
    let extent = galley.size();
    let pictures = emoji::gapped(&line.text).1;
    let formula_galley =
        (!ready_formulas.is_empty() || !failed_formulas.is_empty()).then(|| galley.clone());
    glyphs(ui, &r, origin, galley, pictures, ink, size, draw);
    if let Some(galley) = formula_galley {
        for (range, picture, fitted) in &ready_formulas {
            let a = bytes.partition_point(|b| *b < range.start);
            let b = bytes
                .partition_point(|b| *b < range.end)
                .min(bytes.len().saturating_sub(1));
            let g_start = galley.pos_from_cursor(CCursor::new(a));
            let g_end = galley.pos_from_cursor(CCursor::new(b));
            let center_x = if g_start.top() == g_end.top() {
                let span_w = (g_end.left() - g_start.left()).max(fitted.x);
                g_start.left() + span_w * 0.5
            } else {
                g_start.left() + fitted.x * 0.5
            };
            let center = origin + vec2(center_x, g_start.center().y);
            let min = ((center - *fitted * 0.5).to_vec2() * scale).round() / scale;
            let img_rect = Rect::from_min_size(min.to_pos2(), *fitted);
            ui.painter().image(
                picture.texture.id(),
                img_rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        for (range, note) in &failed_formulas {
            let a = bytes.partition_point(|b| *b < range.start);
            let b = bytes
                .partition_point(|b| *b < range.end)
                .min(bytes.len().saturating_sub(1));
            let mut area: Option<Rect> = None;
            for k in a..b {
                let start = galley.pos_from_cursor(CCursor::new(k));
                let end = galley.pos_from_cursor(CCursor::new(k + 1));
                let right = if end.top() == start.top() {
                    end.left()
                } else {
                    start.left() + 8.
                };
                let seg = Rect::from_min_max(
                    origin + pos2(start.left(), start.top()).to_vec2(),
                    origin + pos2(right, start.bottom()).to_vec2(),
                );
                ui.painter().line_segment(
                    [seg.left_bottom(), seg.right_bottom()],
                    (1., draw.theme.quiet),
                );
                area = Some(area.map_or(seg, |acc| acc.union(seg)));
            }
            if let Some(area) = area {
                ui.interact(area, id.with(("math-fail", range.start)), Sense::hover())
                    .on_hover_text(format!("Formula not rendered: {note}"));
            }
        }
    }
    extent
}

#[allow(clippy::too_many_arguments)]
fn layout_line_with_math(
    ui: &Ui,
    line: &Line,
    font: FontId,
    room: f32,
    ink: Color32,
    link_color: Color32,
    draw: &Draw<'_>,
    ready: &mut Vec<(Range<usize>, DiagramPicture, egui::Vec2)>,
    failed: &mut Vec<(Range<usize>, String)>,
) -> (
    Arc<Galley>,
    crate::conversation::inline::Links,
    crate::conversation::inline::Codes,
) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = room;
    let mut plain = TextFormat::simple(font.clone(), ink);
    let base_line = (plain.font_id.size * 1.5).round();
    plain.line_height = Some(base_line);
    plain.valign = egui::Align::Center;
    let scale = ui.ctx().pixels_per_point();
    let mut gap = 0.;
    let mut at = 0;
    let mut links = Vec::new();
    let mut codes = Vec::new();

    for span in &line.spans {
        let a = span.bytes.start;
        let b = span.bytes.end;
        if a > at {
            job.append(
                &emoji::gapped(&line.text[at..a]).0,
                std::mem::take(&mut gap),
                plain.clone(),
            );
        }
        if span.math {
            let formula_src = &line.text[a..b];
            match diagrams::get(
                ui.ctx(),
                DiagramKind::InlineMath,
                formula_src,
                &draw.theme.palette,
                font.size,
                scale,
            ) {
                DiagramState::Ready(picture) => {
                    let fitted = diagrams::fit(picture.size, (room - 4.).max(1.));
                    let chars = formula_src.chars().count().max(1);
                    let fs = (fitted.x / (chars as f32 * 0.65)).clamp(1.0, font.size);
                    let base_w = ui
                        .painter()
                        .layout_no_wrap(
                            formula_src.to_owned(),
                            FontId::monospace(fs),
                            Color32::TRANSPARENT,
                        )
                        .size()
                        .x;
                    let mut format = plain.clone();
                    format.font_id = FontId::monospace(fs);
                    format.color = Color32::TRANSPARENT;
                    format.line_height = Some(fitted.y.max(base_line));
                    let (pad, spacing) = if chars > 1 {
                        (1.5, ((fitted.x - base_w) / (chars - 1) as f32).max(0.01))
                    } else {
                        (((fitted.x - base_w) * 0.5).max(1.5), 0.)
                    };
                    // Keep the exact source text in the galley so LabelSelectionState
                    // copies the formula source when selected. egui spaces the first
                    // glyph of a section too, so that one stands by itself.
                    let gapped = emoji::gapped(formula_src).0;
                    let first = gapped.chars().next().map_or(0, char::len_utf8);
                    job.append(
                        &gapped[..first],
                        std::mem::take(&mut gap).max(pad),
                        format.clone(),
                    );
                    if first < gapped.len() {
                        format.extra_letter_spacing = spacing;
                        job.append(&gapped[first..], 0., format);
                    }
                    ready.push((a..b, picture, fitted));
                    gap = pad;
                }
                other => {
                    if let DiagramState::Failed(note) = other {
                        failed.push((a..b, note));
                    }
                    let mut format = plain.clone();
                    format.font_id = FontId::monospace((font.size * 0.88).round());
                    codes.push(a..b);
                    gap += 5.;
                    job.append(&emoji::gapped(formula_src).0, gap, format);
                    gap = 5.;
                }
            }
            at = b;
            continue;
        }
        let mut format = plain.clone();
        if span.bold {
            format.font_id = theme::bold(format.font_id.size);
        }
        if span.code {
            format.font_id = FontId::monospace(14.);
            codes.push(a..b);
            gap += 5.;
        }
        if let Some(url) = &span.url {
            format.color = link_color;
            links.push((span.bytes.clone(), url.clone()));
        }
        job.append(&emoji::gapped(&line.text[a..b]).0, gap, format);
        gap = if span.code { 5. } else { 0. };
        at = b;
    }
    if at < line.text.len() || job.sections.is_empty() {
        job.append(&emoji::gapped(&line.text[at..]).0, gap, plain);
    }
    (ui.painter().layout_job(job), links, codes)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_file_images_resolve_and_keep_surrounding_text() {
        let ctx = egui::Context::default();
        let source = "before ![plot](chart.png) after";
        let doc = file(source, |url| {
            assert_eq!(url, "chart.png");
            Some((
                ctx.load_texture(
                    "image",
                    egui::ColorImage::filled([1, 1], Color32::WHITE),
                    Default::default(),
                ),
                vec2(1., 1.),
            ))
        });
        assert!(matches!(&doc.blocks[0].kind, Kind::Prose(line) if line.text.trim() == "before"));
        assert!(matches!(&doc.blocks[1].kind, Kind::Picture(_, _, alt) if alt == "plot"));
        assert!(matches!(&doc.blocks[2].kind, Kind::Prose(line) if line.text.trim() == "after"));
        assert!(
            matches!(&parse(source)[0].kind, Kind::Prose(line) if line.text == "before plot after")
        );
    }

    #[test]
    fn issue_links_keep_formatting_and_leave_unknown_numbers_and_web_links_alone() {
        let source = "## **see #7**\n\n次 #8 `#7` [#7](https://example.org)\n\n|issue|\n|---|\n|#7|\n\n```\n#7\n```";
        let doc = Read.compute((source, &[7][..]));
        let Kind::Heading(2, heading) = &doc.blocks[0].kind else {
            panic!()
        };
        let link = heading.spans.last().unwrap();
        assert!(link.bold);
        assert_eq!(&heading.text[link.bytes.clone()], "#7");
        assert_eq!(link.url.as_deref(), Some("issue:7"));
        let Kind::Prose(body) = &doc.blocks[1].kind else {
            panic!()
        };
        assert_eq!(body.spans.len(), 2);
        assert!(body.spans[0].code);
        assert_eq!(body.spans[0].url.as_deref(), Some("issue:7"));
        assert_eq!(body.spans[1].url.as_deref(), Some("https://example.org"));
        let Kind::Table(rows) = &doc.blocks[2].kind else {
            panic!()
        };
        assert_eq!(rows[1][0].spans[0].url.as_deref(), Some("issue:7"));
        assert!(matches!(&doc.blocks[3].kind,Kind::Code(text) if text == "#7"));
        let ordinary = Read.compute((source, &[][..]));
        let Kind::Heading(_, heading) = &ordinary.blocks[0].kind else {
            panic!()
        };
        assert!(heading.spans.iter().all(|span| span.url.is_none()));
    }

    fn told(source: &str) -> Vec<String> {
        parse(source)
            .iter()
            .map(|block| {
                let words = match &block.kind {
                    Kind::Prose(line) => line.text.clone(),
                    Kind::Heading(level, line) => format!("h{level} {}", line.text),
                    Kind::Code(code) => format!("code {code}"),
                    Kind::Mermaid(code) => format!("mermaid {code}"),
                    Kind::Math(code) => format!("math {code}"),
                    Kind::Table(rows) => rows
                        .iter()
                        .map(|row| {
                            let cells: Vec<_> = row.iter().map(|c| c.text.as_str()).collect();
                            cells.join("|")
                        })
                        .collect::<Vec<_>>()
                        .join("/"),
                    Kind::Picture(_, _, alt) => alt.clone(),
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

    #[test]
    fn markdown_recognises_mermaid_display_math_and_inline_math() {
        let source = concat!(
            "Inline $E = mc^2$ and \\(a + b\\)\n\n",
            "$$\n\\frac{1}{2}\n$$\n\n",
            "\\[x^2\\]\n\n",
            "```math\ny = mx + b\n```\n\n",
            "```mermaid\ngraph LR;\nA-->B;\n```\n",
        );
        let blocks = parse(source);
        let Kind::Prose(line) = &blocks[0].kind else {
            panic!()
        };
        let math: Vec<_> = line
            .spans
            .iter()
            .filter(|s| s.math)
            .map(|s| &line.text[s.bytes.clone()])
            .collect();
        assert_eq!(math, ["E = mc^2", "a + b"]);
        assert_eq!(
            told(source),
            [
                "00None Inline E = mc^2 and a + b",
                "00None math \\frac{1}{2}",
                "00None math x^2",
                "00None math y = mx + b",
                "00None mermaid graph LR;\nA-->B;",
            ]
        );
    }
}

#[cfg(test)]
mod markdown_rendering {
    use super::*;

    #[test]
    fn inline_styles_and_fences_survive_both_readers() {
        let source = "*one* ~~two~~\n\n```DiFF extra\n+a\n-b\n```";
        let blocks = parse(source);
        let Kind::Prose(line) = &blocks[0].kind else { panic!() };
        assert!(line.spans[0].italic && line.spans[1].strike);
        let Kind::Code(_, syntax) = &blocks[1].kind else { panic!() };
        assert_eq!(syntax.language.as_deref(), Some("diff"));
        assert_eq!(syntax.tokens[0].kind, TokenKind::Added);
        assert_eq!(syntax.tokens[1].kind, TokenKind::Removed);
        let doc = document::parse(source);
        assert!(doc.spans[0].italic && doc.spans[1].strike);
        assert_eq!(doc.languages[&1], "diff");
    }

    #[test]
    fn long_blocks_skip_the_lexer() {
        let syntax = Syntax::new(&"+a\n".repeat(2001), Some("diff".into()));
        assert!(syntax.tokens.is_empty());
    }

    #[test]
    fn alerts_are_recognised_in_both_readers() {
        for name in ["NOTE","TIP","IMPORTANT","WARNING","CAUTION"] {
            let source = format!("> [!{name}]\n> body");
            let alert = parse(&source)[0].alert.unwrap();
            assert_eq!(alert.title().to_uppercase(), name);
            assert_eq!(document::parse(&source).alerts[&0], alert);
        }
    }

    #[test]
    fn properties_belong_only_to_files() {
        let source = "---\ntags: [a, b]\n---\ntext";
        assert!(matches!(file(source, |_| None).blocks[0].kind, Kind::Properties(_)));
        assert!(matches!(parse(source)[0].kind, Kind::Rule));
        assert!(document::parse(source).text.contains("tags"));
    }
}
