use crate::emoji::Emoji;
use crate::{
    client::State,
    theme::{self, Theme},
};
use base64::Engine;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle};
use std::{collections::HashMap, sync::mpsc};
use tsumugi_core::icons::{Icon, RoleIcon, agent_svg};
use tsumugi_model::{
    Agent, EnvironmentId,
    bot::{
        Bot, PICTURE_CORNER_RATIO, PICTURE_ICON_RATIO, PICTURE_TILE_ALPHA, PictureColour,
        automatic_picture,
    },
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::bot_picture::{self, Cache, Key};

#[derive(Clone)]
pub struct Portrait {
    key: Option<Key>,
    colour: PictureColour,
    icon: Option<RoleIcon>,
    symbol: String,
}
impl Portrait {
    /// The picture of the bot whose session `tab` shows.
    pub fn of_tab(
        view: &tsumugi_core::state::ViewState,
        tab: &tsumugi_core::content::Tab,
    ) -> Option<Self> {
        let env = tab.environment();
        bot_picture::of_tab(view.hosts.work(env), tab).map(|bot| Self::new(env, bot))
    }

    pub fn new(env: &EnvironmentId, bot: &Bot) -> Self {
        let auto = automatic_picture(&bot.id, bot.role.as_deref(), &bot.name);
        Self {
            key: bot.picture.as_ref().map(|hash| (env.clone(), hash.clone())),
            colour: auto.colour,
            icon: bot.role.as_deref().and_then(RoleIcon::for_role),
            symbol: auto.symbol.into(),
        }
    }
}

fn palette_colors(colour: PictureColour, dark: bool) -> (Color32, Color32) {
    let (r, g, b) = colour.rgb(dark);
    (
        Color32::from_rgb(r, g, b),
        Color32::from_rgba_unmultiplied(r, g, b, PICTURE_TILE_ALPHA),
    )
}

type Connection = tokio::sync::watch::Receiver<(u64, Option<bool>)>;
type Loaded = (
    Key,
    Result<(Option<String>, Option<ColorImage>), Connection>,
);
pub struct Pictures {
    icons: HashMap<(Icon, u32), TextureHandle>,
    role_icons: HashMap<(RoleIcon, u32), TextureHandle>,
    agents: HashMap<(Agent, u32, Color32), Option<TextureHandle>>,
    bots: HashMap<Key, TextureHandle>,
    pub emoji: Emoji,
    cache: Cache,
    failed: HashMap<Key, Connection>,
    tx: mpsc::Sender<Loaded>,
    rx: mpsc::Receiver<Loaded>,
}
impl Default for Pictures {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            icons: HashMap::new(),
            role_icons: HashMap::new(),
            agents: HashMap::new(),
            bots: HashMap::new(),
            emoji: Emoji::default(),
            cache: Cache::default(),
            failed: HashMap::new(),
            tx,
            rx,
        }
    }
}

