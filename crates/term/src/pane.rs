//! A window onto one session in the daemon: the screen and images it sends,
//! mirrored as they change, and the input sent to it.

mod search;
mod signals;
pub use search::{Found, HitSpan, SearchQuery};
pub use signals::PaneSignals;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::input::Event as _;
use felis_client_core::renderer_effect::{RendererEffect, renderer_effect};
use felis_client_core::{
    AttachIntent, Connection, ImageId, ImageLayout, ImageShadow, OutgoingFrame, ShadowScreen,
};
use felis_grid::image_layout::ImageDraw;
use felis_protocol::MessageKind;
use felis_protocol::messages::{
    ConnToClientMsg, GridDims, GridMsg, ImageMsg, ImageTarget, InputMods, InputMsg, MouseAction,
    MouseButton, MouseEvent, MouseProtocol, PushMsg, RequestedDims, SearchToClientMsg,
    SearchToDaemonMsg, SessionInfo, SessionToDaemonMsg, Subject, ThemeChannel, ViewportAnchor,
};
use felis_transport::local::{ReadHalf, WriteHalf};
use felis_transport::{ClientDriver, Delivery, Incoming, Payload};
use tokio::sync::mpsc;

use crate::daemon::{Daemon, Error, Result, Spawn, spawn_args};
use crate::held::{RELEASE, held_by};
use crate::screen::{Overrides, screen_of};
use crate::{Key, Palette, Presence, Rgb, Screen};

/// The parts of a screen needed when a native terminal draws the cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenSummary {
    pub cols: usize,
    pub rows: usize,
    pub background: Rgb,
    pub caret: Option<(usize, usize)>,
}

/// How large a pane is, in cells and in the pixels of a cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// A cell's pixels as drawn.
    pub cell_width: f64,
    pub cell_height: f64,
}

impl Size {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols,
            rows,
            cell_width: 8.0,
            cell_height: 17.0,
        }
    }

    /// A cell's pixels as the daemon knows them, whole: it divides the
    /// grid's pixels by its cells and drops the rest, so a fraction told to
    /// it is lost there, and an image would take rows by one size and be
    /// drawn by another.
    pub(crate) fn cell_px(self) -> (u32, u32) {
        let whole = |v: f64| (v.round() as u32).max(1);
        (whole(self.cell_width), whole(self.cell_height))
    }

    /// The size as the daemon takes it.
    pub(crate) fn dims(self) -> RequestedDims {
        let (cols, rows) = (u32::from(self.cols.max(1)), u32::from(self.rows.max(1)));
        let (w, h) = self.cell_px();
        RequestedDims {
            rows,
            cols,
            pixel_w: cols * w,
            pixel_h: rows * h,
        }
    }
}

/// A part of an image drawn over the screen: `src` of its own pixels,
/// `size` in all, drawn at `dst`, counted in cells from the top left;
/// both are `[x, y, width, height]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub url: Arc<str>,
    /// What the image shows, as [`Drawn::shows`] tells it.
    pub shows: u64,
    pub size: [u32; 2],
    pub src: [f32; 4],
    pub dst: [f32; 4],
}

/// An image a program sent, as it first came in whole: straight RGBA8
/// pixels, `width` by `height`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Drawn {
    /// What the image shows, hashed: the same for the same pixels, so one
    /// drawn over the screen is told for the one handed over.
    pub fn shows(&self) -> u64 {
        shows(self.width, self.height, &self.rgba)
    }
}

fn shows(width: u32, height: u32, rgba: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (width, height, rgba).hash(&mut h);
    h.finish()
}

/// One display owns this snapshot. A recycled atlas can ask for any live
/// image after the pane lock has been released.
#[derive(Default)]
pub struct ImageFrame {
    pub layout: ImageLayout,
    pub dirty: Vec<ImageId>,
    pub changed: bool,
    pixels: HashMap<ImageId, (u64, Drawn)>,
}

impl ImageFrame {
    pub fn pixels(&self, id: ImageId) -> Option<&Drawn> {
        self.pixels.get(&id).map(|(_, drawn)| drawn)
    }

    /// Join placeholder tiles for the reader and for finding the text
    /// above a clicked preview. Keep different layers separate.
    pub fn placements(&self) -> Vec<ImageDraw> {
        [
            self.layout.under_bg(),
            self.layout.under_text(),
            self.layout.above_text(),
        ]
        .into_iter()
        .flat_map(|layer| merged(layer.to_vec()))
        .collect()
    }

    pub fn generation(&self, id: ImageId) -> Option<u64> {
        self.pixels.get(&id).map(|(generation, _)| *generation)
    }

    fn refresh(&mut self, s: &State, cell: (f32, f32)) {
        let visible = |layout: &ImageLayout| {
            !layout.under_bg().is_empty()
                || !layout.under_text().is_empty()
                || !layout.above_text().is_empty()
        };
        self.changed = visible(&self.layout);
        s.images.layout_into(
            &mut self.layout,
            s.shadow.screen(),
            cell,
            s.shadow.viewport(),
        );
        self.dirty.clear();
        if !visible(&self.layout) {
            self.pixels.clear();
            return;
        }
        self.changed = true;
        // A new display and a placement returning from offscreen both
        // need pixels even if the shadow's dirty list was already drained.
        let live = self.layout.live_images();
        let mut drawable = 0;
        for &id in live {
            let Some(image) = s.images.image(id).filter(|i| i.is_drawable()) else {
                self.pixels.remove(&id);
                continue;
            };
            drawable += 1;
            if self.generation(id) == Some(image.generation()) {
                continue;
            }
            let mut rgba = self
                .pixels
                .remove(&id)
                .filter(|(_, old)| old.width == image.width && old.height == image.height)
                .map(|(_, old)| old.rgba)
                .unwrap_or_default();
            image.write_rgba8(&mut rgba);
            let drawn = Drawn {
                width: image.width,
                height: image.height,
                rgba,
            };
            self.pixels.insert(id, (image.generation(), drawn));
            self.dirty.push(id);
        }
        if self.pixels.len() != drawable {
            let held: HashSet<_> = live.iter().copied().collect();
            self.pixels.retain(|id, _| held.contains(id));
        }
    }
}

/// The most images waiting to be taken; past it the oldest give way, so a
/// pane nobody takes from holds no more.
const WAITING: usize = 8;

type Waker = Arc<dyn Fn() + Send + Sync>;

/// A single consumer takes the shadow's accumulated damage. Keep GPU waits
/// outside the pane lock, which also protects keyboard and mouse modes.
pub struct GridFrame {
    pub screen: felis_grid::ScreenBuffer,
    pub palette: Palette,
    pub indexed: HashMap<u8, Rgb>,
    pub reverse: bool,
    pub viewport: u32,
    pub viewport_max: u32,
    /// Whether the program has the alternate screen, which scrolls nothing off.
    pub alternate: bool,
    /// What an input method composes at the cursor, not sent yet.
    pub composed: String,
}

struct State {
    search: search::Search,
    signals: PaneSignals,
    title_only: bool,
    title: String,
    title_wake: Option<signals::Wake>,
    signal_wake: Option<signals::Wake>,
    composed: String,
    grid_wake: std::sync::Weak<tokio::sync::Notify>,
    shadow: ShadowScreen,
    mouse_protocol: MouseProtocol,
    focused: bool,
    jumped: bool,
    images: ImageShadow,
    placements_changed: bool,
    layout: ImageLayout,
    overrides: Overrides,
    palette: Palette,
    /// Images begun anew, not yet in whole.
    fresh: HashSet<ImageId>,
    /// What each image held showed as it was last handed over.
    handed: HashMap<ImageId, u64>,
    /// Images in whole since they were last taken, oldest first.
    drawn: VecDeque<Drawn>,
    /// Each image as a `data:` URL and what it shows, made once for each
    /// generation of it.
    urls: HashMap<ImageId, (u64, Arc<str>, u64)>,
    exited: bool,
    /// A cell's pixels as the daemon was last told them.
    cell: (f32, f32),
    /// The size the daemon was last asked for. A pane is made on a new
    /// connection, so it starts with none and its first size always goes.
    asked: Option<RequestedDims>,
    closed: bool,
}

