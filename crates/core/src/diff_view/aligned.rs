//! Both anchor coordinates are nondecreasing. A context interval with positive
//! heights is invertible. A change may have zero extent on either side, so
//! scrolling follows the sum of both distances, scaled to the taller pane.
//! Each line belongs to one section. Shared banners have one screen origin,
//! and the last scroll position exposes both pane ends without padding rows.

use super::{DiffKind, DiffLine};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default)]
pub struct Heights {
    pub left: f32,
    pub right: f32,
    pub left_comment: f32,
    pub right_comment: f32,
    pub picture: f32,
}

#[derive(Debug)]
pub struct AlignedLayout {
    pub sections: Vec<Section>,
    pub total_height: f32,
}

#[derive(Debug)]
pub enum Section {
    Banner(Banner),
    Split(Split),
}

#[derive(Debug)]
pub struct Banner {
    pub top: f32,
    pub height: f32,
    pub line: usize,
    pub folded: Option<u32>,
}

#[derive(Debug)]
pub struct Split {
    pub top: f32,
    pub left: Vec<Row>,
    pub right: Vec<Row>,
    pub anchors: Vec<(f32, f32)>,
    pub connectors: Vec<Connector>,
    lines: Range<usize>,
}

#[derive(Debug)]
pub struct Row {
    pub line: usize,
    pub y0: f32,
    pub y1: f32,
    distance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorKind {
    Added,
    Removed,
    Changed,
}

#[derive(Debug)]
pub struct Connector {
    pub kind: ConnectorKind,
    pub old_lines: Range<usize>,
    pub new_lines: Range<usize>,
    pub left_y: (f32, f32),
    pub right_y: (f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Banner,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinePlacement {
    pub pane: Pane,
    pub local_y: f32,
    /// Virtual position to place at the viewport reference point.
    pub scroll_y: f32,
}

pub struct Visible<'a> {
    pub section: &'a Section,
    /// Screen origins relative to the viewport top. Add the row's local y.
    pub left_y: f32,
    pub right_y: f32,
}

/// What a line of a diff takes up of two columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stand {
    /// The whole width: a heading, or a note about the file.
    Whole,
    Left,
    Right,
    Both,
}

pub fn stand(lines: &[DiffLine], i: usize) -> Stand {
    match lines[i].kind {
        DiffKind::Removed => Stand::Left,
        DiffKind::Added => Stand::Right,
        // `\ No newline at end of file` is about the line before it.
        DiffKind::Context if i > 0 && lines[i].text.starts_with('\\') => match lines[i - 1].kind {
            DiffKind::Removed => Stand::Left,
            DiffKind::Added => Stand::Right,
            _ => Stand::Both,
        },
        // A line of the file keeps its sign; "Binary files differ" has none.
        DiffKind::Context if lines[i].text.starts_with(char::is_alphabetic) => Stand::Whole,
        DiffKind::Context => Stand::Both,
        _ => Stand::Whole,
    }
}

impl Section {
    pub fn top(&self) -> f32 {
        match self {
            Self::Banner(b) => b.top,
            Self::Split(s) => s.top,
        }
    }
    pub fn bottom(&self) -> f32 {
        match self {
            Self::Banner(b) => b.top + b.height,
            Self::Split(s) => s.bottom(),
        }
    }
}

impl AlignedLayout {
    /// One measurement per source line. Folds are sorted as returned by diff_view::folds.
    pub fn new(
        lines: &[DiffLine],
        heights: &[Heights],
        folds: &[(usize, u32)],
        fold_height: f32,
    ) -> Self {
        assert_eq!(lines.len(), heights.len());
        let mut sections = Vec::new();
        let mut top = 0.;
        let mut folds = folds.iter().copied().peekable();
        let mut i = 0;
        while i < lines.len() {
            if let Some((_, count)) = folds.next_if(|&(line, _)| line == i) {
                sections.push(Section::Banner(Banner {
                    top,
                    height: fold_height,
                    line: i,
                    folded: Some(count),
                }));
                top += fold_height;
            }
            let start = i;
            while i < lines.len()
                && stand(lines, i) != Stand::Whole
                && folds.peek().is_none_or(|&(at, _)| at != i)
            {
                i += 1;
            }
            if i > start {
                let split = Split::build(top, start..i, lines, heights);
                top = split.bottom();
                sections.push(Section::Split(split));
            } else {
                let h = heights[i];
                let height = (h.left + h.left_comment).max(h.right + h.right_comment) + h.picture;
                sections.push(Section::Banner(Banner {
                    top,
                    height,
                    line: i,
                    folded: None,
                }));
                top += height;
                i += 1;
            }
        }
        Self {
            sections,
            total_height: top,
        }
    }

