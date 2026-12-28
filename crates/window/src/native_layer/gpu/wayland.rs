//! GTK owns the display and the parent. Only our surface is given to Vulkan.
use std::ffi::c_void;
use std::ptr::NonNull;

use gtk::glib::translate::ToGlibPtr;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry,
        wl_subcompositor::WlSubcompositor, wl_subsurface::WlSubsurface, wl_surface::WlSurface,
    },
};

#[link(name = "gdk-3")]
unsafe extern "C" {
    fn gdk_wayland_display_get_wl_display(display: *mut gtk::gdk::ffi::GdkDisplay) -> *mut c_void;
    fn gdk_wayland_window_get_wl_surface(window: *mut gtk::gdk::ffi::GdkWindow) -> *mut c_void;
}

struct DispatchState;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for DispatchState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(DispatchState: WlCompositor);
delegate_noop!(DispatchState: WlSubcompositor);
delegate_noop!(DispatchState: WlSubsurface);
delegate_noop!(DispatchState: WlRegion);
delegate_noop!(DispatchState: ignore WlSurface);

pub(super) struct Child {
    queue: EventQueue<DispatchState>,
    surface: WlSurface,
    role: WlSubsurface,
    position: Option<(i32, i32, i32)>,
}

impl Child {
    pub(super) fn new(parent: &gtk::gdk::Window) -> Result<(Self, super::Target), String> {
        // SAFETY: the host checked the GDK backend. Its unrealize handler
        // retires both the renderer and this connection before GTK's display.
        let (display, window) = unsafe {
            (
                gdk_wayland_display_get_wl_display(parent.display().to_glib_none().0),
                gdk_wayland_window_get_wl_surface(parent.to_glib_none().0),
            )
        };
        let display = NonNull::new(display).ok_or("Missing Wayland display")?;
        let window = NonNull::new(window).ok_or("Missing parent wl_surface")?;
        // SAFETY: both pointers come from the same live GTK toplevel. The
        // foreign proxy is only borrowed to assign the child's parent.
        let (backend, id) = unsafe {
            (
                Backend::from_foreign_display(display.as_ptr().cast()),
                ObjectId::from_ptr(WlSurface::interface(), window.as_ptr().cast())
                    .map_err(|e| e.to_string())?,
            )
        };
        let connection = Connection::from_backend(backend);
        let parent = WlSurface::from_id(&connection, id).map_err(|e| e.to_string())?;
        let (globals, queue) =
            registry_queue_init::<DispatchState>(&connection).map_err(|e| e.to_string())?;
        let handle = queue.handle();
        let compositor: WlCompositor = globals
            .bind(&handle, 3..=4, ())
            .map_err(|e| e.to_string())?;
        let sub: WlSubcompositor = globals
            .bind(&handle, 1..=1, ())
            .map_err(|e| e.to_string())?;
        let surface = compositor.create_surface(&handle, ());
        let role = sub.get_subsurface(&surface, &parent, &handle, ());
        sub.destroy();
        role.set_desync();
        let empty = compositor.create_region(&handle, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        let pointer =
            NonNull::new(surface.id().as_ptr().cast()).ok_or("Missing child wl_surface")?;
        let target = super::Target::Wayland {
            display,
            pointer,
            surface: surface.clone(),
            connection,
        };
        Ok((
            Self {
                queue,
                surface,
                role,
                position: None,
            },
            target,
        ))
    }

    pub(super) fn place(&mut self, x: i32, y: i32, scale: i32) -> Result<bool, String> {
        self.queue
            .dispatch_pending(&mut DispatchState)
            .map_err(|e| e.to_string())?;
        if self.position == Some((x, y, scale)) {
            return Ok(false);
        }
        self.position = Some((x, y, scale));
        self.role.set_position(x, y);
        self.surface.set_buffer_scale(scale);
        // The parent must commit even in desynchronized mode.
        Ok(true)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.role.destroy();
        self.surface.destroy();
    }
}
