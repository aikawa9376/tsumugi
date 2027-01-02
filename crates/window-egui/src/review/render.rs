//! Drawing helpers for the diff review: file headers, diff lines with
//! word-level change marks, fold bars, and the files/guide sidebar.
use super::ribbons;
use crate::tokens::{height, radius, space};
use crate::{a11y, sidebar::Draw, syntax, theme};
use eframe::egui::{
    self, Align2, Color32, FontFamily, FontId, Rect, Sense, StrokeKind, Ui, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};
use std::collections::{BTreeSet, HashMap};
use tsumugi_core::{
    diff_view::{self, GuideHeading},
    icons::Icon,
};
use tsumugi_model::{
    repository::{Change, DiffKind, DiffLine},
    review::{self as notes, GuideKind},
};

pub(super) const LINE_H: f32 = height::DIFF_LINE;
pub(super) const FILE_H: f32 = LINE_H + space::BASE + space::XS;
pub(super) const FOLD_H: f32 = LINE_H + space::SM;

/// How a line stands in the review.
pub(super) struct Look {
    pub lead: bool,
    pub marked: bool,
    pub noted: bool,
    /// Of a change with both removed and added lines, in two columns.
    pub changed: bool,
}

/// What was clicked on a file header.
#[derive(Default)]
pub(super) struct HeaderClick {
    pub select: bool,
    pub fold: bool,
    pub viewed: bool,
}

pub(super) fn prepare_line(line: &mut DiffLine) {
    if line.kind == DiffKind::Difft && line.text.contains('\x1b') {
        line.text = plain(&line.text);
    }
}

pub(super) fn plain(s: &str) -> String {
    let mut t = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for x in chars.by_ref() {
                    if ('@'..='~').contains(&x) {
                        break;
                    }
                }
            }
        } else {
            t.push(c);
        }
    }
    t
}

/// Added and removed line counts per file in a diff stream.
pub(super) fn file_stats(lines: &[DiffLine]) -> HashMap<String, (usize, usize)> {
    let mut stats = HashMap::new();
    for (path, range) in diff_view::parts(lines) {
        let mut added = 0usize;
        let mut removed = 0usize;
        for l in &lines[range] {
            match l.kind {
                DiffKind::Added => added += 1,
                DiffKind::Removed => removed += 1,
                _ => {}
            }
        }
        stats.insert(path, (added, removed));
    }
    stats
}

/// Colour variable name for a git file status string (`A`, `D`, `M`, `R`, `??`).
pub(super) fn status_var(status: &str) -> &'static str {
    let trimmed = status.trim();
    if trimmed == "??" || trimmed.starts_with('A') {
        "--done"
    } else if trimmed.contains('D') {
        "--fail"
    } else if trimmed.contains('R') || trimmed.contains('C') {
        "--coord"
    } else if trimmed.contains('M') {
        "--wait"
    } else {
        "--text-3"
    }
}

pub(super) fn guide_group(kind: Option<GuideKind>) -> &'static str {
    match kind {
        Some(GuideKind::Core) => "Core",
        Some(GuideKind::Supporting) => "Supporting",
        Some(GuideKind::Glue | GuideKind::Test) => "Glue and tests",
        None => "",
    }
}

