//! Chromium, which a program of its own runs through CEF. The pages are its
//! X11 windows inside this one, and everything else goes over a socket.

mod host;
mod link;
mod popup;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dioxus::desktop::DesktopContext;
use gtk::prelude::*;
use tsumugi_cef::{Ask, PageId, Tell};

use super::{
    BrowserContext, DownloadStarted, Later, Load, Log, PageEvents, PageStart, PageView, Profile,
    Region, Termination,
};
use crate::native_layer::{Child, Layer};
use host::Host;
pub(super) use link::Chromium;
use link::{Download, Link};

/// The size a page is laid out at until it is first placed.
const UNPLACED: [i32; 2] = [1280, 800];

pub(super) struct Context {
    chromium: Rc<Chromium>,
    profile: PathBuf,
}

impl Context {
    pub fn new(chromium: Rc<Chromium>, profile: &Profile) -> Self {
        Self {
            profile: chromium.profile(profile),
            chromium,
        }
    }

    pub fn page_on(
        &self,
        layer: &Layer,
        start: PageStart,
        mut events: PageEvents,
    ) -> Result<View, String> {
        let download_started =
            std::mem::replace(&mut events.download_started, Box::new(|_, _| false));
        let child = layer.interactive_child();
        let host = Host::new(&child.widget)?;
        let page = Rc::new(Page {
            chromium: self.chromium.clone(),
            profile: self.profile.clone(),
            scripts: start.scripts,
            events,
            download_started: RefCell::new(download_started),
            place: RefCell::new(Some((child, host))),
            size: Cell::new(UNPLACED),
            shown: Cell::new(false),
            at: RefCell::default(),
            address: RefCell::default(),
            calls: RefCell::default(),
            made: RefCell::default(),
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
        Ok(Box::new(self.page_on(
            &Layer::of(desktop)?,
            start,
            events,
        )?))
    }
}

/// Where a page is in the window. Kept until Chromium has closed the page's
/// own window inside it.
type Placed = (Child, Host);

/// What to do with the JSON a page answers an evaluation with.
type Answered = Box<dyn FnOnce(String) + Send>;

/// Hears the base64 of what was made of a page, or why it was not.
type Made = tokio::sync::oneshot::Sender<Result<String, String>>;

struct Page {
    chromium: Rc<Chromium>,
    profile: PathBuf,
    scripts: Vec<&'static str>,
    events: PageEvents,
    download_started: RefCell<DownloadStarted>,
    /// None once the view is dropped.
    place: RefCell<Option<Placed>>,
    /// In device pixels.
    size: Cell<[i32; 2]>,
    shown: Cell<bool>,
    /// The program drawing the page and its name there; none after the
    /// program ended, until the page is loaded again.
    at: RefCell<Option<(Rc<Link>, PageId)>>,
    address: RefCell<String>,
    /// The evaluations not answered yet.
    calls: RefCell<HashMap<u64, Answered>>,
    /// The pictures and PDFs being made.
    made: RefCell<HashMap<u64, Made>>,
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
        if host.window() == 0 {
            link.ask(&Ask::Scale {
                page,
                scale: host.area().scale_factor(),
            });
        }
        if self.shown.get() {
            link.ask(&Ask::Show { page, on: true });
        }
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
            Tell::Downloading {
                question,
                download,
                url,
                name,
                ..
            } => self.download(question, download, url, &name),
            Tell::Made { call, result, .. } => {
                let done = self.made.borrow_mut().remove(&call);
                if let Some(done) = done {
                    let _ = done.send(result);
                }
            }
            Tell::Evaluated { call, result, .. } => {
                let done = self.calls.borrow_mut().remove(&call);
                if let (Some(done), Some(result)) = (done, result) {
                    done(result);
                }
            }
            Tell::Surface { event, .. } => {
                if let Some((_, host)) = &*self.place.borrow() {
                    host.event(event)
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
            Tell::Picture { .. }
            | Tell::Ready { .. }
            | Tell::Title { .. }
            | Tell::Downloaded { .. } => {}
        }
    }

    /// The page is not drawn any more, though its view is open: the program
    /// ended.
    fn lost(&self) {
        self.at.borrow_mut().take();
        self.calls.borrow_mut().clear();
        self.made.borrow_mut().clear();
        (self.events.terminated)(Termination::Crashed);
    }

    /// Have the program make something of the page, and give its bytes.
    async fn make(&self, ask: impl FnOnce(PageId, u64) -> Ask) -> Result<Vec<u8>, String> {
        use base64::Engine;
        if self.at.borrow().is_none() {
            return Err("The page has ended; reload it first".into());
        }
        let call = self.new_call();
        let (done, made) = tokio::sync::oneshot::channel();
        self.made.borrow_mut().insert(call, done);
        let _forget = Forget { page: self, call };
        self.ask(|page| ask(page, call));
        let data = made.await.map_err(|_| "The page went away")??;
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|error| error.to_string())
    }

    /// Ask something `done` hears the answer to; it is dropped when none comes.
    fn call(&self, done: Answered, ask: impl FnOnce(PageId, u64) -> Ask) {
        if self.at.borrow().is_none() {
            return;
        }
        let call = self.new_call();
        self.calls.borrow_mut().insert(call, done);
        self.ask(|page| ask(page, call));
    }

    fn new_call(&self) -> u64 {
        self.next_call.replace(self.next_call.get() + 1)
    }

    /// Say where the download a script or a link of this page, or of a popup
    /// of it, asks for is kept.
    fn download(self: &Rc<Self>, question: u64, download: u64, url: String, name: &str) {
        let Some((link, _)) = self.at.borrow().clone() else {
            return;
        };
        let mut path = kept_as(&downloads_folder(), name);
        let taken = (self.download_started.borrow_mut())(url.clone(), &mut path);
        if taken {
            if let Some(folder) = path.parent() {
                // Chromium says that it failed when the folder is not there.
                let _ = std::fs::create_dir_all(folder);
            }
            link.downloading(
                download,
                Download {
                    page: self.clone(),
                    url,
                    path: path.clone(),
                },
            );
        }
        link.ask(&Ask::Download {
            question,
            path: taken.then_some(path),
        });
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

/// Drops what waits for `call` once nobody does: whoever asked can give up.
struct Forget<'a> {
    page: &'a Page,
    call: u64,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.page.made.borrow_mut().remove(&self.call);
    }
}

fn downloads_folder() -> PathBuf {
    gtk::glib::user_special_dir(gtk::glib::UserDirectory::Downloads)
        .unwrap_or_else(gtk::glib::home_dir)
}

/// The file in `folder` for a download a site calls `name`, which can say
/// nothing of the folder.
fn kept_as(folder: &Path, name: &str) -> PathBuf {
    folder.join(Path::new(name).file_name().unwrap_or("download".as_ref()))
}

/// The paper the desktop prints on, in inches.
fn paper() -> [f64; 2] {
    let size = gtk::PaperSize::new(None);
    [size.width(gtk::Unit::Inch), size.height(gtk::Unit::Inch)]
}

pub(super) struct View {
    page: Rc<Page>,
}

impl Drop for View {
    fn drop(&mut self) {
        let place = self.page.place.borrow_mut().take();
        self.page.calls.borrow_mut().clear();
        self.page.made.borrow_mut().clear();
        let at = self.page.at.borrow_mut().take();
        if let (Some(place), Some((link, page))) = (place, at) {
            place.0.widget.hide();
            link.close(page, Some(place));
        }
    }
}

impl PageView for View {
    #[cfg(test)]
    fn test_area(&self) -> Option<gtk::DrawingArea> {
        Some(self.page.place.borrow().as_ref()?.1.area().clone())
    }
    #[cfg(test)]
    fn test_attached(&self, popup: bool) -> bool {
        self.page
            .place
            .borrow()
            .as_ref()
            .is_some_and(|(_, h)| h.attached(popup))
    }
    fn focus_after_address(&self) {
        if let Some((_, host)) = &*self.page.place.borrow()
            && host.window() == 0
        {
            host.area().grab_focus();
        }
    }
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
        if self.page.shown.replace(on) != on {
            self.page.ask(|page| Ask::Show { page, on });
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
        self.page.call(done, |page, call| Ask::Evaluate {
            page,
            call,
            script: script.into(),
        });
        Ok(())
    }

