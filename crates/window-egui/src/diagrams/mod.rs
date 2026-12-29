//! Offscreen rendering of Mermaid diagrams and KaTeX formulas via a single
//! hidden Chromium page, with a bounded in-memory cache and non-blocking API.
use eframe::egui::{self, TextureHandle, Vec2};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use tsumugi_term::Palette;
use tsumugi_window_shared::themes;

#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "Diagrams are drawn on Linux only.")
)]
mod engine;
pub mod math;

/// Maximum number of rendered or failed entries retained in memory.
const MAX_ENTRIES: usize = 128;
/// Maximum estimated RGBA byte footprint retained in the cache (64 MiB).
const MAX_BYTES: usize = 64 * 1024 * 1024;
/// Maximum number of distinct pending renders queued at once.
const MAX_PENDING: usize = 64;

/// What kind of graphic is requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Mermaid,
    DisplayMath,
    InlineMath,
}

/// Cache key: kind + source + theme colours + text size + display scale.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub kind: Kind,
    pub source: String,
    pub scheme: &'static str,
    pub tokens: String,
    pub font_tenths: u16,
    pub scale_hundredths: u16,
}

impl Key {
    #[cfg(test)]
    pub fn new(
        kind: Kind,
        source: impl Into<String>,
        palette: &Palette,
        font_size: f32,
        scale: f32,
    ) -> Self {
        let doc = themes::document(palette);
        Self::from_document(kind, source, doc.scheme, doc.tokens, font_size, scale)
    }

    pub(crate) fn from_document(
        kind: Kind,
        source: impl Into<String>,
        scheme: &'static str,
        tokens: String,
        font_size: f32,
        scale: f32,
    ) -> Self {
        Self {
            kind,
            source: source.into(),
            scheme,
            tokens,
            font_tenths: (font_size.clamp(8.0, 64.0) * 10.0).round() as u16,
            scale_hundredths: (scale.clamp(1.0, 4.0) * 100.0).round() as u16,
        }
    }

    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Diagrams are drawn on Linux only.")
    )]
    pub fn font_size(&self) -> f32 {
        f32::from(self.font_tenths) / 10.0
    }

    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Diagrams are drawn on Linux only.")
    )]
    pub fn scale(&self) -> f32 {
        f32::from(self.scale_hundredths) / 100.0
    }
}

/// A rendered picture ready to paint in egui.
#[derive(Clone)]
pub struct Picture {
    pub texture: TextureHandle,
    /// Natural logical size in points before fitting into a column.
    pub size: Vec2,
}

/// Current state of a requested diagram or formula.
pub enum State {
    /// Queued or rendering off the UI thread; show the source meanwhile.
    Pending,
    /// Rendered picture with transparent ground.
    Ready(Picture),
    /// Rendering failed or Chromium is unavailable; show source with this note.
    Failed(String),
}

/// Fits `size` into `max_width` without upscaling.
pub fn fit(size: Vec2, max_width: f32) -> Vec2 {
    if size.x <= 0.0 || size.y <= 0.0 {
        return Vec2::ZERO;
    }
    let max_width = max_width.max(1.0);
    if size.x <= max_width {
        size
    } else {
        size * (max_width / size.x)
    }
}

#[derive(Clone)]
enum Entry<T> {
    Ready(T),
    Failed(String),
}

struct Slot<T> {
    entry: Entry<T>,
    bytes: usize,
    stamp: u64,
}

/// Bounded LRU in-memory cache holding both rendered pictures and remembered
/// failures so neither grows unbounded nor retries a broken item every frame.
struct Cache<T> {
    entries: HashMap<Key, Slot<T>>,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    clock: u64,
}

impl<T: Clone> Cache<T> {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            clock: 0,
        }
    }

    fn get(&mut self, key: &Key) -> Option<Entry<T>> {
        self.clock = self.clock.wrapping_add(1);
        let stamp = self.clock;
        let slot = self.entries.get_mut(key)?;
        slot.stamp = stamp;
        Some(slot.entry.clone())
    }

    fn insert(&mut self, key: Key, entry: Entry<T>, bytes: usize) {
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= self.max_entries
                || self.total_bytes.saturating_add(bytes) > self.max_bytes)
        {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, slot)| slot.stamp)
                .map(|(k, _)| k.clone());
            let Some(oldest) = oldest else { break };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes);
            }
        }
        self.clock = self.clock.wrapping_add(1);
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.entries.insert(
            key,
            Slot {
                entry,
                bytes,
                stamp: self.clock,
            },
        );
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

