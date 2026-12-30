//! Picture comparisons live as long as the diff that requested them.
use super::*;
use base64::Engine;
use diff_view::{Pictures, Source};
use egui::{Color32, Rect, TextureHandle, vec2};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use tsumugi_model::EnvironmentId;

type Gallery = Arc<Mutex<HashMap<String, Pair>>>;
type Galleries = HashMap<(WindowId, Tab), Gallery>;

fn key() -> egui::Id {
    egui::Id::unique("review pictures")
}

// The pane stops drawing when the last diff closes. The stage still runs.
pub(super) fn retain(ui: &Ui, state: &State) {
    ui.ctx().data_mut(|data| {
        data.get_temp_mut_or_default::<Galleries>(key())
            .retain(|(id, tab), _| state.view.content.windows.shows(*id) == Some(tab))
    });
}

pub(super) fn for_tab(ui: &Ui, id: WindowId, tab: &Tab) -> Gallery {
    ui.ctx().data_mut(|data| {
        data.get_temp_mut_or_default::<Galleries>(key())
            .entry((id, tab.clone()))
            .or_default()
            .clone()
    })
}

enum Side {
    Absent,
    Reading(mpsc::Receiver<Option<egui::ColorImage>>),
    Failed,
    Ready(TextureHandle),
}

fn decode(url: &str, limit: u32) -> Option<egui::ColorImage> {
    let (_, data) = url.split_once(',')?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let image = image::load_from_memory(&bytes).ok()?;
    let pixels = if image.width().max(image.height()) > limit {
        image.thumbnail(limit, limit)
    } else {
        image
    }
    .into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

impl Side {
    fn read(
        state: &State,
        environment: &EnvironmentId,
        worktree: &Path,
        source: Option<Source>,
        limit: u32,
    ) -> Self {
        let Some(source) = source else {
            return Self::Absent;
        };
        let (tx, rx) = mpsc::channel();
        state.ask_in(
            environment,
            Ask::DiffPicture {
                worktree: worktree.to_owned(),
                rev: source.rev,
                path: source.path,
            },
            move |answer| {
                let image = match answer {
                    Answer::Picture { url: Some(url) } => decode(&url, limit),
                    _ => None,
                };
                let _ = tx.send(image);
                Vec::new()
            },
        );
        Self::Reading(rx)
    }

    fn receive(&mut self, ui: &Ui) {
        if let Self::Reading(rx) = self {
            *self = match rx.try_recv() {
                Ok(Some(image)) => Self::Ready(ui.ctx().load_texture(
                    "diff",
                    image,
                    egui::TextureOptions::LINEAR,
                )),
                Err(mpsc::TryRecvError::Empty) => return,
                _ => Self::Failed,
            };
        }
    }

    fn size(&self, width: f32) -> egui::Vec2 {
        let Self::Ready(texture) = self else {
            return vec2(0., LINE_H);
        };
        let size = texture.resolution_vec2();
        size * (width / size.x).clamp(0., 1.)
    }

    fn paint(&self, ui: &Ui, rect: Rect, fraction: f32, opacity: f32) {
        if let Self::Ready(texture) = self {
            let mut clip = rect;
            clip.set_width(rect.width() * fraction);
            ui.painter().with_clip_rect(clip).image(
                texture.id(),
                rect,
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::from_white_alpha((opacity * 255.) as u8),
            );
        }
    }
}

pub(super) struct Pair {
    before: Side,
    after: Side,
    at: f32,
}

impl Pair {
    pub fn read(
        state: &State,
        environment: &EnvironmentId,
        worktree: &Path,
        rev: &Rev,
        change: &Change,
        limit: u32,
    ) -> Self {
        let (before, after) = diff_view::versions(rev, change);
        Self {
            before: Side::read(state, environment, worktree, before, limit),
            after: Side::read(state, environment, worktree, after, limit),
            at: 50.,
        }
    }

    fn reading(&self) -> bool {
        matches!(self.before, Side::Reading(_)) || matches!(self.after, Side::Reading(_))
    }

    pub fn height(&mut self, ui: &Ui, width: f32, how: Pictures) -> f32 {
        self.before.receive(ui);
        self.after.receive(ui);
        if self.reading() {
            return LINE_H;
        }
        let (width, extra) = if how == Pictures::SideBySide {
            ((width - 12.) / 2., LINE_H + 12.)
        } else {
            (width, 52.)
        };
        self.before.size(width).y.max(self.after.size(width).y) + extra
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, how: Pictures, theme: &crate::theme::Theme) {
        let label = |pos, text: &str| {
            ui.painter().text(
                pos,
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(13.),
                theme.var("--text-3"),
            );
        };
        if self.reading() {
            label(rect.min, "Reading…");
            return;
        }
        if how == Pictures::SideBySide {
            let w = (rect.width() - 12.) / 2.;
            for (side, x, present, missing) in [
                (&self.before, 0., "Before", "Not there before"),
                (&self.after, w + 12., "After", "Not there after"),
            ] {
                let pos = rect.min + vec2(x, 0.);
                label(
                    pos,
                    if matches!(side, Side::Absent) {
                        missing
                    } else {
                        present
                    },
                );
                let image = Rect::from_min_size(pos + vec2(0., LINE_H + 6.), side.size(w));
                if matches!(side, Side::Failed) {
                    label(image.min, "It cannot be shown");
                }
                if matches!(side, Side::Ready(_)) {
                    let light = theme.var("--raised");
                    let clear = Color32::TRANSPARENT;
                    let tile = ui.ctx().load_texture_cached(
                        "diff transparency",
                        egui::Id::unique("diff transparency"),
                        egui::ColorImage::new([2, 2], vec![light, clear, clear, light]),
                        egui::TextureOptions::NEAREST_REPEAT,
                    );
                    let uv = Rect::from_min_size(egui::Pos2::ZERO, image.size() / 16.);
                    ui.painter().image(tile.id(), image, uv, Color32::WHITE);
                    side.paint(ui, image, 1., 1.);
                    ui.painter().rect_stroke(
                        image,
                        0.,
                        (1., theme.var("--line")),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            return;
        }
        let swipe = how == Pictures::Swipe;
        let at = self.at / 100.;
        let area = |side: &Side| Rect::from_min_size(rect.min, side.size(rect.width()));
        self.after.paint(ui, area(&self.after), 1., 1.);
        self.before.paint(
            ui,
            area(&self.before),
            if swipe { at } else { 1. },
            if swipe { 1. } else { at },
        );
        let controls = Rect::from_min_max(rect.left_bottom() - vec2(0., 46.), rect.max);
        label(
            controls.min + vec2(0., 24.),
            if swipe {
                "Before on the left of the divider, after on the right"
            } else {
                "The before fades over the after"
            },
        );
        let mut controls = ui.new_child(egui::UiBuilder::new().max_rect(controls));
        controls.spacing_mut().slider_width = rect.width().min(480.);
        controls.add(egui::Slider::new(&mut self.at, 0.0..=100.0).show_value(false));
    }
}

#[test]
fn a_non_png_picture_is_scaled_to_the_texture_limit_before_upload() {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(8, 4)
        .write_to(&mut bytes, image::ImageFormat::Bmp)
        .unwrap();
    let data = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let url = format!("data:image/bmp;base64,{data}");
    assert_eq!(decode(&url, 4).unwrap().resolution(), [4, 2]);
    assert!(decode("data:image/png;base64,AA==", 4).is_none());
}
