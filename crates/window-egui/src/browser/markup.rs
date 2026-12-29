//! Drawing on a still of the page, as a pen, a highlighter, arrows, boxes,
//! ellipses and text; the drawing and the still leave as one image. The still
//! and what is drawn are the window's own: the page's scripts never meet them.

use crate::sidebar::Draw;
use base64::Engine;
use eframe::egui::{
    self, Align2, Color32, FontId, Id, Key, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    TextEdit, TextureHandle, Ui, pos2, vec2,
};
use resvg::{tiny_skia, usvg};
use std::fmt::Write as _;
use tsumugi_core::icons::Icon;

const COLOURS: [(u8, u8, u8); 7] = [
    (0xef, 0x44, 0x44),
    (0xf9, 0x73, 0x16),
    (0xea, 0xb3, 0x08),
    (0x22, 0xc5, 0x5e),
    (0x3b, 0x82, 0xf6),
    (0x11, 0x18, 0x27),
    (0xff, 0xff, 0xff),
];
const WIDTHS: [f32; 3] = [2., 4., 8.];
const SIZES: [f32; 5] = [14., 18., 24., 32., 48.];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Tool {
    #[default]
    Pen,
    Highlight,
    Arrow,
    Rect,
    Ellipse,
    Text,
    Eraser,
}

const TOOLS: [(Tool, &str, Icon); 7] = [
    (Tool::Pen, "Pen", Icon::Pencil),
    (Tool::Highlight, "Highlighter", Icon::Highlight),
    (Tool::Arrow, "Arrow", Icon::ArrowUpRight),
    (Tool::Rect, "Rectangle", Icon::Square),
    (Tool::Ellipse, "Ellipse", Icon::Circle),
    (Tool::Text, "Text", Icon::Typography),
    (Tool::Eraser, "Eraser", Icon::Eraser),
];

/// One mark, in points from the top left of the still as it was drawn on.
#[derive(Clone, Debug)]
struct Mark {
    tool: Tool,
    colour: (u8, u8, u8),
    /// The stroke's width, or the text's size.
    width: f32,
    /// A pen's path; else its two ends, or where the text stands.
    points: Vec<[f32; 2]>,
    text: String,
}

/// The marks, with what was there before each change and after each undone.
#[derive(Default)]
struct Board {
    marks: Vec<Mark>,
    past: Vec<Vec<Mark>>,
    future: Vec<Vec<Mark>>,
}

impl Board {
    fn commit(&mut self, next: Vec<Mark>) {
        self.past.push(std::mem::replace(&mut self.marks, next));
        self.future.clear();
    }

    fn add(&mut self, mark: Mark) {
        let mut next = self.marks.clone();
        next.push(mark);
        self.commit(next);
    }

    fn undo(&mut self) {
        if let Some(before) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.marks, before));
        }
    }

    fn redo(&mut self) {
        if let Some(after) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.marks, after));
        }
    }

    /// Takes away the last mark drawn under `at`.
    fn erase(&mut self, at: [f32; 2]) {
        if let Some(under) = self.marks.iter().rposition(|mark| hits(mark, at)) {
            let mut next = self.marks.clone();
            next.remove(under);
            self.commit(next);
        }
    }
}

fn near(p: [f32; 2], a: [f32; 2], b: [f32; 2], tolerance: f32) -> bool {
    let (p, a, b) = (pos2(p[0], p[1]), pos2(a[0], a[1]), pos2(b[0], b[1]));
    let along = b - a;
    let length = along.length_sq();
    let t = if length == 0. {
        0.
    } else {
        ((p - a).dot(along) / length).clamp(0., 1.)
    };
    p.distance(a + along * t) <= tolerance
}

/// Roughly how wide `text` of `size` is: enough to take it by.
fn wide(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| if c.is_ascii() { size * 0.6 } else { size })
        .sum()
}

fn hits(mark: &Mark, at: [f32; 2]) -> bool {
    let tolerance = mark.width.max(8.) + 4.;
    let Some(&first) = mark.points.first() else {
        return false;
    };
    let last = mark.points.last().copied().unwrap_or(first);
    let inside = |min: [f32; 2], max: [f32; 2], by: f32| {
        (0..2).all(|i| at[i] >= min[i] - by && at[i] <= max[i] + by)
    };
    match mark.tool {
        Tool::Pen | Tool::Highlight => {
            near(at, first, first, tolerance)
                || mark
                    .points
                    .windows(2)
                    .any(|ends| near(at, ends[0], ends[1], tolerance))
        }
        Tool::Arrow => near(at, first, last, tolerance),
        Tool::Rect | Tool::Ellipse => inside(
            [first[0].min(last[0]), first[1].min(last[1])],
            [first[0].max(last[0]), first[1].max(last[1])],
            tolerance,
        ),
        Tool::Text => inside(
            first,
            [
                first[0] + wide(&mark.text, mark.width),
                first[1] + mark.width,
            ],
            4.,
        ),
        Tool::Eraser => false,
    }
}