    fn log(&self, log: Log, done: Box<dyn FnOnce(String) + Send>) -> bool {
        let log = match log {
            Log::Console(limit) => tsumugi_cef::Log::Console { limit },
            Log::Network(limit) => tsumugi_cef::Log::Network { limit },
            Log::Capture(on) => tsumugi_cef::Log::Capture { on },
        };
        self.page
            .call(done, |page, call| Ask::Log { page, call, log });
        true
    }

    fn capture_snapshot(&self, region: Region) -> Later<'_, image::DynamicImage> {
        Box::pin(async move {
            let whole = match region {
                Region::Visible => None,
                Region::Whole(size) => Some(size),
            };
            let made = self
                .page
                .make(|page, call| Ask::Capture { page, call, whole });
            let png = made.await?;
            // A long page takes a while to unpack.
            tokio::task::spawn_blocking(move || image::load_from_memory(&png))
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        })
    }

    fn print_to_pdf(&self) -> Later<'_, Vec<u8>> {
        Box::pin(self.page.make(|page, call| Ask::Print {
            page,
            call,
            paper: paper(),
        }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_stays_in_its_folder_whatever_the_site_calls_it() {
        let folder = Path::new("/home/me/Downloads");
        for (name, kept) in [
            ("report.pdf", "report.pdf"),
            ("../../.bashrc", ".bashrc"),
            ("/etc/passwd", "passwd"),
            ("..", "download"),
            ("", "download"),
        ] {
            assert_eq!(kept_as(folder, name), folder.join(kept), "{name:?}");
        }
    }
}
