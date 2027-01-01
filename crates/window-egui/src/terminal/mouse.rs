use super::*;
use felis_protocol::messages::{InputMods, MouseAction, MouseButton, MouseEvent, MouseProtocol};

/// Whether the pointer is over `r` and nothing is in front of it there: at the
/// edge of a panel egui counts it as in what is behind the panel too.
pub(super) fn under(ui: &egui::Ui, r: &egui::Response) -> bool {
    r.contains_pointer()
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|at| ui.ctx().layer_id_at(at) == Some(ui.layer_id()))
}

impl Entry {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pointer(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        id: Option<WindowId>,
        tab: &Tab,
        view: &ViewState,
        out: &mut Vec<Msg>,
        p: &Pane,
        size: Size,
    ) {
        let r = ui.interact(
            rect,
            ui.make_persistent_id("console"),
            egui::Sense::click_and_drag(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Terminal"));
        let cell = |pos| cell_at(rect, &size, pos);
        let under = under(ui, &r);
        if r.clicked() || r.drag_started() || (under && ui.input(|i| i.pointer.any_pressed())) {
            if let Some(id) = id {
                // The core knows whether the prompt or the program has the keys.
                out.push(Msg::WindowFocus(id));
            } else {
                out.push(Msg::FloatingFocus);
            }
        }
        let mods = ui.input(|i| i.modifiers);
        let scale = ui.ctx().pixels_per_point();
        let protocol = p.mouse_protocol();
        let tracking = protocol != MouseProtocol::Off;
        let mut reserved = false;
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let at = cell(pos);
            let (col, row) = (at.1 as usize, at.0 as usize);
            #[cfg(unix)]
            if let Some(gui) = self.editor.as_ref().filter(|g| g.ready()) {
                self.mouse.cancel(p);
                if r.clicked() {
                    gui.click(col, row);
                }
                if r.hovered() {
                    self.scroll +=
                        ui.input(|i| i.smooth_scroll_delta().y) / size.cell_height as f32;
                    let lines = self.scroll.trunc() as i32;
                    self.scroll -= lines as f32;
                    if lines != 0 {
                        gui.wheel(lines, col, row);
                    }
                }
                return;
            }
            if r.hovered() {
                self.scroll += ui.input(|i| i.smooth_scroll_delta().y) / size.cell_height as f32;
                let lines = self.scroll.trunc() as i32;
                self.scroll -= lines as f32;
                // The rows a wheel passes during a selection are not kept for it.
                if lines != 0 && self.mouse.local.is_none() {
                    self.selection = None;
                    if let Some(reader) = &self.reader {
                        reader.scroll(lines, p)
                    } else if tracking && !mods.shift {
                        self.display.trail.record_input();
                        let button = if lines > 0 {
                            MouseButton::WheelUp
                        } else {
                            MouseButton::WheelDown
                        };
                        let wheel = event(
                            rect,
                            size,
                            scale,
                            pos,
                            mods,
                            Some(button),
                            MouseAction::Press,
                        );
                        for _ in 0..lines.unsigned_abs().min(200) {
                            p.mouse(wheel);
                        }
                    } else if mods.shift {
                        p.scroll(lines);
                    } else {
                        self.display.trail.record_input();
                        p.wheel(lines, col, row)
                    }
                }
            }
            if (r.clicked() || r.is_pointer_button_down_on())
                && matches!(tab, Tab::Session(..))
                && !self.reader.as_ref().is_some_and(|r| r.snapshot)
            {
                let point = (pos - rect.min) * scale;
                let picture = self.images.at(&self.display.images, point, r.clicked());
                reserved = picture.is_some();
                if r.clicked()
                    && let Some((pic, top)) = picture
                    && let Some(target) = tsumugi_core::console::picture::target(
                        tab,
                        pic.shows(),
                        [pic.width, pic.height],
                        top / self.display.cell_px().1,
                        view.hosts.whole(tab.environment()),
                        |rows| {
                            let screen = p.screen();
                            rows.filter_map(|i| screen.lines.get(i).map(tsumugi_term::Line::text))
                                .collect()
                        },
                        |copies| {
                            tsumugi_term::picture::closest_rgba(
                                pic.width, pic.height, &pic.rgba, copies,
                            )
                        },
                    )
                {
                    if let tsumugi_core::content::Tab::Drawn { id, .. } = &target {
                        let Some(url) =
                            tsumugi_term::picture::rgba_url(pic.width, pic.height, &pic.rgba)
                        else {
                            return;
                        };
                        crate::viewers::keep_drawn(ui.ctx(), *id, url);
                    }
                    self.mouse.cancel(p);
                    out.push(Msg::LightboxOpen(target));
                    return;
                }
            }
            if let Some(reader) = &self.reader {
                self.mouse.cancel(p);
                if r.clicked() && tracking {
                    reader.click(p, col, row);
                }
                return;
            }
            if r.hovered()
                && let Some(shape) = p.pointer_shape()
            {
                ui.ctx().set_cursor_icon(icon(&shape));
            }
        }
        let at = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|_| {
                (r.hovered() || r.is_pointer_button_down_on())
                    && (mods.command || mods.ctrl)
                    && (!tracking || mods.shift)
            })
            .map(cell);
        self.hover.update(
            at,
            self.display.previous.as_ref().map(|f| &f.screen),
            view,
            tab,
            r.clicked(),
        );
        if let Some((hit, target)) = &self.hover.current {
            reserved = true;
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if r.clicked()
                && let Some(msg) = target.open(tab, &hit.text, mods.shift)
            {
                self.mouse.cancel(p);
                out.push(msg);
                return;
            }
        }
        if self.reader.is_some() || ui.ctx().current_pass_index() != 0 || !ui.input(|i| i.focused) {
            return;
        }
        let inside = under || r.is_pointer_button_down_on() || r.clicked();
        if !inside && self.mouse.local.is_none() && self.mouse.held.is_empty() {
            self.mouse.leave();
            return;
        }
        let events = ui.input(|i| events(&i.events, drags(protocol)));
        let frame = self.display.previous.as_ref();
        let viewport = frame.map_or(0, |f| f.viewport);
        for input in events {
            match input {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let button = match button {
                        egui::PointerButton::Primary => MouseButton::Left,
                        egui::PointerButton::Secondary => MouseButton::Right,
                        egui::PointerButton::Middle => MouseButton::Middle,
                        _ => continue,
                    };
                    if pressed {
                        if !inside || !rect.contains(pos) {
                            continue;
                        }
                        let left = button == MouseButton::Left;
                        if forward(tracking, button, modifiers.shift, reserved) {
                            self.selection = None;
                            let press = event(
                                rect,
                                size,
                                scale,
                                pos,
                                modifiers,
                                Some(button),
                                MouseAction::Press,
                            );
                            self.display.trail.record_input();
                            self.mouse.held.push(button);
                            self.mouse.send(p, press);
                        } else if left {
                            if !modifiers.shift || modifiers.alt {
                                self.selection = None;
                            }
                            self.mouse.local = Some((cell(pos), viewport, modifiers));
                        }
                    } else if self.mouse.held.contains(&button) {
                        self.display.trail.record_input();
                        self.mouse.held.retain(|b| *b != button);
                        self.mouse.send(
                            p,
                            event(
                                rect,
                                size,
                                scale,
                                pos,
                                modifiers,
                                Some(button),
                                MouseAction::Release,
                            ),
                        );
                        if !rect.contains(pos) {
                            self.mouse.leave();
                        }
                    } else if button == MouseButton::Left
                        && let Some((origin, start, keys)) = self.mouse.local.take()
                    {
                        self.mouse.next_scroll = None;
                        if keys.shift
                            && r.clicked()
                            && let Some(mark) = self.selection.as_mut()
                        {
                            mark.extend(cell(pos), viewport);
                        } else if (r.double_clicked() || r.triple_clicked())
                            && let Some(f) = frame
                        {
                            self.selection = selection::Mark::click(
                                &f.screen,
                                viewport,
                                cell(pos),
                                r.triple_clicked(),
                            );
                        } else if !r.clicked() {
                            self.selection
                                .get_or_insert_with(|| {
                                    selection::Mark::new(origin, start, keys.alt)
                                })
                                .extend(cell(pos), viewport);
                        }
                        if let Some(text) = self.copied() {
                            ui.ctx().copy_text(text);
                        }
                    }
                }
                egui::Event::PointerGone => self.mouse.leave(),
                egui::Event::PointerMoved(pos) => {
                    // The pinned felis reports motion without a button as a
                    // drag with the left one (32 rather than xterm's 35), so
                    // pointing at a program would select in it.
                    let Some(button) = self.mouse.held.last().copied() else {
                        self.mouse.leave();
                        continue;
                    };
                    if self.mouse.local.is_some() || mods.shift || !drags(protocol) {
                        continue;
                    }
                    // A drag that leaves the grid goes on along its edge.
                    let moved = event(
                        rect,
                        size,
                        scale,
                        pos,
                        mods,
                        Some(button),
                        MouseAction::Drag,
                    );
                    if self.mouse.update(moved) {
                        self.display.trail.record_input();
                        p.mouse(moved);
                    }
                }
                _ => {}
            }
        }
        if let Some((origin, start, keys)) = self.mouse.local
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
            && let Some(frame) = frame
            && (r.dragged() || !rect.contains(pos))
        {
            if r.drag_started() {
                self.selection = None;
            }
            let mark = self
                .selection
                .get_or_insert_with(|| selection::Mark::new(origin, start, keys.alt));
            mark.extend(cell(pos), viewport);
            let history = frame
                .viewport_max
                .saturating_sub(u32::from(frame.screen.rows()));
            let direction = if pos.y < rect.top() && viewport < history {
                1
            } else if pos.y > rect.bottom() && viewport > 0 {
                -1
            } else {
                self.mouse.next_scroll = None;
                return;
            };
            let now = Instant::now();
            let next = self.mouse.next_scroll.get_or_insert(now);
            if now >= *next && p.scrolled() == viewport {
                let row = if direction > 0 {
                    frame.screen.rows() - 1
                } else {
                    0
                };
                mark.remember(&frame.screen, viewport, row);
                p.scroll(direction);
                *next = now + Duration::from_millis(50);
            }
            ui.ctx()
                .request_repaint_after(next.saturating_duration_since(now));
        }
    }
}