/// The ends of the two strokes of the head of an arrow.
fn head(from: [f32; 2], to: [f32; 2], width: f32) -> Option<[[f32; 2]; 2]> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    if dx == 0. && dy == 0. {
        return None;
    }
    let angle = dy.atan2(dx);
    let size = (width * 3.5).max(10.);
    Some([-0.45, 0.45].map(|turn| {
        let back = angle + std::f32::consts::PI + turn;
        [to[0] + size * back.cos(), to[1] + size * back.sin()]
    }))
}

/// What stands around a text so that it reads on any ground.
fn halo(colour: (u8, u8, u8)) -> Color32 {
    if colour == (0xff, 0xff, 0xff) {
        Color32::from_black_alpha(180)
    } else {
        Color32::from_white_alpha(230)
    }
}

fn paint(painter: &Painter, origin: Pos2, mark: &Mark) {
    let at = |p: [f32; 2]| origin + vec2(p[0], p[1]);
    let (r, g, b) = mark.colour;
    let ink = Color32::from_rgb(r, g, b);
    let stroke = Stroke::new(mark.width, ink);
    let Some(&first) = mark.points.first() else {
        return;
    };
    let last = mark.points.last().copied().unwrap_or(first);
    match mark.tool {
        Tool::Pen | Tool::Highlight => {
            let stroke = if mark.tool == Tool::Highlight {
                Stroke::new(mark.width * 4., ink.gamma_multiply(0.35))
            } else {
                stroke
            };
            if mark.points.len() == 1 {
                painter.circle_filled(at(first), (stroke.width / 2.).max(1.), stroke.color);
            } else {
                painter.line(mark.points.iter().map(|p| at(*p)).collect(), stroke);
            }
        }
        Tool::Arrow => {
            painter.line_segment([at(first), at(last)], stroke);
            for end in head(first, last, mark.width).into_iter().flatten() {
                painter.line_segment([at(last), at(end)], stroke);
            }
        }
        Tool::Rect => {
            let rect = Rect::from_two_pos(at(first), at(last));
            painter.rect_stroke(rect, 0., stroke, StrokeKind::Middle);
        }
        Tool::Ellipse => {
            let rect = Rect::from_two_pos(at(first), at(last));
            painter.add(Shape::ellipse_stroke(
                rect.center(),
                rect.size() / 2.,
                stroke,
            ));
        }
        Tool::Text => {
            let font = FontId::proportional(mark.width);
            let around = (mark.width / 12.).max(1.);
            for (x, y) in [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)] {
                painter.text(
                    at(first) + vec2(x, y) * around,
                    Align2::LEFT_TOP,
                    &mark.text,
                    font.clone(),
                    halo(mark.colour),
                );
            }
            painter.text(at(first), Align2::LEFT_TOP, &mark.text, font, ink);
        }
        Tool::Eraser => {}
    }
}

fn escaped(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => String::from(c),
        })
        .collect()
}

