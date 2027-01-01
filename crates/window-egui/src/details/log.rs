//! The log shares the core's lane assignments with the other window.
use crate::{sidebar::Draw, theme};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use tsumugi_core::{content::Area, graph, msg::Msg};
use tsumugi_model::repository::Commit;

pub(super) fn marks(c: &Commit) -> impl Iterator<Item = (&str, &'static str)> {
    [
        (c.current, "@", "--accent"),
        (c.conflict, "conflict", "--fail"),
        (c.empty, "empty", "--text-3"),
    ]
    .into_iter()
    .filter_map(|(on, label, color)| on.then_some((label, color)))
    .chain(c.bookmarks.iter().map(|name| (name.as_str(), "--wait")))
}

pub(super) fn show<'a>(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    commits: impl Iterator<Item = (usize, &'a Commit)>,
    selected: Option<usize>,
    follow: bool,
) {
    let commits: Vec<_> = commits.collect();
    let rows = graph::layout(
        commits
            .iter()
            .map(|(_, c)| (c.node.as_str(), c.parents.as_slice())),
    );
    let lanes = rows.iter().map(graph::Row::width).max().unwrap_or(1);
    let theme = draw.theme;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for ((at, c), row) in commits.into_iter().zip(rows) {
            let on = selected == Some(at);
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 52.), Sense::click());
            let subject = if c.subject.is_empty() {
                "(no description)"
            } else {
                c.subject.as_str()
            };
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, subject));
            if on && follow {
                r.scroll_to_me(None);
            }
            if r.clicked() {
                draw.out
                    .extend([Msg::Focus(Area::Details), Msg::DetailsClick(at)]);
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let ground = if on {
                "--select"
            } else if r.hovered() || r.has_focus() {
                "--raised"
            } else {
                "--panel"
            };
            if on {
                crate::motion::Selection::row(
                    ui,
                    egui::Id::unique(&c.id),
                    rect,
                    theme.var(ground),
                    6,
                    None,
                );
            } else if ground != "--panel" {
                p.rect_filled(rect, 6., theme.var(ground));
            }
            let y = rect.center().y;
            let lane = |i| theme.var(["--run", "--coord", "--done", "--wait"][i]);
            let x = |i| rect.left() + 4. + graph::x(i);
            for (edges, top) in [(&row.top, y - rect.height() / 2.), (&row.bottom, y)] {
                for edge in edges {
                    let (a, b) = (x(edge.from), x(edge.to));
                    let mid = top + rect.height() / 4.;
                    let points = [
                        pos2(a, top),
                        pos2(a, mid),
                        pos2(b, mid),
                        pos2(b, top + rect.height() / 2.),
                    ];
                    let curve = egui::epaint::CubicBezierShape::from_points_stroke(
                        points,
                        false,
                        Color32::TRANSPARENT,
                        (2., lane(edge.color)),
                    );
                    p.add(egui::Shape::CubicBezier(curve));
                }
            }
            let ink = lane(row.color);
            let rim = if c.conflict {
                theme.var("--fail")
            } else if c.current {
                theme.var("--text")
            } else {
                ink
            };
            let fill = if c.empty { theme.var(ground) } else { ink };
            p.circle(
                pos2(x(row.lane), y),
                if c.current { 5. } else { 4. },
                fill,
                (
                    if c.empty || c.current || c.conflict {
                        2.
                    } else {
                        0.
                    },
                    rim,
                ),
            );
            let hash = p.text(
                pos2(rect.left() + 10. + graph::LANE * lanes as f32, y - 11.),
                Align2::LEFT_CENTER,
                &c.short,
                FontId::monospace(12.),
                theme.var("--run"),
            );
            let mut left = hash.right() + 8.;
            let quiet = theme.var("--text-3");
            let when = theme::line(
                &p,
                &c.when,
                FontId::proportional(12.),
                quiet,
                rect.right() - left - 8.,
            );
            p.galley(pos2(left, y - 2. + crate::tokens::space::SM), when, quiet);
            for (label, color) in marks(c) {
                let ink = theme.var(color);
                let g = p.layout_no_wrap(label.to_owned(), FontId::proportional(11.), ink);
                let chip = Rect::from_min_size(pos2(left, y - 20.), vec2(g.size().x + 12., 18.));
                let edge = if matches!(color, "--accent" | "--fail") {
                    ink
                } else {
                    theme.var("--line")
                };
                p.rect_stroke(chip, 4., (1., edge), egui::StrokeKind::Inside);
                p.galley(pos2(left + 6., y - 11. - g.size().y / 2.), g, ink);
                left = chip.right() + 6.;
            }
            let ink = if c.subject.is_empty() {
                quiet
            } else {
                theme.var("--text")
            };
            draw.pictures.emoji.line(
                &p,
                pos2(left, y - 11.),
                subject,
                FontId::proportional(13.),
                ink,
                (rect.right() - left - 8.).max(0.),
            );
        }
    });
}
