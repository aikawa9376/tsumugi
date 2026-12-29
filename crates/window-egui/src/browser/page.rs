//! One page: what Chromium told of it, and the pointer and keys it is given.
use super::{
    chromium::Link,
    keys::{self, Clicks},
    picture::Picture,
};
use eframe::egui::{self, CursorIcon, Event, ImeEvent, Modifiers, MouseWheelUnit, Rect, Ui, vec2};
use tsumugi_cef::{Ask, Input, Mouse, PageId, Reply, Surface};

/// A dialog a script of the page waits for.
pub struct Dialog {
    pub id: u64,
    pub origin: String,
    pub message: String,
    pub alert: bool,
    /// What a prompt holds.
    pub text: Option<String>,
}

pub struct Menu {
    pub id: u64,
    pub at: [i32; 2],
    pub items: Vec<(i32, String, bool)>,
}

#[derive(Default)]
pub struct Page {
    pub name: PageId,
    /// Where it is, as the program last said.
    pub address: String,
    pub loading: bool,
    /// How many loads it has finished.
    pub loads: u64,
    /// Whether the user has typed into it since it loaded.
    pub edited: bool,
    /// Where it is scrolled to, as it last said.
    pub scroll: [f64; 2],
    /// Where it is scrolled once it has loaded, after it was put to rest.
    pub restore: Option<[f64; 2]>,
    /// Whether something of the window lies over it and takes the pointer.
    pub blocked: bool,
    pub picture: Picture,
    /// The list a field of the page dropped down.
    pub list: Picture,
    pub list_at: Option<[i32; 4]>,
    /// In device pixels, and how many of those a point takes.
    pub size: [i32; 2],
    pub scale: i32,
    pub shown: bool,
    /// Whether it was told that it has the keys.
    pub keyed: bool,
    pub caret: [i32; 4],
    pub cursor: CursorIcon,
    pub tooltip: String,
    pub dialog: Option<Dialog>,
    pub menu: Option<Menu>,
    /// Buttons held since they were pressed on the page.
    held: u32,
    clicks: Clicks,
    inside: bool,
    /// A key waiting for the text it makes.
    waiting: Option<Input>,
}

impl Page {
    pub fn new(name: PageId) -> Self {
        Self {
            name,
            size: [1280, 800],
            scale: 1,
            ..Self::default()
        }
    }

    pub fn input(&self, link: &Link, event: Input) {
        link.ask(&Ask::Input {
            page: self.name,
            event,
        });
    }

    pub fn reply(&self, link: &Link, id: u64, reply: Reply) {
        self.input(link, Input::Reply { id, reply });
    }

    pub fn input_script(&self, link: &Link, script: &str) {
        link.ask(&Ask::Run {
            page: self.name,
            script: script.into(),
        });
    }

    pub fn show(&mut self, link: &Link, on: bool) {
        if std::mem::replace(&mut self.shown, on) != on {
            link.ask(&Ask::Show {
                page: self.name,
                on,
            });
        }
        if !on {
            self.focus(link, false);
        }
    }

    pub fn focus(&mut self, link: &Link, on: bool) {
        if std::mem::replace(&mut self.keyed, on) != on {
            self.waiting = None;
            link.ask(&Ask::Focus {
                page: self.name,
                on,
            });
        }
    }

    /// Whether a question or menu of the page takes the keys.
    pub fn asks(&self) -> bool {
        self.dialog.is_some() || self.menu.is_some()
    }

