use crate::client::State;
use eframe::egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, pos2, vec2};
use std::{path::PathBuf, sync::mpsc};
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
    pub fn draw(
        &mut self,
        state: &State,
        painter: &Painter,
        key: &Key,
        at: Pos2,
        width: f32,
        border: Color32,
    ) {
        match self {
            Self::Empty => {
                let (Some(link), Some(runtime)) = (&state.link, &state.runtime) else {
                    return;
                };
                let answer = link.ask(Ask::Picture {
                    path: key.0.clone(),
                    whole: false,
                });
                let (tx, rx) = mpsc::channel();
                let ctx = painter.ctx().clone();
                *self = Self::Waiting(rx);
                runtime.spawn(async move {
                    let image = match answer.await {
                        Answer::Picture { url: Some(url) } => crate::pictures::decode(&url),
                        _ => None,
                    };
                    let _ = tx.send(image);
                    ctx.request_repaint();
                });
                return;
            }
            Self::Waiting(rx) => match rx.try_recv() {
                Ok(Some(image)) => {
                    *self = Self::Loaded(painter.ctx().load_texture(
                        "conversation picture",
                        image,
                        Default::default(),
                    ))
                }
                Err(mpsc::TryRecvError::Empty) => return,
                _ => *self = Self::Failed,
            },
            _ => {}
        }
        if let Self::Loaded(tex) = self {
            let [w, h] = tex.resolution();
            let size = vec2(w as f32, h as f32);
            let scale = (width / size.x).min(80. / size.y).min(1.);
            painter.rect_stroke(
                Rect::from_min_size(at, size * scale).expand(1.),
                8,
                (1., border),
                eframe::egui::StrokeKind::Outside,
            );
            painter.image(
                tex.id(),
                Rect::from_min_size(at, size * scale),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }
}