/// The marks as a picture of `size` points, with nothing behind them.
fn svg(marks: &[Mark], size: [f32; 2]) -> String {
    let [w, h] = size;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" fill="none" stroke-linecap="round" stroke-linejoin="round">"#
    );
    for mark in marks {
        let (r, g, b) = mark.colour;
        let ink = format!("#{r:02x}{g:02x}{b:02x}");
        let width = mark.width;
        let Some(&first) = mark.points.first() else {
            continue;
        };
        let last = mark.points.last().copied().unwrap_or(first);
        let (x, y) = (first[0].min(last[0]), first[1].min(last[1]));
        let (dx, dy) = ((last[0] - first[0]).abs(), (last[1] - first[1]).abs());
        let line = |a: [f32; 2], b: [f32; 2]| {
            format!(
                r#"<path d="M{} {}L{} {}" stroke="{ink}" stroke-width="{width}"/>"#,
                a[0], a[1], b[0], b[1]
            )
        };
        // Writing to a String does not fail.
        let _ = match mark.tool {
            Tool::Pen | Tool::Highlight => {
                let (width, opacity) = if mark.tool == Tool::Highlight {
                    (width * 4., 0.35)
                } else {
                    (width, 1.)
                };
                if mark.points.len() == 1 {
                    write!(
                        out,
                        r#"<circle cx="{}" cy="{}" r="{}" fill="{ink}" fill-opacity="{opacity}"/>"#,
                        first[0],
                        first[1],
                        (width / 2.).max(1.)
                    )
                } else {
                    let path: Vec<_> = mark
                        .points
                        .iter()
                        .map(|p| format!("{} {}", p[0], p[1]))
                        .collect();
                    write!(
                        out,
                        r#"<path d="M{}" stroke="{ink}" stroke-width="{width}" stroke-opacity="{opacity}"/>"#,
                        path.join("L")
                    )
                }
            }
            Tool::Arrow => {
                out.push_str(&line(first, last));
                for end in head(first, last, width).into_iter().flatten() {
                    out.push_str(&line(last, end));
                }
                Ok(())
            }
            Tool::Rect => write!(
                out,
                r#"<rect x="{x}" y="{y}" width="{dx}" height="{dy}" stroke="{ink}" stroke-width="{width}"/>"#
            ),
            Tool::Ellipse => write!(
                out,
                r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" stroke="{ink}" stroke-width="{width}"/>"#,
                x + dx / 2.,
                y + dy / 2.,
                dx / 2.,
                dy / 2.
            ),
            Tool::Text => {
                let around = halo(mark.colour);
                let (edge, opacity) = if around.r() == 0 {
                    ("#000000", 0.7)
                } else {
                    ("#ffffff", 0.9)
                };
                write!(
                    out,
                    r#"<text x="{}" y="{}" font-family="sans-serif" font-weight="600" font-size="{width}" fill="{ink}" stroke="{edge}" stroke-opacity="{opacity}" stroke-width="{}" paint-order="stroke">{}</text>"#,
                    first[0],
                    first[1] + width * 0.85,
                    (width / 6.).max(2.),
                    escaped(&mark.text)
                )
            }
            Tool::Eraser => Ok(()),
        };
    }
    out.push_str("</svg>");
    out
}