    pub fn surface(&mut self, link: &Link, ctx: &egui::Context, event: Surface) {
        match event {
            Surface::Copy(text) => ctx.copy_text(text),
            Surface::Cursor(name) => self.cursor = cursor(&name),
            Surface::Tooltip(text) => self.tooltip = text,
            Surface::Caret(at) => self.caret = at,
            Surface::Popup(at) => self.list_at = at,
            Surface::Fullscreen(on) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
            }
            Surface::Script {
                id,
                origin,
                message,
                alert,
                prompt,
            } => {
                self.dialog = Some(Dialog {
                    id,
                    origin,
                    message,
                    alert,
                    text: prompt,
                });
            }
            Surface::Menu { id, at, items } => {
                if items.is_empty() {
                    self.reply(link, id, Reply::Command(None));
                } else {
                    self.menu = Some(Menu { id, at, items });
                }
            }
            // The page's own drags end where they began.
            Surface::Drag(_, at) => {
                self.input(link, Input::Drag(tsumugi_cef::Drag::End(at, false)));
            }
            Surface::Files { .. } | Surface::Traverse(_) => {}
        }
    }

    /// One event of the keyboard while the page has the keys; whether it was
    /// the page's.
    pub fn key(&mut self, link: &Link, event: &Event) -> bool {
        match event {
            Event::Text(text) => {
                if let Some(mut key) = self.waiting.take() {
                    if let Input::Key { text: made, .. } = &mut key {
                        made.clone_from(text);
                    }
                    self.input(link, key);
                } else {
                    self.input(link, Input::Commit(text.clone()));
                }
            }
            Event::Key {
                key,
                physical_key,
                pressed,
                modifiers,
                ..
            } => {
                self.flush(link);
                let code = keys::code(*key);
                let plain = !(modifiers.ctrl || modifiers.alt || modifiers.mac_cmd);
                let input = Input::Key {
                    up: !pressed,
                    modifiers: keys::modifiers(*modifiers) | self.held,
                    native: keys::native(physical_key.unwrap_or(*key)),
                    code,
                    text: match code {
                        13 => "\r".into(),
                        32..=126 if !plain => char::from(code as u8).to_ascii_lowercase().into(),
                        _ => String::new(),
                    },
                };
                // The text comes right after, or not at all.
                if *pressed
                    && plain
                    && !matches!(code, 0 | 8 | 9 | 13 | 16..=18 | 27 | 91 | 92 | 33..=46 | 112..=135)
                {
                    self.waiting = Some(input);
                } else {
                    self.input(link, input);
                }
            }
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                self.waiting = None;
                self.input(
                    link,
                    Input::Preedit {
                        caret: text.encode_utf16().count() as u32,
                        text: text.clone(),
                    },
                );
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                self.waiting = None;
                self.input(link, Input::Commit(text.clone()));
            }
            _ => return false,
        }
        true
    }

    /// The key that made no text.
    pub fn flush(&mut self, link: &Link) {
        if let Some(key) = self.waiting.take() {
            self.input(link, key);
        }
    }

    /// Draws the page in `rect` and gives it the pointer there. Whether it
    /// was pressed.
    pub fn draw(&mut self, ui: &mut Ui, rect: Rect, link: &Link) -> bool {
        self.flush(link);
        let scale = ui.ctx().pixels_per_point().ceil().max(1.) as i32;
        let size = [rect.width(), rect.height()].map(|n| (n.floor() as i32).max(1) * scale);
        if std::mem::replace(&mut self.scale, scale) != scale {
            link.ask(&Ask::Scale {
                page: self.name,
                scale,
            });
        }
        if std::mem::replace(&mut self.size, size) != size {
            link.ask(&Ask::Resize {
                page: self.name,
                size,
            });
        }
        self.show(link, true);
        let painter = ui.painter().with_clip_rect(rect);
        let whole = Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.));
        let drawn = |picture: &Picture, at: egui::Pos2| {
            if let Some(id) = picture.id() {
                let size = picture.size.map(|n| n as f32 / scale as f32);
                let at = Rect::from_min_size(at, size.into());
                painter.image(id, at, whole, egui::Color32::WHITE);
            }
        };
        drawn(&self.picture, rect.min);
        let list = self.list_at.map(|at| {
            let room = [rect.width() as i32, rect.height() as i32];
            (at, fitted(room, at))
        });
        if let Some((_, [x, y])) = list {
            drawn(&self.list, rect.min + vec2(x as f32, y as f32));
        }
        let id = egui::Id::unique(("page", self.name));
        let response = ui.interact(rect, id, egui::Sense::click_and_drag());
        let over = response.contains_pointer()
            && !self.blocked
            && self.menu.is_none()
            && self.dialog.is_none();
        let pressed = self.pointer(ui, rect, link, over, list);
        if over {
            ui.ctx().set_cursor_icon(self.cursor);
            if !self.tooltip.is_empty() {
                response.on_hover_text(&self.tooltip);
            }
        }
        if self.keyed {
            let [x, y, w, h] = self.caret.map(|n| n as f32);
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect,
                    cursor_rect: Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h)),
                    should_interrupt_composition: false,
                });
            });
        }
        pressed
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        rect: Rect,
        link: &Link,
        over: bool,
        list: Option<([i32; 4], [i32; 2])>,
    ) -> bool {
        let place = |pos: egui::Pos2| {
            let mut at = [pos.x - rect.min.x, pos.y - rect.min.y].map(|n| n.floor() as i32);
            // The list may have been moved to fit; the page has it elsewhere.
            if let Some(([left, top, w, h], [x, y])) = list
                && (0..w).contains(&(at[0] - x))
                && (0..h).contains(&(at[1] - y))
            {
                at = [at[0] + left - x, at[1] + top - y];
            }
            at
        };
        let (events, now, modifiers, last) = ui.input(|i| {
            (
                i.events.clone(),
                i.time,
                i.modifiers,
                i.pointer.latest_pos().unwrap_or_default(),
            )
        });
        let mut pressed = false;
        let mouse = |held: u32, m: Modifiers, at: [i32; 2], action: Mouse| Input::Mouse {
            at,
            modifiers: keys::modifiers(m) | held,
            action,
        };
        for event in events {
            match event {
                Event::PointerMoved(pos) if over || self.held != 0 => {
                    self.inside = true;
                    let moved = mouse(
                        self.held,
                        modifiers,
                        place(pos),
                        Mouse::Move { leave: false },
                    );
                    self.input(link, moved);
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: down,
                    modifiers,
                } => {
                    let (button, flag) = keys::button(button);
                    let at = place(pos);
                    if down && over && rect.contains(pos) {
                        pressed = true;
                        self.held |= flag;
                        self.clicks.press(button, now, at);
                    } else if down || self.held & flag == 0 && flag != 0 {
                        continue;
                    }
                    let click = Mouse::Click {
                        button,
                        up: !down,
                        count: self.clicks.count.max(1),
                    };
                    self.input(link, mouse(self.held, modifiers, at, click));
                    if !down {
                        self.held &= !flag;
                    }
                }
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if over => {
                    let by = match unit {
                        MouseWheelUnit::Line => delta * 120.,
                        MouseWheelUnit::Point => delta,
                        MouseWheelUnit::Page => delta * rect.height(),
                    };
                    let wheel = Mouse::Wheel([by.x.round() as i32, by.y.round() as i32]);
                    self.input(link, mouse(self.held, modifiers, place(last), wheel));
                }
                _ => {}
            }
        }
        if self.inside && !over && self.held == 0 {
            self.inside = false;
            let left = mouse(0, modifiers, place(last), Mouse::Move { leave: true });
            self.input(link, left);
        }
        pressed
    }
}

