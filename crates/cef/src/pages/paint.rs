use super::*;
use std::os::unix::fs::FileExt;
use tsumugi_cef::pictures;

#[cfg(test)]
#[test]
fn only_the_matching_release_allows_a_buffer_to_be_written_again() {
    let mut pool = Pool::default();
    for id in 1..=3 {
        assert!(pool.write(id, [1, 1], &[0; 4]).is_some())
    }
    assert!(pool.write(4, [1, 1], &[0; 4]).is_none());
    assert!(!pool.release(7));
    assert!(pool.release(2));
    assert!(pool.write(5, [2, 1], &[0; 8]).is_some());
    assert!(!pool.release(2));
}

struct Slot {
    frame: Option<u64>,
    size: [i32; 2],
    file: std::fs::File,
    dirty: std::ops::Range<usize>,
}

#[derive(Default)]
struct Pool {
    slots: Vec<Slot>,
    pending: bool,
}

impl Pool {
    // CEF reports damage since its last paint. A slot can be several
    // paints behind, including while the compositor owns it.
    fn damage(&mut self, rows: std::ops::Range<usize>) {
        for slot in &mut self.slots {
            if slot.dirty.is_empty() {
                slot.dirty = rows.clone()
            } else {
                slot.dirty.start = slot.dirty.start.min(rows.start);
                slot.dirty.end = slot.dirty.end.max(rows.end);
            }
        }
    }
    fn write(&mut self, id: u64, size: [i32; 2], pixels: &[u8]) -> Option<&std::fs::File> {
        let len = pictures::bytes(size)?;
        // Retiring a slot drops our descriptor. The compositor still has
        // its own and the new allocation cannot alias it.
        self.slots.retain(|slot| slot.size == size);
        let index = self
            .slots
            .iter()
            .position(|s| s.frame.is_none())
            .unwrap_or(self.slots.len());
        if index == 3 {
            self.pending = true;
            return None;
        }
        if index == self.slots.len() {
            self.slots.push(Slot {
                frame: None,
                size,
                file: pictures::allocate(len).ok()?,
                dirty: 0..size[1] as usize,
            });
        }
        let slot = &mut self.slots[index];
        let stride = size[0] as usize * 4;
        let start = slot.dirty.start * stride;
        let end = slot.dirty.end * stride;
        slot.file
            .write_all_at(pixels.get(start..end)?, start as u64)
            .ok()?;
        slot.dirty = 0..0;
        slot.frame = Some(id);
        self.pending = false;
        Some(&slot.file)
    }
    fn release(&mut self, id: u64) -> bool {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.frame == Some(id)) {
            slot.frame = None;
            return std::mem::take(&mut self.pending);
        }
        false
    }
}