/// A file heading in the diff stream: fold chevron, file icon, path, `+N -M`
/// counts, and a viewed toggle button.
#[allow(clippy::too_many_arguments)]
pub(super) fn file_header(
    ui: &mut Ui,
    size: egui::Vec2,
    path: &str,
    counts: (usize, usize),
    collapsed: bool,
    viewed: bool,
    look: Look,
    draw: &mut Draw<'_>,
) -> HeaderClick {
    let theme = draw.theme;
    let mut out = HeaderClick::default();
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| {
        let status = if viewed { "viewed" } else { "file" };
        egui::WidgetInfo::selected(
            egui::Role::ListItem,
            true,
            look.lead,
            format!("{path}, {status}"),
        )
    });
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let ground = if look.lead || r.hovered() {
        theme.var("--select")
    } else {
        theme.var("--panel")
    };
    painter.rect_filled(rect, 0., ground);
    let border = (1., theme.var("--line"));
    painter.hline(rect.x_range(), rect.top().round(), border);
    painter.hline(rect.x_range(), (rect.bottom() - 0.5).round(), border);
    if look.lead || look.noted {
        let edge = if look.lead {
            theme.accent
        } else {
            theme.var("--wait")
        };
        painter.rect_filled(rect.with_max_x(rect.left() + 3.), 0., edge);
    }

    let y = rect.center().y;
    let mut left_x = rect.left() + 8.;

    // Fold chevron button.
    let fold_rect = Rect::from_center_size(pos2(left_x + 9., y), vec2(20., 20.));
    let fold_r = ui.interact(
        fold_rect,
        ui.scope_id().with(("fold", path)),
        Sense::click(),
    );
    a11y::button_for(&fold_r, if collapsed { "Expand" } else { "Fold" }, path);
    if fold_r.hovered() {
        painter.rect_filled(fold_rect, 4., theme.var("--raised"));
    }
    let chevron = if collapsed {
        Icon::ChevronRight
    } else {
        Icon::ChevronDown
    };
    draw.pictures.icon(
        ui,
        chevron,
        Rect::from_center_size(fold_rect.center(), vec2(12., 12.)),
        theme.quiet,
    );
    if fold_r.clicked() {
        out.fold = true;
    }
    left_x = fold_rect.right() + 4.;

    // File icon (coloured by kind).
    let icon_rect = Rect::from_center_size(pos2(left_x + 7., y), vec2(14., 14.));
    let icon_ink = theme.var(theme::kind(Icon::File).unwrap_or("--text-2"));
    draw.pictures.icon(ui, Icon::File, icon_rect, icon_ink);
    left_x = icon_rect.right() + 6.;

    // Right side: viewed toggle, then -M and +N counts.
    let mut right_x = rect.right() - 14.;
    let viewed_label = if viewed { "viewed" } else { "Viewed" };
    let viewed_w = if viewed { 72. } else { 56. };
    let viewed_rect = Rect::from_min_max(
        pos2((right_x - viewed_w).max(left_x + 20.), rect.top() + 4.),
        pos2(right_x, rect.bottom() - 4.),
    );
    let viewed_r = ui
        .interact(
            viewed_rect,
            ui.scope_id().with(("viewed", path)),
            Sense::click(),
        )
        .on_hover_text("Viewed: folds the file until its diff changes (V)");
    a11y::toggle(&viewed_r, viewed, &format!("Mark {path} viewed"));
    if viewed {
        painter.rect_filled(viewed_rect, 4., theme.var("--done-tint"));
        painter.rect_stroke(
            viewed_rect,
            4.,
            (1., theme.var("--done").gamma_multiply(0.4)),
            StrokeKind::Inside,
        );
        let check_rect = Rect::from_center_size(pos2(viewed_rect.left() + 10., y), vec2(11., 11.));
        draw.pictures
            .icon(ui, Icon::Check, check_rect, theme.var("--done"));
        painter.text(
            pos2(viewed_rect.left() + 19., y),
            Align2::LEFT_CENTER,
            viewed_label,
            FontId::proportional(12.),
            theme.var("--done"),
        );
    } else {
        if viewed_r.hovered() {
            painter.rect_filled(viewed_rect, 4., theme.var("--raised"));
            painter.rect_stroke(
                viewed_rect,
                4.,
                (1., theme.var("--line-strong")),
                StrokeKind::Inside,
            );
        }
        painter.text(
            viewed_rect.center(),
            Align2::CENTER_CENTER,
            viewed_label,
            FontId::proportional(12.),
            if viewed_r.hovered() {
                theme.var("--text")
            } else {
                theme.var("--text-3")
            },
        );
    }
    if viewed_r.clicked() {
        out.viewed = true;
    }
    right_x = viewed_rect.left() - 10.;

    let stat_font = FontId::monospace(12.);
    let (added, removed) = counts;
    if removed > 0 && right_x > left_x + 50. {
        let g = painter.layout_no_wrap(
            format!("-{removed}"),
            stat_font.clone(),
            theme.var("--fail"),
        );
        right_x -= g.size().x;
        painter.galley(pos2(right_x, y - g.size().y * 0.5), g, Color32::WHITE);
        right_x -= 6.;
    }
    if added > 0 && right_x > left_x + 50. {
        let g = painter.layout_no_wrap(format!("+{added}"), stat_font, theme.var("--done"));
        right_x -= g.size().x;
        painter.galley(pos2(right_x, y - g.size().y * 0.5), g, Color32::WHITE);
        right_x -= 10.;
    }

    // File path truncated cleanly to what remains.
    let path_w = (right_x - left_x).max(0.);
    let galley = theme::line(
        &painter,
        path,
        theme::bold(13.),
        theme.var("--text"),
        path_w,
    );
    painter.galley(
        pos2(left_x, (y - galley.size().y * 0.5).round()),
        galley,
        Color32::WHITE,
    );

    if r.clicked() && !out.fold && !out.viewed {
        out.select = true;
    }
    out
}