/// Where a list goes to be whole in `room`.
fn fitted([w, h]: [i32; 2], [x, y, width, height]: [i32; 4]) -> [i32; 2] {
    [
        x.clamp(0, (w - width).max(0)),
        y.clamp(0, (h - height).max(0)),
    ]
}

/// The pointer CSS calls `name`.
fn cursor(name: &str) -> CursorIcon {
    use CursorIcon::*;
    match name {
        "none" => None,
        "pointer" => PointingHand,
        "text" => Text,
        "vertical-text" => VerticalText,
        "crosshair" => Crosshair,
        "wait" => Wait,
        "progress" => Progress,
        "help" => Help,
        "move" | "all-scroll" => Move,
        "grab" => Grab,
        "grabbing" => Grabbing,
        "not-allowed" => NotAllowed,
        "no-drop" => NoDrop,
        "copy" => Copy,
        "alias" => Alias,
        "cell" => Cell,
        "context-menu" => ContextMenu,
        "col-resize" | "ew-resize" | "e-resize" | "w-resize" => ResizeHorizontal,
        "row-resize" | "ns-resize" | "n-resize" | "s-resize" => ResizeVertical,
        "nesw-resize" | "ne-resize" | "sw-resize" => ResizeNeSw,
        "nwse-resize" | "nw-resize" | "se-resize" => ResizeNwSe,
        "zoom-in" => ZoomIn,
        "zoom-out" => ZoomOut,
        _ => Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_near_the_edge_is_moved_inside() {
        assert_eq!(fitted([500, 300], [470, 230, 100, 120]), [400, 180]);
        assert_eq!(fitted([100, 100], [-5, 5, 120, 70]), [0, 5]);
    }
}
