//! The program that runs Chromium: finding it, starting it and the socket it
//! is spoken to over. All of it is on GTK's thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use tsumugi_cef::{Ask, CONNECT, DATA, Lines, PROTOCOL, PageId, Runtime, SCALE, Tell};

use super::popup::Popup;
use super::{Page, Placed, Profile};

/// How long the program is given to start. It takes less than a second, and
/// the window waits for it.
const START_WITHIN: Duration = Duration::from_secs(10);
/// How long the program running already is given to take the window on, once
/// it was asked to.
const TAKEN_ON_WITHIN: Duration = Duration::from_secs(2);

/// Chromium for one data directory, started again when it ended.
pub(in crate::browser::engine) struct Chromium {
    runtime: Runtime,
    data: PathBuf,
    link: RefCell<Option<Rc<Link>>>,
}

impl Chromium {
    /// Chromium keeping its data beside that of `profile`, started, or why
    /// this window has none.
    pub fn start(profile: &Profile) -> Result<Rc<Self>, String> {
        let chromium = Rc::new(Self {
            runtime: Self::installed()?,
            data: data(profile),
            link: RefCell::default(),
        });
        chromium.link()?;
        Ok(chromium)
    }

    /// The CEF this window can draw pages with, or why it can not.
    pub fn installed() -> Result<Runtime, String> {
        let display = gtk::gdk::Display::default().ok_or("no desktop display")?;
        if !matches!(
            display.type_().name(),
            "GdkX11Display" | "GdkWaylandDisplay"
        ) {
            return Err("unsupported display backend".into());
        }
        let given = std::env::var_os("CEF_PATH").filter(|path| !path.is_empty());
        tsumugi_cef::find(given.as_deref().map(Path::new), &crate::paths::data_dir())
            .ok_or_else(|| "CEF is not installed".into())
    }

    /// Where Chromium keeps the data of `profile`: directly under its data
    /// directory, as it wants its profiles.
    pub fn profile(&self, profile: &Profile) -> PathBuf {
        self.data
            .join(profile.directory.file_name().unwrap_or_default())
    }

    /// The program running, started when none is.
    pub(super) fn link(&self) -> Result<Rc<Link>, String> {
        let running = self.link.borrow().clone().filter(|link| link.open.get());
        if let Some(link) = running {
            return Ok(link);
        }
        let stream = start(&self.runtime, &self.data)
            // The one asked to take the window on can have been leaving.
            .or_else(|error| match error.kind() {
                ErrorKind::ConnectionRefused => start(&self.runtime, &self.data),
                _ => Err(error),
            })
            .map_err(|error| format!("Chromium did not start: {error}"))?;
        let link = Link::over(stream).map_err(|error| error.to_string())?;
        *self.link.borrow_mut() = Some(link.clone());
        Ok(link)
    }
}

fn data(profile: &Profile) -> PathBuf {
    profile.directory.with_file_name("chromium")
}

/// How many device pixels GTK draws a pixel of the window with. X11 has one
/// number for all its screens.
fn scale() -> i32 {
    gtk::gdk::Display::default()
        .and_then(|display| display.monitor(0))
        .map_or(1, |monitor| monitor.scale_factor().max(1))
}

