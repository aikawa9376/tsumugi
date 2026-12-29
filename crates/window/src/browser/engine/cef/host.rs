//! The GTK anchor for an embedded X11 window or a Wayland page surface.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::glib::translate::{ToGlibPtr, from_glib_none};
use gtk::prelude::*;
use tsumugi_cef::{Ask, PageId};

use super::link::Link;
mod dialogs;
mod drag;
mod input;

#[link(name = "gdk-3")]
unsafe extern "C" {
    fn gdk_x11_display_get_xdisplay(
        display: *mut gtk::gdk::ffi::GdkDisplay,
    ) -> *mut std::ffi::c_void;
    fn gdk_x11_display_error_trap_push(display: *mut gtk::gdk::ffi::GdkDisplay);
    fn gdk_x11_display_error_trap_pop_ignored(display: *mut gtk::gdk::ffi::GdkDisplay);
    fn gdk_x11_screen_lookup_visual(
        screen: *mut gtk::gdk::ffi::GdkScreen,
        visual: std::ffi::c_ulong,
    ) -> *mut gtk::gdk::ffi::GdkVisual;
    fn gdk_x11_window_get_xid(window: *mut gtk::gdk::ffi::GdkWindow) -> std::ffi::c_ulong;
}
#[link(name = "X11")]
unsafe extern "C" {
    fn XInternAtom(
        display: *mut std::ffi::c_void,
        name: *const std::ffi::c_char,
        only_if_exists: std::ffi::c_int,
    ) -> std::ffi::c_ulong;
    fn XSendEvent(
        display: *mut std::ffi::c_void,
        window: std::ffi::c_ulong,
        propagate: std::ffi::c_int,
        mask: std::ffi::c_long,
        event: *mut Event,
    ) -> std::ffi::c_int;
    fn XDefaultScreen(display: *mut std::ffi::c_void) -> std::ffi::c_int;
    fn XDefaultVisual(
        display: *mut std::ffi::c_void,
        screen: std::ffi::c_int,
    ) -> *mut std::ffi::c_void;
    fn XVisualIDFromVisual(visual: *mut std::ffi::c_void) -> std::ffi::c_ulong;
    fn XGetInputFocus(
        display: *mut std::ffi::c_void,
        window: *mut std::ffi::c_ulong,
        revert_to: *mut std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn XQueryTree(
        display: *mut std::ffi::c_void,
        window: std::ffi::c_ulong,
        root: *mut std::ffi::c_ulong,
        parent: *mut std::ffi::c_ulong,
        children: *mut *mut std::ffi::c_ulong,
        count: *mut std::ffi::c_uint,
    ) -> std::ffi::c_int;
    fn XFree(data: *mut std::ffi::c_void) -> std::ffi::c_int;
    fn XSync(display: *mut std::ffi::c_void, discard: std::ffi::c_int) -> std::ffi::c_int;
}
/// How long the focus is left to move on after it came to a page.
const SETTLED_AFTER: Duration = Duration::from_millis(50);
/// How long a page needs at most to take the keys it was given.
const TAKEN_WITHIN: Duration = Duration::from_millis(300);
const CLIENT_MESSAGE: std::ffi::c_int = 33;
const CURRENT_TIME: std::ffi::c_ulong = 0;

/// Xlib's `XClientMessageEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Message {
    kind: std::ffi::c_int,
    serial: std::ffi::c_ulong,
    sent: std::ffi::c_int,
    display: *mut std::ffi::c_void,
    window: std::ffi::c_ulong,
    message: std::ffi::c_ulong,
    format: std::ffi::c_int,
    data: [std::ffi::c_ulong; 5],
}

/// Xlib's `XEvent`, the size of any of them.
#[repr(C)]
union Event {
    message: Message,
    size: [std::ffi::c_long; 24],
}

pub(super) struct Host {
    im: Option<gtk::IMMulticontext>,
    surfaces: Rc<RefCell<Surfaces>>,
    area: gtk::DrawingArea,
    window: u64,
    keys: Rc<Keys>,
    /// The signal of the window around, which outlives the host.
    around: Option<(gtk::Window, gtk::glib::SignalHandlerId)>,
}