/// Whether `dims` differs from what was last asked, remembering it if so.
fn changed(asked: &mut Option<RequestedDims>, dims: RequestedDims) -> bool {
    if *asked == Some(dims) {
        return false;
    }
    *asked = Some(dims);
    true
}

/// Forget what was asked when the daemon announces another size, which
/// another client's resize can cause, so the next ask is sent and takes the
/// size back. The daemon's answer to our own ask is the size asked.
fn overruled(asked: &mut Option<RequestedDims>, announced: GridDims) {
    if let Some(a) = asked
        && (a.rows, a.cols) != (u32::from(announced.rows), u32::from(announced.cols))
    {
        *asked = None;
    }
}

/// A window onto one session.
enum WriteRequest {
    Frames {
        frames: Vec<OutgoingFrame>,
        input: Option<u64>,
    },
    Fence(tokio::sync::oneshot::Sender<std::result::Result<(), String>>),
    /// The search of that number, or the end of any.
    Search(u64, Option<SearchToDaemonMsg>),
}

struct QueuedWrite {
    request: WriteRequest,
    _slot: Option<tokio::sync::OwnedSemaphorePermit>,
}

pub struct Pane {
    id: u128,
    last_input_ms: AtomicU64,
    input: crate::InputPermission,
    state: Arc<Mutex<State>>,
    out: mpsc::UnboundedSender<QueuedWrite>,
    slots: Option<Arc<tokio::sync::Semaphore>>,
    waker: Waker,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.send_session(&SessionToDaemonMsg::Detach);
        self.reader.abort();
    }
}

pub(crate) fn theme(palette: &Palette) -> SessionToDaemonMsg {
    let rgb = |c: Rgb| (c.r, c.g, c.b);
    SessionToDaemonMsg::ConfigureTheme {
        fg: Some(rgb(palette.foreground)),
        bg: Some(rgb(palette.background)),
        cursor: Some(rgb(palette.cursor)),
        palette: (0..16u8)
            .map(|i| (i, rgb(palette.indexed(i))))
            .collect::<BTreeMap<_, _>>(),
    }
}

pub(crate) fn dark(palette: &Palette) -> bool {
    let lum = |c: Rgb| 0.2126 * f64::from(c.r) + 0.7152 * f64::from(c.g) + 0.0722 * f64::from(c.b);
    lum(palette.background) < lum(palette.foreground)
}

/// How long [`Pane::repainted`] waits.
const REPAINT_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

impl Pane {
    /// Attach to session `id` at `size`, drawn in `palette`. `waker` runs
    /// on another task whenever the screen changes or the session ends.
    pub async fn attach(
        daemon: &Daemon,
        id: u128,
        size: Size,
        palette: &Palette,
        waker: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let mut conn = daemon.window().await?;
        let info = conn.attach(id, AttachIntent::Deliberate).await?;
        Ok(Self::over(
            conn,
            &info,
            size,
            palette,
            waker,
            daemon.input.clone().unwrap_or_default(),
            daemon.forwarded,
        ))
    }

    /// Start a session as `spawn` says, at `size` rather than the size it
    /// names, and attach to it, drawn in `palette`. `waker_for` makes the
    /// waker [`Pane::attach`] takes, given the session's id. The program
    /// runs only once the session has the palette, so the first colour it
    /// asks for is the palette's.
    pub async fn start<W>(
        daemon: &Daemon,
        spawn: Spawn,
        size: Size,
        palette: &Palette,
        waker_for: impl FnOnce(u128) -> W,
    ) -> Result<Self>
    where
        W: Fn() + Send + Sync + 'static,
    {
        Self::start_prepared(daemon, spawn, size, palette, waker_for, |_| async {
            Ok(())
        })
        .await
    }

    /// Record ownership while the child is gated, before it can edit or report.
    /// A refused preparation destroys this newly created session.
    pub async fn start_prepared<W, F>(
        daemon: &Daemon,
        spawn: Spawn,
        size: Size,
        palette: &Palette,
        waker_for: impl FnOnce(u128) -> W,
        prepare: impl FnOnce(u128) -> F,
    ) -> Result<Self>
    where
        W: Fn() + Send + Sync + 'static,
        F: std::future::Future<Output = Result<()>>,
    {
        let (pane, ()) = Self::started(
            daemon,
            spawn,
            size,
            palette,
            waker_for,
            prepare,
            |_| async { Ok(()) },
        )
        .await?;
        Ok(pane)
    }

    /// Start a session as [`Pane::start_prepared`] does for no window to
    /// show, returning the [`Presence`] that tells it `palette` for as long
    /// as it is kept, there before the program runs.
    pub async fn start_unshown<F>(
        daemon: &Daemon,
        spawn: Spawn,
        size: Size,
        palette: &Palette,
        prepare: impl FnOnce(u128) -> F,
    ) -> Result<Presence>
    where
        F: std::future::Future<Output = Result<()>>,
    {
        let (_pane, presence) = Self::started(
            daemon,
            spawn,
            size,
            palette,
            |_| || {},
            prepare,
            |id| daemon.present(id, palette),
        )
        .await?;
        Ok(presence)
    }

    /// [`Pane::start_prepared`], with `before_release` done once the pane has
    /// told the session `palette` and before its program runs.
    async fn started<W, F, T, G>(
        daemon: &Daemon,
        spawn: Spawn,
        size: Size,
        palette: &Palette,
        waker_for: impl FnOnce(u128) -> W,
        prepare: impl FnOnce(u128) -> F,
        before_release: impl FnOnce(u128) -> G,
    ) -> Result<(Self, T)>
    where
        W: Fn() + Send + Sync + 'static,
        F: std::future::Future<Output = Result<()>>,
        G: std::future::Future<Output = Result<T>>,
    {
        let mut args = spawn_args(held_by(daemon, spawn)?);
        args.dims = Some(size.dims());
        let mut conn = daemon.window().await?;
        let info = conn.create_with(args).await?;
        if let Err(error) = prepare(info.id).await {
            return match daemon.end(info.id).await {
                Ok(()) => Err(Error::PreparationAborted {
                    session: info.id,
                    reason: error.to_string(),
                }),
                Err(stopping) => Err(Error::Protocol(format!(
                    "{error}; cannot confirm stopping the startup gate: {stopping}"
                ))),
            };
        }
        let waker = waker_for(info.id);
        let pane = Self::over(
            conn,
            &info,
            size,
            palette,
            waker,
            daemon.input.clone().unwrap_or_default(),
            daemon.forwarded,
        );
        let before = match before_release(info.id).await {
            Ok(before) => before,
            Err(error) => {
                let _ = daemon.end(info.id).await;
                return Err(error);
            }
        };
        if daemon.startup_lease.is_some() {
            pane.input_fence().await?;
            daemon.release(info.id).await?;
        } else {
            pane.send(InputMsg::KeyBytes(RELEASE.to_vec()));
            pane.input_fence().await?;
        }
        Ok((pane, before))
    }