    /// Context lines use their left placement.
    pub fn locate_line(&self, line: usize) -> Option<LinePlacement> {
        let index = self.sections.partition_point(|s| match s {
            Section::Banner(b) => b.line < line || (b.line == line && b.folded.is_some()),
            Section::Split(s) => s.lines.end <= line,
        });
        match self.sections.get(index)? {
            Section::Banner(b) => Some(LinePlacement {
                pane: Pane::Banner,
                local_y: 0.,
                scroll_y: b.top,
            }),
            Section::Split(s) => s.locate(line),
        }
    }

    pub fn visible_sections(
        &self,
        scroll_y: f32,
        viewport_h: f32,
    ) -> impl Iterator<Item = Visible<'_>> {
        self.visible_at(scroll_y, viewport_h, 0.35)
    }

    pub fn visible_at(
        &self,
        scroll_y: f32,
        viewport_h: f32,
        ratio: f32,
    ) -> impl Iterator<Item = Visible<'_>> {
        let h = viewport_h.max(0.);
        let scroll = scroll_y.clamp(0., (self.total_height - h).max(0.));
        let first = self.sections.partition_point(|s| s.bottom() <= scroll);
        self.sections[first..]
            .iter()
            .take_while(move |s| h > 0. && s.top() < scroll + h)
            .map(move |section| {
                let top = section.top() - scroll;
                let (left_y, right_y) = match section {
                    Section::Banner(_) => (top, top),
                    Section::Split(s) => {
                        let (l, r) = s.heights();
                        let height = l.max(r);
                        let focus = (h * ratio.clamp(0., 1.) - top).clamp(0., height);
                        let (x, y) = s.point(focus);
                        let origin = |at: f32, length: f32| {
                            if length >= h {
                                if top >= 0. {
                                    return top;
                                }
                                let remaining = top + height - h;
                                if remaining <= 0. {
                                    return top + height - length;
                                }
                                // A pane can advance at most twice as fast as virtual
                                // distance. Meet each shared edge without a jump.
                                let lower = (2. * top).max(h - length);
                                let upper = (h - length + 2. * remaining).min(0.);
                                return (top + focus - at).clamp(lower, upper.max(lower));
                            }
                            let slack = height - length;
                            let a = (-top).clamp(0., slack);
                            let b = (h - top - length).clamp(0., slack);
                            top + (focus - at).clamp(a.min(b), a.max(b))
                        };
                        (origin(x, l), origin(y, r))
                    }
                };
                Visible {
                    section,
                    left_y,
                    right_y,
                }
            })
    }
}

impl Split {
    fn build(top: f32, range: Range<usize>, lines: &[DiffLine], heights: &[Heights]) -> Self {
        let mut s = Self {
            top,
            left: Vec::new(),
            right: Vec::new(),
            connectors: Vec::new(),
            anchors: vec![(0., 0.)],
            lines: range.clone(),
        };
        let (mut x, mut y) = (0., 0.);
        let mut i = range.start;
        while i < range.end {
            let start = i;
            let (x0, y0) = (x, y);
            let context = stand(lines, i) == Stand::Both;
            let mut middle = i;
            if !context {
                while middle < range.end && stand(lines, middle) == Stand::Left {
                    middle += 1;
                }
            }
            let mut end = middle;
            if context {
                end += 1;
            } else {
                while end < range.end && stand(lines, end) == Stand::Right {
                    end += 1;
                }
            }
            for (line, h) in heights.iter().enumerate().take(end).skip(start) {
                if context || line < middle {
                    let y0 = x;
                    x += h.left + h.left_comment;
                    s.left.push(Row {
                        line,
                        y0,
                        y1: x,
                        distance: 0.,
                    });
                }
                if context || line >= middle {
                    let y0 = y;
                    y += h.right + h.right_comment;
                    s.right.push(Row {
                        line,
                        y0,
                        y1: y,
                        distance: 0.,
                    });
                }
            }
            let span = (x - x0) + (y - y0);
            for (rows, from, to) in [(&mut s.left, x0, x), (&mut s.right, y0, y)] {
                for row in rows.iter_mut().rev().take_while(|row| row.line >= start) {
                    let distance = if to > from {
                        (row.y0 - from) / (to - from) * span
                    } else {
                        0.
                    };
                    row.distance = x0 + y0 + distance;
                }
            }
            if !context {
                let kind = if start == middle {
                    ConnectorKind::Added
                } else if middle == end {
                    ConnectorKind::Removed
                } else {
                    ConnectorKind::Changed
                };
                s.connectors.push(Connector {
                    kind,
                    old_lines: start..middle,
                    new_lines: middle..end,
                    left_y: (x0, x),
                    right_y: (y0, y),
                });
            }
            s.anchors.push((x, y));
            i = end;
        }
        s
    }

