//! Chromium, which a program of its own runs through CEF. The pages are its
//! X11 windows inside this one, and everything else goes over a socket.

mod host;
mod link;
mod popup;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use dioxus::desktop::DesktopContext;
use gtk::prelude::*;
use tsumugi_cef::{Ask, PageId, Tell};

use super::{
    BrowserContext, Later, Load, PageEvents, PageStart, PageView, Profile, Region, Stage,
    Termination,
};
use crate::native_layer::{Child, Layer};
use host::Host;
pub(super) use link::Chromium;
use link::Link;

/// The size a page is laid out at until it is first placed.
const UNPLACED: [i32; 2] = [1280, 800];

pub(super) struct Context {
    chromium: Rc<Chromium>,
    profile: PathBuf,
    stage: Rc<Stage>,
}

impl Context {
    pub fn new(chromium: Rc<Chromium>, profile: &Profile, stage: Rc<Stage>) -> Self {
        Self {
            profile: chromium.profile(profile),
            chromium,
            stage,
        }
    }

    pub fn page_on(
        &self,
        layer: &Layer,
        start: PageStart,
        events: PageEvents,
    ) -> Result<View, String> {
        let child = layer.interactive_child();
        let host = Host::new(&child.widget)?;
        let page = Rc::new(Page {
            chromium: self.chromium.clone(),
            profile: self.profile.clone(),
            scripts: start.scripts,
            events,
            place: RefCell::new(Some((child, host))),
            size: Cell::new(UNPLACED),
            at: RefCell::default(),
            address: RefCell::default(),
            calls: RefCell::default(),
            next_call: Cell::new(1),
        });
        page.open(&start.url)?;
        Ok(View { page })
    }
}

impl BrowserContext for Context {
    fn page(
        &self,
        desktop: &DesktopContext,
        start: PageStart,
        events: PageEvents,
    ) -> Result<Box<dyn PageView>, String> {
        let layer = self.stage.layer(desktop)?;
        Ok(Box::new(self.page_on(&layer, start, events)?))
    }
}

/// Where a page is in the window. Kept until Chromium has closed the page's
/// own window inside it.
type Placed = (Child, Host);

/// What to do with the JSON a page answers an evaluation with.
type Answered = Box<dyn FnOnce(String) + Send>;

struct Page {
    chromium: Rc<Chromium>,
    profile: PathBuf,
    scripts: Vec<&'static str>,
    events: PageEvents,
    /// None once the view is dropped.
    place: RefCell<Option<Placed>>,
    /// In device pixels.
    size: Cell<[i32; 2]>,
    /// The program drawing the page and its name there; none after the
    /// program ended, until the page is loaded again.
    at: RefCell<Option<(Rc<Link>, PageId)>>,
    address: RefCell<String>,
    /// The evaluations not answered yet.
    calls: RefCell<HashMap<u64, Answered>>,
    next_call: Cell<u64>,
}

impl Page {
    /// Have the page made, at `url`.
    fn open(self: &Rc<Self>, url: &str) -> Result<(), String> {
        let link = self.chromium.link()?;
        let page = link.name();
        let place = self.place.borrow();
        let (_, host) = place.as_ref().ok_or("The page is closed")?;
        host.serve(&link, page);
        link.add(page, link::Member::Page(self.clone()));
        link.ask(&Ask::Open {
            page,
            parent: host.window(),
            size: self.size.get(),
            profile: self.profile.clone(),
            url: url.into(),
            scripts: self.scripts.iter().map(|s| (*s).into()).collect(),
        });
        *self.at.borrow_mut() = Some((link, page));
        Ok(())
    }

    fn ask(&self, ask: impl FnOnce(PageId) -> Ask) {
        let at = self.at.borrow().clone();
        if let Some((link, page)) = at {
            link.ask(&ask(page));
        }
    }

    fn told(self: &Rc<Self>, tell: Tell) {
        match tell {
            Tell::Address { url, .. } => *self.address.borrow_mut() = url,
            Tell::LoadStarted { .. } => (self.events.load)(Load::Started),
            Tell::LoadFinished { .. } => (self.events.load)(Load::Finished),
            Tell::Message { text, .. } => (self.events.message)(text),
            Tell::NewWindow { url, .. } => (self.events.new_window)(url),
            Tell::Navigating { question, url, .. } => {
                let allow = (self.events.navigation)(url);
                self.ask(|_| Ask::Navigate { question, allow });
            }
            Tell::Popup {
                question,
                url,
                size,
                ..
            } => self.popup(question, &url, size),
            Tell::Evaluated { call, result, .. } => {
                let done = self.calls.borrow_mut().remove(&call);
                if let (Some(done), Some(result)) = (done, result) {
                    done(result);
                }
            }
            Tell::Focused { .. } => {
                if let Some((_, host)) = &*self.place.borrow() {
                    host.focused();
                }
            }
            Tell::Terminated { out_of_memory, .. } => (self.events.terminated)(if out_of_memory {
                Termination::OutOfMemory
            } else {
                Termination::Crashed
            }),
            Tell::Closed { .. } => self.lost(),
            Tell::Ready { .. } | Tell::Title { .. } => {}
        }
    }