/// Who has the keys, and whom to tell.
#[derive(Default)]
struct Keys {
    menu_trigger: RefCell<Option<gtk::gdk::Event>>,
    drag: drag::Source,
    popup: Cell<Option<([i32; 4], [i32; 2])>>,
    page: RefCell<Option<(Weak<Link>, PageId)>>,
    /// Whether the page was given the keys, or took them.
    held: Cell<bool>,
    /// When it was given them, until it says that it took them.
    awaited: Cell<Option<Instant>>,
    /// When they were taken back before it had said so.
    recalled: Cell<Option<Instant>>,
}

impl Keys {
    /// The page has the keys no longer, and `top` has them unless the user
    /// left the page for another window already.
    fn returned(&self, top: &gtk::Window, host: u64) {
        let here = holds_focus(&top.display(), host);
        let given = self.awaited.get();
        let coming = !here && given.is_some_and(|at| at.elapsed() < TAKEN_WITHIN);
        self.recalled.set(coming.then(Instant::now));
        self.give(false);
        if here || coming {
            take_back(top);
        }
    }

    fn give(&self, on: bool) {
        self.held.set(on);
        self.awaited.set(on.then(Instant::now));
        let page = self.page.borrow().clone();
        if let Some((link, page)) = page
            && let Some(link) = link.upgrade()
        {
            link.ask(&Ask::Focus { page, on });
        }
    }
}

/// The visual X11 windows have by default on `display`, none when it is not
/// an X11 one.
fn default_visual(display: &gtk::gdk::Display) -> Option<gtk::gdk::Visual> {
    if display.type_().name() != "GdkX11Display" {
        return None;
    }
    let screen = display.default_screen();
    // SAFETY: the display and its screen are alive and are X11 ones, and the
    // visual belongs to the screen.
    unsafe {
        let x = gdk_x11_display_get_xdisplay(display.to_glib_none().0);
        let visual = XVisualIDFromVisual(XDefaultVisual(x, XDefaultScreen(x)));
        from_glib_none(gdk_x11_screen_lookup_visual(
            screen.to_glib_none().0,
            visual,
        ))
    }
}

/// The X11 window of `widget`, which is realized.
fn window_of(widget: &impl IsA<gtk::Widget>) -> Option<u64> {
    let window = widget.window()?;
    if window.type_().name() != "GdkX11Window" || !window.ensure_native() {
        return None;
    }
    // SAFETY: the window is alive and is an X11 one.
    Some(unsafe { gdk_x11_window_get_xid(window.to_glib_none().0) })
}

impl Host {
    /// A host filling `container`, which is in a window already.
    pub fn new(container: &gtk::Box) -> Result<Self, String> {
        let area = gtk::DrawingArea::new();
        area.set_can_focus(true);
        // Chromium makes its window with the X server's default visual, which
        // the window around has to have. GTK takes one suited to OpenGL.
        area.set_visual(default_visual(&area.display()).as_ref());
        container.pack_start(&area, true, true, 0);
        area.show();
        area.realize();
        if area.display().type_().name() == "GdkWaylandDisplay" {
            return Ok(Self::windowless(area));
        }
        let window = window_of(&area).ok_or("The page has no X11 window to be drawn in")?;
        // The program finds the window only once the X server has made it.
        area.display().sync();
        let keys = Rc::new(Keys::default());
        // The window around has the keys again, or the user moved to the page
        // by the keyboard.
        let given = keys.clone();
        area.connect_focus_in_event(move |area, _| {
            // A click that brings the user back to the window moves GTK's focus
            // on at once when it is not on the page.
            let (area, given) = (area.downgrade(), Rc::downgrade(&given));
            gtk::glib::timeout_add_local_once(SETTLED_AFTER, move || {
                if let (Some(area), Some(keys)) = (area.upgrade(), given.upgrade()) {
                    hand_over(&area, window, &keys);
                }
            });
            gtk::glib::Propagation::Proceed
        });
        let around = area
            .toplevel()
            .and_then(|top| top.downcast::<gtk::Window>().ok())
            .map(|top| {
                let (own, held) = (area.downgrade(), keys.clone());
                let handler = top.connect_set_focus(move |top, now| {
                    let own = own.upgrade().map(gtk::glib::object::Cast::upcast);
                    if held.held.get() && now != own.as_ref() {
                        held.returned(top, window);
                    }
                });
                (top, handler)
            });
        Ok(Self {
            im: None,
            surfaces: Default::default(),
            area,
            window,
            keys,
            around,
        })
    }