/// The bar for the lines folded away above a hunk: how many they are, and the
/// `place` in the file the hunk is at.
pub(super) fn fold_bar(
    ui: &mut Ui,
    size: egui::Vec2,
    hidden: u32,
    path: &str,
    place: Option<&str>,
    theme: &theme::Theme,
) -> bool {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let count = format!(
        "{hidden} unchanged line{}",
        if hidden == 1 { "" } else { "s" }
    );
    a11y::button_for(&r, "Unfold", &format!("{path}: {count}"));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if r.hovered() {
        painter.rect_filled(rect, 0., theme.var("--select"));
    } else {
        painter.rect_filled(rect, 0., theme.var("--surface-faint"));
    }
    let line_col = theme.var("--line");
    painter.hline(rect.x_range(), rect.top().round(), (1., line_col));
    painter.hline(
        rect.x_range(),
        (rect.bottom() - 0.5).round(),
        (1., line_col),
    );
    let ink = |at_rest| theme.var(if r.hovered() { "--text" } else { at_rest });
    let y = rect.center().y;
    let said = |x, text: &str, ink| {
        let font = FontId::proportional(12.);
        painter.text(pos2(x, y), Align2::LEFT_CENTER, text, font, ink)
    };
    let end = said(
        rect.left() + FOLD_PAD,
        &format!("⋯ {count}"),
        ink("--text-3"),
    )
    .right();
    let Some(place) = place else {
        return r.on_hover_text(UNFOLD).clicked();
    };
    let font = FontId::proportional(12.);
    let dot = painter.layout_no_wrap("·".into(), font, theme.var("--text-3"));
    let x = end + space::BASE * 2. + dot.size().x;
    let room = rect.right() - FOLD_PAD - x;
    if room >= 48. {
        painter.galley(
            pos2(end + space::BASE, (y - dot.size().y / 2.).round()),
            dot,
            Color32::WHITE,
        );
        let font = FontId::monospace(12.);
        let galley = theme::line(&painter, place, font, ink("--text-2"), room);
        let at = pos2(x, (y - galley.size().y / 2.).round());
        painter.galley(at, galley, Color32::WHITE);
    }
    r.on_hover_text(format!("{place}\n{UNFOLD}")).clicked()
}

const FOLD_PAD: f32 = 14.;
const UNFOLD: &str = "Show the whole file (z a)";

/// Where a line's text starts, after both its numbers or the one of its side.
pub(super) const GUTTER_BOTH: f32 = 86.;
pub(super) const GUTTER_ONE: f32 = 52.;