    /// The pane over `conn`, attached to the session `info` lists.
    fn over(
        conn: Connection<ReadHalf, WriteHalf>,
        info: &SessionInfo,
        size: Size,
        palette: &Palette,
        waker: impl Fn() + Send + Sync + 'static,
        input: crate::InputPermission,
        forwarded: bool,
    ) -> Self {
        let id = info.id;
        let (w, h) = size.cell_px();
        let state = Arc::new(Mutex::new(State::new(
            info.dims,
            palette.clone(),
            info.exited,
            (w as f32, h as f32),
        )));
        let (out, queue) = mpsc::unbounded_channel::<QueuedWrite>();
        let waker: Waker = Arc::new(waker);
        let reader = tokio::spawn(serve(
            id,
            conn,
            queue,
            state.clone(),
            waker.clone(),
            input.clone(),
        ));
        let pane = Self {
            id,
            last_input_ms: AtomicU64::new(0),
            input,
            state,
            out,
            slots: forwarded.then(|| Arc::new(tokio::sync::Semaphore::new(32))),
            waker,
            reader,
        };
        pane.send_session(&theme(palette));
        pane.send(InputMsg::ColorScheme {
            dark: dark(palette),
        });
        pane.resize(size);
        pane
    }

    /// The latest key, text, paste or mouse input sent to the program since
    /// this pane attached, in milliseconds since the Unix epoch.
    pub fn last_input_ms(&self) -> Option<u64> {
        match self.last_input_ms.load(Ordering::Relaxed) {
            0 => None,
            at => Some(at),
        }
    }