    /// The page is not drawn any more, though its view is open: the program
    /// ended.
    fn lost(&self) {
        self.at.borrow_mut().take();
        self.calls.borrow_mut().clear();
        (self.events.terminated)(Termination::Crashed);
    }

    /// Open the window a script of this page, or of a popup of it, asks for.
    fn popup(self: &Rc<Self>, question: u64, url: &str, size: Option<[i32; 2]>) {
        let Some((link, owner)) = self.at.borrow().clone() else {
            return;
        };
        let allowed = url.is_empty() || (self.events.navigation)(url.into());
        let top = self
            .place
            .borrow()
            .as_ref()
            .and_then(|(child, _)| child.widget.toplevel())
            .and_then(|top| top.downcast::<gtk::Window>().ok());
        let place = allowed
            .then(|| popup::Popup::open(&link, owner, self, top.as_ref(), size))
            .and_then(Result::ok);
        link.ask(&Ask::Popup { question, place });
    }
}

pub(super) struct View {
    page: Rc<Page>,
}

impl Drop for View {
    fn drop(&mut self) {
        let place = self.page.place.borrow_mut().take();
        self.page.calls.borrow_mut().clear();
        let at = self.page.at.borrow_mut().take();
        if let (Some(place), Some((link, page))) = (place, at) {
            place.0.widget.hide();
            link.close(page, Some(place));
        }
    }
}

impl PageView for View {
    fn url(&self) -> Result<String, String> {
        Ok(self.page.address.borrow().clone())
    }

    fn load_url(&self, url: &str) -> Result<(), String> {
        if self.page.at.borrow().is_none() {
            return self.page.open(url);
        }
        self.page.ask(|page| Ask::Load {
            page,
            url: url.into(),
        });
        Ok(())
    }

    fn reload(&self) -> Result<(), String> {
        self.load_again(false)
    }

    fn reload_bypass_cache(&self) -> Result<(), String> {
        self.load_again(true)
    }

    fn go_back(&self) -> Result<(), String> {
        self.page.ask(|page| Ask::Back { page });
        Ok(())
    }

    fn go_forward(&self) -> Result<(), String> {
        self.page.ask(|page| Ask::Forward { page });
        Ok(())
    }

    fn set_bounds(&self, rect: [f64; 4]) {
        let place = self.page.place.borrow();
        let Some((child, host)) = &*place else {
            return;
        };
        child.set_bounds(rect);
        let size = host.device([rect[2], rect[3]]);
        if self.page.size.replace(size) != size {
            self.page.ask(|page| Ask::Resize { page, size });
        }
    }

    fn set_visible(&self, on: bool) {
        if let Some((child, _)) = &*self.page.place.borrow() {
            child.widget.set_visible(on);
        }
    }

    fn evaluate_script(&self, script: &str) -> Result<(), String> {
        self.page.ask(|page| Ask::Run {
            page,
            script: script.into(),
        });
        Ok(())
    }

    fn evaluate_script_with_callback(
        &self,
        script: &str,
        done: Box<dyn FnOnce(String) + Send>,
    ) -> Result<(), String> {
        if self.page.at.borrow().is_none() {
            return Ok(());
        }
        let call = self.page.next_call.replace(self.page.next_call.get() + 1);
        self.page.calls.borrow_mut().insert(call, done);
        self.page.ask(|page| Ask::Evaluate {
            page,
            call,
            script: script.into(),
        });
        Ok(())
    }

    fn capture_snapshot(&self, _region: Region) -> Later<'_, image::DynamicImage> {
        Box::pin(async { Err("Pictures of a page drawn by Chromium are not made yet".into()) })
    }

    fn print_to_pdf(&self) -> Later<'_, Vec<u8>> {
        Box::pin(async { Err("A page drawn by Chromium is not exported as a PDF yet".into()) })
    }
}

impl View {
    fn load_again(&self, bypass_cache: bool) -> Result<(), String> {
        if self.page.at.borrow().is_none() {
            let address = self.page.address.borrow().clone();
            return self.page.open(&address);
        }
        self.page.ask(|page| Ask::Reload { page, bypass_cache });
        Ok(())
    }
}
