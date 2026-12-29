//! The hidden offscreen Chromium worker that renders Mermaid diagrams and
//! KaTeX formulas to transparent PNG images, one at a time, with no network.
use super::{Key, Kind};
use base64::Engine;
use eframe::egui;
use std::sync::mpsc;
use std::time::Duration;

/// How long the hidden page stays open without another render request.
pub(super) const IDLE_CLOSE: Duration = Duration::from_secs(60);

/// Maximum time to wait for the hidden page to load or render one item.
#[cfg(target_os = "linux")]
const RENDER_TIMEOUT: Duration = Duration::from_secs(15);

/// A single queued render request.
pub(super) struct Job {
    pub id: u64,
    pub key: Key,
}

/// What the worker hands back to the UI thread.
pub(super) enum Done {
    Rendered {
        key: Key,
        image: egui::ColorImage,
        size: egui::Vec2,
    },
    Failed {
        key: Key,
        reason: String,
    },
    /// Chromium is unavailable in this environment; do not retry every frame.
    Unavailable(String),
}

/// The static HTML shell of our hidden page: strict no-network CSP, empty
/// style slots filled with our bundled assets, and a transparent stage.
pub(super) const PAGE_HTML: &str = concat!(
    "<!doctype html>",
    "<html data-tsumugi-theme=\"dark\">",
    "<head>",
    "<meta charset=\"utf-8\">",
    "<meta http-equiv=\"Content-Security-Policy\" content=\"",
    "default-src 'none'; ",
    "style-src 'unsafe-inline'; ",
    "img-src data: blob:; ",
    "font-src data:; ",
    "frame-src about:; ",
    "connect-src 'none'; ",
    "object-src 'none'; ",
    "media-src 'none'; ",
    "base-uri 'none'; ",
    "form-action 'none'\">",
    "<style id=\"arto-css\"></style>",
    "<style id=\"tsumugi-theme\"></style>",
    "<style id=\"tsumugi-host\">",
    "html,body{margin:0;padding:0;background:transparent!important;overflow:visible}",
    ".markdown-viewer{background:transparent!important;min-height:0!important;padding:0!important;color:var(--fgColor-default)}",
    "#stage{display:inline-block;background:transparent!important}",
    "</style>",
    "</head>",
    "<body><div class=\"markdown-viewer\" data-theme=\"dark\"><div id=\"stage\"></div></div></body>",
    "</html>",
);

pub(super) const HOST_JS: &str = include_str!("page.js");

/// The data URL loaded by our hidden page.
pub(super) fn page_url() -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(PAGE_HTML.as_bytes());
    format!("data:text/html;base64,{encoded}")
}

/// Builds the JS call that passes `job` purely as base64-encoded JSON data
/// without splicing any source characters into script or HTML.
pub(super) fn render_script(job: &Job) -> String {
    let payload = serde_json::json!({
        "id": job.id,
        "kind": match job.key.kind {
            Kind::Mermaid => "mermaid",
            Kind::DisplayMath => "display_math",
            Kind::InlineMath => "inline_math",
        },
        "source": job.key.source,
        "scheme": job.key.scheme,
        "tokens": job.key.tokens,
        "font_size": job.key.font_size(),
        "scale": job.key.scale(),
    })
    .to_string();
    let encoded = base64::engine::general_purpose::STANDARD.encode(payload.as_bytes());
    format!("window.__tsumugiRender(\"{encoded}\");")
}

/// Builds the JS call that installs Arto's bundled CSS as base64 data.
pub(super) fn css_script(css: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(css.as_bytes());
    format!("window.__tsumugiSetCss(\"{encoded}\");")
}