struct Service {
    cache: Cache<Picture>,
    pending: HashSet<Key>,
    unavailable: Option<String>,
    worker: Option<(mpsc::Sender<engine::Job>, mpsc::Receiver<engine::Done>)>,
    next_id: u64,
    revision: u64,
    /// Last palette converted to document tokens so repeated lookups do not
    /// rebuild CSS strings every frame.
    theme_cache: Option<(Palette, &'static str, String)>,
}

impl Default for Service {
    fn default() -> Self {
        Self {
            cache: Cache::new(MAX_ENTRIES, MAX_BYTES),
            pending: HashSet::new(),
            unavailable: None,
            worker: None,
            next_id: 1,
            revision: 0,
            theme_cache: None,
        }
    }
}

impl Service {
    fn key(
        &mut self,
        kind: Kind,
        source: &str,
        palette: &Palette,
        font_size: f32,
        scale: f32,
    ) -> Key {
        let same = self
            .theme_cache
            .as_ref()
            .is_some_and(|(kept, _, _)| kept == palette);
        if !same {
            let doc = themes::document(palette);
            self.theme_cache = Some((palette.clone(), doc.scheme, doc.tokens));
        }
        let (_, scheme, tokens) = self.theme_cache.as_ref().expect("theme cached");
        Key::from_document(kind, source, scheme, tokens.clone(), font_size, scale)
    }

