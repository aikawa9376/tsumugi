use crate::client::State;
use base64::Engine;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle};
use std::{collections::HashMap, sync::mpsc};
use tsumugi_core::icons::Icon;
use tsumugi_model::{
    EnvironmentId,
    bot::{Bot, automatic_picture},
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::bot_picture::{self, Cache, Key};

#[derive(Clone)]
pub struct Portrait {
    key: Option<Key>,
    symbol: String,
    colour: tsumugi_model::bot::PictureColour,
}
impl Portrait {
    pub fn new(env: &EnvironmentId, bot: &Bot) -> Self {
        let auto = automatic_picture(&bot.id, bot.role.as_deref(), &bot.name);
        Self {
            key: bot.picture.as_ref().map(|hash| (env.clone(), hash.clone())),
            symbol: auto.symbol.into(),
            colour: auto.colour,
        }
    }
}

type Loaded = (Key, Option<String>, Option<ColorImage>);
pub struct Pictures {
    icons: HashMap<(Icon, u32), TextureHandle>,
    bots: HashMap<Key, TextureHandle>,
    cache: Cache,
    tx: mpsc::Sender<Loaded>,
    rx: mpsc::Receiver<Loaded>,
}
impl Default for Pictures {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            icons: HashMap::new(),
            bots: HashMap::new(),
            cache: Cache::default(),
            tx,
            rx,
        }
    }
}

fn decode(url: &str) -> Option<ColorImage> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(url.strip_prefix("data:image/png;base64,")?)
        .ok()?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

impl Pictures {
    pub fn receive(&mut self, ctx: &egui::Context, state: &State, changed: bool) {
        while let Ok((key, url, image)) = self.rx.try_recv() {
            self.cache.finish(&key, url.map(Into::into));
            if let Some(image) = image
                && self.cache.url(&key).is_some()
            {
                self.bots
                    .insert(key, ctx.load_texture("bot", image, Default::default()));
            }
        }
        if changed {
            self.cache.prune(&state.hosts);
            self.bots.retain(|key, _| self.cache.url(key).is_some());
        }
    }

    pub fn portrait(&mut self, ui: &egui::Ui, state: &State, portrait: &Portrait, rect: Rect) {
        if let Some(key) = &portrait.key {
            if let Some(tex) = self.bots.get(key) {
                paint(ui, tex, rect, Color32::WHITE);
                return;
            }
            if let (Some(link), Some(runtime)) = (&state.link, &state.runtime)
                && key.0 == state.hosts.environment
                && bot_picture::supported(Some(&state.hosts.own().link))
                && self.cache.begin(key)
            {
                let key = key.clone();
                let tx = self.tx.clone();
                let ctx = ui.ctx().clone();
                let answer = link.ask(Ask::ReadBotPicture {
                    hash: key.1.clone(),
                });
                runtime.spawn(async move {
                    let url = match answer.await {
                        Answer::Picture { url } => url,
                        _ => None,
                    };
                    let image = url.as_deref().and_then(decode);
                    let _ = tx.send((key, url, image));
                    ctx.request_repaint();
                });
            }
        }
        let rgb = if ui.visuals().dark_mode {
            portrait.colour.dark
        } else {
            portrait.colour.light
        };
        let [_, r, g, b] = rgb.to_be_bytes();
        ui.painter()
            .rect_filled(rect, 4., Color32::from_rgb(r, g, b));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &portrait.symbol,
            egui::FontId::proportional(14.),
            Color32::WHITE,
        );
    }

    pub fn icon(&mut self, ui: &egui::Ui, icon: Icon, rect: Rect, color: Color32) {
        use resvg::{tiny_skia, usvg};
        let px = (rect.width() * ui.ctx().pixels_per_point()).round().max(1.) as u32;
        let tex = self.icons.entry((icon, px)).or_insert_with(|| {
            let svg = icon
                .svg()
                .replace("stroke-width=\"2\"", "stroke-width=\"1.5\"");
            let tree =
                usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("embedded icon");
            let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("icon dimensions");
            let scale = px as f32 / tree.size().width();
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
            let pixels = pixmap
                .data()
                .chunks_exact(4)
                .map(|p| Color32::from_white_alpha(p[3]))
                .collect();
            ui.ctx().load_texture(
                icon.name(),
                ColorImage::new([px as usize; 2], pixels),
                Default::default(),
            )
        });
        paint(ui, tex, rect, color);
    }
}

fn paint(ui: &egui::Ui, tex: &TextureHandle, rect: Rect, color: Color32) {
    ui.painter().image(
        tex.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        color,
    );
}
