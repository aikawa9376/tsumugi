//! What is attached: a picture small, a file or a link by its name, each with
//! the cross that takes it off.
use super::thumb::Thumb;
use crate::{sidebar::Draw, theme};
use eframe::egui::{self, Align2, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tsumugi_core::{
    attach::{is_address, is_picture},
    icons::Icon,
};

type Thumbs = Arc<Mutex<HashMap<PathBuf, Thumb>>>;
/// More than anyone attaches at once: what is over is read again.
const KEPT: usize = 64;

/// What an attachment is called: a file's name, an address without its scheme.
pub fn name(path: &Path) -> String {
    let whole = path.to_string_lossy();
    if is_address(path) {
        let bare = whole.split_once("://").map_or(&*whole, |(_, rest)| rest);
        return bare.trim_end_matches('/').to_string();
    }
    path.file_name()
        .map_or_else(|| whole.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Draws `paths` in a row, each `size`; the one whose cross was pressed.
pub fn show(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    paths: &[PathBuf],
    size: egui::Vec2,
    enabled: bool,
) -> Option<PathBuf> {
    let thumbs = ui.data_mut(|d| {
        d.get_temp_mut_or_default::<Thumbs>(egui::Id::unique("attached pictures"))
            .clone()
    });
    let mut thumbs = thumbs.lock().unwrap_or_else(|e| e.into_inner());
    if thumbs.len() > KEPT {
        thumbs.retain(|path, _| paths.contains(path));
    }
    let mut removed = None;
    for (index, path) in paths.iter().enumerate() {
        // The cross stands out over the corner.
        let (outer, tile) = ui.allocate_exact_size(size + vec2(10., 8.), Sense::hover());
        if !ui.is_rect_visible(outer) {
            continue;
        }
        let rect = Rect::from_min_size(pos2(outer.left(), outer.top() + 8.), size);
        let theme = draw.theme;
        let line = Stroke::new(1., theme.var("--line-strong"));
        let round = CornerRadius::same(6);
        let picture = is_picture(path);
        let open = if picture && enabled {
            let id = ui.make_persistent_id(("annotate picture", index, path));
            Some(ui.interact(rect, id, Sense::click()))
        } else {
            None
        };
        // Registered after `open` so the corner cross wins clicks where they overlap.
        let cross = Rect::from_center_size(rect.right_top() + vec2(-5., 5.), vec2(22., 22.));
        let press_id = ui.make_persistent_id(("take off", path));
        let press = ui.interact(
            cross,
            press_id,
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let hovered_picture = open
            .as_ref()
            .is_some_and(|r| r.hovered() && !press.hovered());
        let border = if hovered_picture {
            Stroke::new(1.5, theme.accent)
        } else {
            line
        };
        ui.painter().rect(
            rect,
            round,
            theme.var("--ground"),
            border,
            StrokeKind::Inside,
        );
        let name = name(path);
        if picture {
            let inner = rect.shrink(3.);
            thumbs.entry(path.clone()).or_default().fit(
                draw.state,
                draw.state
                    .view
                    .hosts
                    .environment_of(draw.state.view.content.active()),
                ui.painter(),
                path,
                inner,
                theme.var("--text-2"),
            );
            if let Some(open) = open {
                crate::a11y::button_for(&open, "Annotate", &name);
                if open
                    .on_hover_text(format!("Click to annotate · {}", path.display()))
                    .clicked()
                    && !press.clicked()
                    && !press.hovered()
                    && let Some(input) = tsumugi_core::attach::asking(&draw.state.view)
                {
                    crate::capture::open_annotation(
                        ui.ctx(),
                        input,
                        tsumugi_core::annotation::Slot {
                            index,
                            path: path.clone(),
                        },
                    );
                }
            } else {
                tile.on_hover_text(path.display().to_string());
            }
        } else {
            let icon = if is_address(path) {
                Icon::Link
            } else {
                Icon::FileText
            };
            let at = Rect::from_center_size(rect.center() - vec2(0., 9.), vec2(14., 14.));
            draw.pictures.icon(ui, icon, at, theme.accent);
            let text = theme::line(
                ui.painter(),
                &name,
                egui::FontId::proportional(11.),
                theme.var("--text"),
                size.x - 12.,
            );
            let at = Align2::CENTER_CENTER.align_size_within_rect(
                text.size(),
                Rect::from_center_size(rect.center() + vec2(0., 12.), text.size()),
            );
            ui.painter().galley(at.min, text, theme.var("--text"));
            tile.on_hover_text(path.display().to_string());
        }
        let fill = theme.var(if press.hovered() {
            "--select"
        } else {
            "--raised"
        });
        ui.painter().circle(cross.center(), 9., fill, line);
        let at = Rect::from_center_size(cross.center(), vec2(10., 10.));
        draw.pictures.icon(ui, Icon::X, at, theme.var("--text"));
        crate::a11y::button_for(&press, "Remove", &name);
        if press.on_hover_text(format!("Remove {name}")).clicked() {
            removed = Some(path.clone());
        }
    }
    removed
}

#[test]
fn a_chip_names_a_file_by_its_name_and_a_link_without_its_scheme() {
    assert_eq!(name(Path::new("/docs/plan.md")), "plan.md");
    assert_eq!(
        name(Path::new("https://example.com/issues/1/")),
        "example.com/issues/1"
    );
}