pub(crate) fn decode(url: &str) -> Option<ColorImage> {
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
    // A repaint alone must not send another request to a failing host.
    fn retry(&mut self) {
        self.failed.retain(|key, connection| {
            if matches!(connection.has_changed(), Ok(false)) {
                return true;
            }
            self.cache.give_up(key);
            false
        });
    }

    pub fn receive(&mut self, ctx: &egui::Context, state: &State, changed: bool) {
        while let Ok((key, result)) = self.rx.try_recv() {
            let (url, image) = match result {
                Ok(picture) => picture,
                Err(connection) => {
                    self.failed.insert(key, connection);
                    continue;
                }
            };
            self.failed.remove(&key);
            self.cache.finish(&key, url.map(Into::into));
            if let Some(image) = image
                && self.cache.url(&key).is_some()
            {
                self.bots
                    .insert(key, ctx.load_texture("bot", image, Default::default()));
            }
        }
        self.retry();
        if changed {
            self.cache.prune(&state.hosts);
            self.bots.retain(|key, _| self.cache.url(key).is_some());
        }
    }

    pub fn portrait(
        &mut self,
        ui: &egui::Ui,
        state: &State,
        portrait: &Portrait,
        theme: &Theme,
        rect: Rect,
    ) {
        if let Some(key) = &portrait.key {
            if let Some(tex) = self.bots.get(key) {
                paint(ui, tex, rect, Color32::WHITE);
                return;
            }
            if let (Some(link), Some(runtime)) = (state.link_in(&key.0), &state.runtime)
                && bot_picture::supported(state.hosts.get(&key.0).map(|h| &h.link))
                && self.cache.begin(key)
            {
                let key = key.clone();
                let tx = self.tx.clone();
                let ctx = ui.ctx().clone();
                let connection = link.watch_connection();
                let answer = link.ask(Ask::ReadBotPicture {
                    hash: key.1.clone(),
                });
                runtime.spawn(async move {
                    let result = match answer.await {
                        Answer::Picture { url } => {
                            let image = url.as_deref().and_then(decode);
                            Ok((url, image))
                        }
                        _ => Err(connection),
                    };
                    let _ = tx.send((key, result));
                    ctx.request_repaint();
                });
            }
        }
        let (ink, tile) = palette_colors(portrait.colour, theme.palette.is_dark());
        ui.painter()
            .rect_filled(rect, rect.width() * PICTURE_CORNER_RATIO, tile);
        if let Some(icon) = portrait.icon {
            let icon_rect = Rect::from_center_size(rect.center(), rect.size() * PICTURE_ICON_RATIO);
            self.role_icon(ui, icon, icon_rect, ink);
            return;
        }
        let size = rect.height() * 0.75;
        if self
            .emoji
            .alone(ui.painter(), rect.center(), &portrait.symbol, size)
        {
            return;
        }
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &portrait.symbol,
            theme::bold(size.floor()),
            ink,
        );
    }

    fn role_icon(&mut self, ui: &egui::Ui, icon: RoleIcon, rect: Rect, color: Color32) {
        let px = (rect.width() * ui.ctx().pixels_per_point()).round().max(1.) as u32;
        let tex = self.role_icons.entry((icon, px)).or_insert_with(|| {
            let drawn = raster(icon.svg(), px).expect("embedded role icon");
            let pixels = drawn
                .as_chunks::<4>()
                .0
                .iter()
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

    /// The mark of an agent in its own colours; one that takes the text's is
    /// drawn in `ink`.
    pub fn agent(&mut self, ui: &egui::Ui, agent: Agent, rect: Rect, ink: Color32) {
        let px = (rect.width() * ui.ctx().pixels_per_point()).round().max(1.) as u32;
        let tex = self.agents.entry((agent, px, ink)).or_insert_with(|| {
            let [r, g, b, _] = ink.to_array();
            let svg = agent_svg(agent)?.replace("currentColor", &format!("#{r:02x}{g:02x}{b:02x}"));
            let image = ColorImage::from_rgba_premultiplied([px as usize; 2], &raster(&svg, px)?);
            Some(ui.ctx().load_texture("agent", image, Default::default()))
        });
        if let Some(tex) = tex {
            paint(ui, tex, rect, Color32::WHITE);
        }
    }

    pub fn icon(&mut self, ui: &egui::Ui, icon: Icon, rect: Rect, color: Color32) {
        let px = (rect.width() * ui.ctx().pixels_per_point()).round().max(1.) as u32;
        let tex = self.icons.entry((icon, px)).or_insert_with(|| {
            let svg = icon
                .svg()
                .replace("stroke-width=\"2\"", "stroke-width=\"1.5\"");
            let drawn = raster(&svg, px).expect("embedded icon");
            let pixels = drawn
                .as_chunks::<4>()
                .0
                .iter()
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

/// An SVG as premultiplied pixels, `px` on each side.
fn raster(svg: &str, px: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let scale = px as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(pixmap.take())
}

fn paint(ui: &egui::Ui, tex: &TextureHandle, rect: Rect, color: Color32) {
    ui.painter().image(
        tex.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        color,
    );
}

#[test]
fn a_failed_portrait_waits_for_reconnection_but_a_missing_one_stays_cached() {
    let mut pictures = Pictures::default();
    let key = (EnvironmentId::default(), "bot".to_owned());
    let (tx, connection) = tokio::sync::watch::channel((1, Some(true)));
    assert!(pictures.cache.begin(&key));
    pictures.failed.insert(key.clone(), connection);
    pictures.retry();
    assert!(!pictures.cache.begin(&key));
    tx.send_replace((2, Some(true)));
    pictures.retry();
    assert!(pictures.cache.begin(&key));
    pictures.cache.finish(&key, None);
    tx.send_replace((3, Some(true)));
    pictures.retry();
    assert!(!pictures.cache.begin(&key));
}

#[test]
fn bot_portraits_use_fixed_palette_and_shared_role_shapes() {
    let env = EnvironmentId::default();
    let bot = |id: &str, role: Option<&str>, name: &str| Bot {
        id: id.into(),
        project: "p".into(),
        name: name.into(),
        description: String::new(),
        role: role.map(str::to_owned),
        picture: None,
        profile: None,
        model: None,
        effort: None,
        connectors: Vec::new(),
        mcp_servers: Vec::new(),
        cross_project_read: false,
        home: std::path::PathBuf::new(),
    };
    for role in tsumugi_model::bot::roles() {
        let b = bot(role.id, Some(role.id), "Bot");
        let portrait = Portrait::new(&env, &b);
        let auto = automatic_picture(&b.id, b.role.as_deref(), &b.name);
        assert_eq!(portrait.colour, auto.colour);
        assert_eq!(portrait.icon, RoleIcon::for_role(role.id));
        let (light_ink, light_tile) = palette_colors(portrait.colour, false);
        let (dark_ink, dark_tile) = palette_colors(portrait.colour, true);
        let (lr, lg, lb) = auto.colour.rgb(false);
        let (dr, dg, db) = auto.colour.rgb(true);
        assert_eq!(light_ink, Color32::from_rgb(lr, lg, lb));
        assert_eq!(
            light_tile,
            Color32::from_rgba_unmultiplied(lr, lg, lb, PICTURE_TILE_ALPHA)
        );
        assert_eq!(dark_ink, Color32::from_rgb(dr, dg, db));
        assert_eq!(
            dark_tile,
            Color32::from_rgba_unmultiplied(dr, dg, db, PICTURE_TILE_ALPHA)
        );
        let icon = portrait.icon.unwrap();
        let drawn = raster(icon.svg(), 36).expect("role icon raster");
        let pixels: Vec<&[u8]> = drawn.chunks(4).collect();
        assert!(pixels.iter().any(|p| p[3] > 0), "{}", role.id);
        assert_eq!(pixels[0][3], 0, "{} corner should be clear", role.id);
    }
    let plain = Portrait::new(&env, &bot("plain", None, "👩🏽‍💻 Dev"));
    assert_eq!(plain.icon, None);
    assert_eq!(plain.symbol, "👩🏽‍💻");
}