    fn record_input(&self) {
        if let Ok(elapsed) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            self.last_input_ms
                .fetch_max(elapsed.as_millis() as u64, Ordering::Relaxed);
        }
    }

    pub fn id(&self) -> u128 {
        self.id
    }

    /// Returns once the daemon has taken everything sent through this pane
    /// so far, the colours it told among them.
    pub async fn fenced(&self) -> Result<()> {
        self.input_fence().await
    }

    async fn input_fence(&self) -> Result<()> {
        let (reply, accepted) = tokio::sync::oneshot::channel();
        if !self.queue(WriteRequest::Fence(reply)) {
            return Err(Error::Protocol(
                "the terminal writer stopped or is overloaded".into(),
            ));
        }
        accepted
            .await
            .map_err(|_| Error::Protocol("the terminal stopped before accepting input".into()))?
            .map_err(Error::Protocol)
    }

    fn send(&self, msg: InputMsg) -> bool {
        self.send_many(std::iter::once(msg))
    }

    fn send_many(&self, messages: impl IntoIterator<Item = InputMsg>) -> bool {
        let mut input = None;
        let mut frames = Vec::new();
        for msg in messages {
            if matches!(
                msg,
                InputMsg::KeyBytes(_)
                    | InputMsg::Paste(_)
                    | InputMsg::Mouse(_)
                    | InputMsg::Key(_)
                    | InputMsg::FocusChange { .. }
            ) {
                let Some(ticket) = self.input.ticket() else {
                    return false;
                };
                input = Some(ticket);
            }
            if let Ok(frame) = OutgoingFrame::input(&msg) {
                frames.push(frame);
            } else {
                return false;
            }
        }
        self.queue(WriteRequest::Frames { frames, input })
    }

    fn send_session(&self, msg: &SessionToDaemonMsg) {
        if let Ok(frame) = OutgoingFrame::ordered(msg) {
            self.queue(WriteRequest::Frames {
                frames: vec![frame],
                input: None,
            });
        }
    }

    fn queue(&self, request: WriteRequest) -> bool {
        let slot = match &self.slots {
            Some(slots) => match slots.clone().try_acquire_owned() {
                Ok(slot) => Some(slot),
                // Input left out is reported to whoever typed it, but a
                // left-out size or colour would leave the screen wrong.
                Err(_) if matches!(request, WriteRequest::Frames { input: None, .. }) => {
                    self.reader.abort();
                    self.state.lock().unwrap().closed = true;
                    (self.waker)();
                    return false;
                }
                Err(_) => return false,
            },
            None => None,
        };
        self.out
            .send(QueuedWrite {
                request,
                _slot: slot,
            })
            .is_ok()
    }

    /// The current grid size in columns and rows.
    pub fn dims(&self) -> (u16, u16) {
        let s = self.state.lock().unwrap();
        let grid = s.shadow.screen();
        (grid.cols(), grid.rows())
    }

    /// The native display has a separate wakeup so it need not wait for
    /// bookkeeping or page redraws. A hidden display releases its interest.
    pub fn watch_grid(&self, wake: Option<&Arc<tokio::sync::Notify>>) {
        self.state.lock().unwrap().grid_wake = wake.map(Arc::downgrade).unwrap_or_default();
    }

    pub fn grid_watched(&self) -> bool {
        self.state.lock().unwrap().grid_wake.strong_count() != 0
    }

    /// Tells the native display of the text being composed, or of none.
    pub fn compose(&self, text: String) {
        let mut s = self.state.lock().unwrap();
        if s.composed != text {
            s.composed = text;
            if let Some(wake) = s.grid_wake.upgrade() {
                wake.notify_one();
            }
        }
    }

    pub fn has_images(&self) -> bool {
        !self.state.lock().unwrap().images.is_empty()
    }

    /// Pass no previous frame on a change of pane, size, font or focus.
    pub fn take_grid(&self, previous: Option<&GridFrame>) -> Option<GridFrame> {
        let mut s = self.state.lock().unwrap();
        if s.shadow.is_rehydrating() {
            return None;
        }
        Self::grid_frame(&mut s, previous)
    }

    /// Read both layers at the same viewport. Image-only changes leave
    /// the previous grid and its cursor blink time intact.
    pub fn take_grid_with_images(
        &self,
        previous: Option<&GridFrame>,
        cell: (f32, f32),
        images: &mut ImageFrame,
    ) -> Option<GridFrame> {
        images.changed = false;
        images.dirty.clear();
        let mut s = self.state.lock().unwrap();
        if s.shadow.is_rehydrating() {
            return None;
        }
        let grid = Self::grid_frame(&mut s, previous);
        let pixels_changed = !s.images.is_empty() && !s.images.take_dirty_images().is_empty();
        if std::mem::take(&mut s.placements_changed)
            || pixels_changed
            || (grid.is_some() && !s.images.is_empty())
        {
            images.refresh(&s, cell);
        }
        grid
    }

    /// The reader paints a different grid and must leave live damage intact.
    pub fn reader_images(&self, cell: (f32, f32), images: &mut ImageFrame) {
        let s = self.state.lock().unwrap();
        if !s.shadow.is_rehydrating() && (!s.images.is_empty() || !images.pixels.is_empty()) {
            images.refresh(&s, cell);
        }
    }

    fn grid_frame(s: &mut State, previous: Option<&GridFrame>) -> Option<GridFrame> {
        let grid = s.shadow.screen();
        let mut palette = s.palette.clone();
        palette.foreground = s.overrides.foreground.unwrap_or(palette.foreground);
        palette.background = s.overrides.background.unwrap_or(palette.background);
        palette.cursor = s.overrides.cursor.unwrap_or(palette.cursor);
        if let Some(old) = previous
            && grid.damage().dirty_rows().next().is_none()
            && grid.cursor() == old.screen.cursor()
            && grid.cursor_style() == old.screen.cursor_style()
            && s.shadow.viewport() == old.viewport
            && s.shadow.viewport_max() == old.viewport_max
            && s.shadow.alt_screen() == old.alternate
            && palette == old.palette
            && s.overrides.indexed == old.indexed
            && s.overrides.reverse == old.reverse
            && s.composed == old.composed
        {
            return None;
        }
        // The client shadow holds only the visible grid. Preserve its tables
        // and row damage together until submission, even through a resize.
        let frame = GridFrame {
            screen: grid.clone(),
            palette,
            indexed: s.overrides.indexed.clone(),
            reverse: s.overrides.reverse,
            viewport: s.shadow.viewport(),
            viewport_max: s.shadow.viewport_max(),
            alternate: s.shadow.alt_screen(),
            composed: s.composed.clone(),
        };
        s.shadow.clear_damage();
        Some(frame)
    }

    pub fn summary(&self) -> ScreenSummary {
        let s = self.state.lock().unwrap();
        let grid = s.shadow.screen();
        ScreenSummary {
            cols: grid.cols().into(),
            rows: grid.rows().into(),
            background: s.overrides.background.unwrap_or(s.palette.background),
            caret: (s.shadow.viewport() == 0).then(|| {
                let cursor = grid.cursor();
                (cursor.row.into(), cursor.col.into())
            }),
        }
    }

    /// Waits until the screen shows something other than `before`, for as
    /// long as a program is given to repaint after a key.
    pub async fn repainted(&self, before: &Screen) {
        let until = tokio::time::Instant::now() + REPAINT_WAIT;
        while tokio::time::Instant::now() < until && self.screen() == *before {
            tokio::time::sleep(std::time::Duration::from_millis(16)).await;
        }
    }

    /// The screen as the view is scrolled now.
    pub fn screen(&self) -> Screen {
        let s = self.state.lock().unwrap();
        screen_of(
            s.shadow.screen(),
            &s.palette,
            &s.overrides,
            s.shadow.viewport() == 0,
        )
    }

    /// Everything its session keeps, as [`Daemon::everything`] reads it, in
    /// the colours this pane draws: the palette with what the program set
    /// over it.
    pub async fn everything(&self, daemon: &Daemon, cols: u16) -> Result<Screen> {
        let (palette, overrides) = {
            let s = self.state.lock().unwrap();
            (s.palette.clone(), s.overrides.clone())
        };
        daemon
            .everything_in(self.id, cols, &palette, &overrides)
            .await
    }

    /// The images over the screen as the view is scrolled now, back to
    /// front, laid out in cells of the pixels the daemon took rows for them
    /// by.
    pub fn pictures(&self) -> Vec<Picture> {
        let mut guard = self.state.lock().unwrap();
        let s = &mut *guard;
        let viewport = s.shadow.viewport();
        let cell = s.cell;
        s.images
            .layout_into(&mut s.layout, s.shadow.screen(), cell, viewport);
        let draws: Vec<ImageDraw> = s
            .layout
            .under_bg()
            .iter()
            .chain(s.layout.under_text())
            .chain(s.layout.above_text())
            .copied()
            .collect();
        let mut out = Vec::new();
        for d in merged(draws) {
            let Some((url, shows)) = s.url(d.image_id) else {
                continue;
            };
            let [x, y, w, h] = d.dst;
            out.push(Picture {
                url,
                shows,
                size: d.image_size,
                src: d.src,
                dst: [x / cell.0, y / cell.1, w / cell.0, h / cell.1],
            });
        }
        let live: Vec<ImageId> = s.layout.live_images().to_vec();
        s.urls.retain(|id, _| live.contains(id));
        out
    }

    /// The images the program sent since they were last taken, oldest
    /// first, each once, whether still shown or not.
    pub fn take_drawn(&self) -> Vec<Drawn> {
        self.state.lock().unwrap().drawn.drain(..).collect()
    }

    /// Send a key, as the program's modes ask; `false` when the key never
    /// reaches a program.
    pub fn key(&self, key: &Key) -> bool {
        if self.input.ticket().is_none() {
            return false;
        }
        match key.event() {
            Some(e) => {
                self.to_bottom();
                let sent = self.send(InputMsg::Key(e));
                if sent {
                    self.record_input();
                }
                sent
            }
            None => false,
        }
    }

    /// Send text as if it were typed.
    pub fn type_text(&self, text: &str) {
        if self.input.ticket().is_none() {
            return;
        }
        self.to_bottom();
        if self.send(InputMsg::KeyBytes(text.as_bytes().to_vec())) && !text.is_empty() {
            self.record_input();
        }
    }

    /// Paste text, bracketed when the program asks for it.
    pub fn paste(&self, text: &str) {
        if self.input.ticket().is_none() {
            return;
        }
        self.to_bottom();
        if self.send(InputMsg::Paste(text.as_bytes().to_vec())) {
            self.record_input();
        }
    }

    pub fn jump_prompt(&self, direction: crate::PromptJump) {
        if self.send(InputMsg::JumpPrompt { direction }) {
            self.state.lock().unwrap().jumped = true;
        }
    }

    pub async fn region(&self, daemon: &Daemon, source: crate::RegionSource) -> Result<String> {
        daemon.region(self.id, source).await
    }

    /// Show the bottom again, as a terminal does when typed into.
    fn to_bottom(&self) {
        // A key can follow a jump before its viewport reaches the shadow.
        let return_live = {
            let mut state = self.state.lock().unwrap();
            std::mem::take(&mut state.jumped) || state.shadow.viewport() > 0
        };
        if return_live {
            self.send(InputMsg::Viewport {
                lines_from_bottom: 0,
                anchor: None,
            });
        }
    }

    /// The daemon aggregates attached windows and checks DECSET 1004 at the PTY.
    pub fn focus(&self, focused: bool) {
        let mut state = self.state.lock().unwrap();
        if state.focused != focused && self.send(InputMsg::FocusChange { focused }) {
            state.focused = focused;
        }
    }

    pub fn pointer_shape(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .shadow
            .pointer_shape()
            .map(str::to_owned)
    }

    pub fn mouse_protocol(&self) -> MouseProtocol {
        self.state.lock().unwrap().mouse_protocol
    }

    pub fn mouse(&self, event: MouseEvent) {
        if felis_grid::mouse_event_reported(self.mouse_protocol(), event.action)
            && self.send(InputMsg::Mouse(event))
            && event.action != MouseAction::Motion
        {
            self.record_input();
        }
    }

    /// Whether the program takes the mouse's wheel and clicks itself.
    pub fn takes_mouse(&self) -> bool {
        self.state.lock().unwrap().shadow.mouse_protocol_active()
    }

    fn mouse_message(button: MouseButton, action: MouseAction, col: usize, row: usize) -> InputMsg {
        let at = |n: usize| u16::try_from(n + 1).unwrap_or(u16::MAX);
        InputMsg::Mouse(MouseEvent {
            button: Some(button),
            action,
            mods: InputMods::empty(),
            x: at(col),
            y: at(row),
            px: 0,
            py: 0,
        })
    }

    /// Click the cell at `col` and `row`, counted from 0, for a program
    /// that asked for the mouse.
    pub fn click(&self, col: usize, row: usize) {
        let mouse = self.takes_mouse();
        let sent = self.send_many([
            Self::mouse_message(MouseButton::Left, MouseAction::Press, col, row),
            Self::mouse_message(MouseButton::Left, MouseAction::Release, col, row),
        ]);
        if sent && mouse {
            self.record_input();
        }
    }

    /// Turn the wheel `lines` notches, up when positive, over `col` and
    /// `row`: to a program that asked for the mouse, as arrow keys to one
    /// on the alternate screen, and otherwise through the scrollback.
    pub fn wheel(&self, lines: i32, col: usize, row: usize) {
        let (mouse, alternate) = {
            let s = self.state.lock().unwrap();
            (s.shadow.mouse_protocol_active(), s.shadow.alt_screen())
        };
        let notches = lines.unsigned_abs().min(200);
        if notches > 0 && (mouse || alternate) && self.input.ticket().is_some() {
            self.record_input();
        }
        if mouse {
            self.send_many((0..notches).map(|_| {
                Self::mouse_message(
                    if lines > 0 {
                        MouseButton::WheelUp
                    } else {
                        MouseButton::WheelDown
                    },
                    MouseAction::Press,
                    col,
                    row,
                )
            }));
        } else if alternate {
            let arrow = Key::new(if lines > 0 { "ArrowUp" } else { "ArrowDown" });
            self.send_many((0..notches).map(|_| InputMsg::Key(arrow.event().unwrap())));
        } else {
            self.scroll(lines);
        }
    }

    /// Scroll the view `lines` back through the scrollback, forward when
    /// negative.
    pub fn scroll(&self, lines: i32) {
        let (at, anchor) = {
            let s = self.state.lock().unwrap();
            (s.shadow.viewport(), s.shadow.viewport_anchor())
        };
        self.set_viewport(at.saturating_add_signed(lines), anchor);
    }

    /// Put the view `lines_from_bottom` back in the scrollback. Lines that
    /// come in meanwhile move it by as many, counted from `anchor`.
    pub fn set_viewport(&self, lines_from_bottom: u32, anchor: Option<ViewportAnchor>) {
        self.send(InputMsg::Viewport {
            lines_from_bottom,
            anchor: anchor.filter(|_| lines_from_bottom > 0),
        });
    }

    pub fn viewport_anchor(&self) -> Option<ViewportAnchor> {
        self.state.lock().unwrap().shadow.viewport_anchor()
    }

    /// How many lines back the view is scrolled.
    pub fn scrolled(&self) -> u32 {
        self.state.lock().unwrap().shadow.viewport()
    }

    /// Tell the program its window is `size`. The same size again is not
    /// sent: the daemon answers every resize with a new frame, which a
    /// display redraws whole, so a caller that asks on each refresh of its
    /// state would make the screen flash.
    pub fn resize(&self, size: Size) {
        let dims = size.dims();
        {
            let mut s = self.state.lock().unwrap();
            if !changed(&mut s.asked, dims) {
                return;
            }
            s.shadow.local_resize(size.rows.max(1), size.cols.max(1));
            let (w, h) = size.cell_px();
            s.cell = (w as f32, h as f32);
        }
        self.send(InputMsg::Resize { dims });
    }

    /// Draw by `palette`, and tell the program of it.
    pub fn set_palette(&self, palette: &Palette) {
        {
            let mut s = self.state.lock().unwrap();
            s.palette = palette.clone();
            if let Some(wake) = s.grid_wake.upgrade() {
                wake.notify_one();
            }
        }
        self.send_session(&theme(palette));
        self.send(InputMsg::ColorScheme {
            dark: dark(palette),
        });
    }

    /// Whether the program wants pastes bracketed, which a program ready
    /// for input turns on.
    pub fn bracketed_paste(&self) -> bool {
        self.state.lock().unwrap().shadow.bracketed_paste()
    }

    /// Whether the program has exited, or the daemon let the pane go.
    pub fn exited(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.exited || s.closed
    }

    /// Whether the terminal host confirmed the program's exit.
    pub fn program_exited(&self) -> bool {
        self.state.lock().unwrap().exited
    }
}