/// The still with the marks on it, as a PNG: `stage` is the size in points
/// they were drawn over.
fn composed(still: &[u8], marks: &[Mark], stage: [f32; 2]) -> Result<Vec<u8>, String> {
    let still = image::load_from_memory(still)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let (width, height) = still.dimensions();
    let size = tiny_skia::IntSize::from_wh(width, height).ok_or("The page has no picture")?;
    let mut pixels =
        tiny_skia::Pixmap::from_vec(still.into_raw(), size).ok_or("The page has no picture")?;
    let mut options = usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_str(&svg(marks, stage), &options).map_err(|e| e.to_string())?;
    let scale = width as f32 / stage[0].max(1.);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    // Opaque throughout, so its premultiplied pixels are the plain ones.
    let out = image::RgbaImage::from_raw(width, height, pixels.take())
        .ok_or("The page has no picture")?;
    let mut png = std::io::Cursor::new(Vec::new());
    out.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

/// What the user did with the drawing.
pub enum Done {
    Not,
    Cancel,
    Add(Vec<u8>),
}

/// A still being drawn on.
pub struct Markup {
    png: Vec<u8>,
    /// The page the still is of.
    pub url: String,
    texture: Option<TextureHandle>,
    board: Board,
    tool: Tool,
    colour: (u8, u8, u8),
    width: f32,
    size: f32,
    drawing: Option<Mark>,
    /// A text being typed, and where.
    typing: Option<([f32; 2], String)>,
}

impl Markup {
    /// Over the still `data`, a PNG in base64.
    pub fn new(data: &str, url: String) -> Result<Self, String> {
        let png = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            png,
            url,
            texture: None,
            board: Board::default(),
            tool: Tool::Pen,
            colour: COLOURS[0],
            width: WIDTHS[1],
            size: SIZES[1],
            drawing: None,
            typing: None,
        })
    }

    fn finish_text(&mut self) {
        if let Some((at, text)) = self.typing.take()
            && !text.trim().is_empty()
        {
            self.board.add(Mark {
                tool: Tool::Text,
                colour: self.colour,
                width: self.size,
                points: vec![at],
                text: text.trim().into(),
            });
        }
    }

    /// Draws the still in `rect` with its tools, and takes the pointer there.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        rect: Rect,
        busy: bool,
        fields: &mut Vec<Id>,
    ) -> Done {
        if self.texture.is_none()
            && let Ok(still) = image::load_from_memory(&self.png)
        {
            let still = still.into_rgba8();
            let size = [still.width() as usize, still.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, still.as_raw());
            self.texture = Some(ui.ctx().load_texture(
                "page-still",
                pixels,
                egui::TextureOptions::LINEAR,
            ));
        }
        let painter = ui.painter().with_clip_rect(rect);
        if let Some(texture) = &self.texture {
            let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
            painter.image(texture.id(), rect, whole, Color32::WHITE);
        }
        let id = Id::unique("page-markup");
        let canvas = ui.interact(rect, id, Sense::click_and_drag());
        canvas.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Drawing on the page")
        });
        if canvas.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let at = canvas.interact_pointer_pos().map(|p| {
            let p = p.clamp(rect.min, rect.max) - rect.min;
            [p.x, p.y]
        });
        if let Some(at) = at
            && !busy
        {
            if canvas.is_pointer_button_down_on() && self.drawing.is_none() {
                let pressed = ui.input(|i| i.pointer.primary_pressed());
                if pressed {
                    self.press(at);
                }
            } else if let Some(mark) = &mut self.drawing {
                if matches!(mark.tool, Tool::Pen | Tool::Highlight) {
                    if mark.points.last() != Some(&at) {
                        mark.points.push(at);
                    }
                } else {
                    mark.points.truncate(1);
                    mark.points.push(at);
                }
            }
        }
        if !ui.input(|i| i.pointer.primary_down())
            && let Some(mark) = self.drawing.take()
        {
            self.board.add(mark);
        }
        for mark in self.board.marks.iter().chain(&self.drawing) {
            paint(&painter, rect.min, mark);
        }
        self.text_field(ui, rect, fields);
        self.bar(ui.ctx(), draw, rect, busy)
    }

    fn press(&mut self, at: [f32; 2]) {
        // A press elsewhere ends the text that was being typed.
        if self.typing.is_some() {
            self.finish_text();
            return;
        }
        match self.tool {
            Tool::Eraser => self.board.erase(at),
            Tool::Text => self.typing = Some((at, String::new())),
            tool => {
                self.drawing = Some(Mark {
                    tool,
                    colour: self.colour,
                    width: self.width,
                    points: vec![at],
                    text: String::new(),
                });
            }
        }
    }

    fn text_field(&mut self, ui: &mut Ui, rect: Rect, fields: &mut Vec<Id>) {
        let Some((at, text)) = &mut self.typing else {
            return;
        };
        let field = Id::unique("page-markup-text");
        fields.push(field);
        let (r, g, b) = self.colour;
        let room = Rect::from_min_size(
            rect.min + vec2(at[0], at[1]),
            vec2(
                (wide(text, self.size) + self.size * 2.).max(80.),
                self.size * 1.5,
            ),
        );
        let typed = ui.put(
            room,
            TextEdit::singleline(text)
                .id(field)
                .font(FontId::proportional(self.size))
                .text_color(Color32::from_rgb(r, g, b))
                .hint_text("Text"),
        );
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if typed.lost_focus() {
            if escape {
                self.typing = None;
            } else if enter {
                self.finish_text();
            }
        } else if !typed.has_focus() {
            typed.request_focus();
        }
    }

    fn bar(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, rect: Rect, busy: bool) -> Done {
        let mut done = Done::Not;
        let panel = draw.theme.var("--panel");
        let edge = draw.theme.var("--line-strong");
        let frame = egui::Frame::new()
            .fill(panel)
            .stroke((1., edge))
            .corner_radius(8.)
            .inner_margin(egui::Margin::symmetric(7, 5));
        egui::Area::new(Id::unique("page-markup-bar"))
            .order(egui::Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(rect.center_bottom() - vec2(0., 12.))
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_max_width((rect.width() - 24.).max(200.));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        for (tool, name, icon) in TOOLS {
                            if icon_button(ui, draw, icon, name, self.tool == tool, true) {
                                self.finish_text();
                                self.tool = tool;
                            }
                        }
                        ui.separator();
                        for colour in COLOURS {
                            swatch(ui, draw, colour, &mut self.colour);
                        }
                        ui.separator();
                        if self.tool == Tool::Text {
                            for size in SIZES {
                                ui.selectable_value(&mut self.size, size, format!("{size}"));
                            }
                        } else {
                            for width in WIDTHS {
                                ui.selectable_value(&mut self.width, width, format!("{width} px"));
                            }
                        }
                        ui.separator();
                        let undo = !self.board.past.is_empty();
                        if icon_button(ui, draw, Icon::ArrowBackUp, "Undo", false, undo) {
                            self.finish_text();
                            self.board.undo();
                        }
                        let redo = !self.board.future.is_empty();
                        if icon_button(ui, draw, Icon::ArrowForwardUp, "Redo", false, redo) {
                            self.board.redo();
                        }
                        let marked = !self.board.marks.is_empty();
                        if icon_button(ui, draw, Icon::Trash, "Clear all", false, marked) {
                            self.typing = None;
                            self.board.commit(Vec::new());
                        }
                    });
                    ui.horizontal(|ui| {
                        crate::forms::parts::note(
                            ui,
                            draw.theme,
                            "Draw on the page, then add the drawing to the prompt.",
                        );
                        use crate::forms::parts::{Weight, button};
                        if button(ui, draw.theme, Weight::Plain, "Cancel", !busy) {
                            done = Done::Cancel;
                        }
                        if button(ui, draw.theme, Weight::Primary, "Add to prompt", !busy) {
                            self.finish_text();
                            match composed(
                                &self.png,
                                &self.board.marks,
                                [rect.width(), rect.height()],
                            ) {
                                Ok(png) => done = Done::Add(png),
                                Err(why) => draw.out.push(tsumugi_core::msg::Msg::Notice(why)),
                            }
                        }
                    });
                });
            });
        done
    }
}