    /// The page drawn here, which is told when it has the keys.
    pub fn serve(&self, link: &Rc<Link>, page: PageId) {
        self.keys.menu_trigger.take();
        {
            let mut s = self.surfaces.borrow_mut();
            s.children = Default::default();
        }
        *self.keys.page.borrow_mut() = Some((Rc::downgrade(link), page));
    }

    pub fn window(&self) -> u64 {
        self.window
    }

    pub fn area(&self) -> &gtk::DrawingArea {
        &self.area
    }

    /// `size` of the window's content in device pixels.
    pub fn device(&self, size: [f64; 2]) -> [i32; 2] {
        let scale = f64::from(self.area.scale_factor().max(1));
        // As `Child::set_bounds` rounds it.
        size.map(|side| (side.floor().max(1.0) * scale) as i32)
    }

    /// The page took the keys, as by a click: GTK's own focus follows, so
    /// that whatever takes it next takes the keys back.
    pub fn focused(&self) {
        if self.window == 0 {
            return;
        }
        // It took the keys it was given, after they were taken back.
        let recalled = self.keys.recalled.get();
        if recalled.is_some_and(|at| at.elapsed() < TAKEN_WITHIN)
            && let Some((top, _)) = &self.around
        {
            return take_back(top);
        }
        self.keys.held.set(true);
        self.keys.awaited.set(None);
        if !self.area.is_focus() {
            self.area.grab_focus();
        }
        hand_over(&self.area, self.window, &self.keys);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some((top, handler)) = self.around.take() {
            top.disconnect(handler);
            if self.keys.held.get() {
                self.keys.returned(&top, self.window);
            }
        }
    }
}

/// Give the page in `area`, whose window is `host`, the keys if GTK would send
/// them there and the window around has them.
fn hand_over(area: &gtk::DrawingArea, host: u64, keys: &Keys) {
    // GTK takes the window for focused also while the user is in another
    // application and the pointer is over this one.
    let display = area.display();
    let around = area.toplevel().and_then(|top| window_of(&top));
    if area.is_focus()
        && around.is_some_and(|around| holds_focus(&display, around))
        && !holds_focus(&display, host)
    {
        keys.give(true);
    }
}

/// Whether the X11 input focus is in the window `host` or inside it.
fn holds_focus(display: &gtk::gdk::Display, host: u64) -> bool {
    // SAFETY: the host's window is an X11 one, so the display is. A window can
    // go away between the calls, and GDK traps the error.
    unsafe {
        let gdk = display.to_glib_none().0;
        let x = gdk_x11_display_get_xdisplay(gdk);
        gdk_x11_display_error_trap_push(gdk);
        let (mut at, mut revert) = (0, 0);
        XGetInputFocus(x, &mut at, &mut revert);
        // None and the root's stand-in are not windows.
        while at > 1 && at != host as std::ffi::c_ulong {
            let (mut root, mut parent, mut children, mut count) = (0, 0, std::ptr::null_mut(), 0);
            if XQueryTree(x, at, &mut root, &mut parent, &mut children, &mut count) == 0 {
                at = 0;
                break;
            }
            if !children.is_null() {
                XFree(children.cast());
            }
            at = parent;
        }
        gdk_x11_display_error_trap_pop_ignored(gdk);
        at == host as std::ffi::c_ulong
    }
}

