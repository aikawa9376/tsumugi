//! Native children anchored to rectangles in the desktop page. The consoles
//! and the browser's pages of a window lie on one layer over it.

use dioxus::desktop::wry::WebViewExtUnix;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub(crate) mod gpu;

pub(crate) fn uncovered([width, height]: [f64; 2], cover: Option<[f64; 4]>) -> gtk::cairo::Region {
    let region = gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(
        0,
        0,
        width.ceil() as i32,
        height.ceil() as i32,
    ));
    if let Some([x, y, w, h]) = cover {
        let (left, top) = (x.floor() as i32, y.floor() as i32);
        region
            .subtract_rectangle(&gtk::cairo::RectangleInt::new(
                left,
                top,
                (x + w).ceil() as i32 - left,
                (y + h).ceil() as i32 - top,
            ))
            .expect("valid console cover");
    }
    region
}

pub(crate) struct Child {
    pub(crate) widget: gtk::Box,
    bounds: Rc<Cell<[i32; 4]>>,
    overlay: gtk::Overlay,
    handler: Option<gtk::glib::SignalHandlerId>,
}

impl Child {
    pub(crate) fn set_bounds(&self, [x, y, w, h]: [f64; 4]) {
        self.bounds.set([
            x.round() as i32,
            y.round() as i32,
            w.floor().max(1.0) as i32,
            h.floor().max(1.0) as i32,
        ]);
        self.overlay.queue_resize();
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.widget.parent().as_ref() == Some(self.overlay.upcast_ref()) {
            if let Some(handler) = self.handler.take() {
                self.overlay.disconnect(handler);
            }
            self.overlay.remove(&self.widget);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Layer {
    overlay: gtk::Overlay,
    pub(crate) fixed: gtk::Fixed,
}

impl Layer {
    /// The layer over the page of `desktop`, put there by whoever asks first.
    pub(crate) fn of(desktop: &dioxus::desktop::DesktopContext) -> Result<Self, String> {
        Self::over(&desktop.webview.webview())
    }

    pub(crate) fn interactive_child(&self) -> Child {
        let child = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let bounds = Rc::new(Cell::new([0, 0, 1, 1]));
        let position = bounds.clone();
        let weak = child.downgrade();
        let handler = self.overlay.connect_get_child_position(move |_, widget| {
            let child = weak.upgrade()?;
            if widget != child.upcast_ref::<gtk::Widget>() {
                return None;
            }
            let [x, y, w, h] = position.get();
            Some(gtk::Allocation::new(x, y, w, h))
        });
        self.overlay.add_overlay(&child);
        self.overlay.set_overlay_pass_through(&child, false);
        Child {
            widget: child,
            bounds,
            overlay: self.overlay.clone(),
            handler: Some(handler),
        }
    }

    /// The layer over `webview`. Putting one there takes the page out of the
    /// window and back in, above whatever is on a layer already there, so the
    /// widgets themselves say whether there is one.
    pub(crate) fn over(webview: &impl IsA<gtk::Widget>) -> Result<Self, String> {
        if let Some(layer) = Self::found(webview) {
            return Ok(layer);
        }
        let parent = webview
            .parent()
            .and_then(|p| p.downcast::<gtk::Container>().ok())
            .ok_or("The desktop webview has no GTK container")?;
        let overlay = gtk::Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        let fixed = gtk::Fixed::new();
        fixed.set_hexpand(true);
        fixed.set_vexpand(true);
        parent.remove(webview);
        overlay.add(webview);
        if let Some(parent) = parent.downcast_ref::<gtk::Box>() {
            parent.pack_start(&overlay, true, true, 0);
        } else {
            parent.add(&overlay);
        }
        overlay.add_overlay(&fixed);
        // Displays start as paint only; interactive children opt into input.
        overlay.set_overlay_pass_through(&fixed, true);
        overlay.show_all();
        Ok(Self { overlay, fixed })
    }

    fn found(webview: &impl IsA<gtk::Widget>) -> Option<Self> {
        let overlay = webview.parent()?.downcast::<gtk::Overlay>().ok()?;
        let fixed = overlay
            .children()
            .into_iter()
            .find_map(|child| child.downcast::<gtk::Fixed>().ok())?;
        Some(Self { overlay, fixed })
    }

    /// What was placed on the layer last.
    #[cfg(test)]
    pub(crate) fn last_child(&self) -> gtk::Widget {
        self.overlay.children().pop().expect("a child")
    }

    #[cfg(test)]
    pub(crate) fn passes_input(&self) -> bool {
        self.overlay.is_overlay_pass_through(&self.fixed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a GTK display"]
    fn a_page_has_one_layer_whoever_asks_for_it_first() {
        gtk::init().unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let page = gtk::DrawingArea::new();
        parent.pack_start(&page, true, true, 0);
        window.add(&parent);
        window.show_all();
        let consoles = Layer::over(&page).unwrap();
        let shown = gtk::DrawingArea::new();
        consoles.fixed.put(&shown, 0, 0);
        shown.show();
        let child = consoles.interactive_child();
        // Neither the page nor what is on the layer is taken out again.
        let left = Rc::new(Cell::new(0));
        for widget in [page.upcast_ref::<gtk::Widget>(), shown.upcast_ref()] {
            let left = left.clone();
            widget.connect_unrealize(move |_| left.set(left.get() + 1));
        }
        let pages = Layer::over(&page).unwrap();
        assert_eq!(pages.overlay, consoles.overlay);
        assert_eq!(pages.fixed, consoles.fixed);
        assert_eq!(page.parent(), Some(consoles.overlay.clone().upcast()));
        assert_eq!(consoles.overlay.parent(), Some(parent.upcast()));
        assert_eq!(left.get(), 0);
        // A layer whose children are gone is found still.
        drop(child);
        consoles.fixed.remove(&shown);
        assert_eq!(Layer::over(&page).unwrap().overlay, consoles.overlay);
        // SAFETY: the window is this test's own, on GTK's thread.
        unsafe { window.destroy() };
    }
}
