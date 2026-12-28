use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_ulong, c_void};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WaylandDisplayHandle,
    WaylandWindowHandle, WindowHandle, XlibDisplayHandle, XlibWindowHandle,
};
use tokio::sync::{Notify, mpsc};

use super::{Command, Event, Format, Paint, View, Worker, wayland};
use crate::native_layer::{Layer, uncovered};

#[link(name = "gdk-3")]
unsafe extern "C" {
    fn gdk_x11_display_get_xdisplay(display: *mut gtk::gdk::ffi::GdkDisplay) -> *mut c_void;
    fn gdk_x11_screen_get_screen_number(screen: *mut gtk::gdk::ffi::GdkScreen) -> c_int;
    fn gdk_x11_window_get_xid(window: *mut gtk::gdk::ffi::GdkWindow) -> c_ulong;
}

pub(super) enum Target {
    X11 {
        display: NonNull<c_void>,
        screen: c_int,
        xid: c_ulong,
    },
    Wayland {
        display: NonNull<c_void>,
        pointer: NonNull<c_void>,
        surface: wayland_client::protocol::wl_surface::WlSurface,
        connection: wayland_client::Connection,
    },
}

// SAFETY: GTK initializes threaded Xlib, and libwayland supports separate
// queues on a shared connection. Only the render thread uses these handles,
// never a GTK object. Running joins it before the GTK child is unrealized.
unsafe impl Send for Target {}
// SAFETY: the handles are immutable and share the lifetime above.
unsafe impl Sync for Target {}

impl Target {
    fn x11(window: &gtk::gdk::Window) -> Result<Self, String> {
        if !window.ensure_native() {
            return Err("No native X11 child window".into());
        }
        window.set_pass_through(true);
        // SAFETY: the caller checked the backend and the child is realized.
        unsafe {
            let display = NonNull::new(gdk_x11_display_get_xdisplay(
                window.display().to_glib_none().0,
            ))
            .ok_or("Missing X11 display")?;
            let screen = gdk_x11_screen_get_screen_number(window.screen().to_glib_none().0);
            let xid = gdk_x11_window_get_xid(window.to_glib_none().0);
            if xid == 0 {
                return Err("Missing X11 child".into());
            }
            window.display().flush();
            Ok(Self::X11 {
                display,
                screen,
                xid,
            })
        }
    }

    pub(super) fn unmap(&self) {
        if let Self::Wayland {
            surface,
            connection,
            ..
        } = self
        {
            // Serialize detachment with presentation so a late frame cannot
            // put the child back over a menu.
            surface.attach(None, 0, 0);
            surface.commit();
            let _ = connection.flush();
        }
    }
}

impl HasDisplayHandle for Target {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = match self {
            Self::X11 {
                display, screen, ..
            } => XlibDisplayHandle::new(Some(*display), *screen).into(),
            Self::Wayland { display, .. } => WaylandDisplayHandle::new(*display).into(),
        };
        // SAFETY: the worker is retired before the GTK display.
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

impl HasWindowHandle for Target {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = match self {
            Self::X11 { xid, .. } => XlibWindowHandle::new(*xid).into(),
            Self::Wayland { pointer, .. } => WaylandWindowHandle::new(*pointer).into(),
        };
        // SAFETY: Running drops the worker first, even during unrealize.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

struct Running {
    worker: Worker,
    child: Option<wayland::Child>,
}

pub(crate) struct Host {
    layer: Layer,
    widget: gtk::Widget,
    x11: bool,
    obscured: Rc<Cell<bool>>,
    bounds: Option<[i32; 4]>,
    /// The size and banner the X11 child was last cut to.
    shaped: Option<([f64; 2], Option<[f64; 4]>)>,
    running: Rc<RefCell<Option<Running>>>,
    events: mpsc::UnboundedSender<Event>,
}

impl Host {
    pub(crate) fn new(
        layer: Layer,
        changed: Rc<Notify>,
        events: mpsc::UnboundedSender<Event>,
    ) -> Result<Self, String> {
        let x11 = match layer.fixed.display().type_().name() {
            "GdkX11Display" => true,
            "GdkWaylandDisplay" => false,
            _ => return Err("No GPU child for this display".into()),
        };
        let obscured = Rc::new(Cell::new(false));
        let widget: gtk::Widget = if x11 {
            let area = gtk::DrawingArea::new();
            area.set_app_paintable(true);
            // SAFETY: GTK's Cairo back buffer would overwrite Vulkan's
            // presentation on expose. This is our own live GTK3 widget.
            unsafe { gtk::ffi::gtk_widget_set_double_buffered(area.as_ptr().cast(), 0) };
            area.connect_draw(|_, _| gtk::glib::Propagation::Stop);
            area.add_events(gtk::gdk::EventMask::VISIBILITY_NOTIFY_MASK);
            let visible = obscured.clone();
            let changed = changed.clone();
            area.connect_event(move |_, event| {
                if let Some(event) = event.downcast_ref::<gtk::gdk::EventVisibility>() {
                    visible.set(event.state() == gtk::gdk::VisibilityState::FullyObscured);
                    changed.notify_one();
                }
                gtk::glib::Propagation::Proceed
            });
            area.upcast()
        } else {
            gtk::Box::new(gtk::Orientation::Vertical, 0).upcast()
        };
        widget.set_can_focus(false);
        widget.set_no_show_all(true);
        layer.fixed.put(&widget, 0, 0);
        let running = Rc::new(RefCell::new(None::<Running>));
        widget.connect_unrealize({
            let running = running.clone();
            let events = events.clone();
            move |_| {
                if running.borrow_mut().take().is_some() {
                    let _ = events.send(Event::Failed("GPU host unrealized".into()));
                }
            }
        });
        widget.connect_size_allocate({
            let changed = changed.clone();
            move |_, _| changed.notify_one()
        });
        widget.connect_map({
            let changed = changed.clone();
            move |_| changed.notify_one()
        });
        widget.connect_unmap({
            let changed = changed.clone();
            move |_| changed.notify_one()
        });
        widget.connect_scale_factor_notify(move |_| changed.notify_one());
        Ok(Self {
            layer,
            widget,
            x11,
            obscured,
            bounds: None,
            shaped: None,
            running,
            events,
        })
    }