    pub fn heights(&self) -> (f32, f32) {
        *self.anchors.last().unwrap()
    }
    fn bottom(&self) -> f32 {
        let (l, r) = self.heights();
        self.top + l.max(r)
    }

    fn locate(&self, line: usize) -> Option<LinePlacement> {
        let (l, r) = self.heights();
        for (pane, rows) in [(Pane::Left, &self.left), (Pane::Right, &self.right)] {
            if let Ok(i) = rows.binary_search_by_key(&line, |row| row.line) {
                let row = &rows[i];
                let fraction = if l + r > 0. {
                    row.distance / (l + r)
                } else {
                    0.
                };
                return Some(LinePlacement {
                    pane,
                    local_y: row.y0,
                    scroll_y: self.top + fraction.clamp(0., 1.) * l.max(r),
                });
            }
        }
        None
    }

    fn point(&self, focus: f32) -> (f32, f32) {
        let (l, r) = self.heights();
        if l.max(r) == 0. {
            return (0., 0.);
        }
        self.interpolate(focus / l.max(r) * (l + r), |(x, y)| x + y)
    }

    pub fn map_left_to_right(&self, left_y: f32) -> f32 {
        self.interpolate(left_y, |(x, _)| x).1
    }

    pub fn map_right_to_left(&self, right_y: f32) -> f32 {
        self.interpolate(right_y, |(_, y)| y).0
    }

