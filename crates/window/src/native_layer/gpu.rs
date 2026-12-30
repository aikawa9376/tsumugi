//! The child surface and its one render thread live across changes of view.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use felis_render_wgpu::{Renderer, RendererConfig, SurfaceError};
use felis_shaping::{CellMetrics, InstalledFamily};
use tokio::sync::{Notify, mpsc};

mod surface;
pub(crate) mod wayland;
pub(crate) use surface::Host;
use surface::Target;

#[cfg(test)]
mod tests;

#[derive(Clone, PartialEq)]
pub(crate) struct Format {
    pub pixels: [u32; 2],
    pub family: String,
    pub weight: u16,
    pub font_px: f32,
    pub refresh_millihz: i32,
}

impl Format {
    fn config(&self) -> RendererConfig {
        RendererConfig {
            font_family: Some(self.family.clone()),
            font_size_physical_px: Some(self.font_px),
            font_fallbacks: tsumugi_window_shared::installed_fonts::CONSOLE_FALLBACKS
                .iter()
                .map(|family| felis_render_wgpu::FaceSpec::named(*family))
                .collect(),
            ..Default::default()
        }
    }
}

pub(crate) enum Event {
    Presented(u64, CellMetrics),
    Failed(String),
}

/// Returns false when a wakeup carried no visible change.
type Paint = Box<dyn FnMut(&mut Renderer, bool) -> Result<bool, SurfaceError> + Send>;

struct View {
    serial: u64,
    format: Format,
    paint: Paint,
}

enum Command {
    Show(View),
    Hide,
    Stop,
}

#[derive(Default)]
struct Mailbox {
    next: Mutex<Option<Command>>,
    wake: Arc<Notify>,
}

impl Mailbox {
    fn replace(&self, command: Command) {
        *self.next.lock().unwrap() = Some(command);
        self.wake.notify_one();
    }
}

