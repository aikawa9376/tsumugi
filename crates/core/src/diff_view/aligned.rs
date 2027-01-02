//! Two columns without padding rows. Each line belongs to one section: a
//! banner across both columns, or a split whose sides each keep their own
//! lines together, so that one side is taller than the other.
//!
//! The taller side moves with the scroll. The shorter one follows a map from
//! the taller side's heights to its own through the anchors, with the slope
//! held to `FASTEST`: a run that only the shorter side has would otherwise be
//! passed in one jump. A shorter side that fills the viewport begins and ends
//! with the taller one: neither leaves room above its first line, nor below
//! its last while it has more lines. One that does not fill it stands level
//! instead, with room above or below it inside its split, but none between
//! the viewport's top and its first line.

use super::{DiffKind, DiffLine};
use std::ops::Range;

/// How far below the top of a viewport `viewport_h` tall the two sides are
/// level and a line is scrolled to: near the top, where reading goes on, so
/// that what two changes near each other leave between them gets there.
pub fn reference_y(viewport_h: f32) -> f32 {
    (viewport_h.max(0.) * 0.2).min(154.)
}

/// How fast the shorter side may move, as a multiple of the scroll.
const FASTEST: f32 = 2.;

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
    /// The least `shorter - FASTEST * taller` of the anchors up to each one,
    /// and the greatest of those from each one on.
    lowest_before: Vec<f32>,
    highest_after: Vec<f32>,
    /// From the first line both sides have to the end of the last, on the
    /// taller side.
    shared: Option<(f32, f32)>,
    lines: Range<usize>,
}

#[derive(Debug)]
pub struct Row {
    pub line: usize,
    pub y0: f32,
    pub y1: f32,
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
    /// The position to put at `reference_y` of the viewport.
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

/// Where the removed run from `start` ends, and where the added run that took
/// its place ends, notes about either with them, both short of `end` or at it.
pub(super) fn run(lines: &[DiffLine], start: usize, end: usize) -> (usize, usize) {
    let mut middle = start;
    while middle < end && stand(lines, middle) == Stand::Left {
        middle += 1;
    }
    let mut last = middle;
    while last < end && stand(lines, last) == Stand::Right {
        last += 1;
    }
    (middle, last)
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

    /// Where the line `line` is, and the position that brings it to
    /// `reference_y` of a viewport `viewport_h` tall, as far as the ends of the
    /// layout allow. A context line goes by the taller side, so that going
    /// down the lines scrolls evenly.
    pub fn locate_line(&self, line: usize, viewport_h: f32) -> Option<LinePlacement> {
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
            Section::Split(s) => s.locate(line, viewport_h.max(0.), self.total_height),
        }
    }