    fn drain(&mut self, ctx: &egui::Context) {
        let mut disconnected = false;
        let mut changed = false;
        if let Some((_, done_rx)) = &self.worker {
            loop {
                match done_rx.try_recv() {
                    Ok(engine::Done::Rendered { key, image, size }) => {
                        self.pending.remove(&key);
                        let bytes = image.pixels().len().saturating_mul(4);
                        let texture = ctx.load_texture(
                            format!("diagram-{}", self.next_id),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        self.cache
                            .insert(key, Entry::Ready(Picture { texture, size }), bytes);
                        changed = true;
                    }
                    Ok(engine::Done::Failed { key, reason }) => {
                        // It is told on one line.
                        let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
                        self.pending.remove(&key);
                        let bytes = reason.len().max(64);
                        self.cache.insert(key, Entry::Failed(reason), bytes);
                        changed = true;
                    }
                    Ok(engine::Done::Unavailable(reason)) => {
                        self.pending.clear();
                        self.unavailable = Some(reason);
                        disconnected = true;
                        changed = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.worker = None;
            for key in self.pending.drain() {
                let reason = self
                    .unavailable
                    .clone()
                    .unwrap_or_else(|| "Diagram renderer stopped".into());
                let bytes = reason.len().max(64);
                self.cache.insert(key, Entry::Failed(reason), bytes);
                changed = true;
            }
        }
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn get(
        &mut self,
        ctx: &egui::Context,
        kind: Kind,
        source: &str,
        palette: &Palette,
        font_size: f32,
        scale: f32,
    ) -> State {
        self.drain(ctx);
        if let Some(reason) = &self.unavailable {
            return State::Failed(reason.clone());
        }
        let key = self.key(kind, source, palette, font_size, scale);
        if let Some(entry) = self.cache.get(&key) {
            return match entry {
                Entry::Ready(picture) => State::Ready(picture),
                Entry::Failed(reason) => State::Failed(reason),
            };
        }
        if self.pending.contains(&key) {
            return State::Pending;
        }
        if self.pending.len() >= MAX_PENDING {
            return State::Pending;
        }
        let (job_tx, _) = self
            .worker
            .get_or_insert_with(|| engine::spawn(ctx.clone()));
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        if job_tx
            .send(engine::Job {
                id,
                key: key.clone(),
            })
            .is_ok()
        {
            self.pending.insert(key);
            State::Pending
        } else {
            let reason = "Diagram renderer unavailable".to_owned();
            self.unavailable = Some(reason.clone());
            self.worker = None;
            State::Failed(reason)
        }
    }
}

thread_local! {
    static SERVICE: RefCell<Service> = RefCell::default();
}

/// Drains finished renders into the texture cache and returns a monotonic
/// revision that advances whenever a diagram or formula finishes or fails.
pub fn poll(ctx: &egui::Context) -> u64 {
    SERVICE.with_borrow_mut(|service| {
        service.drain(ctx);
        service.revision
    })
}

/// Non-blocking lookup of a rendered Mermaid diagram or KaTeX formula.
/// Never waits for Chromium; returns `State::Pending` while queued/rendering.
pub fn get(
    ctx: &egui::Context,
    kind: Kind,
    source: &str,
    palette: &Palette,
    font_size: f32,
    scale: f32,
) -> State {
    SERVICE.with_borrow_mut(|service| service.get(ctx, kind, source, palette, font_size, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(kind: Kind, source: &str, scale: f32) -> Key {
        Key::new(kind, source, &Palette::default(), 16.0, scale)
    }

    #[test]
    fn key_distinguishes_kind_source_theme_and_scale() {
        let a = key(Kind::DisplayMath, "x^2", 1.0);
        let b = key(Kind::InlineMath, "x^2", 1.0);
        let c = key(Kind::DisplayMath, "x^3", 1.0);
        let d = key(Kind::DisplayMath, "x^2", 2.0);
        let other = Palette {
            background: tsumugi_term::Rgb::new(250, 250, 250),
            ..Default::default()
        };
        let e = Key::new(Kind::DisplayMath, "x^2", &other, 16.0, 1.0);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
        assert_ne!(a, e);
    }

    #[test]
    fn cache_evicts_least_recently_used_by_count_and_bytes() {
        let mut cache: Cache<u32> = Cache::new(2, 100);
        let k1 = key(Kind::Mermaid, "a", 1.0);
        let k2 = key(Kind::Mermaid, "b", 1.0);
        let k3 = key(Kind::Mermaid, "c", 1.0);
        cache.insert(k1.clone(), Entry::Ready(1), 40);
        cache.insert(k2.clone(), Entry::Ready(2), 40);
        // Touch k1 so k2 becomes oldest.
        assert!(matches!(cache.get(&k1), Some(Entry::Ready(1))));
        cache.insert(k3.clone(), Entry::Ready(3), 40);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&k2).is_none());
        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k3).is_some());

        // Byte budget eviction.
        let k4 = key(Kind::Mermaid, "d", 1.0);
        cache.insert(k4.clone(), Entry::Ready(4), 90);
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&k4).is_some());
    }

    #[test]
    fn failures_are_remembered_in_the_cache() {
        let mut cache: Cache<u32> = Cache::new(8, 4096);
        let k = key(Kind::Mermaid, "broken", 1.0);
        cache.insert(k.clone(), Entry::Failed("parse error".into()), 64);
        assert!(matches!(
            cache.get(&k),
            Some(Entry::Failed(msg)) if msg == "parse error"
        ));
    }

    #[test]
    fn fit_keeps_natural_size_and_scales_down_wide_pictures() {
        assert_eq!(fit(Vec2::new(200.0, 100.0), 500.0), Vec2::new(200.0, 100.0));
        assert_eq!(fit(Vec2::new(800.0, 400.0), 400.0), Vec2::new(400.0, 200.0));
        assert_eq!(fit(Vec2::new(0.0, 100.0), 400.0), Vec2::ZERO);
    }

    #[test]
    fn hidden_page_has_no_network_csp_and_small_url() {
        assert!(engine::PAGE_HTML.contains("default-src 'none'"));
        assert!(engine::PAGE_HTML.contains("connect-src 'none'"));
        assert!(engine::PAGE_HTML.contains("font-src data:"));
        let url = engine::page_url();
        assert!(url.starts_with("data:text/html;base64,"));
        assert!(url.len() < 4096);
    }

    #[test]
    fn source_is_passed_as_base64_data_never_spliced() {
        let hostile = "</script><img src=x onerror=alert(1)>\"'\\\u{2028}";
        let job = engine::Job {
            id: 7,
            key: key(Kind::Mermaid, hostile, 1.0),
        };
        let script = engine::render_script(&job);
        assert!(!script.contains("</script>"));
        assert!(!script.contains("onerror"));
        assert!(!script.contains('\u{2028}'));
        assert!(script.starts_with("window.__tsumugiRender(\""));
        assert!(script.ends_with("\");"));
    }
}
