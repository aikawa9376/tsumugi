//! Two columns without padding rows: each side keeps its own lines together,
//! and a gutter between them joins each change to what took its place.
use super::{
    FILE_H, FOLD_H, cards, file_gap, pictures, ribbons, row_height,
    sheet::{self, Pressed, Sheet},
};
use crate::{a11y, sidebar::Draw};
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use std::collections::HashMap;
use tsumugi_core::{
    diff_view::{
        Row,
        aligned::{
            AlignedLayout, Connector, ConnectorKind, Heights, Pane, Row as Placed, Split, Stand,
            stand,
        },
    },
    review::Mode,
};
use tsumugi_model::repository::{DiffKind, DiffLine};

pub(super) const GUTTER_W: f32 = 28.;

/// The widths of the left and right panes of a tab `width` wide.
pub(super) fn panes(width: f32) -> (f32, f32) {
    let left = ((width - GUTTER_W) * 0.5).floor().max(0.);
    (left, (width - GUTTER_W - left).max(0.))
}

/// The pane the comments of the line `i` stand in.
pub(super) fn side_of(lines: &[DiffLine], i: usize) -> Pane {
    match stand(lines, i) {
        Stand::Left => Pane::Left,
        Stand::Right | Stand::Both => Pane::Right,
        Stand::Whole => Pane::Banner,
    }
}

/// The layout of the last frame, and the card heights it was measured with.
pub(super) struct Cached {
    cards: Vec<(usize, u32)>,
    pub layout: AlignedLayout,
}

fn measured(
    lines: &[DiffLine],
    breaks: &[Vec<usize>],
    pictured: &HashMap<usize, f32>,
    cards: &[cards::Card<'_>],
) -> Vec<Heights> {
    let mut heights: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            if line.kind == DiffKind::File {
                Heights {
                    left: file_gap(i) + FILE_H,
                    picture: pictured.get(&i).copied().unwrap_or_default(),
                    ..Default::default()
                }
            } else {
                let height = row_height(Row::Whole(i), breaks);
                Heights {
                    left: height,
                    right: height,
                    ..Default::default()
                }
            }
        })
        .collect();
    for card in cards {
        if let Some(of) = heights.get_mut(card.row) {
            match card.pane {
                Pane::Right => of.right_comment += card.height,
                Pane::Left | Pane::Banner => of.left_comment += card.height,
            }
        }
    }
    heights
}

