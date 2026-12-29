//! The program that runs Chromium, spoken to from this window.
use eframe::egui;
use std::{
    cell::Cell,
    collections::VecDeque,
    fs::File,
    io::{ErrorKind, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc,
};
use tsumugi_cef::{Ask, Lines, PageId, Tell, launch, pictures};

pub enum Heard {
    Told(Tell),
    Picture {
        page: PageId,
        frame: u64,
        size: [i32; 2],
        popup: bool,
        file: File,
    },
    /// The program ended, and every page with it.
    Gone,
}

pub struct Link {
    stream: UnixStream,
    next: Cell<PageId>,
    pub heard: mpsc::Receiver<Heard>,
}

/// Where Chromium keeps every profile's data, shared with the old window.
pub fn data() -> PathBuf {
    root().join("chromium")
}

pub fn root() -> PathBuf {
    tsumugi_model::paths::data_dir().join("tsumugi/browser")
}

/// Starts the program aside, as it takes a moment.
pub fn start(ctx: &egui::Context) -> mpsc::Receiver<Result<Link, String>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(open(&ctx));
        ctx.request_repaint();
    });
    rx
}

fn open(ctx: &egui::Context) -> Result<Link, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("Pages are drawn on Wayland only in this window".into());
    }
    let given = std::env::var_os("CEF_PATH").map(PathBuf::from);
    let runtime = tsumugi_cef::find(given.as_deref(), &tsumugi_model::paths::data_dir())
        .ok_or("CEF is not installed")?;
    // The scale of each page is told once it is drawn.
    let start = || launch::start(&runtime, &data(), 1, true, false);
    let stream = start()
        // The one asked to take the window on can have been leaving.
        .or_else(|error| match error.kind() {
            ErrorKind::ConnectionRefused => start(),
            _ => Err(error),
        })
        .map_err(|error| format!("Chromium did not start: {error}"))?;
    let from = stream.try_clone().map_err(|error| error.to_string())?;
    let (tx, heard) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("chromium".into())
        .spawn(move || listen(&from, &tx, &ctx))
        .map_err(|error| error.to_string())?;
    Ok(Link {
        stream,
        next: Cell::new(1),
        heard,
    })
}

fn listen(from: &UnixStream, tx: &mpsc::Sender<Heard>, ctx: &egui::Context) {
    let (mut lines, mut files) = (Lines::default(), VecDeque::new());
    let mut bytes = vec![0; 64 * 1024];
    loop {
        let told = match pictures::receive(from, &mut bytes, &mut files) {
            Ok(0) => break,
            Ok(n) => lines.push::<Tell>(&bytes[..n]),
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let Ok(told) = told else { break };
        for tell in told {
            let heard = match tell {
                Tell::Picture {
                    page,
                    frame,
                    size,
                    popup,
                } => match files.pop_front() {
                    Some(file) => Heard::Picture {
                        page,
                        frame,
                        size,
                        popup,
                        file,
                    },
                    None => continue,
                },
                tell => Heard::Told(tell),
            };
            if tx.send(heard).is_err() {
                return;
            }
        }
        ctx.request_repaint();
    }
    let _ = tx.send(Heard::Gone);
    ctx.request_repaint();
}

impl Link {
    /// A name no page of the link has had.
    pub fn name(&self) -> PageId {
        self.next.replace(self.next.get() + 1)
    }

    pub fn ask(&self, ask: &Ask) {
        // One that ended is seen where its messages are read.
        let mut line = Vec::new();
        if tsumugi_cef::write(&mut line, ask).is_ok() {
            let _ = (&self.stream).write_all(&line);
        }
    }

    pub fn send(&self, ask: &Ask, file: &File) {
        if pictures::send(&self.stream, file, ask).is_err() {
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The reader holds the socket too.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}