/// Write what `queue` asks to `conn` and mirror what it sends into
/// `reading`, waking `waker` on each change drawn, until either side ends.
async fn serve(
    id: u128,
    mut conn: Connection<ReadHalf, WriteHalf>,
    mut queue: mpsc::UnboundedReceiver<QueuedWrite>,
    reading: Arc<Mutex<State>>,
    waker: Waker,
    input: crate::InputPermission,
) {
    loop {
        let frame = tokio::select! {
            queued = queue.recv() => {
                let Some(queued) = queued else { break; };
                let written = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                match queued.request {
                    WriteRequest::Frames { frames, input: ticket } => {
                        if ticket.is_some_and(|ticket| !input.allows(ticket)) { return false; }
                        for frame in frames {
                            if ticket.is_some_and(|ticket| !input.allows(ticket)) { return false; }
                            if conn.writer.send_checked_unflushed(frame.frame()).await.is_err() { return false; }
                        }
                        conn.writer.flush().await.is_ok()
                    }
                    WriteRequest::Fence(reply) => {
                        let result = conn.input_fence().await.map_err(|error| error.to_string());
                        let failed = result.is_err();
                        let _ = reply.send(result);
                        !failed
                    }
                    WriteRequest::Search(number, query) => {
                        search::open(&mut conn, &reading, number, query).await
                    }
                }
                }).await;
                if !matches!(written, Ok(true)) { break; }
                continue;
            }
            frame = conn.next_frame() => {
                match frame {
                    Ok(Some(frame)) => frame,
                    _ => break,
                }
            }
        };
        let Ok(incoming) = conn.driver.classify(&frame) else {
            break;
        };
        let p = match incoming {
            Incoming::Payload(p) => p,
            Incoming::Control(ConnToClientMsg::End { stream_id, .. }) => {
                reading.lock().unwrap().search_ended(stream_id, None);
                waker();
                continue;
            }
            // Only a search opens streams here, and one that fails ends alone.
            Incoming::Control(ConnToClientMsg::Error {
                subject: Subject::Stream(id),
                detail,
                ..
            }) => {
                reading.lock().unwrap().search_ended(id, Some(&detail));
                waker();
                continue;
            }
            Incoming::Control(ConnToClientMsg::Error { .. }) => break,
            _ => continue,
        };
        let (ok, drawn, signal, surplus) = {
            let mut s = reading.lock().unwrap();
            s.title_only = false;
            let ok = s.take(id, &mut conn.driver, &p);
            let drawn = !s.title_only && !s.shadow.is_rehydrating();
            if ok
                && drawn
                && let Some(wake) = s.grid_wake.upgrade()
            {
                wake.notify_one();
            }
            (ok, drawn, s.signal_waker(), s.search.surplus())
        };
        if let Some(stream) = surplus
            && !search::cancel(&mut conn, stream).await
        {
            break;
        }
        if let Some(wake) = signal {
            wake();
        }
        if !ok {
            break;
        }
        if drawn {
            waker();
        }
    }
    reading.lock().unwrap().closed = true;
    waker();
}

impl State {
    fn new(dims: GridDims, palette: Palette, exited: bool, cell: (f32, f32)) -> Self {
        Self {
            search: Default::default(),
            signals: PaneSignals::default(),
            title_only: false,
            title: String::new(),
            title_wake: None,
            signal_wake: None,
            composed: String::new(),
            grid_wake: Default::default(),
            mouse_protocol: MouseProtocol::Off,
            focused: false,
            jumped: false,
            shadow: ShadowScreen::new(dims.rows, dims.cols),
            images: ImageShadow::new(),
            placements_changed: false,
            layout: ImageLayout::new(),
            overrides: Overrides::default(),
            palette,
            fresh: HashSet::new(),
            handed: HashMap::new(),
            drawn: VecDeque::new(),
            urls: HashMap::new(),
            exited,
            cell,
            asked: None,
            closed: false,
        }
    }

