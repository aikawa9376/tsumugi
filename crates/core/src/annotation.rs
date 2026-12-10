//! Draft image edits in image coordinates and the editor viewport.

use std::path::PathBuf;
use std::sync::Arc;

use crate::viewers::Zoom;

mod geometry;
#[cfg(test)]
mod tests;

pub use geometry::{pin_at, svg_marks};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    x: f64,
    y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Self {
        let unit = |value: f64| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Self {
            x: unit(x),
            y: unit(y),
        }
    }

    fn pixels(self, size: Size) -> (f64, f64) {
        (
            self.x * f64::from(size.width),
            self.y * f64::from(size.height),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    fn longer(self) -> f64 {
        f64::from(self.width.max(self.height))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Color {
    #[default]
    Red,
    Yellow,
    Blue,
}

impl Color {
    pub fn hex(self) -> &'static str {
        match self {
            Self::Red => "#e83337",
            Self::Yellow => "#ffcc27",
            Self::Blue => "#2684ff",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Width {
    #[default]
    Thin,
    Thick,
}

impl Width {
    fn pixels(self, size: Size) -> f64 {
        match self {
            Self::Thin => (size.longer() * 0.004).max(1.5),
            Self::Thick => (size.longer() * 0.01).max(3.0),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Pen,
    Rectangle,
    Arrow,
    Pin,
    Pan,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Pen(Arc<Vec<Point>>),
    Rectangle(Point, Point),
    Arrow(Point, Point),
    Pin(Point, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    kind: Kind,
    color: Color,
    width: Width,
}

impl Shape {
    pub fn stroke(tool: Tool, from: Point, to: Point, color: Color, width: Width) -> Self {
        let kind = match tool {
            Tool::Pen => Kind::Pen(Arc::new(vec![from, to])),
            Tool::Rectangle => Kind::Rectangle(from, to),
            Tool::Arrow => Kind::Arrow(from, to),
            Tool::Pin | Tool::Pan => unreachable!("Only drawing tools make strokes"),
        };
        Self { kind, color, width }
    }

    pub fn extend(&mut self, to: Point) {
        match &mut self.kind {
            Kind::Pen(points) => {
                let points = Arc::make_mut(points);
                if points.last() != Some(&to) {
                    points.push(to);
                }
            }
            Kind::Rectangle(_, end) | Kind::Arrow(_, end) => *end = to,
            Kind::Pin(..) => {}
        }
    }

    pub fn pin(at: Point, color: Color) -> Self {
        Self {
            kind: Kind::Pin(at, String::new()),
            color,
            width: Width::Thin,
        }
    }

    pub fn note(&self) -> Option<&str> {
        match &self.kind {
            Kind::Pin(_, note) => Some(note),
            _ => None,
        }
    }
}

pub const NOTE_LIMIT: usize = 40;

#[derive(Debug, Clone, Default)]
pub struct Drawing {
    shapes: Vec<Shape>,
    undo: Vec<Vec<Shape>>,
    redo: Vec<Vec<Shape>>,
}

impl Drawing {
    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn add(&mut self, shape: Shape) {
        self.change(|shapes| shapes.push(shape));
    }

    pub fn remove_pin(&mut self, index: usize) {
        if self.shapes.get(index).and_then(Shape::note).is_some() {
            self.change(|shapes| {
                shapes.remove(index);
            });
        }
    }

    pub fn set_note(&mut self, index: usize, note: String) {
        let note: String = note
            .trim()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(NOTE_LIMIT)
            .collect();
        if self
            .shapes
            .get(index)
            .and_then(Shape::note)
            .is_some_and(|old| old != note)
        {
            self.change(|shapes| {
                if let Kind::Pin(_, value) = &mut shapes[index].kind {
                    *value = note;
                }
            });
        }
    }

    pub fn clear(&mut self) {
        if !self.shapes.is_empty() {
            self.change(Vec::clear);
        }
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo
                .push(std::mem::replace(&mut self.shapes, previous));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.shapes, next));
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn change(&mut self, change: impl FnOnce(&mut Vec<Shape>)) {
        self.undo.push(self.shapes.clone());
        self.redo.clear();
        change(&mut self.shapes);
    }
}

/// The source and marks retained only for an editable draft attachment.
#[derive(Clone, Debug)]
pub struct SavedEdit {
    original: Arc<[u8]>,
    drawing: Drawing,
}

impl SavedEdit {
    pub fn new(original: Arc<[u8]>, drawing: &Drawing) -> Self {
        Self {
            original,
            drawing: drawing.clone(),
        }
    }

    pub fn original(&self) -> &Arc<[u8]> {
        &self.original
    }

    pub fn drawing(&self) -> Drawing {
        self.drawing.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub index: usize,
    pub path: PathBuf,
}

impl Slot {
    pub fn replace(&self, paths: &mut [PathBuf], replacement: PathBuf) -> bool {
        let Some(path) = paths.get_mut(self.index).filter(|path| **path == self.path) else {
            return false;
        };
        *path = replacement;
        true
    }
}

#[derive(Default)]
pub struct Viewport {
    zoom: Zoom,
    pan: (f64, f64),
}

impl Viewport {
    pub fn zoom(&mut self, direction: i8) {
        self.zoom = match direction.cmp(&0) {
            std::cmp::Ordering::Greater => self.zoom.zoom_in(),
            std::cmp::Ordering::Less => self.zoom.zoom_out(),
            std::cmp::Ordering::Equal => self.zoom,
        };
    }

    pub fn percent(&self) -> u32 {
        self.zoom.percent()
    }

    pub fn fit(&mut self) {
        *self = Self::default();
    }

    pub fn pan(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.pan.0 += dx;
            self.pan.1 += dy;
        }
    }

    pub fn transform(&self, size: Size) -> String {
        let (x, y) = self.pan;
        let scale = self.zoom.factor();
        let x = x + (1.0 - scale) * f64::from(size.width) / 2.0;
        let y = y + (1.0 - scale) * f64::from(size.height) / 2.0;
        format!("translate({x} {y}) scale({scale})")
    }
}