/// Measures the lines again only when `slot` is empty or a card under a line
/// came, went or changed its height; the caller empties it for anything else.
pub(super) fn sync(
    slot: &mut Option<Cached>,
    lines: &[DiffLine],
    folds: &HashMap<usize, u32>,
    breaks: &[Vec<usize>],
    pictured: &HashMap<usize, f32>,
    cards: &[cards::Card<'_>],
) {
    let key: Vec<_> = cards
        .iter()
        .filter(|card| card.row < lines.len())
        .map(|card| (card.row, card.height.to_bits()))
        .collect();
    if slot.as_ref().is_some_and(|cached| cached.cards == key) {
        return;
    }
    let mut folds: Vec<_> = folds.iter().map(|(&line, &count)| (line, count)).collect();
    folds.sort_unstable();
    let heights = measured(lines, breaks, pictured, cards);
    *slot = Some(Cached {
        cards: key,
        layout: AlignedLayout::new(lines, &heights, &folds, FOLD_H),
    });
}

/// Where the cursor is scrolled to in a viewport `viewport_h` tall: the place
/// of its line, or of its outdated comment under the last line.
pub(super) fn scroll_to(
    layout: &AlignedLayout,
    cursor: usize,
    lines: usize,
    cards: &[cards::Card<'_>],
    viewport_h: f32,
) -> f32 {
    layout.locate_line(cursor, viewport_h).map_or_else(
        || {
            let before: f32 = cards
                .iter()
                .filter(|card| card.row >= lines)
                .take(cursor.saturating_sub(lines))
                .map(|card| card.height)
                .sum();
            layout.total_height + before
        },
        |place| place.scroll_y,
    )
}

/// How tall the layout is with the outdated comments under its `lines`.
pub(super) fn content_height(
    layout: &AlignedLayout,
    lines: usize,
    cards: &[cards::Card<'_>],
) -> f32 {
    let below: f32 = under(cards, lines).iter().map(|card| card.height).sum();
    layout.total_height + below
}

/// The rows of a pane drawn from `base` that reach into `top..bottom`.
fn within(rows: &[Placed], base: f32, top: f32, bottom: f32) -> &[Placed] {
    let first = rows.partition_point(|row| base + row.y1 <= top);
    let len = rows[first..].partition_point(|row| base + row.y0 < bottom);
    &rows[first..first + len]
}

/// The connectors of a split with an end reaching into `top..bottom`.
fn reaching(
    connectors: &[Connector],
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
) -> &[Connector] {
    let first =
        connectors.partition_point(|c| (left + c.left_y.1).max(right + c.right_y.1) < top - 2.);
    let len = connectors[first..]
        .partition_point(|c| (left + c.left_y.0).min(right + c.right_y.0) <= bottom + 2.);
    &connectors[first..first + len]
}

/// The part of a column from `x`, `width` wide, that belongs to a section and
/// is in sight.
fn column(x: f32, width: f32, section: egui::Rangef, seen: Rect) -> Rect {
    Rect::from_x_y_ranges(x..=x + width, section).intersect(seen)
}

/// The cards under the line `line`.
fn under<'c, 'a>(cards: &'c [cards::Card<'a>], line: usize) -> &'c [cards::Card<'a>] {
    let first = cards.partition_point(|card| card.row < line);
    let len = cards[first..].partition_point(|card| card.row == line);
    &cards[first..first + len]
}

/// What the drawing of a frame writes to.
pub(super) struct Out<'o, 'd> {
    pub mode: &'o mut Mode,
    pub edit: egui::Id,
    pub draw: &'o mut Draw<'d>,
    pub gallery: &'o mut HashMap<String, pictures::Pair>,
    pub pressed: &'o mut Pressed,
    pub said: &'o mut cards::Said,
}

/// Cards stacked from `at` across `width`.
fn stack<'c, 'a: 'c>(
    ui: &mut Ui,
    at: egui::Pos2,
    width: f32,
    cards: impl Iterator<Item = &'c cards::Card<'a>>,
    out: &mut Out<'_, '_>,
) {
    let mut at = at;
    for card in cards {
        let rect = Rect::from_min_size(at, vec2(width, card.height));
        sheet::card(ui, card, rect, out.mode, out.edit, out.draw.theme, out.said);
        at.y += card.height;
    }
}