    /// Take one message `payload` carries in; `false` when it cannot be, and
    /// the connection has to end.
    fn take(&mut self, id: u128, driver: &mut ClientDriver, payload: &Payload) -> bool {
        match payload.kind {
            MessageKind::Grid => match driver.decode::<GridMsg>(payload) {
                Ok(Delivery::Deliver(d)) => self.grid(&d.msg),
                Ok(_) => true,
                Err(_) => false,
            },
            MessageKind::Image => match driver.decode::<ImageMsg>(payload) {
                Ok(Delivery::Deliver(d)) => self.image(&d.msg),
                Ok(_) => true,
                Err(_) => false,
            },
            MessageKind::Search => match driver.decode::<SearchToClientMsg>(payload) {
                Ok(Delivery::Deliver(d)) => {
                    self.search_match(d.stream(), d.msg);
                    true
                }
                Ok(_) => true,
                Err(_) => false,
            },
            MessageKind::Notify => {
                match driver.decode::<felis_protocol::messages::NotifyToClientMsg>(payload) {
                    Ok(Delivery::Deliver(d)) => {
                        self.notify(id, &d.msg);
                        true
                    }
                    Ok(_) => true,
                    Err(_) => false,
                }
            }
            MessageKind::Push => match driver.decode::<PushMsg>(payload) {
                Ok(Delivery::Deliver(d)) => {
                    if matches!(d.msg, PushMsg::SessionExited { .. }) {
                        self.exited = true;
                    }
                    true
                }
                Ok(_) => true,
                Err(_) => false,
            },
            _ => true,
        }
    }

    /// Take one grid message in; `false` when it cannot be, and the
    /// connection has to end.
    fn grid(&mut self, msg: &GridMsg) -> bool {
        if self.shadow.apply(msg).is_err() {
            return false;
        }
        self.title_only = matches!(msg, GridMsg::Title { .. });
        self.signal(msg);
        self.search_moved(msg);
        // ShadowScreen exposes only whether tracking is on.
        if let GridMsg::ModeFlags { mouse_protocol, .. } = msg {
            self.mouse_protocol = *mouse_protocol;
        }
        if let GridMsg::Size { dims } = msg {
            overruled(&mut self.asked, *dims);
        }
        let rgb = |(r, g, b)| Rgb::new(r, g, b);
        match renderer_effect(msg) {
            Some(RendererEffect::ThemeOverride { channel, rgb: c }) => match channel {
                ThemeChannel::Foreground => self.overrides.foreground = c.map(rgb),
                ThemeChannel::Background => self.overrides.background = c.map(rgb),
                ThemeChannel::Cursor => self.overrides.cursor = c.map(rgb),
            },
            Some(RendererEffect::PaletteOverride { index, rgb: c }) => match c {
                Some(c) => {
                    self.overrides.indexed.insert(index, rgb(c));
                }
                None => {
                    self.overrides.indexed.remove(&index);
                }
            },
            Some(RendererEffect::ResetPalette) => self.overrides.indexed.clear(),
            Some(RendererEffect::ResetSessionColors) => {
                let reverse = self.overrides.reverse;
                self.overrides = Overrides {
                    reverse,
                    ..Overrides::default()
                };
            }
            Some(RendererEffect::ReverseVideo(on)) => self.overrides.reverse = on,
            None => {}
        }
        true
    }

    /// Take one image message in, keeping an image as it comes in whole;
    /// `false` when it cannot be, and the connection has to end.
    fn image(&mut self, msg: &ImageMsg) -> bool {
        if self.images.apply(msg).is_err() {
            return false;
        }
        self.placements_changed |= matches!(
            msg,
            ImageMsg::Placement { .. }
                | ImageMsg::PlacementRemoved { .. }
                | ImageMsg::VirtualPlacement { .. }
                | ImageMsg::PlacementsShifted { .. }
                | ImageMsg::Delete { .. }
                | ImageMsg::Header {
                    target: ImageTarget::New { .. },
                    ..
                }
        );
        match msg {
            ImageMsg::Header {
                id,
                target: ImageTarget::New { .. },
            } => {
                self.fresh.insert(*id);
            }
            ImageMsg::Delete { id } => {
                self.fresh.remove(id);
                self.handed.remove(id);
            }
            ImageMsg::Complete { id } if self.fresh.remove(id) => {
                if let Some(image) = self.images.image(*id)
                    && image.is_complete()
                {
                    let mut rgba = Vec::new();
                    image.write_rgba8(&mut rgba);
                    // The daemon sends an image drawn while a window attaches
                    // twice: with the screen as it was, and as it is drawn.
                    let shows = shows(image.width, image.height, &rgba);
                    if self.handed.insert(*id, shows) == Some(shows) {
                        return true;
                    }
                    if self.drawn.len() == WAITING {
                        self.drawn.pop_front();
                    }
                    self.drawn.push_back(Drawn {
                        width: image.width,
                        height: image.height,
                        rgba,
                    });
                }
            }
            _ => {}
        }
        true
    }

    /// The image `id` as a `data:` URL, and what it shows as
    /// [`Drawn::shows`] tells it.
    fn url(&mut self, id: ImageId) -> Option<(Arc<str>, u64)> {
        let image = self.images.image(id)?;
        let generation = image.generation();
        if let Some((g, url, shows)) = self.urls.get(&id)
            && *g == generation
        {
            return Some((url.clone(), *shows));
        }
        let mut pixels = Vec::new();
        image.write_rgba8(&mut pixels);
        let url = crate::picture::rgba_url(image.width, image.height, &pixels)?;
        let shows = shows(image.width, image.height, &pixels);
        self.urls.insert(id, (generation, url.clone(), shows));
        Some((url, shows))
    }
}

