use crate::client::State;
use eframe::egui::{
    Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, Vec2, pos2, text::LayoutJob, vec2,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};
use tsumugi_protocol::{Answer, Ask, MessagePictures};
pub type Key = (PathBuf, Option<u64>);

pub fn keys(pictures: &[MessagePictures], i: usize) -> Vec<Key> {
    pictures
        .iter()
        .filter(|p| p.message == i)
        .flat_map(MessagePictures::keys)
        .map(|(p, s)| (p.clone(), s))
        .collect()
}

#[derive(Default)]
pub enum Thumb {
    #[default]
    Empty,
    Waiting(mpsc::Receiver<Option<ColorImage>>),
    Loaded(TextureHandle),
    Failed,
}
impl Thumb {
    /// The picture at `path` once the work host has given it, asked for once.
    fn loaded(
        &mut self,
        state: &State,
        environment: &tsumugi_model::EnvironmentId,
        painter: &Painter,
        path: &Path,
    ) -> Option<&TextureHandle> {
        match self {
            Self::Empty => {
                let answer = state.link_in(environment)?.ask(Ask::Picture {
                    path: path.to_owned(),
                    whole: false,
                });
                let (tx, rx) = mpsc::channel();
                let ctx = painter.ctx().clone();
                state.runtime.as_ref()?.spawn(async move {
                    let image = match answer.await {
                        Answer::Picture { url: Some(url) } => crate::pictures::decode(&url),
                        _ => None,
                    };
                    let _ = tx.send(image);
                    ctx.request_repaint();
                });
                *self = Self::Waiting(rx);
            }
            Self::Waiting(rx) => match rx.try_recv() {
                Ok(Some(image)) => {
                    *self = Self::Loaded(painter.ctx().load_texture(
                        "conversation picture",
                        image,
                        Default::default(),
                    ))
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => *self = Self::Failed,
            },
            _ => {}
        }
        match self {
            Self::Loaded(texture) => Some(texture),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        state: &State,
        environment: &tsumugi_model::EnvironmentId,
        painter: &Painter,
        key: &Key,
        at: Pos2,
        width: f32,
        border: Color32,
    ) {
        if let Some(texture) = self.loaded(state, environment, painter, &key.0) {
            let size = scaled(texture, vec2(width, 80.));
            let rect = Rect::from_min_size(at, size);
            painter.rect_stroke(
                rect.expand(1.),
                8,
                (1., border),
                eframe::egui::StrokeKind::Outside,
            );
            image(painter, texture, rect);
        }
    }

    /// Whole in the middle of `rect`, or why it is not there.
    pub fn fit(
        &mut self,
        state: &State,
        environment: &tsumugi_model::EnvironmentId,
        painter: &Painter,
        path: &Path,
        rect: Rect,
        ink: Color32,
    ) {
        if let Some(texture) = self.loaded(state, environment, painter, path) {
            let size = scaled(texture, rect.size());
            image(
                painter,
                texture,
                Rect::from_center_size(rect.center(), size),
            );
        } else if matches!(self, Self::Failed) {
            let font = eframe::egui::FontId::proportional(11.);
            let job = LayoutJob::simple("Image unavailable".into(), font, ink, rect.width());
            let text = painter.layout_job(job);
            painter.galley(rect.center() - text.size() / 2., text, ink);
        }
    }
}

/// The size of `texture` within `room`, never larger than it is.
fn scaled(texture: &TextureHandle, room: Vec2) -> Vec2 {
    let [w, h] = texture.resolution();
    let size = vec2(w as f32, h as f32);
    size * (room.x / size.x).min(room.y / size.y).min(1.)
}

fn image(painter: &Painter, texture: &TextureHandle, rect: Rect) {
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    painter.image(texture.id(), rect, whole, Color32::WHITE);
}