/// One side of a split, its rows starting at `base` and kept inside `clip`.
#[allow(clippy::too_many_arguments)]
fn pane(
    ui: &mut Ui,
    sheet: &Sheet<'_>,
    rows: &[Placed],
    side: Pane,
    (x, width): (f32, f32),
    base: f32,
    clip: Rect,
    cards: &[cards::Card<'_>],
    out: &mut Out<'_, '_>,
) {
    if !clip.is_positive() {
        return;
    }
    for row in within(rows, base, clip.top(), clip.bottom()) {
        let i = row.line;
        let height = row_height(Row::Whole(i), sheet.breaks);
        let rect = Rect::from_min_size(pos2(x, base + row.y0), vec2(width, height));
        let mut line = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        line.shrink_clip_rect(clip);
        let number = sheet.numbers[i];
        let number = if side == Pane::Left {
            number.old
        } else {
            number.new
        };
        let mut laid = sheet.laid(i);
        // A context line stands on both sides; the right one speaks for it.
        if side == Pane::Left && stand(sheet.lines, i) == Stand::Both {
            laid.focus = None;
            laid.by = None;
            laid.code = sheet.code(i, true);
        }
        sheet.line(
            &mut line,
            rect.size(),
            i,
            Some(number),
            laid,
            out.draw.theme,
            out.pressed,
        );
        let below = under(cards, i);
        if below.iter().any(|card| card.pane == side) {
            let mut held = ui.new_child(egui::UiBuilder::new().max_rect(clip));
            held.shrink_clip_rect(clip);
            stack(
                &mut held,
                rect.left_bottom(),
                width,
                below.iter().filter(|card| card.pane == side),
                out,
            );
        }
    }
}

/// The gutter of a split and the bands and hairlines of its changes.
#[allow(clippy::too_many_arguments)]
fn gutter(
    ui: &mut Ui,
    sheet: &Sheet<'_>,
    split: &Split,
    origin: egui::Pos2,
    (left_w, right_w): (f32, f32),
    (left_base, right_base): (f32, f32),
    section: egui::Rangef,
    out: &mut Out<'_, '_>,
) {
    let theme = out.draw.theme;
    let seen = ui.clip_rect();
    let x0 = (origin.x + left_w).round();
    let x1 = (origin.x + left_w + GUTTER_W).round();
    let clip = column(x0, x1 - x0, section, seen);
    if !clip.is_positive() {
        return;
    }
    // The edges are centred on the gutter's sides, half a pixel out of it.
    let painter = ui
        .painter()
        .with_clip_rect(clip.expand2(vec2(1., 0.)).intersect(seen));
    painter.rect_filled(clip, 0., theme.var("--side"));
    let divider = (1., theme.var("--divider"));
    painter.vline(x0, clip.y_range(), divider);
    painter.vline(x1, clip.y_range(), divider);

    let response = ui.interact(
        clip,
        ui.scope_id().with(("ribbons", split.top.to_bits())),
        Sense::CLICK,
    );
    a11y::button(&response, "Jump to change");
    let whole = column(origin.x, left_w + GUTTER_W + right_w, section, seen);
    let pointer = ui
        .input(|input| input.pointer.hover_pos())
        .filter(|_| ui.rect_contains_pointer(whole));

    let connectors = reaching(
        &split.connectors,
        left_base,
        right_base,
        clip.top(),
        clip.bottom(),
    );
    let banded = painter.with_clip_rect(clip);
    for c in connectors {
        let left = (left_base + c.left_y.0, left_base + c.left_y.1);
        let right = (right_base + c.right_y.0, right_base + c.right_y.1);
        let band = ribbons::Band::new(x0, x1, left, right);
        let over_rows = pointer.is_some_and(|at| {
            (at.x < x0 && (left.0..left.1).contains(&at.y))
                || (at.x > x1 && (right.0..right.1).contains(&at.y))
        });
        let on_band = pointer.is_some_and(|at| band.hit(at));
        let emphasised = c.old_lines.contains(&sheet.cursor)
            || c.new_lines.contains(&sheet.cursor)
            || over_rows
            || on_band;
        let strength = ribbons::strength(!ui.visuals().dark_mode, emphasised);
        let color = theme.var(match c.kind {
            ConnectorKind::Removed => "--fail",
            ConnectorKind::Added => "--done",
            ConnectorKind::Changed => "--run",
        });
        banded.add(egui::Shape::mesh(
            band.mesh(color.gamma_multiply(strength.fill)),
        ));
        for edge in [band.top(), band.bottom()] {
            banded.add(egui::Shape::line(
                edge.to_vec(),
                egui::Stroke::new(strength.edge_width, color.gamma_multiply(strength.edge)),
            ));
        }
        // Where one side has no lines, mark in its pane where they stand.
        let mark = match c.kind {
            ConnectorKind::Removed => Some((x1, right_w, right_base + c.right_y.0)),
            ConnectorKind::Added => Some((origin.x, x0 - origin.x, left_base + c.left_y.0)),
            ConnectorKind::Changed => None,
        };
        if let Some((x, width, y)) = mark {
            ui.painter()
                .with_clip_rect(column(x, width, section, seen))
                .hline(
                    x..=x + width,
                    y,
                    (1.5, color.gamma_multiply(strength.hairline)),
                );
        }
        if on_band && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if on_band && response.clicked() {
            // The old lines begin where the change does, even when it has none.
            out.pressed.line = Some(c.old_lines.start);
        }
    }
}

/// Draws what of `layout` is in sight, then the outdated comments under it.
pub(super) fn show(
    ui: &mut Ui,
    viewport: Rect,
    width: f32,
    layout: &AlignedLayout,
    sheet: &Sheet<'_>,
    cards: &[cards::Card<'_>],
    out: &mut Out<'_, '_>,
) {
    let outdated = under(cards, sheet.lines.len());
    ui.set_height(content_height(layout, sheet.lines.len(), cards).max(1.));
    let origin = ui.min_rect().min;
    let (left_w, right_w) = panes(width);
    // The layout stops at its end; the outdated comments scroll on under it.
    let scrolled = viewport
        .top()
        .clamp(0., (layout.total_height - viewport.height()).max(0.));
    let top = origin.y + scrolled;
    for visible in layout.visible_sections(viewport.top(), viewport.height()) {
        match visible.section {
            tsumugi_core::diff_view::aligned::Section::Banner(banner) => {
                let mut at = pos2(origin.x, top + visible.left_y);
                let i = banner.line;
                if let Some(hidden) = banner.folded {
                    let rect = Rect::from_min_size(at, vec2(width, FOLD_H));
                    sheet.fold_bar(ui, rect, hidden, i, out.draw.theme, out.pressed);
                    continue;
                }
                if sheet.lines[i].kind == DiffKind::File {
                    at.y += file_gap(i);
                    sheet.file(ui, at, width, i, out.draw, out.gallery, out.pressed);
                    at.y += FILE_H + sheet.pictured.get(&i).copied().unwrap_or_default();
                } else {
                    let height = row_height(Row::Whole(i), sheet.breaks);
                    let rect = Rect::from_min_size(at, vec2(width, height));
                    let mut line = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    sheet.line(
                        &mut line,
                        rect.size(),
                        i,
                        None,
                        sheet.laid(i),
                        out.draw.theme,
                        out.pressed,
                    );
                    at.y += height;
                }
                stack(ui, at, width, under(cards, i).iter(), out);
            }
            tsumugi_core::diff_view::aligned::Section::Split(split) => {
                let (l, r) = split.heights();
                let start = origin.y + split.top;
                let section = egui::Rangef::new(start, start + l.max(r));
                let seen = ui.clip_rect();
                let bases = (top + visible.left_y, top + visible.right_y);
                let right_x = origin.x + left_w + GUTTER_W;
                pane(
                    ui,
                    sheet,
                    &split.left,
                    Pane::Left,
                    (origin.x, left_w),
                    bases.0,
                    column(origin.x, left_w, section, seen),
                    cards,
                    out,
                );
                pane(
                    ui,
                    sheet,
                    &split.right,
                    Pane::Right,
                    (right_x, right_w),
                    bases.1,
                    column(right_x, right_w, section, seen),
                    cards,
                    out,
                );
                // Where the shorter side ends above its split, before the
                // gutter's marks of a run it has none of.
                let (short, base, x, wide) = if l < r {
                    (l, bases.0, origin.x, left_w)
                } else {
                    (r, bases.1, right_x, right_w)
                };
                let end = base + short;
                if short > 0. && (l - r).abs() >= 0.5 && end < section.max - 0.5 {
                    ui.painter()
                        .with_clip_rect(column(x, wide, section, seen))
                        .hline(x..=x + wide, end, (1., out.draw.theme.var("--divider")));
                }
                gutter(
                    ui,
                    sheet,
                    split,
                    origin,
                    (left_w, right_w),
                    bases,
                    section,
                    out,
                );
            }
        }
    }
    let at = pos2(origin.x, origin.y + layout.total_height);
    stack(ui, at, width, outdated.iter(), out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use DiffKind::*;

    fn lines(kinds: &[DiffKind]) -> Vec<DiffLine> {
        kinds
            .iter()
            .map(|&kind| DiffLine {
                kind,
                text: String::new(),
            })
            .collect()
    }

    fn laid(kinds: &[DiffKind], cards: &[cards::Card<'_>]) -> Option<Cached> {
        let mut slot = None;
        sync(
            &mut slot,
            &lines(kinds),
            &HashMap::new(),
            &[],
            &HashMap::new(),
            cards,
        );
        slot
    }

    #[test]
    fn the_panes_share_what_the_gutter_leaves() {
        assert_eq!(panes(1029.), (500., 501.));
    }

    #[test]
    fn comments_stand_on_the_side_of_their_line() {
        let of = |kind| side_of(&lines(&[kind]), 0);
        assert_eq!(of(Removed), Pane::Left);
        assert_eq!(of(Added), Pane::Right);
        assert_eq!(of(Context), Pane::Right);
        assert_eq!(of(File), Pane::Banner);
        let cards = [cards::Card::writing(0, of(Context))];
        let heights = measured(&lines(&[Context]), &[], &HashMap::new(), &cards);
        assert_eq!(heights[0].left_comment, 0.);
        assert_eq!(heights[0].right_comment, cards[0].height);
    }

    #[test]
    fn a_file_banner_holds_its_heading_picture_and_comment() {
        let cards = [cards::Card::writing(0, Pane::Banner)];
        let mut slot = None;
        sync(
            &mut slot,
            &lines(&[File]),
            &HashMap::new(),
            &[],
            &HashMap::from([(0, 240.)]),
            &cards,
        );
        assert_eq!(
            slot.unwrap().layout.total_height,
            FILE_H + 240. + cards[0].height
        );
    }

    #[test]
    fn the_layout_is_measured_again_only_when_a_card_changes() {
        let kinds = lines(&[Context, Context]);
        let (folds, pictured) = (HashMap::new(), HashMap::new());
        let mut slot = None;
        sync(&mut slot, &kinds, &folds, &[], &pictured, &[]);
        // A marker the next measurement would overwrite.
        slot.as_mut().unwrap().layout.total_height = -1.;
        sync(&mut slot, &kinds, &folds, &[], &pictured, &[]);
        assert_eq!(slot.as_ref().unwrap().layout.total_height, -1.);
        let cards = [cards::Card::writing(1, Pane::Right)];
        sync(&mut slot, &kinds, &folds, &[], &pictured, &cards);
        assert!(slot.unwrap().layout.total_height > 0.);
    }

    #[test]
    fn an_outdated_comment_is_scrolled_to_under_the_last_line() {
        let cards = [
            cards::Card::writing(1, Pane::Banner),
            cards::Card::writing(1, Pane::Banner),
        ];
        let layout = laid(&[Context], &cards).unwrap().layout;
        assert_eq!(scroll_to(&layout, 1, 1, &cards, 100.), layout.total_height);
        assert_eq!(
            scroll_to(&layout, 2, 1, &cards, 100.),
            layout.total_height + cards[0].height
        );
        assert_eq!(
            content_height(&layout, 1, &cards),
            layout.total_height + 2. * cards[0].height
        );
    }

    #[test]
    fn a_pane_shorter_than_the_other_draws_only_its_own_rows_inside_the_split() {
        let model = laid(&[Removed, Added, Added, Added, Added], &[]).unwrap();
        let tsumugi_core::diff_view::aligned::Section::Split(split) = &model.layout.sections[0]
        else {
            panic!()
        };
        let height = super::super::LINE_H;
        assert_eq!(within(&split.left, 0., 0., 4. * height).len(), 1);
        assert_eq!(within(&split.right, 0., 0., 2. * height).len(), 2);
        assert!(within(&split.left, 0., 2. * height, 4. * height).is_empty());
        let section = egui::Rangef::new(10., 10. + 4. * height);
        let seen = Rect::from_min_max(pos2(0., 20.), pos2(100., 500.));
        assert_eq!(
            column(0., 50., section, seen),
            Rect::from_min_max(pos2(0., 20.), pos2(50., 10. + 4. * height))
        );
    }
}