#[derive(Default)]
pub(super) struct Pointer {
    local: Option<((u16, u16), u32, egui::Modifiers)>,
    next_scroll: Option<Instant>,
    held: Vec<MouseButton>,
    last: Option<MouseEvent>,
    cell: Option<(u16, u16)>,
}

impl Pointer {
    /// Whether a press in the console is not released yet.
    pub(super) fn held(&self) -> bool {
        self.local.is_some() || !self.held.is_empty()
    }

    pub(super) fn leave(&mut self) {
        self.cell = None;
    }

    pub(super) fn update(&mut self, event: MouseEvent) -> bool {
        // A synthetic release on blur still needs the most recent pixel pair.
        self.last = Some(event);
        let cell = (event.x, event.y);
        self.cell.replace(cell) != Some(cell)
    }

    fn send(&mut self, pane: &Pane, event: MouseEvent) {
        self.update(event);
        pane.mouse(event);
    }

    pub(super) fn cancel(&mut self, pane: &Pane) {
        if let Some(last) = self.last {
            for button in self.held.drain(..) {
                pane.mouse(MouseEvent {
                    button: Some(button),
                    action: MouseAction::Release,
                    ..last
                });
            }
        }
        *self = Self::default();
    }
}

pub(super) fn forward(tracking: bool, button: MouseButton, shift: bool, reserved: bool) -> bool {
    tracking && !shift && (button != MouseButton::Left || !reserved)
}