#[derive(Default)]
pub(super) struct View {
    pub size: [i32; 2],
    pub scale: i32,
    next: u64,
    pools: [Pool; 2],
}
impl View {
    pub fn new(size: [i32; 2]) -> Self {
        Self {
            size,
            scale: 1,
            ..Default::default()
        }
    }
    pub fn release(&mut self, id: u64) -> Option<PaintElementType> {
        if self.pools[0].release(id) {
            Some(PaintElementType::VIEW)
        } else if self.pools[1].release(id) {
            Some(PaintElementType::POPUP)
        } else {
            None
        }
    }
    fn rect(&self) -> Rect {
        let [width, height] = self.size.map(|v| (v / self.scale.max(1)).max(1));
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
}
wrap_render_handler! {
    struct Paint {
        own: Own,
    }
    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                *rect = self
                    .own
                    .with(|p| p.view.rect())
                    .unwrap_or_else(|| View::default().rect());
            }
        }
        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            info: Option<&mut ScreenInfo>,
        ) -> i32 {
            let Some(info) = info else { return 0 };
            self.own
                .with(|p| {
                    info.device_scale_factor = p.view.scale.max(1) as f32;
                    info.rect = p.view.rect();
                    info.available_rect = p.view.rect();
                    1
                })
                .unwrap_or(0)
        }
        fn on_text_selection_changed(
            &self,
            _browser: Option<&mut Browser>,
            text: Option<&CefString>,
            _range: Option<&Range>,
        ) {
            self.own.surface(tsumugi_cef::Surface::Selection(
                text.map(CefString::to_string).unwrap_or_default(),
            ));
        }
        fn start_dragging(
            &self,
            _browser: Option<&mut Browser>,
            data: Option<&mut DragData>,
            _allowed: DragOperationsMask,
            x: i32,
            y: i32,
        ) -> i32 {
            let Some(data) = data else { return 0 };
            let text = CefString::from(&data.fragment_text()).to_string();
            let url = CefString::from(&data.link_url()).to_string();
            if text.is_empty() && url.is_empty() {
                return 0;
            }
            self.own.surface(tsumugi_cef::Surface::Drag(
                tsumugi_cef::Content {
                    text,
                    url,
                    files: Vec::new(),
                },
                [x, y],
            ));
            1
        }
        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: i32) {
            if show == 0 {
                self.own.surface(tsumugi_cef::Surface::Popup(None));
            }
        }
        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let Some(r) = rect {
                self.own.surface(tsumugi_cef::Surface::Popup(Some([
                    r.x, r.y, r.width, r.height,
                ])));
            }
        }
        fn on_ime_composition_range_changed(
            &self,
            _browser: Option<&mut Browser>,
            selected: Option<&Range>,
            bounds: Option<&[Rect]>,
        ) {
            let bounds = bounds.unwrap_or_default();
            let pos = selected.map_or(0, |r| r.to as usize);
            if let Some(r) = bounds.get(pos).or_else(|| bounds.last()) {
                let x = if pos >= bounds.len() {
                    r.x + r.width
                } else {
                    r.x
                };
                self.own
                    .surface(tsumugi_cef::Surface::Caret([x, r.y, 1, r.height]));
            }
        }
        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            kind: PaintElementType,
            dirty: Option<&[Rect]>,
            buffer: *const u8,
            width: i32,
            height: i32,
        ) {
            let size = [width, height];
            let Some(len) = pictures::bytes(size) else {
                return;
            };
            if buffer.is_null() {
                return;
            }
            // SAFETY: CEF supplies a complete BGRA bitmap until on_paint returns.
            let pixels = unsafe { std::slice::from_raw_parts(buffer, len as usize) };
            self.own.with(|p| {
                if !p.shown {
                    return;
                }
                let popup = kind == PaintElementType::POPUP;
                let view = &mut p.view;
                view.next += 1;
                let frame = view.next;
                let pool = &mut view.pools[popup as usize];
                if let Some(rects) = dirty.filter(|r| !r.is_empty()) {
                    for rect in rects {
                        let start = rect.y.clamp(0, height) as usize;
                        let end = rect.y.saturating_add(rect.height).clamp(0, height) as usize;
                        pool.damage(start..end);
                    }
                } else {
                    pool.damage(0..height as usize)
                }
                if let Some(file) = pool.write(frame, size, pixels) {
                    self.own.link.picture(
                        file,
                        &Tell::Picture {
                            page: self.own.page,
                            frame,
                            size,
                            popup,
                        },
                    );
                }
            });
        }
    }
}
pub(super) fn handler(own: Own) -> RenderHandler {
    Paint::new(own)
}