    pub fn visible_sections(
        &self,
        scroll_y: f32,
        viewport_h: f32,
    ) -> impl Iterator<Item = Visible<'_>> {
        self.visible_at(scroll_y, viewport_h, reference_y(viewport_h))
    }

    fn visible_at(
        &self,
        scroll_y: f32,
        viewport_h: f32,
        reference: f32,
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
                    Section::Split(s) => s.origins(top, h, reference),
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
            lowest_before: Vec::new(),
            highest_after: Vec::new(),
            shared: None,
            lines: range.clone(),
        };
        let mut shared: Option<((f32, f32), (f32, f32))> = None;
        let (mut x, mut y) = (0., 0.);
        let mut i = range.start;
        while i < range.end {
            let start = i;
            let (x0, y0) = (x, y);
            let context = stand(lines, i) == Stand::Both;
            let (middle, end) = if context {
                (i, i + 1)
            } else {
                run(lines, i, range.end)
            };
            for (line, h) in heights.iter().enumerate().take(end).skip(start) {
                if context || line < middle {
                    let y0 = x;
                    x += h.left + h.left_comment;
                    s.left.push(Row { line, y0, y1: x });
                }
                if context || line >= middle {
                    let y0 = y;
                    y += h.right + h.right_comment;
                    s.right.push(Row { line, y0, y1: y });
                }
            }
            if context {
                shared = Some((shared.map_or((x0, y0), |(from, _)| from), (x, y)));
            } else {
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
        let left = x >= y;
        let taller = |(x, y): (f32, f32)| if left { x } else { y };
        s.shared = shared.map(|(from, to)| (taller(from), taller(to)));
        let gap = |&(x, y): &(f32, f32)| {
            let (taller, shorter) = if left { (x, y) } else { (y, x) };
            shorter - FASTEST * taller
        };
        let mut least = f32::INFINITY;
        s.lowest_before = s
            .anchors
            .iter()
            .map(|anchor| {
                least = least.min(gap(anchor));
                least
            })
            .collect();
        let mut most = f32::NEG_INFINITY;
        s.highest_after = s
            .anchors
            .iter()
            .rev()
            .map(|anchor| {
                most = most.max(gap(anchor));
                most
            })
            .collect();
        s.highest_after.reverse();
        s
    }

    pub fn heights(&self) -> (f32, f32) {
        *self.anchors.last().unwrap()
    }
    fn bottom(&self) -> f32 {
        let (l, r) = self.heights();
        self.top + l.max(r)
    }

    /// The height of the shorter side that stands level with `at` of the
    /// taller one: never going back, and at most `FASTEST` as fast. Away from
    /// a steep stretch of the anchors it is what they say.
    fn shorter_at(&self, at: f32) -> f32 {
        let (l, r) = self.heights();
        let (taller, shorter) = (l.max(r), l.min(r));
        if shorter <= 0. {
            return 0.;
        }
        let at = at.clamp(0., taller);
        let of = |(x, y): (f32, f32)| if l >= r { (x, y) } else { (y, x) };
        let after = self.anchors.partition_point(|&a| of(a).0 <= at);
        let from = self.anchors.partition_point(|&a| of(a).0 < at);
        // Anchors at `at` are a step from the first of them to the last;
        // between anchors the map is a straight line.
        let (low, high) = if from < after {
            (of(self.anchors[from]).1, of(self.anchors[after - 1]).1)
        } else {
            let (a, b) = (of(self.anchors[after - 1]), of(self.anchors[from]));
            let level = a.1 + (at - a.0) / (b.0 - a.0) * (b.1 - a.1);
            (level, level)
        };
        // The mean of the nearest maps below and above that are not too steep.
        let below = low
            .min(FASTEST * at + self.lowest_before[after - 1])
            .max(0.)
            .max(shorter - FASTEST * (taller - at));
        let above = high
            .max(FASTEST * at + self.highest_after[from])
            .min(shorter)
            .min(FASTEST * at);
        ((below + above) * 0.5).clamp(0., shorter)
    }

    /// The screen origins of the panes of a viewport `h` tall whose sides are
    /// level at `reference`, with the split's top `top` below the viewport's.
    fn origins(&self, top: f32, h: f32, reference: f32) -> (f32, f32) {
        let (l, r) = self.heights();
        let (taller, shorter) = (l.max(r), l.min(r));
        let focus = reference - top;
        // How far down its split the shorter side is level at `at`.
        let down = |at: f32| at - self.shorter_at(at);
        let left = top + taller - h;
        let follows = if shorter < h {
            match self.shared {
                // Before the first line in common and after the last there is
                // nothing to be level with: it stays as it stands at those.
                Some((first, last)) => {
                    let most = taller - shorter;
                    let down = |at: f32| down(at).clamp(0., most);
                    // It is level with the first as long as its own top is in
                    // sight, and then leaves no room above itself: it waits at
                    // the viewport's top for what it is level with next.
                    let highest = (top + down(first)).max(0.);
                    (top + down(focus.clamp(first, last)))
                        .min(highest)
                        .clamp(top, top + most)
                }
                // It stays in sight until its split ends.
                None => top.max((top + taller - shorter).min(0.)),
            }
        } else if top >= 0. {
            top
        } else if left <= 0. {
            top + taller - shorter
        } else {
            let level = top + down(focus.clamp(0., taller));
            // It may run ahead of the taller side or behind it, and is back
            // with it at both ends without moving faster than `FASTEST`.
            let min = (FASTEST * top).max(h - shorter);
            let max = (h - shorter + FASTEST * left).min(0.);
            level.clamp(min, max.max(min))
        };
        if l >= r {
            (top, follows)
        } else {
            (follows, top)
        }
    }

    fn locate(&self, line: usize, h: f32, total: f32) -> Option<LinePlacement> {
        let (l, r) = self.heights();
        let mut panes = [(Pane::Left, &self.left), (Pane::Right, &self.right)];
        if l < r {
            panes.reverse();
        }
        let [taller, shorter] = panes.map(|(pane, rows)| {
            let found = rows.binary_search_by_key(&line, |row| row.line).ok();
            found.map(|i| (pane, rows[i].y0))
        });
        if let Some((pane, local_y)) = taller {
            return Some(LinePlacement {
                pane,
                local_y,
                scroll_y: self.top + local_y,
            });
        }
        let (pane, local_y) = shorter?;
        // A line of the shorter side only goes up as the scroll grows, but not
        // evenly: halve for the scroll that puts it at the reference.
        let reference = reference_y(h);
        let (mut from, mut to) = (self.top - reference, self.top + l.max(r));
        for _ in 0..40 {
            let middle = (from + to) / 2.;
            let (left, right) = self.origins(self.top - middle, h, reference);
            let origin = if l >= r { right } else { left };
            if origin + local_y > reference {
                from = middle;
            } else {
                to = middle;
            }
        }
        // Past its end the layout moves as one, which would take the line on.
        Some(LinePlacement {
            pane,
            local_y,
            scroll_y: to.min((total - h).max(0.)) + reference,
        })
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
        assert_eq!(model.locate_line(0, 10.).unwrap().pane, Pane::Right);
        assert_eq!(model.locate_line(2, 10.).unwrap().pane, Pane::Left);
        // A context line goes by the taller side.
        let context = model.locate_line(1, 10.).unwrap();
        assert_eq!((context.pane, context.local_y), (Pane::Right, 3.));
        assert_eq!(model.locate_line(7, 10.), None);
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
        assert_eq!(model.locate_line(1, 10.).unwrap().pane, Pane::Banner);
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
    fn unequal_wraps_and_comments_put_a_line_at_its_own_height() {
        let mut heights = [size(40., 10.), size(10., 40.), size(50., 50.)];
        heights[0].left_comment = 10.;
        heights[1].right_comment = 10.;
        let model = layout(&[Context, Context, Context], &heights);
        let p = model.locate_line(1, 10.).unwrap();
        assert_eq!((p.pane, p.local_y, p.scroll_y), (Pane::Left, 50., 50.));
        let v = model.visible_at(p.scroll_y - 5., 10., 5.).next().unwrap();
        assert!((v.left_y + 50. - 5.).abs() < 0.001);
        let empty = layout(&[Removed], &[size(0., 0.)]);
        assert_eq!(empty.locate_line(0, 100.).unwrap().scroll_y, 0.);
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
        assert_eq!(model.locate_line(1, 2.).unwrap().scroll_y, 10.);
        assert_eq!(model.locate_line(3, 2.).unwrap().scroll_y, 14.);
        assert_eq!(model.locate_line(4, 2.).unwrap().pane, Pane::Banner);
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
                    let (l, r) = s.heights();
                    assert_eq!(end - s.top, l.max(r));
                }
            }
            assert_eq!(end, model.total_height);
            for i in 0..n {
                let p = model.locate_line(i, 10.).unwrap();
                assert!((0.0..=end + 10.).contains(&p.scroll_y));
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

    /// `count` lines of each run, `LINE` tall on the sides they stand on.
    fn runs(of: &[(DiffKind, usize)]) -> AlignedLayout {
        let kinds: Vec<_> = of
            .iter()
            .flat_map(|&(kind, count)| std::iter::repeat_n(kind, count))
            .collect();
        layout(&kinds, &vec![size(LINE, LINE); kinds.len()])
    }

    const LINE: f32 = 10.;

    /// Streams of uneven changes, and one shorter than the viewports.
    fn streams() -> Vec<AlignedLayout> {
        let mut all = vec![
            runs(&[(Added, 40), (Context, 10)]),
            runs(&[(Context, 10), (Removed, 40)]),
            runs(&[
                (Context, 5),
                (Added, 30),
                (Context, 5),
                (Removed, 20),
                (Context, 5),
            ]),
            runs(&[(Removed, 60), (Context, 5), (Added, 55), (Context, 2)]),
            runs(&[(Added, 60), (Context, 5), (Removed, 80)]),
            runs(&[(Removed, 1), (Added, 2)]),
        ];
        let mut seed = 29u32;
        let mut next = move |most: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) % most
        };
        for _ in 0..30 {
            let mut kinds = Vec::new();
            for _ in 0..next(12) + 1 {
                let kind = [Context, Context, Added, Removed, Hunk][next(5) as usize];
                let count = match kind {
                    Hunk => 1,
                    _ if next(5) == 0 => next(30) + 1,
                    _ => next(5) + 1,
                };
                kinds.extend(std::iter::repeat_n(kind, count as usize));
            }
            let heights: Vec<_> = kinds
                .iter()
                .map(|_| {
                    let more = if next(9) == 0 { next(40) } else { 0 };
                    Heights {
                        left_comment: more as f32,
                        right_comment: if next(9) == 0 { 25. } else { 0. },
                        ..size((next(12) + 4) as f32, (next(12) + 4) as f32)
                    }
                })
                .collect();
            all.push(layout(&kinds, &heights));
        }
        all
    }

    /// Every pixel of the scroll of `model`, and fractions about the places
    /// where a section's edge crosses one of the viewport's.
    fn scrolls(model: &AlignedLayout, h: f32) -> Vec<f32> {
        let end = (model.total_height - h).max(0.);
        let mut all: Vec<f32> = (0..=end as u32).map(|at| at as f32).collect();
        for section in &model.sections {
            for edge in [section.top(), section.bottom()] {
                for at in [edge, edge - h, edge - reference_y(h)] {
                    all.extend([at - 0.25, at, at + 0.25]);
                }
            }
        }
        all.push(end);
        all.retain(|at| (0.0..=end).contains(at));
        all.sort_by(f32::total_cmp);
        all
    }

    const NEAR: f32 = 0.01;

    #[test]
    fn a_shorter_side_that_fills_the_viewport_leaves_no_room_at_its_ends_nor_any_leaves_its_split()
    {
        for model in streams() {
            for h in [37., 100., 240.] {
                for scroll in scrolls(&model, h) {
                    for section in &model.sections {
                        let Section::Split(s) = section else {
                            continue;
                        };
                        let (l, r) = s.heights();
                        let (taller, shorter) = (l.max(r), l.min(r));
                        let top = s.top - scroll;
                        let (left, right) = s.origins(top, h, reference_y(h));
                        let (with, follows) = if l >= r { (left, right) } else { (right, left) };
                        assert_eq!(with, top);
                        let (end, bottom) = (follows + shorter, top + taller);
                        if shorter < h {
                            assert!(follows >= top - NEAR && end <= bottom + NEAR);
                            continue;
                        }
                        if top >= 0. {
                            assert_eq!(follows, top);
                        } else {
                            assert!(follows <= NEAR);
                        }
                        if bottom > h && top < 0. {
                            assert!(end >= h - NEAR);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scrolling_moves_no_side_back_nor_more_than_twice_as_fast() {
        for model in streams() {
            for h in [37., 100., 240.] {
                for pair in scrolls(&model, h).windows(2) {
                    let step = pair[1] - pair[0];
                    for section in &model.sections {
                        let Section::Split(s) = section else {
                            continue;
                        };
                        let was = s.origins(s.top - pair[0], h, reference_y(h));
                        let is = s.origins(s.top - pair[1], h, reference_y(h));
                        for moved in [was.0 - is.0, was.1 - is.1] {
                            assert!(
                                moved >= -NEAR && moved <= FASTEST * step + NEAR,
                                "moved {moved} for a scroll of {step}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_shorter_side_ends_with_its_split_at_the_bottom() {
        let mut met = 0;
        for model in streams() {
            let h = 37.;
            for scroll in scrolls(&model, h) {
                for section in &model.sections {
                    let Section::Split(s) = section else {
                        continue;
                    };
                    let (l, r) = s.heights();
                    let bottom = section.bottom() - scroll;
                    if l.min(r) < h || bottom > h {
                        continue;
                    }
                    let (left, right) = s.origins(s.top - scroll, h, reference_y(h));
                    assert!((left + l - bottom).abs() < NEAR || l >= r);
                    assert!((right + r - bottom).abs() < NEAR || r > l);
                    met += 1;
                }
            }
        }
        assert!(met > 0);
    }

    #[test]
    fn the_shorter_side_is_level_with_its_anchors_away_from_a_steep_stretch() {
        let model = runs(&[
            (Context, 10),
            (Removed, 5),
            (Context, 10),
            (Added, 2),
            (Context, 10),
        ]);
        let Section::Split(s) = &model.sections[0] else {
            panic!()
        };
        assert_eq!(s.heights(), (350., 320.));
        for (taller, shorter) in [
            (0., 0.),
            (50., 50.),
            (125., 100.),
            (200., 150.),
            (300., 270.),
            (340., 310.),
            (350., 320.),
        ] {
            let level = s.shorter_at(taller);
            assert!((level - shorter).abs() < NEAR, "{taller}: {level}");
        }
    }

    #[test]
    fn what_did_not_change_is_level_between_changes_that_even_out() {
        let model = runs(&[(Removed, 20), (Context, 60), (Added, 20)]);
        let Section::Split(s) = &model.sections[0] else {
            panic!()
        };
        assert_eq!(s.heights(), (800., 800.));
        let h = 100.;
        let level = |scroll: f32| {
            let (left, right) = s.origins(-scroll, h, reference_y(h));
            // The first line in common stands at 200 on the left, 0 on the right.
            left + 200. - right
        };
        assert_eq!(level(0.), 200.);
        assert!(level(365.).abs() < NEAR, "{}", level(365.));
        assert_eq!(level(700.), 200.);
    }

    /// How far the line `line`, which both sides have, is from level.
    fn apart(model: &AlignedLayout, line: usize, scroll: f32, h: f32) -> f32 {
        let Section::Split(s) = &model.sections[0] else {
            panic!()
        };
        let (left, right) = s.origins(s.top - scroll, h, reference_y(h));
        let at = |rows: &[Row]| rows.iter().find(|row| row.line == line).unwrap().y0;
        left + at(&s.left) - right - at(&s.right)
    }

    #[test]
    fn a_short_side_is_level_all_the_way_when_only_its_ends_differ() {
        let model = runs(&[
            (Added, 21),
            (Context, 12),
            (Removed, 1),
            (Added, 1),
            (Context, 2),
            (Added, 24),
        ]);
        for h in [200., 450., 900.] {
            for scroll in scrolls(&model, h) {
                for line in [21, 32, 35, 36] {
                    let apart = apart(&model, line, scroll, h);
                    assert!(apart.abs() < NEAR, "{line} at {scroll}: {apart}");
                }
            }
        }
    }

    #[test]
    fn a_short_side_is_level_at_the_reference_and_where_the_scroll_begins() {
        let model = runs(&[(Context, 3), (Added, 40), (Context, 60), (Added, 1)]);
        let h = 900.;
        assert!(model.total_height > h);
        assert!(apart(&model, 0, 0., h).abs() < NEAR);
        let low = runs(&[(Hunk, 90), (Context, 3), (Added, 40), (Context, 3)]);
        let Some(Section::Split(s)) = low.sections.last() else {
            panic!()
        };
        let level = |at: f32| {
            let top = reference_y(h) - at;
            let (left, right) = s.origins(top, h, reference_y(h));
            (left - right, top)
        };
        for at in [-300., 0., 30., reference_y(h)] {
            assert!(level(at).0.abs() < NEAR, "{at}");
        }
        // The last lines in common wait at the top until the others are there.
        for at in [200., 430., 460., 550.] {
            let (apart, top) = level(at);
            assert!((top + apart).abs() < NEAR, "{at}");
        }
        for at in [reference_y(h) + 400., 700.] {
            assert!((level(at).0 - 400.).abs() < NEAR, "{at}");
        }
    }

    /// The first change of `b11ac35b` to `screen_capture.rs`, its heading as
    /// tall as six lines and the sides level at the seventh.
    #[test]
    fn what_changes_near_each_other_leave_between_them_is_level_in_turn() {
        let model = runs(&[
            (Hunk, 6),
            (Removed, 2),
            (Added, 2),
            (Context, 1),
            (Added, 1),
            (Context, 2),
            (Added, 5),
            (Context, 5),
            (Added, 6),
            (Context, 4),
            (Hunk, 60),
        ]);
        let Section::Split(s) = &model.sections[6] else {
            panic!()
        };
        let h = 35. * LINE;
        let scrolls = 0..s.bottom() as u32;
        let origins = |scroll: u32| s.origins(s.top - scroll as f32, h, reference_y(h));
        for scroll in scrolls.clone() {
            let (left, right) = origins(scroll);
            assert!(left <= right.max(0.) + NEAR, "room above at {scroll}");
        }
        // Each run in common is level in one go, one after the other.
        let mut before = 0;
        for (line, rows) in [(10, 6), (19, 3), (30, 4)] {
            let at = |rows: &[Row]| rows.iter().find(|row| row.line == line).unwrap().y0;
            let apart = at(&s.left) - at(&s.right);
            let level: Vec<_> = scrolls
                .clone()
                .filter(|&scroll| {
                    let (left, right) = origins(scroll);
                    (left - right + apart).abs() < NEAR
                })
                .collect();
            let (first, last) = (level[0], level[level.len() - 1]);
            assert_eq!(level.len() as u32, last - first + 1, "{line} in one go");
            assert!(
                level.len() >= rows * LINE as usize,
                "{line}: {first}..{last}"
            );
            assert!(first >= before, "{line} at {first}, after {before}");
            before = last;
        }
    }

    #[test]
    fn a_short_side_beside_a_long_addition_waits_at_the_top() {
        let model = runs(&[
            (Hunk, 1),
            (Context, 3),
            (Added, 110),
            (Context, 3),
            (Hunk, 90),
        ]);
        let Section::Split(s) = &model.sections[1] else {
            panic!()
        };
        let h = 400.;
        for scroll in 0..1200 {
            let top = s.top - scroll as f32;
            let (left, right) = s.origins(top, h, reference_y(h));
            if top >= 0. {
                assert_eq!(left, right, "level from the heading on");
            } else {
                assert!(left <= NEAR, "{left} of room above at {scroll}");
                assert!(left >= -60. - NEAR || top + 1160. <= NEAR);
            }
        }
    }

    #[test]
    fn a_line_of_either_side_is_scrolled_into_view() {
        for model in streams() {
            let last = model.sections.last().unwrap();
            let lines = match last {
                Section::Banner(b) => b.line + 1,
                Section::Split(s) => s.lines.end,
            };
            for h in [100., 240.] {
                let end = (model.total_height - h).max(0.);
                for line in 0..lines {
                    let p = model.locate_line(line, h).unwrap();
                    // As the window scrolls to it.
                    let scroll = (p.scroll_y - reference_y(h)).max(0.).min(end);
                    let index = model.sections.partition_point(|s| match s {
                        Section::Banner(b) => b.line < line,
                        Section::Split(s) => s.lines.end <= line,
                    });
                    let section = &model.sections[index];
                    let top = section.top() - scroll;
                    let origin = match section {
                        Section::Banner(_) => top,
                        Section::Split(s) => {
                            let (left, right) = s.origins(top, h, reference_y(h));
                            if p.pane == Pane::Left { left } else { right }
                        }
                    };
                    let at = origin + p.local_y;
                    assert!(at >= -NEAR && at < h, "line {line} at {at} of {h}");
                    if scroll > 0. && scroll < end {
                        assert!((at - reference_y(h)).abs() < 0.05, "line {line} at {at}");
                    }
                }
            }
        }
    }
}