    pub(crate) fn visible(&self) -> bool {
        self.widget.is_visible()
    }

    pub(crate) fn hide(&self) {
        self.pause();
        self.widget.hide();
        self.obscured.set(false);
    }

    pub(crate) fn pause(&self) {
        if let Some(running) = self.running.borrow().as_ref() {
            running.worker.inbox.replace(Command::Hide);
        }
    }

    /// A Wayland subsurface has no arbitrary bounding shape. Let the page
    /// composite its own banner and the grid underneath it together.
    pub(crate) fn can_clip(&self, cover: Option<[f64; 4]>) -> bool {
        self.x11 || cover.is_none()
    }

    pub(crate) fn place(
        &mut self,
        rect: [f64; 4],
        cover: Option<[f64; 4]>,
    ) -> Result<Option<([u32; 2], i32, i32)>, String> {
        let [x, y, w, h] = rect;
        let bounds = [
            x.round() as i32,
            y.round() as i32,
            w.floor() as i32,
            h.floor() as i32,
        ];
        let [x, y, w, h] = bounds;
        if self.bounds != Some(bounds) {
            self.bounds = Some(bounds);
            self.layer.fixed.move_(&self.widget, x, y);
            self.widget.set_size_request(w, h);
        }
        self.widget.show();
        if !self.widget.is_mapped() {
            return Ok(None);
        }
        if (
            self.widget.allocated_width(),
            self.widget.allocated_height(),
        ) != (w, h)
        {
            // GTK can leave the request for a later layout that may not come
            // while the page is busy, and the console waits for its size.
            let origin = self.layer.fixed.allocation();
            let _ = self.widget.preferred_size();
            self.widget
                .size_allocate(&gtk::Allocation::new(origin.x() + x, origin.y() + y, w, h));
        }
        let window = self.widget.window().ok_or("Missing GPU anchor window")?;
        let top = window.toplevel();
        let scale = self.widget.scale_factor().max(1);
        let mut running = self.running.borrow_mut();
        if running.is_none() {
            let (target, child) = if self.x11 {
                (Target::x11(&window)?, None)
            } else {
                let (child, target) = wayland::Child::new(&top)?;
                (target, Some(child))
            };
            *running = Some(Running {
                worker: Worker::start(target, self.events.clone())?,
                child,
            });
        }
        if let Some(child) = &mut running.as_mut().unwrap().child {
            let parent = self.widget.toplevel().ok_or("Missing GPU parent")?;
            let (left, top) = self
                .layer
                .fixed
                .translate_coordinates(&parent, x, y)
                .ok_or("Cannot locate GPU child")?;
            if child.place(left, top, scale)? {
                parent.queue_draw();
            }
        } else {
            // Not when the widget is asked to move: it may not be mapped yet,
            // and the cut would then stay the last console's.
            let shape = ([rect[2], rect[3]], cover);
            if self.shaped != Some(shape) {
                window.shape_combine_region(Some(&uncovered(shape.0, cover)), 0, 0);
                self.shaped = Some(shape);
                // The renderer must not present before the server knows the size.
                window.display().flush();
            }
        }
        if self.obscured.get()
            || !top.is_viewable()
            || top.state().contains(gtk::gdk::WindowState::ICONIFIED)
            || self.widget.allocated_width() != w
            || self.widget.allocated_height() != h
        {
            tracing::debug!(
                obscured = self.obscured.get(), viewable = top.is_viewable(), state = ?top.state(),
                allocated = ?(self.widget.allocated_width(), self.widget.allocated_height()), wanted = ?(w, h),
                "GPU layer waits"
            );
            return Ok(None);
        }
        let rate = top
            .display()
            .monitor_at_window(&top)
            .map_or(0, |m| m.refresh_rate());
        Ok(Some((
            [(w * scale) as u32, (h * scale) as u32],
            scale,
            rate,
        )))
    }

    pub(crate) fn show(&self, serial: u64, format: Format, paint: Paint) -> Arc<Notify> {
        let running = self.running.borrow();
        let inbox = &running.as_ref().expect("placed GPU child").worker.inbox;
        inbox.replace(Command::Show(View {
            serial,
            format,
            paint,
        }));
        inbox.wake.clone()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.running.borrow_mut().take();
        // SAFETY: this child belongs to this GTK thread.
        unsafe { self.widget.destroy() };
    }
}
