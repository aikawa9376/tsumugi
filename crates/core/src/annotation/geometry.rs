use std::fmt::Write as _;

use super::{Kind, Point, Shape, Size};

fn radius(size: Size) -> f64 {
    (size.longer() * 0.025).max(6.0)
}

pub fn pin_at(shapes: &[Shape], size: Size, point: Point) -> Option<usize> {
    let (x, y) = point.pixels(size);
    shapes.iter().rposition(|shape| {
        let Kind::Pin(at, _) = &shape.kind else {
            return false;
        };
        let (px, py) = at.pixels(size);
        (x - px).hypot(y - py) <= radius(size)
    })
}

/// SVG fragments in original image pixels, shared by the editor and exporter.
/// Input notes are escaped before they become XML text.
pub fn svg_marks(shapes: &[Shape], active: Option<&Shape>, size: Size) -> String {
    let mut marks = String::new();
    let mut pin = 0;
    for shape in shapes.iter().chain(active) {
        let color = shape.color.hex();
        let stroke = shape.width.pixels(size);
        match &shape.kind {
            Kind::Pin(at, note) => {
                pin += 1;
                draw_pin(&mut marks, pin, *at, note, color, size);
            }
            Kind::Pen(points) => {
                let Some((first, rest)) = points.split_first() else {
                    continue;
                };
                let (x, y) = first.pixels(size);
                if rest.iter().all(|point| point == first) {
                    let _ = write!(
                        marks,
                        r#"<circle cx="{x}" cy="{y}" r="{}" fill="{color}"/>"#,
                        stroke / 2.0
                    );
                    continue;
                }
                let _ = write!(marks, r#"<path d="M {x} {y}"#);
                for point in rest {
                    let (x, y) = point.pixels(size);
                    let _ = write!(marks, " L {x} {y}");
                }
                stroke_end(&mut marks, color, stroke);
            }
            Kind::Rectangle(from, to) => {
                let (x1, y1) = from.pixels(size);
                let (x2, y2) = to.pixels(size);
                let (x, y) = (x1.min(x2), y1.min(y2));
                let (width, height) = ((x2 - x1).abs(), (y2 - y1).abs());
                let _ = write!(
                    marks,
                    r#"<rect x="{x}" y="{y}" width="{width}" height="{height}"#
                );
                stroke_end(&mut marks, color, stroke);
            }
            Kind::Arrow(from, to) => draw_arrow(&mut marks, *from, *to, color, stroke, size),
        }
    }
    marks
}

fn stroke_end(marks: &mut String, color: &str, stroke: f64) {
    let _ = write!(
        marks,
        r#"" fill="none" stroke="{color}" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round"/>"#
    );
}

fn draw_arrow(marks: &mut String, from: Point, to: Point, color: &str, stroke: f64, size: Size) {
    let (x1, y1) = from.pixels(size);
    let (x2, y2) = to.pixels(size);
    let (dx, dy) = (x2 - x1, y2 - y1);
    let distance = dx.hypot(dy);
    if distance == 0.0 {
        return;
    }
    let head = (stroke * 4.0)
        .max(size.longer() * 0.025)
        .min(distance * 0.7);
    let (ux, uy) = (dx / distance, dy / distance);
    let (base_x, base_y) = (x2 - ux * head, y2 - uy * head);
    let (hx, hy) = (-uy * head * 0.5, ux * head * 0.5);
    let _ = write!(
        marks,
        r#"<path d="M {x1} {y1} L {x2} {y2} M {} {} L {x2} {y2} L {} {}"#,
        base_x + hx,
        base_y + hy,
        base_x - hx,
        base_y - hy
    );
    stroke_end(marks, color, stroke);
}

fn draw_pin(marks: &mut String, number: usize, at: Point, note: &str, color: &str, size: Size) {
    let (x, y) = at.pixels(size);
    let r = radius(size);
    let ink = if color == super::Color::Yellow.hex() {
        "#171717"
    } else {
        "white"
    };
    let number_y = y + r * 0.43;
    let number_size = (r * 1.3).min(r * 3.0 / number.to_string().len() as f64);
    let _ = write!(
        marks,
        r##"<circle cx="{x}" cy="{y}" r="{r}" fill="{color}" stroke="#171717" stroke-width="{}"/><text x="{x}" y="{number_y}" text-anchor="middle" font-size="{number_size}" font-family="sans-serif" font-weight="bold" fill="{ink}">{number}</text>"##,
        (r * 0.09).max(0.75)
    );
    if note.is_empty() {
        return;
    }
    let left = x > f64::from(size.width) / 2.0;
    let note_x = if left { x - r * 1.35 } else { x + r * 1.35 };
    let (anchor, available) = if left {
        ("end", note_x)
    } else {
        ("start", f64::from(size.width) - note_x)
    };
    let note_size = number_size.min(available / (note.chars().count() as f64 * 0.85));
    if note_size <= 0.0 {
        return;
    }
    let note_y = y + note_size / 3.0;
    let note = escape(note);
    let outline = (note_size * 0.1).max(0.5);
    for stroke in [Some(outline), None] {
        let border = stroke.map_or_else(String::new, |width| {
            format!(r##" stroke="#171717" stroke-width="{width}" stroke-linejoin="round""##)
        });
        let _ = write!(
            marks,
            r#"<text x="{note_x}" y="{note_y}" text-anchor="{anchor}" font-size="{note_size}" font-family="sans-serif" font-weight="bold" fill="white"{border}>{note}</text>"#
        );
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