pub(super) fn input(host: &BrowserHost, event: tsumugi_cef::Input) {
    use tsumugi_cef::{Input, Mouse};
    match event {
        Input::Reply { .. } => {}
        Input::Drag(event) => drag(host, event),
        Input::Commit(text) => host.ime_commit_text(Some(&CefString::from(text.as_str())), None, 0),
        Input::Preedit { text, caret } => {
            if text.is_empty() {
                host.ime_cancel_composition();
                return;
            }
            let line = CompositionUnderline {
                range: Range {
                    from: 0,
                    to: text.encode_utf16().count() as u32,
                },
                color: 0xff000000,
                style: CompositionUnderlineStyle::SOLID,
                ..Default::default()
            };
            host.ime_set_composition(
                Some(&CefString::from(text.as_str())),
                Some(&[line]),
                None,
                Some(&Range {
                    from: caret,
                    to: caret,
                }),
            );
        }
        Input::Mouse {
            at: [x, y],
            modifiers,
            action,
        } => {
            let mouse = MouseEvent { x, y, modifiers };
            match action {
                Mouse::Move { leave } => host.send_mouse_move_event(Some(&mouse), leave.into()),
                Mouse::Wheel([dx, dy]) => host.send_mouse_wheel_event(Some(&mouse), dx, dy),
                Mouse::Click { button, up, count } => {
                    let button = match button {
                        1 => MouseButtonType::LEFT,
                        2 => MouseButtonType::MIDDLE,
                        3 => MouseButtonType::RIGHT,
                        8 => MouseButtonType::BACK,
                        9 => MouseButtonType::FORWARD,
                        _ => return,
                    };
                    host.send_mouse_click_event(Some(&mouse), button, up.into(), count);
                }
            }
        }
        Input::Key {
            up,
            modifiers,
            native,
            code,
            text,
        } => {
            if !up && let Some(command) = dialogs::zoom(code, modifiers) {
                host.zoom(command);
                return;
            }
            if !up && code == 27 && host.is_fullscreen() != 0 {
                host.exit_fullscreen(1);
                return;
            }
            let ch = text.encode_utf16().next().unwrap_or_default();
            let mut event = KeyEvent {
                type_: if up {
                    KeyEventType::KEYUP
                } else {
                    KeyEventType::RAWKEYDOWN
                },
                modifiers,
                windows_key_code: code,
                native_key_code: native,
                character: ch,
                unmodified_character: ch,
                is_system_key: ((modifiers & 8) != 0).into(),
                ..Default::default()
            };
            host.send_key_event(Some(&event));
            if !up && modifiers & (4 | 8 | 128) == 0 {
                event.type_ = KeyEventType::CHAR;
                for unit in text.encode_utf16() {
                    event.character = unit;
                    event.unmodified_character = unit;
                    event.windows_key_code = unit.into();
                    host.send_key_event(Some(&event));
                }
            }
        }
    }
}

fn drag(host: &BrowserHost, event: tsumugi_cef::Drag) {
    use tsumugi_cef::Drag;
    let copy = DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_COPY);
    let mouse = |[x, y]: [i32; 2]| MouseEvent { x, y, modifiers: 0 };
    match event {
        Drag::Enter(content, at) => {
            let Some(mut data) = drag_data_create() else {
                return;
            };
            if !content.text.is_empty() {
                data.set_fragment_text(Some(&CefString::from(content.text.as_str())))
            }
            if !content.url.is_empty() {
                data.set_link_url(Some(&CefString::from(content.url.as_str())))
            }
            for name in content.files {
                data.add_file(Some(&CefString::from(name.as_str())), None)
            }
            host.drag_target_drag_enter(Some(&mut data), Some(&mouse(at)), copy);
        }
        Drag::Over(at) => host.drag_target_drag_over(Some(&mouse(at)), copy),
        Drag::Leave => host.drag_target_drag_leave(),
        Drag::Drop(at) => host.drag_target_drop(Some(&mouse(at))),
        Drag::End([x, y], ok) => {
            host.drag_source_ended_at(x, y, if ok { copy } else { Default::default() });
            host.drag_source_system_drag_ended();
        }
    }
}

#[test]
fn a_reused_slot_gets_every_row_changed_since_its_previous_picture() {
    use std::os::unix::fs::FileExt;
    let mut pool = Pool::default();
    pool.write(1, [1, 3], &[1; 12]).unwrap();
    pool.damage(1..2);
    pool.write(2, [1, 3], &[2; 12]).unwrap();
    pool.release(1);
    pool.damage(2..3);
    let file = pool.write(3, [1, 3], &[3; 12]).unwrap();
    let mut bytes = [0; 12];
    file.read_exact_at(&mut bytes, 0).unwrap();
    assert_eq!(bytes, [1, 1, 1, 1, 3, 3, 3, 3, 3, 3, 3, 3]);
}