    // At a repeated coordinate choose the trailing boundary of the change.
    fn interpolate(&self, value: f32, key: impl Fn((f32, f32)) -> f32) -> (f32, f32) {
        let i = self.anchors.partition_point(|&a| key(a) <= value);
        if i == 0 {
            return self.anchors[0];
        }
        let a = self.anchors[i - 1];
        let Some(&b) = self.anchors.get(i) else {
            return a;
        };
        let t = (value - key(a)) / (key(b) - key(a));
        (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use DiffKind::*;

    fn layout(kinds: &[DiffKind], heights: &[Heights]) -> AlignedLayout {
        let lines: Vec<_> = kinds
            .iter()
            .map(|&kind| DiffLine {
                kind,
                text: String::new(),
            })
            .collect();
        AlignedLayout::new(&lines, heights, &[], 0.)
    }

    fn size(left: f32, right: f32) -> Heights {
        Heights {
            left,
            right,
            ..Default::default()
        }
    }

    #[test]
    fn changes_have_only_real_lines() {
        let model = layout(
            &[Added, Context, Removed, Context, Removed, Removed, Added],
            &[size(2., 3.); 7],
        );
        let Section::Split(s) = &model.sections[0] else {
            panic!()
        };
        assert_eq!((s.left.len(), s.right.len()), (5, 4));
        assert_eq!(
            s.connectors
                .iter()
                .map(|c| (c.kind, c.left_y, c.right_y))
                .collect::<Vec<_>>(),
            [
                (ConnectorKind::Added, (0., 0.), (0., 3.)),
                (ConnectorKind::Removed, (2., 4.), (6., 6.)),
                (ConnectorKind::Changed, (6., 10.), (9., 12.)),
            ]
        );
        assert_eq!(s.connectors[2].old_lines, 4..6);
        assert_eq!(s.connectors[2].new_lines, 6..7);
        assert_eq!(model.locate_line(0).unwrap().pane, Pane::Right);
        assert_eq!(model.locate_line(2).unwrap().pane, Pane::Left);
        assert_eq!(model.locate_line(1).unwrap().local_y, 0.);
        assert_eq!(model.locate_line(7), None);
    }

    #[test]
    fn notes_stand_where_what_they_are_about_stands() {
        let line = |kind, text: &str| DiffLine {
            kind,
            text: text.into(),
        };
        let none = "\\ No newline at end of file";
        let lines = [
            line(File, "a.png"),
            line(Context, "Binary files differ"),
            line(File, "b"),
            line(Hunk, "@@ -1,2 +1,2 @@"),
            line(Context, " same"),
            line(Removed, "-old"),
            line(Context, none),
            line(Added, "+new"),
            line(Context, none),
        ];
        let model = AlignedLayout::new(&lines, &[size(1., 1.); 9], &[], 0.);
        assert_eq!(model.locate_line(1).unwrap().pane, Pane::Banner);
        let Some(Section::Split(s)) = model.sections.last() else {
            panic!()
        };
        // The note between them does not part the old line from the new one.
        let [change] = &s.connectors[..] else {
            panic!()
        };
        assert_eq!(change.kind, ConnectorKind::Changed);
        assert_eq!((&change.old_lines, &change.new_lines), (&(5..7), &(7..9)));
        assert_eq!((s.left.len(), s.right.len()), (3, 3));
        assert_eq!(
            stand(&[line(Context, " a"), line(Context, none)], 1),
            Stand::Both
        );
    }

    #[test]
    fn unequal_wraps_and_comments_follow_the_virtual_cursor() {
        let mut heights = [size(40., 10.), size(10., 40.), size(50., 50.)];
        heights[0].left_comment = 10.;
        heights[1].right_comment = 10.;
        let model = layout(&[Context, Context, Context], &heights);
        let p = model.locate_line(1).unwrap();
        assert_eq!(p.local_y, 50.);
        assert!((p.scroll_y - 30.).abs() < 0.001);
        let v = model.visible_at(p.scroll_y - 5., 10., 0.5).next().unwrap();
        assert!((v.left_y + 50. - 5.).abs() < 0.001);
        assert!((v.right_y + 10. - 5.).abs() < 0.001);
        let empty = layout(&[Removed], &[size(0., 0.)]);
        assert_eq!(empty.locate_line(0).unwrap().scroll_y, 0.);
        assert_eq!(empty.visible_sections(0., 100.).count(), 0);
    }

    #[test]
    fn pictures_folds_and_headers_share_one_stream() {
        let lines = [File, Hunk, Added, File, File, Removed].map(|kind| DiffLine {
            kind,
            text: String::new(),
        });
        let mut heights = [size(2., 2.); 6];
        heights[0].picture = 5.;
        let model = AlignedLayout::new(&lines, &heights, &[(1, 10)], 3.);
        assert_eq!(model.total_height, 20.);
        assert_eq!(model.locate_line(1).unwrap().scroll_y, 10.);
        assert_eq!(model.locate_line(3).unwrap().scroll_y, 14.);
        assert_eq!(model.locate_line(4).unwrap().pane, Pane::Banner);
        assert_eq!(model.visible_sections(0., 50.).count(), 7);
        assert_eq!(model.visible_sections(14., 2.).count(), 1);
    }

    #[test]
    fn generated_streams_keep_their_anchors_and_endpoints() {
        let mut seed = 17u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        for n in 0..100 {
            let kinds: Vec<_> = (0..n)
                .map(|_| [File, Hunk, Context, Added, Removed][next() as usize % 5])
                .collect();
            let heights: Vec<_> = (0..n)
                .map(|_| Heights {
                    left_comment: (next() % 3) as f32,
                    right_comment: (next() % 4) as f32,
                    ..size((next() % 8) as f32, (next() % 9) as f32)
                })
                .collect();
            let model = layout(&kinds, &heights);
            let mut end = 0.;
            for section in &model.sections {
                assert_eq!(section.top(), end);
                end = section.bottom();
                if let Section::Split(s) = section {
                    for pair in s.anchors.windows(2) {
                        assert!(pair[0].0 <= pair[1].0 && pair[0].1 <= pair[1].1);
                    }
                    for row in &s.left {
                        let h = heights[row.line];
                        if kinds[row.line] == Context
                            && row.y1 > row.y0
                            && h.right + h.right_comment > 0.
                        {
                            let mid = (row.y0 + row.y1) * 0.5;
                            assert!(
                                (s.map_right_to_left(s.map_left_to_right(mid)) - mid).abs() < 0.001
                            );
                        }
                    }
                    let (l, r) = s.heights();
                    assert_eq!(end - s.top, l.max(r));
                    assert!(s.map_left_to_right(0.).is_finite());
                    assert!(s.map_right_to_left(0.).is_finite());
                }
            }
            assert_eq!(end, model.total_height);
            for i in 0..n {
                let p = model.locate_line(i).unwrap();
                assert!((0.0..=end).contains(&p.scroll_y));
            }
            for scroll in [0., end / 2., end] {
                for v in model.visible_sections(scroll, 10.) {
                    assert!(v.left_y.is_finite() && v.right_y.is_finite());
                    match v.section {
                        Section::Banner(_) => assert_eq!(v.left_y, v.right_y),
                        Section::Split(s) if scroll == end && s.bottom() == end => {
                            let (l, r) = s.heights();
                            assert!(v.left_y + l <= 10.001 && v.right_y + r <= 10.001);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
