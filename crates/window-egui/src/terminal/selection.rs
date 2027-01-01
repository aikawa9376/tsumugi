use felis_grid::{Grapheme, ScreenBuffer, push_cell_text};
use felis_render_core::SelectionRange;
use std::collections::BTreeMap;
use tsumugi_term::{GridPos, Selection};

// The shadow contains only the viewport. Count rows relative to the live
// top so a selection anchor stays put as the daemon changes the viewport.
type Point = (i64, u16);

fn point((row, col): (u16, u16), viewport: u32) -> Point {
    (i64::from(row) - i64::from(viewport), col)
}

pub(super) struct Mark {
    anchor: Point,
    end: Point,
    rectangle: bool,
    history: BTreeMap<i64, Row>,
}

impl Mark {
    pub fn new(at: (u16, u16), viewport: u32, rectangle: bool) -> Self {
        let anchor = point(at, viewport);
        Self {
            anchor,
            end: anchor,
            rectangle,
            history: BTreeMap::new(),
        }
    }

    pub fn click(
        screen: &ScreenBuffer,
        viewport: u32,
        (row, col): (u16, u16),
        line: bool,
    ) -> Option<Self> {
        let selected = if line {
            Selection::line_at(screen, row)?
        } else {
            Selection::word_at(screen, GridPos { row, col })?
        };
        let (start, end) = selected.range();
        let mut mark = Self::new(start, viewport, false);
        mark.extend(end, viewport);
        Some(mark)
    }

    pub fn extend(&mut self, to: (u16, u16), viewport: u32) {
        self.end = point(to, viewport);
    }

    pub fn remember(&mut self, screen: &ScreenBuffer, viewport: u32, row: u16) {
        self.history
            .insert(point((row, 0), viewport).0, Row::read(screen, row));
    }

    fn clipped(&self, screen: &ScreenBuffer, viewport: u32) -> Option<Selection> {
        let top = -i64::from(viewport);
        let bottom = top + i64::from(screen.rows()) - 1;
        if self.anchor.0.max(self.end.0) < top || self.anchor.0.min(self.end.0) > bottom {
            return None;
        }
        let clip = |(row, col): Point| GridPos {
            row: (row.clamp(top, bottom) - top) as u16,
            col: if self.rectangle || (top..=bottom).contains(&row) {
                col
            } else if row < top {
                0
            } else {
                screen.cols() - 1
            },
        };
        let mut sel = if self.rectangle {
            Selection::new_rectangle(clip(self.anchor))
        } else {
            Selection::new(clip(self.anchor))
        };
        sel.extend(clip(self.end));
        Some(sel)
    }

    pub fn visible(&self, screen: &ScreenBuffer, viewport: u32) -> Option<SelectionRange> {
        let (start, end) = self.clipped(screen, viewport)?.range();
        Some(SelectionRange {
            start,
            end,
            rectangle: self.rectangle,
        })
    }

    pub fn text(&self, screen: &ScreenBuffer, viewport: u32) -> String {
        let (first, last) = (self.anchor.min(self.end), self.anchor.max(self.end));
        let top = -i64::from(viewport);
        if first.0 >= top && last.0 < top + i64::from(screen.rows()) {
            return self.clipped(screen, viewport).unwrap().extract_text(screen);
        }

        // Only rows that have left the viewport need a separate text source.
        let mut text = String::new();
        for at in first.0..=last.0 {
            let visible;
            let row = if (0..i64::from(screen.rows())).contains(&(at - top)) {
                visible = Row::read(screen, (at - top) as u16);
                &visible
            } else if let Some(row) = self.history.get(&at) {
                row
            } else {
                continue;
            };
            if at != first.0 && (self.rectangle || !row.continued) {
                text.truncate(text.trim_end_matches([' ', '\t']).len());
                text.push('\n');
            }
            let (left, right) = if self.rectangle {
                (first.1.min(last.1), first.1.max(last.1))
            } else {
                (
                    if at == first.0 { first.1 } else { 0 },
                    if at == last.0 { last.1 } else { u16::MAX },
                )
            };
            text.push_str(row.slice(left, right));
        }
        text.truncate(text.trim_end_matches([' ', '\t']).len());
        text
    }
}

// A rectangle's column bounds can still change after this row scrolls out.
struct Row {
    continued: bool,
    text: String,
    offsets: Vec<usize>,
}

impl Row {
    fn read(screen: &ScreenBuffer, row: u16) -> Self {
        let mut text = String::new();
        let mut offsets = Vec::new();
        let mut written = 0;
        for cell in screen.row_cells(row).unwrap_or_default() {
            offsets.push(text.len());
            push_cell_text(cell, screen.cluster_table(), &mut text);
            if !matches!(cell.grapheme, Grapheme::Empty) {
                written = text.len();
            }
        }
        offsets.push(text.len());
        text.truncate(written);
        Self {
            continued: screen.row_soft_wrap_continued(row),
            text,
            offsets,
        }
    }

    fn slice(&self, left: u16, right: u16) -> &str {
        let offset = |i: usize| {
            self.offsets
                .get(i)
                .copied()
                .unwrap_or(usize::MAX)
                .min(self.text.len())
        };
        let mut start = usize::from(left);
        let end = offset(usize::from(right) + 1);
        if start > 0
            && start + 1 < self.offsets.len()
            && self.offsets[start] == self.offsets[start + 1]
        {
            start -= 1;
        }
        &self.text[offset(start)..end]
    }
}