/// What of a line's text changed, where it breaks into rows, and how far it
/// is scrolled across.
#[derive(Clone, Copy, Default)]
pub(super) struct Laid<'a> {
    pub focus: Option<&'a crate::focus_trail::Frame>,
    pub marks: &'a [(usize, usize)],
    pub breaks: &'a [usize],
    pub across: f32,
    pub by: Option<&'a str>,
    /// Of a change the cursor or the pointer is in.
    pub strong: bool,
    /// Set for a line of code, drawn in the colours of its words.
    pub code: Option<Code<'a>>,
}

/// The words of a line of code, in bytes of what follows its sign.
#[derive(Clone, Copy)]
pub(super) struct Code<'a> {
    pub spans: &'a [syntax::Span],
    pub palette: &'a syntax::Palette,
}

/// How a line of code is written: its sign in the change's `hue`, its words in
/// their own colours, and those that changed bold on a chip.
fn code_job(
    text: &str,
    code: Code<'_>,
    hue: Option<Color32>,
    marks: &[(usize, usize)],
    breaks: &[usize],
    ink: Color32,
    dark: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let fits = |range: &(usize, usize)| text.get(range.0..range.1).is_some_and(|s| !s.is_empty());
    let sign = text.chars().next().map_or(0, char::len_utf8);
    let spans: Vec<_> = code
        .spans
        .iter()
        .map(|span| ((span.range.start + sign, span.range.end + sign), span.role))
        .filter(|(range, _)| fits(range))
        .collect();
    let marks: Vec<_> = marks.iter().copied().filter(fits).collect();
    let mut cuts = vec![0, sign, text.len()];
    for &(start, end) in spans.iter().map(|(range, _)| range).chain(&marks) {
        cuts.extend([start, end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let (mut span, mut mark) = (0, 0);
    for piece in cuts.windows(2) {
        let (start, end) = (piece[0], piece[1]);
        while spans.get(span).is_some_and(|(range, _)| range.1 <= start) {
            span += 1;
        }
        while marks.get(mark).is_some_and(|range| range.1 <= start) {
            mark += 1;
        }
        let role = spans
            .get(span)
            .filter(|(range, _)| range.0 <= start)
            .map_or(syntax::Role::Plain, |(_, role)| *role);
        let mut format = TextFormat::simple(super::long::font(), code.palette[role as usize]);
        format.line_height = Some(LINE_H);
        format.italics = role == syntax::Role::Comment;
        if let Some(hue) = hue {
            if start < sign {
                format.color = hue;
            } else if marks.get(mark).is_some_and(|range| range.0 <= start) {
                format.font_id.family = FontFamily::Name("Bold Code".into());
                format.color = ink;
                format.background = hue.gamma_multiply(if dark { 0.34 } else { 0.28 });
            }
        }
        job.append(
            &super::long::broken(&text[start..end], start, breaks),
            0.,
            format,
        );
    }
    job
}

/// One line of the diff (unified or one side of two-column view): its line
/// numbers, then its text with optional word-level change marks.
#[allow(clippy::too_many_arguments)]
pub(super) fn diff_line(
    ui: &mut Ui,
    size: egui::Vec2,
    of: &DiffLine,
    number: notes::Numbers,
    single_number: Option<Option<u32>>,
    laid: Laid<'_>,
    look: Look,
    theme: &theme::Theme,
) -> egui::Response {
    // The keys of the review move among the lines, not Tab.
    let (rect, r) = ui.allocate_exact_size(size, Sense::CLICK);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if look.lead
        && let Some(focus) = laid.focus
    {
        focus.row(ui, pos2(rect.left() + 16., rect.center().y));
    }
    let signed = matches!(of.kind, DiffKind::Added | DiffKind::Removed);
    let replaced = signed && look.changed;
    // The hue of the ground and the marks of an added or removed line.
    let hue = theme.var(match of.kind {
        _ if replaced => "--run",
        DiffKind::Added => "--done",
        _ => "--fail",
    });
    let ink = match of.kind {
        _ if signed => hue,
        DiffKind::File => theme.var("--text"),
        DiffKind::Hunk => theme.var("--coord"),
        _ => theme.var("--text-2"),
    };
    let dark = ui.visuals().dark_mode;
    let under = (look.lead || r.hovered()) && !look.marked;
    let ground = match of.kind {
        // The grey under the cursor would drown the hue at its usual strength.
        _ if signed => {
            let added = of.kind == DiffKind::Added && !replaced;
            hue.gamma_multiply(ribbons::fill(dark, added, laid.strong || under))
        }
        DiffKind::File => theme.var("--raised"),
        _ => Color32::TRANSPARENT,
    };
    painter.rect_filled(rect, 0., ground);
    if look.marked {
        painter.rect_filled(rect, 0., theme.accent.gamma_multiply(0.18));
    } else if under {
        let lift = if signed {
            theme
                .var("--text")
                .gamma_multiply(if dark { 0.06 } else { 0.05 })
        } else {
            theme.var("--select")
        };
        painter.rect_filled(rect, 0., lift);
    }
    if look.lead || look.noted {
        let edge = if look.lead {
            theme.accent
        } else {
            theme.var("--wait")
        };
        painter.rect_filled(rect.with_max_x(rect.left() + 3.), 0., edge);
    }

    // The numbers stand at the first of the rows a long line takes.
    let y = rect.top() + (rect.height() - LINE_H * laid.breaks.len() as f32) / 2.;
    let mono = super::long::font();
    let quiet = theme.var("--text-3");
    let mut right = rect.right() - space::LG;
    let mut x = rect.left() + 8.;
    if !matches!(of.kind, DiffKind::File) {
        let agent = Color32::from_rgb(138, 99, 210);
        if single_number.is_none() {
            x += 34.;
            if let Some(n) = number.old {
                painter.text(pos2(x, y), Align2::RIGHT_CENTER, n, mono.clone(), quiet);
            }
        }
        x += 34.;
        if let Some(n) = single_number.unwrap_or(number.new) {
            let color = if laid.by.is_some() { agent } else { quiet };
            painter.text(pos2(x, y), Align2::RIGHT_CENTER, n, mono.clone(), color);
        }
        if let Some(by) = laid.by {
            painter.vline(x + 5., rect.y_range(), (2., agent));
            if r.hover_pos()
                .is_some_and(|p| (x - 34.0..=x + 6.).contains(&p.x))
            {
                r.clone().on_hover_text(format!("Written by {by}"));
            }
            if look.lead {
                let label = painter.layout_no_wrap(
                    format!("written by {by}"),
                    egui::FontId::proportional(12.),
                    agent,
                );
                let left = rect.right() - label.size().x - 14.;
                if left > x + 20. {
                    right = left - 8.;
                    painter.galley(pos2(left, y - label.size().y / 2.), label, agent);
                }
            }
        }
        x += 10.;
    }
    let painter = painter.with_clip_rect(
        painter
            .clip_rect()
            .intersect(rect.with_min_x(x).with_max_x(right)),
    );
    let x = x - laid.across;

    let font = if of.kind == DiffKind::File {
        theme::bold(13.)
    } else {
        mono
    };

    let marked = signed && !laid.marks.is_empty();
    if let Some(code) = laid.code {
        let job = code_job(
            &of.text,
            code,
            signed.then_some(hue),
            laid.marks,
            laid.breaks,
            theme.var("--text"),
            dark,
        );
        let galley = painter.layout_job(job);
        painter.galley(pos2(x, (y - LINE_H * 0.5).round()), galley, Color32::WHITE);
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, look.lead, &of.text)
        });
    } else if marked || !laid.breaks.is_empty() {
        let mut job = LayoutJob {
            wrap: TextWrapping {
                max_width: f32::INFINITY,
                ..Default::default()
            },
            ..Default::default()
        };
        let mark_ground = hue.gamma_multiply(0.32);
        // Blue text on a blue ground would sink into it.
        let mark_ink = if replaced { theme.var("--text") } else { ink };
        let marks = if marked { laid.marks } else { &[] };
        let mut from = 0;
        for (piece, changed) in diff_view::pieces(&of.text, marks) {
            let mut fmt = TextFormat::simple(font.clone(), ink);
            fmt.line_height = Some(LINE_H);
            if changed {
                fmt.background = mark_ground;
                fmt.color = mark_ink;
            }
            job.append(&super::long::broken(piece, from, laid.breaks), 0., fmt);
            from += piece.len();
        }
        let galley = painter.layout_job(job);
        painter.galley(pos2(x, (y - LINE_H * 0.5).round()), galley, Color32::WHITE);
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, look.lead, &of.text)
        });
    } else {
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, look.lead, &of.text)
        });
        let text = of.text.replace('\t', super::long::TAB);
        painter.text(pos2(x, y), Align2::LEFT_CENTER, text, font, ink);
    }
    r
}