struct Worker {
    inbox: Arc<Mailbox>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    fn start(target: Target, events: mpsc::UnboundedSender<Event>) -> Result<Self, String> {
        let inbox = Arc::new(Mailbox::default());
        let mail = inbox.clone();
        let thread = std::thread::Builder::new()
            .name("tsumugi-gpu".into())
            .spawn(move || {
                // wgpu's default uncaptured-error handler can panic on device
                // validation. Only this thread owns the affected renderer.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_time()
                        .build()
                        .map_err(|e| e.to_string())?
                        .block_on(run(target, &mail, &events))
                }));
                let error = match result {
                    Ok(Ok(())) => return,
                    Ok(Err(e)) => e,
                    Err(_) => "GPU render thread panicked".into(),
                };
                let _ = events.send(Event::Failed(error));
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            inbox,
            thread: Some(thread),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // GTK must not invalidate the raw handles while wgpu can use them.
        self.inbox.replace(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
struct FrameClock(Option<Instant>);

impl FrameClock {
    fn delay(&self, now: Instant, refresh_millihz: i32) -> Duration {
        let hz = if refresh_millihz > 0 {
            refresh_millihz
        } else {
            60_000
        };
        let interval = Duration::from_secs_f64(1000.0 / f64::from(hz));
        self.0.map_or(Duration::ZERO, |at| {
            (at + interval).saturating_duration_since(now)
        })
    }

    fn submitted(&mut self, now: Instant) {
        self.0 = Some(now);
    }
}

/// How long a surface may refuse frames before the page draws again. The
/// server learns a new size some frames after the renderer.
const SETTLE: Duration = Duration::from_secs(2);

fn retry(error: &SurfaceError, refused_for: Duration) -> bool {
    refused_for < SETTLE && matches!(error, SurfaceError::Outdated | SurfaceError::Timeout)
}

/// The renderer finds only installed fonts, takes another in place of one it
/// does not find, and draws text at the regular weight alone. The page has
/// Tsumugi's own font and every weight.
fn drawable(format: &Format, installed: &[InstalledFamily]) -> Result<(), String> {
    // Fontconfig tells names apart by neither case nor blanks.
    let plain = |name: &str| name.replace(' ', "").to_lowercase();
    let wanted = plain(&format.family);
    if !installed.iter().any(|f| plain(&f.name) == wanted) {
        return Err(format!("the font {:?} is not installed", format.family));
    }
    if format.weight != 400 {
        return Err(format!("the font weight {} is not regular", format.weight));
    }
    Ok(())
}

fn check_font(format: &Format) -> Result<(), String> {
    drawable(
        format,
        &felis_shaping::installed_families().map_err(|e| e.to_string())?,
    )
}

struct Device {
    renderer: Renderer,
    format: Format,
}

impl Device {
    async fn open(target: Arc<Target>, format: &Format) -> Result<Self, String> {
        check_font(format)?;
        let info = felis_render_wgpu::probe::probe_adapter()
            .await
            .ok_or("No GPU adapter")?;
        if info.device_type == "cpu" {
            return Err("Only a software adapter is available".into());
        }
        tracing::info!(adapter = %info.name, backend = %info.backend, "opening GPU layer");
        let [w, h] = format.pixels;
        let renderer = Renderer::new_with_config(target, w, h, format.config(), None)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self {
            renderer,
            format: format.clone(),
        })
    }

    fn configure(&mut self, format: &Format) -> Result<(), String> {
        if (&self.format.family, self.format.weight) != (&format.family, format.weight) {
            check_font(format)?;
        }
        if self.format.family != format.family {
            let cfg = format.config();
            let _ = self
                .renderer
                .reload_font(
                    cfg.font_family.as_deref(),
                    cfg.font_size_physical_px,
                    &cfg.font_features,
                    &cfg.font_fallbacks,
                    &cfg.style_faces(),
                )
                .map_err(|e| e.to_string())?;
        } else if self.format.font_px != format.font_px {
            let _ = self.renderer.reload_font_size(format.font_px);
        }
        if self.format.pixels != format.pixels {
            let [w, h] = format.pixels;
            self.renderer.resize(w, h);
        }
        self.format.clone_from(format);
        Ok(())
    }
}

async fn run(
    target: Target,
    mail: &Mailbox,
    events: &mpsc::UnboundedSender<Event>,
) -> Result<(), String> {
    let target = Arc::new(target);
    let mut device: Option<Device> = None;
    let mut view: Option<View> = None;
    let mut clock = FrameClock::default();
    let mut attempts = 0;
    let mut refused: Option<Instant> = None;
    let mut first = true;
    loop {
        mail.wake.notified().await;
        let command = mail.next.lock().unwrap().take();
        match command {
            Some(Command::Stop) => return Ok(()),
            Some(Command::Hide) => {
                view = None;
                target.unmap();
                continue;
            }
            Some(Command::Show(next)) => {
                view = Some(next);
                first = true;
                attempts = 0;
                refused = None;
            }
            None => {}
        }
        let Some(view) = view.as_mut() else { continue };
        let delay = clock.delay(Instant::now(), view.format.refresh_millihz);
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if mail.next.lock().unwrap().is_some() {
            continue;
        }
        let device = match &mut device {
            Some(device) => device,
            slot @ None => slot.insert(Device::open(target.clone(), &view.format).await?),
        };
        device.configure(&view.format)?;
        if mail.next.lock().unwrap().is_some() {
            continue;
        }
        let renderer = &mut device.renderer;
        let started = Instant::now();
        let result = (view.paint)(renderer, first || attempts > 0 || refused.is_some());
        if matches!(result, Ok(false)) {
            continue;
        }
        clock.submitted(started);
        match result {
            Ok(_) => {
                refused = None;
                if first {
                    let _ = events.send(Event::Presented(view.serial, renderer.cell_metrics()));
                    first = false;
                }
                if renderer.take_glyph_repaint_request() {
                    if attempts >= 3 {
                        return Err("GPU glyph atlas exhausted".into());
                    }
                    attempts += 1;
                    mail.wake.notify_one();
                } else {
                    attempts = 0;
                }
            }
            Err(error)
                if retry(
                    &error,
                    started.duration_since(*refused.get_or_insert(started)),
                ) =>
            {
                if matches!(error, SurfaceError::Outdated) {
                    renderer.reconfigure_surface();
                }
                mail.wake.notify_one();
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}