/// A button of one icon that can be the one chosen.
pub fn icon_button(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    icon: Icon,
    name: &str,
    on: bool,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(28., 28.), sense);
    let over = enabled && (response.hovered() || response.has_focus());
    if on {
        ui.painter()
            .rect_filled(rect, 6., draw.theme.var("--accent-tint"));
    } else if over {
        ui.painter()
            .rect_filled(rect, 6., draw.theme.var("--line-strong"));
    }
    let mut ink = draw.theme.var(if on { "--accent" } else { "--text-2" });
    if !enabled {
        ink = ink.gamma_multiply(0.4);
    }
    let at = Rect::from_center_size(rect.center().round(), vec2(15., 15.));
    draw.pictures.icon(ui, icon, at, ink);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    let clicked = response.clicked();
    response.on_hover_text(name);
    clicked
}

fn swatch(ui: &mut Ui, draw: &Draw<'_>, colour: (u8, u8, u8), chosen: &mut (u8, u8, u8)) {
    let (rect, response) = ui.allocate_exact_size(vec2(20., 20.), Sense::click());
    let (r, g, b) = colour;
    ui.painter()
        .circle_filled(rect.center(), 9., Color32::from_rgb(r, g, b));
    let ring = if *chosen == colour {
        Stroke::new(2., draw.theme.var("--text"))
    } else {
        Stroke::new(1., draw.theme.var("--line-strong"))
    };
    ui.painter().circle_stroke(rect.center(), 9.5, ring);
    let name = format!("Colour #{r:02x}{g:02x}{b:02x}");
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, *chosen == colour, &name)
    });
    if response.clicked() {
        *chosen = colour;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(tool: Tool, points: &[[f32; 2]]) -> Mark {
        Mark {
            tool,
            colour: COLOURS[0],
            width: 4.,
            points: points.to_vec(),
            text: "a<b".into(),
        }
    }

    #[test]
    fn marks_are_undone_redone_and_erased_from_the_top() {
        let mut board = Board::default();
        board.add(mark(Tool::Rect, &[[0., 0.], [50., 50.]]));
        board.add(mark(Tool::Arrow, &[[200., 200.], [300., 200.]]));
        board.erase([250., 201.]);
        assert_eq!(board.marks.len(), 1);
        board.undo();
        assert_eq!(board.marks.len(), 2);
        board.redo();
        assert_eq!(board.marks.len(), 1);
        board.erase([900., 900.]);
        assert_eq!(board.marks.len(), 1);
    }

    #[test]
    fn what_is_typed_stays_text_in_the_picture() {
        let svg = svg(&[mark(Tool::Text, &[[1., 2.]])], [100., 100.]);
        assert!(svg.contains("a&lt;b</text>"), "{svg}");
        assert!(usvg::Tree::from_str(&svg, &usvg::Options::default()).is_ok());
    }
}