/// Empty partner cell in two-column view.
pub(super) fn empty_cell(ui: &mut Ui, size: egui::Vec2, theme: &theme::Theme) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, 0., theme.var("--surface-faint"));
}

pub(super) fn file_fill(row: Rect) -> Rect {
    row.shrink2(vec2(0., space::XS / 2.))
}

/// The Files sidebar list, styled like the old window's `.diff-files`.
#[allow(clippy::too_many_arguments)]
pub(super) fn file_list(
    ui: &mut Ui,
    changes: Option<&[Change]>,
    stream_files: &[(String, std::ops::Range<usize>)],
    stats: &HashMap<String, (usize, usize)>,
    viewed: &BTreeSet<String>,
    current: Option<&str>,
    draw: &mut Draw<'_>,
) -> Option<String> {
    let theme = draw.theme;
    let mut picked = None;
    let total = changes.map_or(stream_files.len(), <[Change]>::len);
    let counted = match changes {
        Some(list) => list.iter().filter(|c| viewed.contains(&c.path)).count(),
        None => stream_files
            .iter()
            .filter(|(p, _)| viewed.contains(p))
            .count(),
    };
    ui.add_space(4.);
    ui.horizontal(|ui| {
        ui.add_space(8.);
        let text = if total == 0 {
            "No changes".to_owned()
        } else {
            format!("{counted} of {total} viewed")
        };
        ui.label(
            egui::RichText::new(text)
                .size(12.)
                .color(theme.var("--text-3")),
        );
    });
    ui.add_space(4.);

    ui.spacing_mut().item_spacing.y = 0.;
    let mut draw_row = |ui: &mut Ui,
                        path: &str,
                        shown: &str,
                        status: Option<&str>,
                        draw: &mut Draw<'_>| {
        let is_selected = current == Some(path);
        let is_viewed = viewed.contains(path);
        let counts = stats.get(path).copied().unwrap_or((0, 0));
        let width = ui.available_width();
        let (rect, r) = ui.allocate_exact_size(vec2(width, height::FILE_ROW), Sense::click());
        a11y::tree_row(&r, is_selected, shown, is_viewed.then_some("viewed"));
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if is_selected || r.hovered() {
            painter.rect_filled(file_fill(rect), radius::MD, theme.var("--select"));
        }
        let y = rect.center().y;
        let mut left_x = rect.left() + 8.;
        if let Some(st) = status {
            let st_text = st.trim();
            painter.text(
                pos2(left_x + 7., y),
                Align2::CENTER_CENTER,
                st_text,
                FontId::monospace(11.),
                theme.var(status_var(st)),
            );
            left_x += 20.;
        } else {
            let icon_rect = Rect::from_center_size(pos2(left_x + 6., y), vec2(12., 12.));
            let icon_ink = theme.var(theme::kind(Icon::File).unwrap_or("--text-2"));
            draw.pictures.icon(ui, Icon::File, icon_rect, icon_ink);
            left_x += 18.;
        }

        let mut right_x = rect.right() - 8.;
        if is_viewed {
            let check = Rect::from_center_size(pos2(right_x - 6., y), vec2(12., 12.));
            draw.pictures
                .icon(ui, Icon::Check, check, theme.var("--done"));
            right_x -= 16.;
        }
        let stat_font = FontId::monospace(11.);
        if counts.1 > 0 && right_x > left_x + 64. {
            let g = painter.layout_no_wrap(
                format!("-{}", counts.1),
                stat_font.clone(),
                theme.var("--fail"),
            );
            right_x -= g.size().x;
            painter.galley(pos2(right_x, y - g.size().y * 0.5), g, Color32::WHITE);
            right_x -= 4.;
        }
        if counts.0 > 0 && right_x > left_x + 64. {
            let g =
                painter.layout_no_wrap(format!("+{}", counts.0), stat_font, theme.var("--done"));
            right_x -= g.size().x;
            painter.galley(pos2(right_x, y - g.size().y * 0.5), g, Color32::WHITE);
            right_x -= 6.;
        }

        let name_w = (right_x - left_x).max(0.);
        let ink = theme.var(if is_selected {
            "--text"
        } else if is_viewed {
            "--text-3"
        } else {
            "--text-2"
        });
        let galley = theme::line(&painter, shown, FontId::proportional(13.), ink, name_w);
        painter.galley(
            pos2(left_x, (y - galley.size().y * 0.5).round()),
            galley,
            Color32::WHITE,
        );
        if r.on_hover_text(shown).clicked() {
            picked = Some(path.to_owned());
        }
    };

    if let Some(list) = changes {
        for change in list {
            let shown = change.shown();
            draw_row(ui, &change.path, &shown, Some(&change.status), draw);
        }
    } else {
        for (path, _) in stream_files {
            draw_row(ui, path, path, None, draw);
        }
    }
    picked
}