/// Draws of an image that meet edge to edge, on the screen and in the
/// image alike, as one: an image put by placeholder cells comes a cell at
/// a time, and the window draws each draw as an element of its own.
fn merged(draws: Vec<ImageDraw>) -> Vec<ImageDraw> {
    let meets = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let mut rows: Vec<ImageDraw> = Vec::new();
    for d in draws {
        match rows.last_mut() {
            Some(l)
                if l.image_id == d.image_id
                    && meets(l.dst[1], d.dst[1])
                    && meets(l.dst[3], d.dst[3])
                    && meets(l.dst[0] + l.dst[2], d.dst[0])
                    && meets(l.src[1], d.src[1])
                    && meets(l.src[3], d.src[3])
                    && meets(l.src[0] + l.src[2], d.src[0]) =>
            {
                l.dst[2] += d.dst[2];
                l.src[2] += d.src[2];
            }
            _ => rows.push(d),
        }
    }
    let mut out: Vec<ImageDraw> = Vec::new();
    for d in rows {
        let below = out.iter_mut().rev().find(|l| {
            l.image_id == d.image_id
                && meets(l.dst[0], d.dst[0])
                && meets(l.dst[2], d.dst[2])
                && meets(l.src[0], d.src[0])
                && meets(l.src[2], d.src[2])
                && meets(l.dst[1] + l.dst[3], d.dst[1])
                && meets(l.src[1] + l.src[3], d.src[1])
        });
        match below {
            Some(l) => {
                l.dst[3] += d.dst[3];
                l.src[3] += d.src[3];
            }
            None => out.push(d),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::held::gated;

    mod osc133_tests;
    mod search_tests;

    fn queued_pane() -> (Pane, mpsc::UnboundedReceiver<QueuedWrite>) {
        let dims = GridDims {
            cols: 43,
            rows: 7,
            pixel_w: 0,
            pixel_h: 0,
        };
        let (out, queue) = mpsc::unbounded_channel();
        let pane = Pane {
            id: 1,
            last_input_ms: AtomicU64::new(0),
            input: Default::default(),
            state: Arc::new(Mutex::new(State::new(
                dims,
                Palette::default(),
                false,
                (8.0, 16.0),
            ))),
            out,
            slots: None,
            waker: Arc::new(|| {}),
            reader: tokio::spawn(async {}),
        };
        (pane, queue)
    }

    #[tokio::test]
    async fn image_frames_upload_only_when_shown_and_never_while_replaced() {
        let (pane, _queue) = queued_pane();
        let id = ImageId(3);
        let send = |msg| assert!(pane.state.lock().unwrap().image(&msg));
        let header = || ImageMsg::Header {
            id,
            target: ImageTarget::New {
                width: 1,
                height: 1,
                format: felis_protocol::messages::ImageFormat::Rgb24,
                serial: None,
            },
        };
        let pixels = |value: u8| {
            send(ImageMsg::Chunk {
                id,
                bytes: vec![value; 3].into(),
            });
            send(ImageMsg::Complete { id });
        };
        send(header());
        pixels(1);
        let mut images = ImageFrame::default();
        let cell = (8., 16.);
        let grid = pane.take_grid_with_images(None, cell, &mut images).unwrap();
        assert!(images.dirty.is_empty());
        send(ImageMsg::Placement {
            image_id: id,
            placement_id: None,
            anchor_row: 1,
            anchor_col: 1,
            cols: 1,
            rows: 1,
            source: None,
            z_index: 0,
            requested: None,
            serial: None,
        });
        let refresh = |images: &mut ImageFrame| {
            assert!(
                pane.take_grid_with_images(Some(&grid), cell, images)
                    .is_none()
            );
        };
        refresh(&mut images);
        assert_eq!(images.dirty, [id]);
        let number = std::num::NonZeroU32::new(2).unwrap();
        send(ImageMsg::Header {
            id,
            target: ImageTarget::Frame { number },
        });
        pixels(2);
        refresh(&mut images);
        assert!(!images.changed);
        assert!(images.dirty.is_empty());
        send(ImageMsg::ShowFrame { id, number });
        refresh(&mut images);
        assert_eq!(images.dirty, [id]);
        assert_eq!(images.pixels(id).unwrap().rgba, [2, 2, 2, 255]);
        send(header());
        refresh(&mut images);
        assert!(images.changed);
        assert!(images.pixels(id).is_none());
        assert!(images.dirty.is_empty());
    }

    #[tokio::test]
    async fn image_placements_redraw_without_uploading_until_the_display_is_rebuilt() {
        let (pane, _queue) = queued_pane();
        let id = ImageId(7);
        let place = |anchor_row| ImageMsg::Placement {
            image_id: id,
            placement_id: None,
            anchor_row,
            anchor_col: 2,
            cols: 4,
            rows: 2,
            source: None,
            z_index: -1,
            requested: None,
            serial: None,
        };
        for msg in [
            ImageMsg::Header {
                id,
                target: ImageTarget::New {
                    width: 1,
                    height: 1,
                    format: felis_protocol::messages::ImageFormat::Rgba32,
                    serial: None,
                },
            },
            ImageMsg::Chunk {
                id,
                bytes: vec![1, 2, 3, 4].into(),
            },
            ImageMsg::Complete { id },
            place(1),
        ] {
            assert!(pane.state.lock().unwrap().image(&msg));
        }
        let cell = (11., 19.);
        let mut images = ImageFrame::default();
        let first = pane.take_grid_with_images(None, cell, &mut images).unwrap();
        assert_eq!(images.dirty, [id]);
        assert_eq!(images.layout.under_text()[0].dst[0], 11.);
        assert!(
            pane.take_grid_with_images(Some(&first), cell, &mut images)
                .is_none()
        );
        assert!(!images.changed);

        assert!(pane.state.lock().unwrap().image(&place(2)));
        assert!(
            pane.take_grid_with_images(Some(&first), cell, &mut images)
                .is_none()
        );
        assert!(images.changed);
        assert!(images.dirty.is_empty());
        assert_eq!(images.layout.under_text()[0].dst[1], 19.);
        assert_eq!(images.pixels(id).unwrap().rgba, [1, 2, 3, 4]);

        let mut rebuilt = ImageFrame::default();
        assert!(
            pane.take_grid_with_images(None, cell, &mut rebuilt)
                .is_some()
        );
        assert_eq!(rebuilt.dirty, rebuilt.layout.live_images());
        assert_eq!(rebuilt.dirty, [id]);
        assert!(
            pane.state
                .lock()
                .unwrap()
                .image(&ImageMsg::PlacementRemoved {
                    image_id: id,
                    placement_id: None,
                })
        );
        assert!(
            pane.take_grid_with_images(Some(&first), cell, &mut rebuilt)
                .is_none()
        );
        assert!(rebuilt.changed);
        assert!(rebuilt.layout.under_text().is_empty());
        assert!(rebuilt.pixels(id).is_none());
    }

    #[tokio::test]
    async fn grid_frames_consume_damage_once_and_notice_cursor_and_colour_changes() {
        let (pane, _queue) = queued_pane();
        let first = pane.take_grid(None).unwrap();
        assert!(pane.take_grid(Some(&first)).is_none());
        let apply = |msg| assert!(pane.state.lock().unwrap().grid(&msg));
        apply(GridMsg::CursorState {
            row: 2,
            col: 7,
            visible: true,
            style: Default::default(),
            blink: false,
        });
        let moved = pane.take_grid(Some(&first)).unwrap();
        assert_eq!(moved.screen.cursor().col, 7);
        assert_eq!(moved.screen.damage().dirty_rows().count(), 0);
        apply(GridMsg::ThemeColor {
            channel: ThemeChannel::Background,
            action: felis_protocol::messages::ThemeAction::Set { rgb: (1, 2, 3) },
        });
        let coloured = pane.take_grid(Some(&moved)).unwrap();
        assert_eq!(coloured.palette.background, Rgb::new(1, 2, 3));
        assert!(pane.take_grid(Some(&coloured)).is_none());
        let wake = Arc::new(tokio::sync::Notify::new());
        pane.watch_grid(Some(&wake));
        pane.compose("かな".into());
        wake.notified().await;
        let composing = pane.take_grid(Some(&coloured)).unwrap();
        assert_eq!(composing.composed, "かな");
        assert!(pane.take_grid(Some(&composing)).is_none());
        pane.compose(String::new());
        let coloured = pane.take_grid(Some(&composing)).unwrap();
        assert_eq!(coloured.composed, "");
        pane.resize(Size::new(50, 10));
        let resized = pane.take_grid(Some(&coloured)).unwrap();
        assert_eq!(resized.screen.cols(), 50);
        assert!(resized.screen.damage().is_dirty(9));
        assert!(pane.take_grid(Some(&resized)).is_none());
        assert!(
            pane.take_grid(None).is_some(),
            "switching back needs a frame"
        );
    }

    #[tokio::test]
    async fn focus_changes_only_once_per_transition() {
        let (pane, mut queue) = queued_pane();
        for focused in [false, true, true, false, false] {
            pane.focus(focused);
        }
        assert_eq!(queue.len(), 2);
        for _ in 0..2 {
            let WriteRequest::Frames { frames, .. } = queue.try_recv().unwrap().request else {
                panic!("expected focus input");
            };
            assert_eq!(frames.len(), 1);
        }
        assert_eq!(pane.last_input_ms.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn a_click_with_one_queue_slot_left_sends_both_press_and_release() {
        let (mut pane, mut queue) = queued_pane();
        pane.slots = Some(Arc::new(tokio::sync::Semaphore::new(1)));
        pane.click(2, 1);
        let WriteRequest::Frames { frames, .. } = queue.try_recv().unwrap().request else {
            panic!("expected mouse input");
        };
        assert_eq!(frames.len(), 2);
    }

    #[tokio::test]
    async fn pane_summary_matches_the_screen_with_hidden_cursor_osc_11_and_scrollback() {
        let (pane, _queue) = queued_pane();
        let check = || {
            let screen = pane.screen();
            assert_eq!(pane.dims(), (screen.cols as u16, screen.rows as u16));
            let summary = pane.summary();
            assert_eq!((summary.cols, summary.rows), (screen.cols, screen.rows));
            assert_eq!(summary.background, screen.background);
            assert_eq!(summary.caret, screen.caret);
            summary
        };
        assert_eq!(check().background, Palette::default().background);
        let apply = |msg| assert!(pane.state.lock().unwrap().grid(&msg));
        apply(GridMsg::CursorState {
            row: 2,
            col: 7,
            visible: false,
            style: Default::default(),
            blink: false,
        });
        apply(GridMsg::ThemeColor {
            channel: ThemeChannel::Background,
            action: felis_protocol::messages::ThemeAction::Set { rgb: (1, 2, 3) },
        });
        assert_eq!(check().background, Rgb::new(1, 2, 3));
        assert_eq!(check().caret, Some((2, 7)));
        apply(GridMsg::ViewportState {
            lines_from_bottom: 1,
            max: 10,
            anchor: None,
        });
        assert_eq!(check().caret, None);
    }

    fn draw(id: u32, x: f32, y: f32) -> ImageDraw {
        ImageDraw {
            image_id: ImageId(id),
            image_size: [20, 20],
            src: [x * 10.0, y * 10.0, 10.0, 10.0],
            dst: [x, y, 1.0, 1.0],
        }
    }

    #[test]
    fn tiles_of_an_image_side_by_side_and_stacked_are_drawn_as_one() {
        let tiles = vec![
            draw(1, 0.0, 0.0),
            draw(1, 1.0, 0.0),
            draw(1, 0.0, 1.0),
            draw(1, 1.0, 1.0),
        ];
        let one = merged(tiles);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].dst, [0.0, 0.0, 2.0, 2.0]);
        assert_eq!(one[0].src, [0.0, 0.0, 20.0, 20.0]);
    }

    #[test]
    fn an_image_the_daemon_sends_again_as_a_window_attaches_is_handed_over_once() {
        let dims = GridDims {
            rows: 6,
            cols: 40,
            pixel_w: 0,
            pixel_h: 0,
        };
        let mut state = State::new(dims, Palette::default(), false, (8.0, 16.0));
        let id = ImageId(1);
        let mut send = |pixel: [u8; 4]| {
            for msg in [
                ImageMsg::Header {
                    id,
                    target: ImageTarget::New {
                        width: 1,
                        height: 1,
                        format: felis_protocol::messages::ImageFormat::Rgba32,
                        serial: Some(1),
                    },
                },
                ImageMsg::Chunk {
                    id,
                    bytes: pixel.to_vec().into(),
                },
                ImageMsg::Complete { id },
            ] {
                assert!(state.image(&msg));
            }
            state.drawn.drain(..).count()
        };
        let (red, green) = ([255, 0, 0, 255], [0, 255, 0, 255]);
        assert_eq!(send(red), 1);
        assert_eq!(send(red), 0, "sent again, not drawn again");
        assert_eq!(send(green), 1, "another image under the same id");
        assert_eq!(send(red), 1);
    }

    #[test]
    fn the_same_size_is_asked_once_and_another_again() {
        let mut asked = None;
        assert!(changed(&mut asked, Size::new(80, 24).dims()));
        assert!(!changed(&mut asked, Size::new(80, 24).dims()));
        assert!(changed(&mut asked, Size::new(81, 24).dims()));
        assert!(changed(&mut asked, Size::new(80, 24).dims()));
        // A cell of another size is another size, though the cells are not.
        let wide = Size {
            cell_width: 9.0,
            ..Size::new(80, 24)
        };
        assert!(changed(&mut asked, wide.dims()));
    }

    #[test]
    fn a_size_announced_other_than_asked_is_asked_again_even_if_the_same() {
        let announce = |cols, rows| GridDims {
            rows,
            cols,
            pixel_w: 0,
            pixel_h: 0,
        };
        let mut asked = None;
        assert!(changed(&mut asked, Size::new(80, 24).dims()));
        // The daemon's answer to our own ask leaves it asked.
        overruled(&mut asked, announce(80, 24));
        assert!(!changed(&mut asked, Size::new(80, 24).dims()));
        // Another client's size does not.
        overruled(&mut asked, announce(40, 12));
        assert!(changed(&mut asked, Size::new(80, 24).dims()));
    }

    #[test]
    fn the_daemon_is_told_whole_pixels_a_cell() {
        let size = Size {
            cell_width: 8.4,
            cell_height: 18.0,
            ..Size::new(100, 30)
        };
        let dims = size.dims();
        assert_eq!((dims.pixel_w, dims.pixel_h), (800, 540));
    }

    async fn daemon(dir: &std::path::Path) -> Daemon {
        tsumugi_sys::fs::set_mode(dir, 0o700).unwrap();
        let socket = dir.join("d.sock");
        let serving = socket.clone();
        tokio::spawn(async move {
            Daemon::serve(&serving, std::time::Duration::from_secs(1), |_| {}).await
        });
        let d = Daemon::new(socket);
        for _ in 0..100 {
            if d.sessions().await.is_ok() {
                return d;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the daemon did not answer");
    }

    #[tokio::test]
    #[cfg_attr(
        windows,
        ignore = "holds the program back through the tsumugi executable, which the test binary is not"
    )]
    async fn a_gated_program_runs_only_once_released_and_draws_from_the_top() {
        let dir = tempfile::Builder::new()
            .prefix("tsumugi-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        let d = daemon(dir.path()).await;
        let id = d
            .spawn(gated(Spawn {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), "printf started; sleep 5".into()],
                cwd: std::env::temp_dir(),
                cols: 40,
                rows: 6,
                ..Spawn::default()
            }))
            .await
            .unwrap();
        let pane = Pane::attach(&d, id, Size::new(40, 6), &Palette::default(), || {})
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(
            pane.screen().text().iter().all(|l| !l.contains("started")),
            "ran before it was released"
        );
        pane.send(InputMsg::KeyBytes(RELEASE.to_vec()));
        for _ in 0..200 {
            if pane.screen().text()[0] == "started" {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("never drawn at the top: {:?}", pane.screen().text());
    }

    #[tokio::test]
    async fn a_forwarded_pane_refuses_input_beyond_its_queue_and_stays_attached() {
        let dir = tempfile::Builder::new()
            .prefix("tsumugi-")
            .tempdir_in(tsumugi_sys::local::temp_dir())
            .unwrap();
        let d = daemon(dir.path()).await;
        let id = d
            .spawn(Spawn {
                program: if cfg!(windows) { "cat" } else { "/bin/cat" }.into(),
                cwd: std::env::temp_dir(),
                cols: 40,
                rows: 6,
                ..Spawn::default()
            })
            .await
            .unwrap();
        let forwarded = Daemon::forwarded(dir.path().join("d.sock"));
        let pane = Pane::attach(&forwarded, id, Size::new(40, 6), &Palette::default(), || {})
            .await
            .unwrap();
        // Nothing yields between these, so the writer cannot drain the queue.
        let sent: Vec<bool> = (0..100)
            .map(|_| pane.send(InputMsg::KeyBytes(b"x".to_vec())))
            .collect();
        assert!(sent.contains(&false), "the queue was never full");
        assert!(!pane.exited());
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(pane.send(InputMsg::KeyBytes(b"after".to_vec())));
        for _ in 0..200 {
            if pane.screen().text()[0].contains("after") {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("input never arrived: {:?}", pane.screen().text());
    }

    #[test]
    fn tiles_of_different_images_stay_apart() {
        assert_eq!(merged(vec![draw(1, 0.0, 0.0), draw(2, 1.0, 0.0)]).len(), 2);
    }
}
