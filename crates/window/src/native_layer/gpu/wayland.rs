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

#[derive(Default)]
struct DispatchState {
    held: std::collections::HashMap<u64, wl_buffer::WlBuffer>,
    released: Vec<u64>,
}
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

pub(crate) struct Child {
    attached: std::cell::Cell<bool>,
    state: DispatchState,
    shm: Option<wl_shm::WlShm>,
    globals: wayland_client::globals::GlobalList,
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
                attached: Default::default(),
                queue,
                globals,
                state: DispatchState::default(),
                shm: None,
                surface,
                role,
                position: None,
            },
            target,
        ))
    }

    pub(crate) fn place(&mut self, x: i32, y: i32, scale: i32) -> Result<bool, String> {
        self.queue
            .dispatch_pending(&mut self.state)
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
        for (_, buffer) in self.state.held.drain() {
            buffer.destroy()
        }
        self.role.destroy();
        self.surface.destroy();
    }
}

use std::os::fd::AsFd;
use wayland_client::protocol::{wl_buffer, wl_shm, wl_shm_pool};
delegate_noop!(DispatchState: ignore wl_shm::WlShm);
delegate_noop!(DispatchState: wl_shm_pool::WlShmPool);
impl Dispatch<wl_buffer::WlBuffer, u64> for DispatchState {
    fn event(
        state: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        id: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        buffer.destroy();
        state.held.remove(id);
        state.released.push(*id);
    }
}

impl Child {
    pub(crate) fn shared(parent: &gtk::gdk::Window) -> Result<Self, String> {
        let (mut child, _) = Self::new(parent)?;
        child.shm = Some(
            child
                .globals
                .bind(&child.queue.handle(), 1..=1, ())
                .map_err(|e| e.to_string())?,
        );
        Ok(child)
    }

    pub(crate) fn attached(&self) -> bool {
        self.attached.get()
    }
    pub(crate) fn detach(&self) {
        self.attached.set(false);
        self.surface.attach(None, 0, 0);
        self.surface.commit();
    }

    pub(crate) fn present(&mut self, file: &std::fs::File, len: i32, [w, h]: [i32; 2], id: u64) {
        let q = self.queue.handle();
        let pool = self
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), len, &q, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &q, id);
        pool.destroy();
        self.surface.attach(Some(&buffer), 0, 0);
        self.state.held.insert(id, buffer);
        self.attached.set(true);
        self.surface.damage(0, 0, w, h);
        self.surface.commit();
    }

    pub(crate) fn waiting(&self) -> bool {
        self.state.held.len() > usize::from(self.attached())
    }

    pub(crate) fn released(&mut self) -> Vec<u64> {
        let _ = self.queue.dispatch_pending(&mut self.state);
        std::mem::take(&mut self.state.released)
    }
}