/// Give the X11 input focus from the page to the window `top` around it. X
/// sends the keys of a window to the one inside it under the pointer, which
/// can be the page still, so GTK keeps the focus in one of its own aside: it
/// goes there when told to take the focus, as window managers do.
fn take_back(top: &gtk::Window) {
    let Some(window) = window_of(top) else {
        return;
    };
    let display = top.display();
    // SAFETY: the window is an X11 one, so the display is, and the event is
    // one of the size and layout Xlib has for a message to a window.
    unsafe {
        let gdk = display.to_glib_none().0;
        let x = gdk_x11_display_get_xdisplay(gdk);
        let mut event = Event {
            message: Message {
                kind: CLIENT_MESSAGE,
                serial: 0,
                sent: 1,
                display: x,
                window: window as std::ffi::c_ulong,
                message: XInternAtom(x, c"WM_PROTOCOLS".as_ptr(), 0),
                format: 32,
                data: [0; 5],
            },
        };
        event.message.data[0] = XInternAtom(x, c"WM_TAKE_FOCUS".as_ptr(), 0);
        event.message.data[1] = CURRENT_TIME;
        gdk_x11_display_error_trap_push(gdk);
        XSendEvent(x, window as std::ffi::c_ulong, 0, 0, &mut event);
        XSync(x, 0);
        gdk_x11_display_error_trap_pop_ignored(gdk);
    }
}

use crate::native_layer::gpu::wayland::Child;

#[derive(Default)]
struct Surfaces {
    children: [Option<Child>; 2],

    polling: bool,
    offset: [i32; 2],
}

impl Keys {
    fn ask(&self, make: impl FnOnce(PageId) -> Ask) {
        if let Some((link, page)) = self.page.borrow().as_ref()
            && let Some(link) = link.upgrade()
        {
            link.ask(&make(*page))
        }
    }
}

impl Host {
    fn windowless(area: gtk::DrawingArea) -> Self {
        let surfaces = Rc::new(RefCell::new(Surfaces::default()));
        let keys = Rc::new(Keys::default());
        drag::listen(&area, &keys);
        let im = input::listen(&area, &keys);
        let layers = surfaces.clone();
        area.connect_unrealize(move |_| {
            layers.borrow_mut().children = Default::default();
        });
        let layers = surfaces.clone();
        area.connect_unmap(move |_| {
            for layer in layers.borrow().children.iter().flatten() {
                layer.detach()
            }
        });
        let layers = surfaces.clone();
        area.connect_size_allocate(move |area, _| {
            let mut layers = layers.borrow_mut();
            let offset = layers.offset;
            for (i, layer) in layers.children.iter_mut().enumerate() {
                if let Some(layer) = layer {
                    let _ = position(area, layer, if i == 0 { [0, 0] } else { offset });
                }
            }
        });
        let scaled = keys.clone();
        area.connect_scale_factor_notify(move |area| {
            let scale = area.scale_factor().max(1);
            scaled.ask(|page| Ask::Scale { page, scale });
            scaled.ask(|page| Ask::Resize {
                page,
                size: [
                    area.allocated_width() * scale,
                    area.allocated_height() * scale,
                ],
            });
        });
        Self {
            area,
            surfaces,
            keys,
            im: Some(im),
            window: 0,
            around: None,
        }
    }

    #[cfg(test)]
    pub fn attached(&self, popup: bool) -> bool {
        self.surfaces.borrow().children[popup as usize]
            .as_ref()
            .is_some_and(Child::attached)
    }
    pub fn present(&self, frame: u64, size: [i32; 2], popup: bool, file: &std::fs::File) -> bool {
        if self.window != 0 || !self.area.is_mapped() || (popup && self.keys.popup.get().is_none())
        {
            return false;
        }
        let Some(len) = tsumugi_cef::pictures::bytes(size) else {
            return false;
        };
        let scale = self.area.scale_factor().max(1);
        if size.iter().any(|n| n % scale != 0) || !tsumugi_cef::pictures::valid(file, len) {
            return false;
        }
        let mut layers = self.surfaces.borrow_mut();
        let offset = if popup { layers.offset } else { [0, 0] };
        let layer = &mut layers.children[popup as usize];
        if layer.is_none() {
            let Some(window) = self.area.window() else {
                return false;
            };
            match Child::shared(&window.toplevel()) {
                Ok(child) => *layer = Some(child),
                Err(e) => {
                    tracing::warn!("Cannot display Chromium: {e}");
                    return false;
                }
            }
        }
        let layer = layer.as_mut().unwrap();
        if position(&self.area, layer, offset).is_none() {
            return false;
        }
        layer.present(file, len, size, frame);

        if !layers.polling {
            layers.polling = true;
            let (weak, keys) = (Rc::downgrade(&self.surfaces), Rc::downgrade(&self.keys));
            gtk::glib::timeout_add_local(Duration::from_millis(8), move || {
                use gtk::glib::ControlFlow;
                let (Some(layers), Some(keys)) = (weak.upgrade(), keys.upgrade()) else {
                    return ControlFlow::Break;
                };
                let mut layers = layers.borrow_mut();

                for layer in layers.children.iter_mut().flatten() {
                    for frame in layer.released() {
                        keys.ask(|page| Ask::Release { page, frame });
                    }
                }
                layers.polling = layers.children.iter().flatten().any(Child::waiting);
                if layers.polling {
                    ControlFlow::Continue
                } else {
                    ControlFlow::Break
                }
            });
        }
        true
    }
}

