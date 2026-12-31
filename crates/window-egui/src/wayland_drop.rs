//! winit doesn't forward Wayland data-device events to egui.
use std::{
    fs::File,
    io::Read,
    os::fd::{AsFd, OwnedFd},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use eframe::egui;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use rustix::{
    event::{PollFd, PollFlags, poll},
    pipe::{PipeFlags, pipe_with},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::{Backend, WaylandError},
    delegate_noop, event_created_child,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};

const URI_LIST: &str = "text/uri-list";

fn paths(bytes: &[u8]) -> Vec<PathBuf> {
    bytes
        .split(|b| *b == b'\n')
        .filter_map(|line| {
            let uri = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
            let url = url::Url::parse(uri).ok()?;
            (url.scheme() == "file").then(|| url.to_file_path().ok())?
        })
        .collect()
}

#[derive(Debug)]
struct LocalFile(PathBuf);
impl egui::DroppedFile for LocalFile {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

enum Change {
    Hover(Option<egui::Pos2>),
    Files(egui::Pos2, Vec<PathBuf>),
}

pub(super) struct Receiver {
    stop: Option<OwnedFd>,
    worker: Option<thread::JoinHandle<()>>,
    changes: mpsc::Receiver<Change>,
    hover: Option<egui::Pos2>,
}

impl Receiver {
    pub(super) fn start(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let (wake, stop) = pipe_with(PipeFlags::CLOEXEC).ok()?;
        let (tx, changes) = mpsc::channel();
        let mut state = State {
            surface: window.surface.as_ptr() as usize,
            ctx: cc.egui_ctx.clone(),
            tx,
            manager: None,
            seats: Vec::new(),
            drag: None,
            transfer: None,
        };
        // SAFETY: App owns this receiver. Its destructor joins the queue thread
        // before eframe tears down the window and winit's display.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let worker = thread::Builder::new()
            .name("wayland-drop".into())
            .spawn(move || {
                state.run(Connection::from_backend(backend), wake);
            })
            .ok()?;
        Some(Self {
            stop: Some(stop),
            worker: Some(worker),
            changes,
            hover: None,
        })
    }

    pub(super) fn input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let mut position = self.hover;
        for change in self.changes.try_iter() {
            match change {
                Change::Hover(pos) => {
                    self.hover = pos;
                    position = pos;
                    if pos.is_none() {
                        raw.events.push(egui::Event::PointerGone);
                    }
                }
                Change::Files(pos, files) => {
                    for file in files {
                        raw.dropped_files.push(Arc::new(LocalFile(file)));
                    }
                    position = Some(pos);
                    ctx.request_repaint();
                    break;
                }
            }
        }
        if self.hover.is_some() {
            raw.hovered_files.push(egui::HoveredFile {
                path: None,
                mime: URI_LIST.into(),
            });
        }
        // Surface coordinates already account for the compositor's scale.
        if let Some(pos) = position {
            raw.events
                .push(egui::Event::PointerMoved(pos / ctx.zoom_factor()));
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct State {
    surface: usize,
    ctx: egui::Context,
    tx: mpsc::Sender<Change>,
    manager: Option<WlDataDeviceManager>,
    seats: Vec<(u32, WlSeat, Option<WlDataDevice>)>,
    drag: Option<Drag>,
    transfer: Option<Transfer>,
}

struct Drag {
    offer: WlDataOffer,
    pos: egui::Pos2,
}

impl Drop for Drag {
    fn drop(&mut self) {
        self.offer.destroy();
    }
}

struct Transfer {
    drag: Drag,
    file: File,
    bytes: Vec<u8>,
    deadline: Instant,
}

impl State {
    fn send(&self, change: Change) {
        if self.tx.send(change).is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn run(&mut self, conn: Connection, wake: OwnedFd) {
        let mut queue = conn.new_event_queue();
        let _registry = conn.display().get_registry(&queue.handle(), ());
        while queue.dispatch_pending(self).is_ok() {
            let interest = match conn.flush() {
                Ok(()) => PollFlags::IN,
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    PollFlags::IN | PollFlags::OUT
                }
                Err(_) => break,
            };
            let Some(guard) = conn.prepare_read() else {
                continue;
            };
            let mut fds = vec![
                PollFd::new(&wake, PollFlags::IN),
                PollFd::from_borrowed_fd(guard.connection_fd(), interest),
            ];
            let timeout = self.transfer.as_ref().map(|t| {
                fds.push(PollFd::new(&t.file, PollFlags::IN));
                t.deadline
                    .saturating_duration_since(Instant::now())
                    .try_into()
                    .unwrap()
            });
            match poll(&mut fds, timeout.as_ref()) {
                Err(rustix::io::Errno::INTR) => continue,
                Err(_) => break,
                Ok(_) if !fds[0].revents().is_empty() => break,
                _ => {}
            }
            let ready = fds.get(2).is_some_and(|fd| !fd.revents().is_empty());
            if fds[1].revents().intersects(PollFlags::ERR | PollFlags::HUP) {
                break;
            }
            if !fds[1].revents().contains(PollFlags::IN) {
                drop(guard);
            } else {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
            self.receive(ready);
        }
    }

    fn receive(&mut self, ready: bool) {
        if let Some(mut t) = self.transfer.take() {
            if Instant::now() >= t.deadline {
                return;
            }
            if !ready {
                self.transfer = Some(t);
                return;
            }
            let mut buf = [0; 8192];
            match t.file.read(&mut buf) {
                Ok(0) => {
                    t.drag.offer.finish();
                    let files = paths(&t.bytes);
                    if !files.is_empty() {
                        self.send(Change::Files(t.drag.pos, files));
                    }
                }
                Ok(n) if t.bytes.len() + n <= 8 * 1024 * 1024 => {
                    t.bytes.extend_from_slice(&buf[..n]);
                    self.transfer = Some(t);
                }
                _ => {}
            }
        }
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: WlDataDeviceManager);

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_data_device_manager" && version >= 3 => {
                state.manager = Some(registry.bind(name, 3, qh, ()));
            }
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_seat" => {
                state
                    .seats
                    .push((name, registry.bind(name, version.min(5), qh, ()), None));
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(i) = state.seats.iter().position(|s| s.0 == name) {
                    let (_, seat, device) = state.seats.swap_remove(i);
                    if let Some(device) = device {
                        device.release();
                    }
                    if seat.version() >= 5 {
                        seat.release();
                    }
                }
            }
            _ => return,
        }
        if let Some(manager) = &state.manager {
            for (_, seat, device) in &mut state.seats {
                device.get_or_insert_with(|| manager.get_data_device(seat, qh, ()));
            }
        }
    }
}

impl Dispatch<WlDataOffer, AtomicBool> for State {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        uri: &AtomicBool,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && mime_type == URI_LIST
        {
            uri.store(true, Ordering::Relaxed);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, AtomicBool::new(false))
    ]);

    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event;
        match event {
            Event::Selection { id: Some(offer) } => offer.destroy(),
            Event::Enter {
                serial,
                surface,
                x,
                y,
                id: Some(offer),
            } => {
                if surface.id().as_ptr() as usize != state.surface
                    || !offer
                        .data::<AtomicBool>()
                        .is_some_and(|u| u.load(Ordering::Relaxed))
                {
                    offer.destroy();
                    return;
                }
                offer.set_actions(DndAction::Copy, DndAction::Copy);
                offer.accept(serial, Some(URI_LIST.into()));
                let pos = egui::pos2(x as f32, y as f32);
                state.drag = Some(Drag { offer, pos });
                state.send(Change::Hover(Some(pos)));
            }
            Event::Motion { x, y, .. } => {
                if let Some(drag) = &mut state.drag {
                    let pos = egui::pos2(x as f32, y as f32);
                    drag.pos = pos;
                    state.send(Change::Hover(Some(pos)));
                }
            }
            Event::Leave => {
                if state.drag.take().is_some() {
                    state.send(Change::Hover(None));
                }
            }
            Event::Drop => {
                if let Some(drag) = state.drag.take() {
                    state.send(Change::Hover(None));
                    if let Ok((read, write)) = pipe_with(PipeFlags::CLOEXEC) {
                        drag.offer.receive(URI_LIST.into(), write.as_fd());
                        state.transfer = Some(Transfer {
                            drag,
                            file: read.into(),
                            bytes: Vec::new(),
                            deadline: Instant::now() + Duration::from_secs(5),
                        });
                    }
                }
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_preserves_local_paths_in_order() {
        let list = b"# comment\r\nfile:///tmp/a%20b\r\n\r\nhttps://example.org/a\r\nfile://server/tmp/x\r\nfile://localhost/tmp/%E6%97%A5%23.txt\r\n";
        assert_eq!(
            paths(list),
            [PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/日#.txt")]
        );
    }

    #[test]
    fn a_single_file_needs_no_final_newline() {
        assert_eq!(paths(b"file:///tmp/a+b"), [PathBuf::from("/tmp/a+b")]);
    }
}

#[cfg(test)]
mod drag_tests {
    use super::*;

    #[test]
    fn drop_uses_surface_coordinates_and_clears_hover() {
        let ctx = egui::Context::default();
        let (tx, changes) = mpsc::channel();
        let mut receiver = Receiver {
            _listener: smithay_clipboard::listen_for_files(42, |_| {}),
            changes,
            hover: None,
        };
        tx.send(Drag::Over { x: 20., y: 30. }).unwrap();
        let mut raw = egui::RawInput::default();
        receiver.input(&ctx, &mut raw);
        assert_eq!(raw.hovered_files.len(), 1);
        tx.send(Drag::Left).unwrap();
        tx.send(Drag::Dropped {
            x: 80.,
            y: 120.,
            uris: b"file:///tmp/a".to_vec(),
        })
        .unwrap();
        let mut raw = egui::RawInput::default();
        receiver.input(&ctx, &mut raw);
        assert!(raw.hovered_files.is_empty());
        assert_eq!(raw.dropped_files[0].path(), Path::new("/tmp/a"));
        assert!(
            matches!(raw.events.last(), Some(egui::Event::PointerMoved(p)) if *p == egui::pos2(80., 120.))
        );
    }
}
