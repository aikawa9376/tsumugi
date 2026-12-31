//! winit doesn't forward Wayland data-device events to egui.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use smithay_clipboard::{Drag, FileListener, listen_for_files};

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

pub(super) struct Receiver {
    _listener: FileListener,
    changes: mpsc::Receiver<Drag>,
    hover: Option<egui::Pos2>,
}

impl Receiver {
    pub(super) fn start(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let ctx = cc.egui_ctx.clone();
        let (tx, changes) = mpsc::channel();
        let listener = listen_for_files(window.surface.as_ptr() as usize, move |drag| {
            if tx.send(drag).is_ok() {
                ctx.request_repaint();
            }
        });
        Some(Self {
            _listener: listener,
            changes,
            hover: None,
        })
    }

    pub(super) fn input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let mut position = self.hover;
        for change in self.changes.try_iter() {
            match change {
                Drag::Over { x, y } => {
                    self.hover = Some(egui::pos2(x as f32, y as f32));
                    position = self.hover;
                }
                Drag::Left => {
                    self.hover = None;
                    position = None;
                    raw.events.push(egui::Event::PointerGone);
                }
                Drag::Dropped { x, y, uris } => {
                    for file in paths(&uris) {
                        raw.dropped_files.push(Arc::new(LocalFile(file)));
                    }
                    position = Some(egui::pos2(x as f32, y as f32));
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
