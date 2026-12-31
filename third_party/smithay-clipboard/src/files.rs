use std::cell::Cell;
use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use sctk::data_device_manager::data_offer::DragOffer;
use sctk::reexports::calloop::timer::{TimeoutAction, Timer};
use sctk::reexports::calloop::{LoopHandle, PostAction};
use sctk::reexports::client::Proxy;

use crate::state::{State, set_non_blocking};

pub(crate) const MIME: &str = "text/uri-list";

#[derive(Debug)]
pub enum Drag {
    Over { x: f64, y: f64 },
    Left,
    Dropped { x: f64, y: f64, uris: Vec<u8> },
}

pub(crate) type Listener = Arc<dyn Fn(Drag) + Send + Sync>;
static LISTENERS: LazyLock<Mutex<HashMap<usize, Listener>>> = LazyLock::new(Default::default);

/// Register the address of a wl_surface. No pointer is dereferenced.
pub fn listen_for_files(surface: usize, f: impl Fn(Drag) + Send + Sync + 'static) -> FileListener {
    LISTENERS.lock().unwrap().insert(surface, Arc::new(f));
    FileListener(surface)
}

#[must_use]
pub struct FileListener(usize);

impl Drop for FileListener {
    fn drop(&mut self) {
        LISTENERS.lock().unwrap().remove(&self.0);
    }
}

pub(crate) fn listener(surface: usize) -> Option<Listener> {
    LISTENERS.lock().unwrap().get(&surface).cloned()
}

// SCTK destroys offers on leave only when there was no drop.
pub(crate) struct Dropped(pub DragOffer);

impl Drop for Dropped {
    fn drop(&mut self) {
        if self.0.inner().is_alive() {
            self.0.destroy();
        }
    }
}

impl Dropped {
    pub(crate) fn read(self, handle: &LoopHandle<'static, State>, notify: Listener) {
        let Ok(pipe) = self.0.receive(MIME.into()) else {
            return;
        };
        if set_non_blocking(pipe.as_raw_fd()).is_err() {
            return;
        }

        let timer = Rc::new(Cell::new(None));
        let cancel = timer.clone();
        let mut uris = Vec::new();
        let Ok(reader) = handle.insert_source(pipe, move |_, file, state| {
            let mut buf = [0; 8192];
            match (&**file).read(&mut buf) {
                Ok(0) => {
                    if self.0.inner().is_alive() {
                        self.0.finish();
                        notify(Drag::Dropped {
                            x: self.0.x,
                            y: self.0.y,
                            uris: std::mem::take(&mut uris),
                        });
                    }
                }
                Ok(n) if uris.len() + n <= 8 * 1024 * 1024 => {
                    uris.extend_from_slice(&buf[..n]);
                    return PostAction::Continue;
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    return PostAction::Continue;
                }
                _ => {}
            }
            if let Some(token) = cancel.take() {
                state.loop_handle.remove(token);
            }
            PostAction::Remove
        }) else {
            return;
        };

        let deadline = Timer::from_duration(Duration::from_secs(5));
        match handle.insert_source(deadline, move |_, _, state| {
            state.loop_handle.remove(reader);
            TimeoutAction::Drop
        }) {
            Ok(token) => timer.set(Some(token)),
            Err(_) => handle.remove(reader),
        }
    }
}