pub(super) fn guide_offsets() -> (f32, f32) {
    let title = space::MD + space::XS / 2.;
    (title, height::GUIDE_ROW / 2. + space::SM)
}

/// The Guide table of contents in the left sidebar.
pub(super) fn guide_list(
    ui: &mut Ui,
    sections: &[GuideHeading],
    active: Option<usize>,
    draw: &mut Draw<'_>,
) -> Option<(usize, bool)> {
    let theme = draw.theme;
    let mut picked = None;
    ui.spacing_mut().item_spacing.y = space::XS;
    let (title_y, meta_y) = guide_offsets();
    for (i, section) in sections.iter().enumerate() {
        let group = guide_group(section.kind);
        if !group.is_empty() && (i == 0 || guide_group(sections[i - 1].kind) != group) {
            ui.add_space(6.);
            ui.horizontal(|ui| {
                ui.add_space(8.);
                ui.label(
                    egui::RichText::new(group)
                        .font(theme::bold(11.))
                        .color(theme.var("--text-3")),
                );
            });
            ui.add_space(2.);
        }
        let is_active = active == Some(section.id);
        let width = ui.available_width();
        let (rect, r) = ui.allocate_exact_size(vec2(width, height::GUIDE_ROW), Sense::click());
        let meta = format!(
            "Files {} · Hunks {} · {}/{} viewed",
            section.files, section.hunks, section.viewed, section.files
        );
        a11y::tree_row(&r, is_active, &section.title, Some(&meta));
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if is_active || r.hovered() {
            painter.rect_filled(rect, radius::MD, theme.var("--select"));
        }
        let left_x = rect.left() + 8.;
        let inner_w = (rect.width() - 16.).max(0.);
        let title_g = theme::line(
            &painter,
            &section.title,
            theme::bold(13.),
            theme.var("--text"),
            inner_w,
        );
        painter.galley(pos2(left_x, rect.top() + title_y), title_g, Color32::WHITE);
        let meta_g = theme::line(
            &painter,
            &meta,
            FontId::proportional(11.),
            theme.var("--text-3"),
            inner_w,
        );
        painter.galley(pos2(left_x, rect.top() + meta_y), meta_g, Color32::WHITE);
        if r.clicked() {
            picked = Some((section.id, section.folded));
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntax::{Role, Span};

    const HUE: Color32 = Color32::from_rgb(1, 2, 3);
    const INK: Color32 = Color32::from_rgb(4, 5, 6);

    /// Each piece of the job with its format.
    fn job(
        text: &str,
        spans: &[(std::ops::Range<usize>, Role)],
        marks: &[(usize, usize)],
        breaks: &[usize],
    ) -> Vec<(String, TextFormat)> {
        let palette = std::array::from_fn(|role| Color32::from_gray(100 + role as u8));
        let spans: Vec<_> = spans
            .iter()
            .map(|(range, role)| Span {
                range: range.clone(),
                role: *role,
            })
            .collect();
        let code = Code {
            spans: &spans,
            palette: &palette,
        };
        let hue = (!text.starts_with(' ')).then_some(HUE);
        let job = code_job(text, code, hue, marks, breaks, INK, true);
        job.sections
            .into_iter()
            .map(|s| {
                let text = job.text[s.byte_range.start.0..s.byte_range.end.0].to_owned();
                (text, s.format)
            })
            .collect()
    }

    fn of(role: Role) -> Color32 {
        Color32::from_gray(100 + role as u8)
    }

    #[test]
    fn the_sign_is_in_the_hue_of_the_change_and_each_word_in_its_own_colour() {
        let pieces = job(
            "+let a // 変更",
            &[(0..3, Role::Keyword), (6..15, Role::Comment)],
            &[],
            &[],
        );
        let seen: Vec<_> = pieces
            .iter()
            .map(|(text, f)| (text.as_str(), f.color, f.italics))
            .collect();
        assert_eq!(
            seen,
            [
                ("+", HUE, false),
                ("let", of(Role::Keyword), false),
                (" a ", of(Role::Plain), false),
                ("// 変更", of(Role::Comment), true),
            ]
        );
        let shared = job(" x", &[], &[], &[]);
        assert!(shared.iter().all(|(_, f)| f.color == of(Role::Plain)));
    }

    #[test]
    fn a_changed_word_is_bold_text_on_a_chip_and_slanted_only_in_a_comment() {
        let pieces = job("+a // bc", &[(2..7, Role::Comment)], &[(1, 2), (7, 8)], &[]);
        for (text, format) in &pieces {
            let changed = matches!(text.as_str(), "a" | "c");
            let bold = format.font_id.family == FontFamily::Name("Bold Code".into());
            assert_eq!(bold, changed, "{text}");
            assert_eq!(format.color == INK, changed, "{text}");
            let chip = if changed {
                HUE.gamma_multiply(0.34)
            } else {
                Color32::TRANSPARENT
            };
            assert_eq!(format.background, chip, "{text}");
            assert_eq!(format.underline, egui::Stroke::NONE);
        }
        let slanted: String = pieces
            .iter()
            .filter(|(_, f)| f.italics)
            .map(|(text, _)| text.as_str())
            .collect();
        assert_eq!(slanted, "// bc");
    }

    #[test]
    fn tabs_breaks_and_ranges_that_do_not_fit_keep_every_letter() {
        let text = "+\t日本語 a";
        let broken = job(text, &[(1..4, Role::String)], &[], &[5]);
        let all: String = broken.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(all, "+    日\n本語 a");
        // In the middle of a letter, and past the end.
        let odd = job(
            text,
            &[(2..3, Role::String), (9..90, Role::Type)],
            &[(3, 4), (8, 99)],
            &[],
        );
        let all: String = odd.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(all, "+    日本語 a");
        assert!(job("", &[(0..1, Role::Type)], &[(0, 1)], &[]).is_empty());
    }
}