// A frame can cross several cells and include both edges of a click.
pub(super) fn events(input: &[egui::Event], motion: bool) -> Vec<egui::Event> {
    use egui::Event::{PointerButton, PointerGone, PointerMoved};
    input
        .iter()
        .filter(|e| {
            matches!(e, PointerButton { .. } | PointerGone)
                || motion && matches!(e, PointerMoved(_))
        })
        .cloned()
        .collect()
}

pub(super) fn drags(protocol: MouseProtocol) -> bool {
    felis_grid::mouse_event_reported(protocol, MouseAction::Drag)
}

pub(super) fn event(
    rect: Rect,
    size: Size,
    scale: f32,
    pos: egui::Pos2,
    keys: egui::Modifiers,
    button: Option<MouseButton>,
    action: MouseAction,
) -> MouseEvent {
    let (row, col) = cell_at(rect, &size, pos);
    let mut mods = InputMods::empty();
    mods.set(InputMods::SHIFT, keys.shift);
    mods.set(InputMods::ALT, keys.alt);
    mods.set(InputMods::CTRL, keys.ctrl);
    let pixels = (pos - rect.min) * scale;
    let physical = physical_size(size, scale);
    let pixel = |value: f32, cells: u16, extent: f64| {
        (value as u16)
            .saturating_add(1)
            .min(cells.saturating_mul((extent as u16).max(1)))
    };
    MouseEvent {
        button,
        action,
        mods,
        x: col + 1,
        y: row + 1,
        px: pixel(pixels.x, size.cols, physical.cell_width),
        py: pixel(pixels.y, size.rows, physical.cell_height),
    }
}

fn icon(shape: &str) -> egui::CursorIcon {
    use egui::CursorIcon::*;
    match shape {
        "context-menu" => ContextMenu,
        "help" => Help,
        "pointer" => PointingHand,
        "progress" => Progress,
        "wait" => Wait,
        "cell" => Cell,
        "crosshair" => Crosshair,
        "text" => Text,
        "vertical-text" => VerticalText,
        "alias" => Alias,
        "copy" => Copy,
        "move" => Move,
        "no-drop" => NoDrop,
        "not-allowed" => NotAllowed,
        "grab" => Grab,
        "grabbing" => Grabbing,
        "all-scroll" => AllScroll,
        "col-resize" => ResizeColumn,
        "row-resize" => ResizeRow,
        "ew-resize" => ResizeHorizontal,
        "ns-resize" => ResizeVertical,
        "nesw-resize" => ResizeNeSw,
        "nwse-resize" => ResizeNwSe,
        "e-resize" => ResizeEast,
        "w-resize" => ResizeWest,
        "n-resize" => ResizeNorth,
        "s-resize" => ResizeSouth,
        "ne-resize" => ResizeNorthEast,
        "nw-resize" => ResizeNorthWest,
        "se-resize" => ResizeSouthEast,
        "sw-resize" => ResizeSouthWest,
        "zoom-in" => ZoomIn,
        "zoom-out" => ZoomOut,
        _ => Default,
    }
}
