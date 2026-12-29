//! The window a script of a page opens and goes on speaking to, as a sign-in
//! does that hands its result back. It is a window of this program with the
//! page inside, and says which site it shows: a page asks for a password in
//! it, and has no address field.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use tsumugi_cef::{Ask, PageId, Place, Tell};

use super::Page;
use super::host::Host;
use super::link::{Link, Member};

/// The size of a popup that asks for none, and the bounds of one that does.
const SIZE: [i32; 2] = [520, 640];
const SMALLEST: i32 = 200;
const LARGEST: [i32; 2] = [1600, 1200];

pub(super) struct Popup {
    window: gtk::Window,
    site: gtk::Label,
    pub(super) host: Host,
    link: Weak<Link>,
    page: PageId,
    /// The page of the view the popup came from, and its name.
    owner: PageId,
    opener: Weak<Page>,
    title: RefCell<String>,
}

fn size(asked: Option<[i32; 2]>) -> [i32; 2] {
    let [width, height] = asked.unwrap_or(SIZE);
    [
        width.clamp(SMALLEST, LARGEST[0]),
        height.clamp(SMALLEST, LARGEST[1]),
    ]
}

/// What the popup says of where it is: the site, and whether what is typed
/// there can be read on the way.
fn site(url: &str) -> String {
    let name = crate::browser::name_of(url);
    match url.split_once("://") {
        Some(("http", _)) => format!("{name} — not secure"),
        Some(_) => name,
        None => String::new(),
    }
}

impl Popup {
    /// Open a popup over `top` for `opener`, and say where its page goes.
    pub fn open(
        link: &Rc<Link>,
        owner: PageId,
        opener: &Rc<Page>,
        top: Option<&gtk::Window>,
        asked: Option<[i32; 2]>,
    ) -> Result<Place, String> {
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("Tsumugi");
        window.set_transient_for(top);
        window.set_type_hint(gtk::gdk::WindowTypeHint::Dialog);
        let parts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.add(&parts);
        let site = gtk::Label::new(None);
        site.set_margin(6);
        site.set_ellipsize(gtk::pango::EllipsizeMode::Start);
        parts.pack_start(&site, false, false, 0);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        parts.pack_start(&content, true, true, 0);
        let [width, height] = size(asked);
        parts.show_all();
        let (_, bar) = site.preferred_height();
        window.set_default_size(width, height + bar);
        let host = match Host::new(&content) {
            Ok(host) => host,
            Err(error) => {
                // SAFETY: the window was made here and nothing else holds it.
                unsafe { window.destroy() };
                return Err(error);
            }
        };
        let page = link.name();
        host.serve(link, page);
        let place = Place {
            page,
            parent: host.window(),
            size: host.device([f64::from(width), f64::from(height)]),
        };
        if host.window() == 0 {
            // The popup is registered by the helper only after the opener
            // has answered its synchronous request.
            let starting = Rc::downgrade(link);
            let area = host.area().downgrade();
            gtk::glib::idle_add_local_once(move || {
                if let (Some(link), Some(area)) = (starting.upgrade(), area.upgrade()) {
                    link.ask(&Ask::Scale {
                        page,
                        scale: area.scale_factor(),
                    });
                    link.ask(&Ask::Focus {
                        page,
                        on: area.has_focus(),
                    });
                }
            });
        }
        let resizing = Rc::downgrade(link);
        host.area().connect_size_allocate(move |area, now| {
            if let Some(link) = resizing.upgrade() {
                let scale = area.scale_factor().max(1);
                let size = [now.width() * scale, now.height() * scale];
                link.ask(&Ask::Resize { page, size });
            }
        });
        let closing = Rc::downgrade(link);
        window.connect_delete_event(move |_, _| {
            if let Some(link) = closing.upgrade() {
                link.close(page, None);
            }
            // The window goes when its page has.
            gtk::glib::Propagation::Stop
        });
        host.area().grab_focus();
        window.present();
        link.add(
            page,
            Member::Popup(Rc::new(Self {
                window,
                site,
                host,
                link: Rc::downgrade(link),
                page,
                owner,
                opener: Rc::downgrade(opener),
                title: RefCell::default(),
            })),
        );
        Ok(place)
    }

    pub fn owner(&self) -> PageId {
        self.owner
    }

    pub fn hide(&self) {
        self.window.hide();
    }

    pub fn told(&self, tell: Tell) {
        match tell {
            Tell::Address { url, .. } => {
                self.site.set_text(&site(&url));
                self.name();
            }
            Tell::Title { title, .. } => {
                self.title.replace(title);
                self.name();
            }
            Tell::Surface { event, .. } => self.host.event(event),
            Tell::Focused { .. } => self.host.focused(),
            // Nothing is left to show or to hand back.
            Tell::Terminated { .. } => {
                if let Some(link) = self.link.upgrade() {
                    link.close(self.page, None);
                }
            }
            // The rules for where it may go are its opener's, and so are the
            // windows it opens and the files it downloads.
            Tell::Navigating { .. }
            | Tell::NewWindow { .. }
            | Tell::Popup { .. }
            | Tell::Downloading { .. } => {
                if let Some(opener) = self.opener.upgrade() {
                    opener.told(tell);
                }
            }
            _ => {}
        }
    }

    fn name(&self) {
        let (site, title) = (self.site.text(), self.title.borrow());
        self.window.set_title(&if title.is_empty() {
            site.to_string()
        } else {
            format!("{site} — {title}")
        });
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: the window is the popup's own, on GTK's thread.
        unsafe { self.window.destroy() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_is_never_too_small_to_read_or_larger_than_a_screen() {
        assert_eq!(size(None), SIZE);
        assert_eq!(size(Some([600, 700])), [600, 700]);
        assert_eq!(size(Some([1, 1])), [SMALLEST, SMALLEST]);
        assert_eq!(size(Some([9000, 9000])), LARGEST);
    }

    #[test]
    fn a_popup_says_which_site_asks_and_whether_it_is_read_on_the_way() {
        assert_eq!(site("https://github.com/login?a=b"), "github.com");
        assert_eq!(site("https://github.com@evil.test/"), "evil.test");
        assert_eq!(site("http://sso.test/"), "sso.test — not secure");
        assert_eq!(site("about:blank"), "");
        assert_eq!(site(""), "");
    }
}