fn position(area: &gtk::DrawingArea, layer: &mut Child, [x, y]: [i32; 2]) -> Option<()> {
    let parent = area.toplevel()?;
    let (x, y) = area.translate_coordinates(&parent, x, y)?;
    if layer.place(x, y, area.scale_factor().max(1)).ok()? {
        parent.queue_draw()
    }
    Some(())
}

impl Host {
    pub fn event(&self, event: tsumugi_cef::Surface) {
        use tsumugi_cef::Surface;
        match event {
            Surface::Traverse(next) => {
                if self.area.is_focus()
                    && let Some(top) = self.area.toplevel()
                {
                    top.child_focus(if next {
                        gtk::DirectionType::TabForward
                    } else {
                        gtk::DirectionType::TabBackward
                    });
                }
            }
            Surface::Copy(text) => {
                if self.area.is_mapped() {
                    gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(&text);
                }
            }
            Surface::Drag(content, at) => drag::start(&self.area, &self.keys, content, at),
            Surface::Cursor(name) => {
                if let Some(window) = self.area.window() {
                    let display = self.area.display();
                    let cursor = if name == "none" {
                        gtk::gdk::Cursor::for_display(&display, gtk::gdk::CursorType::BlankCursor)
                    } else {
                        gtk::gdk::Cursor::from_name(&display, &name)
                    };
                    window.set_cursor(cursor.as_ref());
                }
            }
            Surface::Tooltip(text) => self
                .area
                .set_tooltip_text((!text.is_empty()).then_some(text.as_str())),
            Surface::Fullscreen(on) => {
                if let Some(top) = self
                    .area
                    .toplevel()
                    .and_then(|w| w.downcast::<gtk::Window>().ok())
                {
                    if on {
                        top.fullscreen()
                    } else {
                        top.unfullscreen()
                    }
                }
            }
            Surface::Script { .. } | Surface::Files { .. } | Surface::Menu { .. } => {
                dialogs::show(&self.area, &self.keys, event)
            }
            Surface::Popup(rect) => {
                let mut layers = self.surfaces.borrow_mut();
                if let Some(rect) = rect {
                    layers.offset = popup_origin(
                        [self.area.allocated_width(), self.area.allocated_height()],
                        rect,
                    );
                    self.keys.popup.set(Some((rect, layers.offset)));
                } else {
                    self.keys.popup.set(None);
                    if let Some(layer) = &layers.children[1] {
                        layer.detach()
                    }
                }
            }
            Surface::Caret([x, y, w, h]) => {
                if let Some(im) = &self.im {
                    im.set_cursor_location(&gtk::gdk::Rectangle::new(x, y, w, h))
                }
            }
        }
    }
}

#[test]
fn a_popup_fits_the_area_that_receives_its_clicks() {
    assert_eq!(popup_origin([500, 300], [470, 230, 100, 120]), [400, 180]);
    assert_eq!(popup_origin([100, 100], [-5, 5, 120, 70]), [0, 5]);
}

fn popup_origin([w, h]: [i32; 2], [x, y, width, height]: [i32; 4]) -> [i32; 2] {
    [
        x.clamp(0, (w - width).max(0)),
        y.clamp(0, (h - height).max(0)),
    ]
}