/// Start the program and wait until Chromium runs.
fn start(runtime: &Runtime, data: &Path) -> std::io::Result<UnixStream> {
    std::fs::create_dir_all(data)?;
    // Only this user can reach the socket in it.
    let place = tempfile::Builder::new().prefix("tsumugi-cef-").tempdir()?;
    let socket = place.path().join("window.sock");
    let listener = UnixListener::bind(&socket)?;
    listener.set_nonblocking(true)?;
    let mut child = Command::new(runtime.program())
        .arg(format!("--{CONNECT}={}", socket.display()))
        .arg(format!("--{DATA}={}", data.display()))
        .arg(format!("--{SCALE}={}", scale()))
        .env("GDK_BACKEND", if wayland() { "wayland" } else { "x11" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(if tracing::enabled!(tracing::Level::DEBUG) {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .spawn()?;
    let mut handed_over = None;
    let connected = accept(&listener, wayland(), || {
        // One that hands the window to the program of another window ends
        // well, and that one connects.
        match child.try_wait()? {
            Some(status) if !status.success() => {
                Err(std::io::Error::other(format!("it ended with {status}")))
            }
            Some(_) if handed_over.get_or_insert_with(Instant::now).elapsed() > TAKEN_ON_WITHIN => {
                Err(ErrorKind::ConnectionRefused.into())
            }
            _ => Ok(()),
        }
    });
    if connected.is_err() {
        let _ = child.kill();
    }
    // It can outlive this window, serving another.
    std::thread::spawn(move || child.wait());
    connected
}

fn accept(
    listener: &UnixListener,
    wayland: bool,
    mut running: impl FnMut() -> std::io::Result<()>,
) -> std::io::Result<UnixStream> {
    let started = Instant::now();
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
        running()?;
        if started.elapsed() > START_WITHIN {
            return Err(ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(START_WITHIN))?;
    // The program says nothing more until it is asked for a page.
    let mut line = Vec::new();
    BufReader::with_capacity(1, &stream).read_until(b'\n', &mut line)?;
    stream.set_read_timeout(None)?;
    match serde_json::from_slice(&line) {
        Ok(Tell::Ready {
            protocol: PROTOCOL,
            wayland: backend,
        }) if backend == wayland => Ok(stream),
        Ok(Tell::Ready {
            protocol: PROTOCOL, ..
        }) => Err(std::io::Error::other(
            "Chromium is already using this data directory on the other display backend (X11 or Wayland)",
        )),
        _ => Err(std::io::Error::other(
            "it was built for another version of Tsumugi",
        )),
    }
}

/// What a name on the link stands for.
pub(super) enum Member {
    Page(Rc<Page>),
    Popup(Rc<Popup>),
    /// Asked to close. What it was placed in is held until it has.
    Closing {
        _place: Option<Placed>,
        _popup: Option<Rc<Popup>>,
    },
}

/// A download running, which can outlast its page.
pub(super) struct Download {
    /// Whose events tell of its end.
    pub page: Rc<Page>,
    pub url: String,
    pub path: PathBuf,
}

impl Download {
    fn ended(self, ok: bool) {
        (self.page.events.download_finished)(self.url, Some(self.path), ok);
    }
}

/// The socket to the program.
pub(super) struct Link {
    stream: UnixStream,
    open: Cell<bool>,
    next: Cell<PageId>,
    // Not borrowed while a page is told something, as it can close itself or
    // open another.
    members: RefCell<HashMap<PageId, Member>>,
    downloads: RefCell<HashMap<u64, Download>>,
}

impl Link {
    fn over(stream: UnixStream) -> std::io::Result<Rc<Self>> {
        let mut files = std::collections::VecDeque::new();
        let from = stream.try_clone()?;
        let fd = from.as_raw_fd();
        let link = Rc::new(Self {
            stream,
            open: Cell::new(true),
            next: Cell::new(1),
            members: RefCell::default(),
            downloads: RefCell::default(),
        });
        let weak = Rc::downgrade(&link);
        let mut lines = Lines::default();
        let mut bytes = vec![0; 64 * 1024];
        glib::source::unix_fd_add_local(
            fd,
            glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR,
            move |_, _| {
                let Some(link) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                // The socket is ready, so this does not wait.
                let told = match tsumugi_cef::pictures::receive(&from, &mut bytes, &mut files) {
                    Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
                    Ok(n) => lines.push::<Tell>(&bytes[..n]),
                    Err(error) if error.kind() == ErrorKind::Interrupted => Ok(Vec::new()),
                    Err(error) => Err(error),
                };
                match told {
                    Ok(told) => {
                        for tell in told {
                            if let Tell::Picture {
                                page,
                                frame,
                                size,
                                popup,
                            } = tell
                            {
                                if let Some(file) = files.pop_front() {
                                    link.picture(page, frame, size, popup, file)
                                }
                            } else {
                                link.told(tell);
                            }
                        }
                        glib::ControlFlow::Continue
                    }
                    Err(error) => {
                        tracing::warn!("the browser's Chromium ended: {error}");
                        link.ended();
                        glib::ControlFlow::Break
                    }
                }
            },
        );
        Ok(link)
    }

    /// A name no page of the link has had.
    pub fn name(&self) -> PageId {
        self.next.replace(self.next.get() + 1)
    }

    pub fn add(&self, page: PageId, member: Member) {
        self.members.borrow_mut().insert(page, member);
    }

    /// `download` runs under the name the program gave it.
    pub fn downloading(&self, name: u64, download: Download) {
        self.downloads.borrow_mut().insert(name, download);
    }

    pub fn paste(&self, ask: &Ask, file: &std::fs::File) {
        if tsumugi_cef::pictures::send(&self.stream, file, ask).is_err() {
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }

    pub fn ask(&self, ask: &Ask) {
        // The program reads whatever else it does, so this does not wait. One
        // that ended is seen where its messages are read.
        let mut line = Vec::new();
        if tsumugi_cef::write(&mut line, ask).is_ok() {
            let _ = (&self.stream).write_all(&line);
        }
    }

    /// Close `page` and the popups it opened, and keep `place` until it has
    /// closed.
    pub fn close(&self, page: PageId, place: Option<Placed>) {
        let popups: Vec<PageId> = self
            .members
            .borrow()
            .iter()
            .filter(|(_, member)| matches!(member, Member::Popup(popup) if popup.owner() == page))
            .map(|(name, _)| *name)
            .collect();
        for popup in popups {
            self.close(popup, None);
        }
        let mut members = self.members.borrow_mut();
        let popup = match members.remove(&page) {
            Some(Member::Popup(popup)) => {
                popup.hide();
                Some(popup)
            }
            Some(Member::Page(_)) => None,
            // Closing already, or gone.
            Some(closing) => {
                members.insert(page, closing);
                return;
            }
            None => return,
        };
        members.insert(
            page,
            Member::Closing {
                _place: place,
                _popup: popup,
            },
        );
        drop(members);
        self.ask(&Ask::Close { page });
    }

    fn told(&self, tell: Tell) {
        let page = match &tell {
            Tell::Picture { .. } | Tell::Ready { .. } => return,
            Tell::Downloaded { download, ok } => {
                let ended = self.downloads.borrow_mut().remove(download);
                if let Some(ended) = ended {
                    ended.ended(*ok);
                }
                return;
            }
            Tell::Surface { page, .. }
            | Tell::Address { page, .. }
            | Tell::Title { page, .. }
            | Tell::Navigating { page, .. }
            | Tell::Popup { page, .. }
            | Tell::NewWindow { page, .. }
            | Tell::LoadStarted { page }
            | Tell::LoadFinished { page }
            | Tell::Message { page, .. }
            | Tell::Evaluated { page, .. }
            | Tell::Made { page, .. }
            | Tell::Downloading { page, .. }
            | Tell::Focused { page }
            | Tell::Terminated { page, .. }
            | Tell::Closed { page } => *page,
        };
        let closed = matches!(tell, Tell::Closed { .. });
        enum To {
            Page(Rc<Page>),
            Popup(Rc<Popup>),
        }
        let to = match self.members.borrow().get(&page) {
            Some(Member::Page(page)) => Some(To::Page(page.clone())),
            Some(Member::Popup(popup)) => Some(To::Popup(popup.clone())),
            Some(Member::Closing { .. }) | None => None,
        };
        // Taken out before it is dropped, which can come back here.
        let gone = closed.then(|| self.members.borrow_mut().remove(&page));
        match to {
            Some(To::Page(page)) => page.told(tell),
            Some(To::Popup(popup)) => popup.told(tell),
            None => {
                // The page waits for an answer even while it closes.
                if let Tell::Navigating { question, .. } = tell {
                    self.ask(&Ask::Navigate {
                        question,
                        allow: false,
                    });
                } else if let Tell::Popup { question, .. } = tell {
                    self.ask(&Ask::Popup {
                        question,
                        place: None,
                    });
                } else if let Tell::Downloading { question, .. } = tell {
                    self.ask(&Ask::Download {
                        question,
                        path: None,
                    });
                }
            }
        }
        drop(gone);
    }

    /// The program ended, and every page with it.
    fn ended(&self) {
        self.open.set(false);
        for download in self.downloads.take().into_values() {
            download.ended(false);
        }
        let members = self.members.take();
        for member in members.values() {
            if let Member::Page(page) = member {
                page.lost();
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The reader holds the socket too, until it next looks.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn wayland() -> bool {
    gtk::gdk::Display::default().is_some_and(|d| d.type_().name() == "GdkWaylandDisplay")
}

impl Link {
    fn picture(&self, page: PageId, frame: u64, size: [i32; 2], popup: bool, file: std::fs::File) {
        let shown = match self.members.borrow().get(&page) {
            Some(Member::Page(p)) => p
                .place
                .borrow()
                .as_ref()
                .is_some_and(|(_, host)| host.present(frame, size, popup, &file)),
            Some(Member::Popup(p)) => p.host.present(frame, size, popup, &file),
            _ => false,
        };
        if !shown {
            self.ask(&Ask::Release { page, frame })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener() -> (tempfile::TempDir, UnixListener, PathBuf) {
        let place = tempfile::tempdir().unwrap();
        let socket = place.path().join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        (place, listener, socket)
    }

    #[test]
    fn a_program_that_ends_before_it_connects_is_not_waited_for() {
        let (_place, listener, _) = listener();
        let ended = accept(&listener, false, || Err(std::io::Error::other("it ended")));
        assert_eq!(ended.unwrap_err().to_string(), "it ended");
    }

    #[test]
    fn a_program_of_another_version_or_display_is_refused() {
        for (said, taken) in [
            (
                format!("{{\"tell\":\"ready\",\"protocol\":{PROTOCOL},\"wayland\":false}}\n"),
                true,
            ),
            // Its pages are of the other display.
            (
                format!("{{\"tell\":\"ready\",\"protocol\":{PROTOCOL},\"wayland\":true}}\n"),
                false,
            ),
            ("{\"tell\":\"ready\",\"protocol\":0}\n".into(), false),
            ("{\"tell\":\"something\"}\n".into(), false),
        ] {
            let (_place, listener, socket) = listener();
            let mut program = UnixStream::connect(socket).unwrap();
            program.write_all(said.as_bytes()).unwrap();
            assert_eq!(accept(&listener, false, || Ok(())).is_ok(), taken, "{said}");
        }
    }

    #[test]
    fn chromium_keeps_its_profiles_together_and_apart_from_webkit_s() {
        let profile = Profile {
            directory: "/data/tsumugi/browser/0a1b".into(),
            id: [0; 32],
        };
        assert_eq!(data(&profile), Path::new("/data/tsumugi/browser/chromium"));
    }
}