/// Starts the background worker thread on first need.
pub(super) fn spawn(ctx: egui::Context) -> (mpsc::Sender<Job>, mpsc::Receiver<Done>) {
    let (job_tx, job_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("diagrams".into())
        .spawn(move || run(ctx, job_rx, done_tx));
    (job_tx, done_rx)
}

#[cfg(not(target_os = "linux"))]
fn run(ctx: egui::Context, job_rx: mpsc::Receiver<Job>, done_tx: mpsc::Sender<Done>) {
    if job_rx.recv().is_ok() {
        let _ = done_tx.send(Done::Unavailable(
            "Diagram rendering requires Chromium on Linux".into(),
        ));
        ctx.request_repaint();
    }
}

#[cfg(target_os = "linux")]
fn run(ctx: egui::Context, job_rx: mpsc::Receiver<Job>, done_tx: mpsc::Sender<Done>) {
    let mut session: Option<linux::Session> = None;
    loop {
        let job = match &mut session {
            Some(_) => match job_rx.recv_timeout(IDLE_CLOSE) {
                Ok(job) => job,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(s) = session.take() {
                        s.close();
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match job_rx.recv() {
                Ok(job) => job,
                Err(_) => break,
            },
        };

        if session.is_none() {
            match linux::Session::open() {
                Ok(s) => session = Some(s),
                Err(linux::OpenError::Unavailable(why)) => {
                    let _ = done_tx.send(Done::Unavailable(why));
                    ctx.request_repaint();
                    break;
                }
                Err(linux::OpenError::Failed(why)) => {
                    let _ = done_tx.send(Done::Failed {
                        key: job.key,
                        reason: why,
                    });
                    ctx.request_repaint();
                    continue;
                }
            }
        }

        let outcome = session.as_mut().expect("session open").render(&job);
        match outcome {
            Ok((image, size)) => {
                let _ = done_tx.send(Done::Rendered {
                    key: job.key,
                    image,
                    size,
                });
            }
            Err(linux::RenderError::Item(reason)) => {
                let _ = done_tx.send(Done::Failed {
                    key: job.key,
                    reason,
                });
            }
            Err(linux::RenderError::Broken(reason)) => {
                if let Some(s) = session.take() {
                    s.close();
                }
                let _ = done_tx.send(Done::Failed {
                    key: job.key,
                    reason,
                });
            }
        }
        ctx.request_repaint();
    }
    if let Some(s) = session.take() {
        s.close();
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::collections::VecDeque;
    use std::fs::File;
    use std::io::{ErrorKind, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::time::Instant;
    use tsumugi_cef::{Ask, Lines, PageId, Tell, launch, pictures};

    const PAGE: PageId = 1;

    pub(super) enum OpenError {
        Unavailable(String),
        Failed(String),
    }

    pub(super) enum RenderError {
        /// This diagram/formula failed; the page is still healthy.
        Item(String),
        /// The page or Chromium link broke; discard the session.
        Broken(String),
    }

    pub(super) struct Session {
        stream: UnixStream,
        lines: Lines,
        files: VecDeque<File>,
        pending: VecDeque<Tell>,
        buf: Vec<u8>,
        page_url: String,
        mermaid_loaded: bool,
        math_loaded: bool,
    }

    fn data_dir() -> PathBuf {
        tsumugi_model::paths::data_dir().join("tsumugi/browser/chromium")
    }

    impl Session {
        pub(super) fn open() -> Result<Self, OpenError> {
            if std::env::var_os("WAYLAND_DISPLAY").is_none() {
                return Err(OpenError::Unavailable(
                    "Diagrams require Wayland in this window".into(),
                ));
            }
            let given = std::env::var_os("CEF_PATH").map(PathBuf::from);
            let runtime = tsumugi_cef::find(given.as_deref(), &tsumugi_model::paths::data_dir())
                .ok_or_else(|| OpenError::Unavailable("Chromium (CEF) is not installed".into()))?;
            let data = data_dir();
            let start = || launch::start(&runtime, &data, 1, true, false);
            let stream = start()
                .or_else(|error| match error.kind() {
                    ErrorKind::ConnectionRefused => start(),
                    _ => Err(error),
                })
                .map_err(|error| {
                    OpenError::Unavailable(format!("Chromium did not start: {error}"))
                })?;

            let url = page_url();
            let mut session = Self {
                stream,
                lines: Lines::default(),
                files: VecDeque::new(),
                pending: VecDeque::new(),
                buf: vec![0; 64 * 1024],
                page_url: url.clone(),
                mermaid_loaded: false,
                math_loaded: false,
            };

            session
                .ask(&Ask::Open {
                    page: PAGE,
                    parent: 0,
                    size: [1280, 900],
                    profile: data.join("diagrams"),
                    url,
                    scripts: Vec::new(),
                })
                .map_err(OpenError::Failed)?;

            let deadline = Instant::now() + RENDER_TIMEOUT;
            loop {
                match session.next_tell(deadline) {
                    Ok(Tell::LoadFinished { page: PAGE }) => break,
                    Ok(Tell::Terminated { page: PAGE, .. } | Tell::Closed { page: PAGE }) => {
                        return Err(OpenError::Failed("Hidden renderer page closed".into()));
                    }
                    Ok(_) => {}
                    Err(why) => return Err(OpenError::Failed(why)),
                }
            }

            session
                .ask(&Ask::Run {
                    page: PAGE,
                    script: HOST_JS.to_owned(),
                })
                .map_err(OpenError::Failed)?;
            session
                .ask(&Ask::Run {
                    page: PAGE,
                    script: css_script(arto_frontend::STYLESHEET),
                })
                .map_err(OpenError::Failed)?;
            Ok(session)
        }

        pub(super) fn render(
            &mut self,
            job: &Job,
        ) -> Result<(egui::ColorImage, egui::Vec2), RenderError> {
            match job.key.kind {
                Kind::Mermaid if !self.mermaid_loaded => {
                    self.ask(&Ask::Run {
                        page: PAGE,
                        script: arto_frontend::MERMAID.to_owned(),
                    })
                    .map_err(RenderError::Broken)?;
                    self.mermaid_loaded = true;
                }
                Kind::DisplayMath | Kind::InlineMath if !self.math_loaded => {
                    self.ask(&Ask::Run {
                        page: PAGE,
                        script: arto_frontend::MATH.to_owned(),
                    })
                    .map_err(RenderError::Broken)?;
                    self.math_loaded = true;
                }
                _ => {}
            }

            // Wake Chromium's offscreen paint/font pipeline only while rendering.
            self.ask(&Ask::Show {
                page: PAGE,
                on: true,
            })
            .map_err(RenderError::Broken)?;
            self.ask(&Ask::Run {
                page: PAGE,
                script: render_script(job),
            })
            .map_err(RenderError::Broken)?;

            let deadline = Instant::now() + RENDER_TIMEOUT;
            let reply = loop {
                match self.next_tell(deadline) {
                    Ok(Tell::Message { page: PAGE, text }) => {
                        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                            continue;
                        };
                        if value["id"].as_u64() != Some(job.id) {
                            continue;
                        }
                        break Ok(value);
                    }
                    Ok(Tell::Terminated { page: PAGE, .. } | Tell::Closed { page: PAGE }) => {
                        break Err(RenderError::Broken("Hidden renderer page crashed".into()));
                    }
                    Ok(_) => {}
                    Err(why) => break Err(RenderError::Broken(why)),
                }
            };

            let _ = self.ask(&Ask::Show {
                page: PAGE,
                on: false,
            });

            let value = reply?;
            if value["ok"].as_bool() != Some(true) {
                let reason = value["error"]
                    .as_str()
                    .unwrap_or("Rendering failed")
                    .to_owned();
                return Err(RenderError::Item(reason));
            }
            let width = value["width"].as_f64().unwrap_or(0.0) as f32;
            let height = value["height"].as_f64().unwrap_or(0.0) as f32;
            if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
                return Err(RenderError::Item(
                    "Rendered picture has invalid size".into(),
                ));
            }
            let encoded = value["png"]
                .as_str()
                .ok_or_else(|| RenderError::Item("Renderer returned no PNG data".into()))?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|e| RenderError::Item(format!("Invalid PNG base64: {e}")))?;
            let rgba = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                .map_err(|e| RenderError::Item(format!("Invalid PNG image: {e}")))?
                .into_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            );
            Ok((image, egui::vec2(width, height)))
        }

        pub(super) fn close(self) {
            let _ = self.ask(&Ask::Close { page: PAGE });
            let _ = self.stream.shutdown(Shutdown::Both);
        }

        fn ask(&self, ask: &Ask) -> Result<(), String> {
            let mut line = Vec::new();
            tsumugi_cef::write(&mut line, ask).map_err(|e| e.to_string())?;
            (&self.stream)
                .write_all(&line)
                .map_err(|e| format!("Chromium socket write failed: {e}"))
        }

        fn next_tell(&mut self, deadline: Instant) -> Result<Tell, String> {
            loop {
                if let Some(tell) = self.pending.pop_front() {
                    return Ok(tell);
                }
                let remaining = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or_else(|| "Timed out waiting for diagram render".to_owned())?;
                self.stream
                    .set_read_timeout(Some(remaining))
                    .map_err(|e| e.to_string())?;
                let n = match pictures::receive(&self.stream, &mut self.buf, &mut self.files) {
                    Ok(0) => return Err("Chromium closed the connection".into()),
                    Ok(n) => n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        return Err("Timed out waiting for diagram render".into());
                    }
                    Err(e) => return Err(format!("Chromium read error: {e}")),
                };
                let told = self
                    .lines
                    .push::<Tell>(&self.buf[..n])
                    .map_err(|e| format!("Invalid Chromium message: {e}"))?;
                for tell in told {
                    match tell {
                        Tell::Picture { page, frame, .. } => {
                            let _ = self.files.pop_front();
                            let _ = self.ask(&Ask::Release { page, frame });
                        }
                        Tell::Navigating { question, url, .. } => {
                            // Only our own static data URL is ever allowed.
                            let _ = self.ask(&Ask::Navigate {
                                question,
                                allow: url == self.page_url,
                            });
                        }
                        Tell::Popup { question, .. } => {
                            let _ = self.ask(&Ask::Popup {
                                question,
                                place: None,
                            });
                        }
                        Tell::Downloading { question, .. } => {
                            let _ = self.ask(&Ask::Download {
                                question,
                                path: None,
                            });
                        }
                        other => self.pending.push_back(other),
                    }
                }
            }
        }
    }
}
