//! What the browser asks of the engine that draws its pages. The tabs, the
//! toolbar, the picker, the agent's commands and the search speak only to
//! these types, so that a platform can be given another engine.
//!
//! Every call is made on the window's thread and every event arrives on it.
//! An event may arrive in the middle of a call to the view, so whoever makes
//! a call holds no lock or borrow that a handler takes.

#[cfg(target_os = "linux")]
mod cef;
mod wry;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::desktop::DesktopContext;

/// What an engine gives later: the future is polled on the window's thread.
pub(super) type Later<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + 'a>>;

/// How much of a page a picture takes in.
#[derive(Clone, Copy)]
pub(super) enum Region {
    /// What is in view.
    Visible,
    /// The whole document, scrolled or not, `[width, height]` in CSS pixels.
    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "only macOS is told the size to take in")
    )]
    Whole([f64; 2]),
}

/// A page as its engine draws it. It is made hidden, and dropping it closes
/// it.
pub(super) trait PageView {
    /// The address of the page, empty or `about:blank` for none.
    fn url(&self) -> Result<String, String>;
    fn load_url(&self, url: &str) -> Result<(), String>;
    /// Load the page again. After its process ended this starts another.
    fn reload(&self) -> Result<(), String>;
    /// Load the page again, asking the network for it and what it draws on
    /// instead of trusting what the cache holds.
    fn reload_bypass_cache(&self) -> Result<(), String>;
    fn go_back(&self) -> Result<(), String>;
    fn go_forward(&self) -> Result<(), String>;

    /// Put the page at `[x, y, width, height]` of the window's content, in
    /// logical pixels.
    fn set_bounds(&self, rect: [f64; 4]);
    /// Show or hide the page. A page hidden goes on running, and can still be
    /// pictured and printed.
    fn set_visible(&self, on: bool);

    /// Run `script` in the main frame.
    fn evaluate_script(&self, script: &str) -> Result<(), String>;
    /// Run `script` in the main frame and hand `done` the JSON of its result,
    /// which is empty, `undefined` or `null` for none. `done` is dropped
    /// uncalled when the page cannot answer: it goes away first, or it has not
    /// loaded its first document yet.
    fn evaluate_script_with_callback(
        &self,
        script: &str,
        done: Box<dyn FnOnce(String) + Send>,
    ) -> Result<(), String>;

    /// A picture of `region`. Whoever asks sets how long it may take.
    fn capture_snapshot(&self, region: Region) -> Later<'_, image::DynamicImage>;
    /// The page as a PDF, laid out as for print. Whoever asks sets how long
    /// it may take.
    fn print_to_pdf(&self) -> Later<'_, Vec<u8>>;
}

/// The website data of one profile, which the pages made in it share. A page
/// keeps what it needs of its context alive.
pub(super) trait BrowserContext {
    /// Make a page in the window `desktop`.
    fn page(
        &self,
        desktop: &DesktopContext,
        start: PageStart,
        events: PageEvents,
    ) -> Result<Box<dyn PageView>, String>;
}

/// Where a context keeps its website data.
pub(super) struct Profile {
    /// A directory of the profile's own, which exists.
    pub directory: PathBuf,
    /// Names the profile to an engine that chooses the place itself.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only macOS chooses the place itself")
    )]
    pub id: [u8; 32],
}

/// What a page is made with.
pub(super) struct PageStart {
    pub url: String,
    /// The scripts run in the main frame of every document before its own, in
    /// this order. They reach the window through
    /// `window.ipc.postMessage(string)`, which the engine provides.
    pub scripts: Vec<&'static str>,
}

/// How far the load of a document has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Load {
    Started,
    Finished,
}

/// Why the process that runs a page ended by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "only Linux's engine is asked why")
)]
pub(super) enum Termination {
    Crashed,
    OutOfMemory,
}

/// Hears of a download of an address and the path it is to be kept at, which it
/// may change; false refuses the download.
pub(super) type DownloadStarted = Box<dyn FnMut(String, &mut PathBuf) -> bool>;

/// What a page tells the window.
pub(super) struct PageEvents {
    /// Whether the page may go to an address.
    pub navigation: Box<dyn Fn(String) -> bool>,
    /// The page asked for a new window at an address. The engine opens none.
    pub new_window: Box<dyn Fn(String) + Send + Sync>,
    pub load: Box<dyn Fn(Load)>,
    /// A script posted a message.
    pub message: Box<dyn Fn(String)>,
    /// The page's process ended, other than by the view being closed. The
    /// view stays, blank, until it is loaded again.
    pub terminated: Box<dyn Fn(Termination)>,
    /// A download starts. An engine whose downloads belong to the context
    /// tells one page of the context about all of them.
    pub download_started: DownloadStarted,
    /// The download of an address ended, kept at the path if the engine says
    /// where, and whether it succeeded.
    pub download_finished: Box<dyn Fn(String, Option<PathBuf>, bool)>,
}

/// Makes the contexts of a window, and holds what the pages of all of them
/// are placed on.
#[derive(Default)]
pub(super) struct Engine {
    #[cfg(target_os = "linux")]
    stage: Rc<Stage>,
    /// Chromium, once the first context asked for it; none where this window
    /// has to do without it.
    #[cfg(target_os = "linux")]
    chromium: std::cell::OnceCell<Option<Rc<cef::Chromium>>>,
}

impl Engine {
    /// A context keeping its website data in `profile`. On Linux Chromium
    /// draws its pages where it is installed, and the platform's web view
    /// anywhere else.
    pub fn context(&self, profile: Profile) -> Rc<dyn BrowserContext> {
        #[cfg(target_os = "linux")]
        {
            let chromium = self
                .chromium
                .get_or_init(|| match cef::Chromium::start(&profile) {
                    Ok(chromium) => Some(chromium),
                    Err(reason) => {
                        tracing::info!("browsing with WebKitGTK: {reason}");
                        None
                    }
                });
            if let Some(chromium) = chromium {
                return Rc::new(cef::Context::new(
                    chromium.clone(),
                    &profile,
                    self.stage.clone(),
                ));
            }
        }
        Rc::new(wry::Context::new(
            profile,
            #[cfg(target_os = "linux")]
            self.stage.clone(),
        ))
    }
}

/// The layer over the window that pages are placed on, put there with the
/// first page.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Stage(std::cell::RefCell<Option<Rc<crate::native_layer::Layer>>>);

#[cfg(target_os = "linux")]
impl Stage {
    fn layer(&self, desktop: &DesktopContext) -> Result<Rc<crate::native_layer::Layer>, String> {
        let mut layer = self.0.borrow_mut();
        if let Some(layer) = &*layer {
            return Ok(layer.clone());
        }
        let installed = Rc::new(crate::native_layer::Layer::install(desktop)?);
        *layer = Some(installed.clone());
        Ok(installed)
    }
}

/// What a native test makes its pages with: the engine's own context, on a
/// layer of the test's.
#[cfg(all(test, target_os = "linux"))]
pub(super) mod testing {
    use super::*;

    pub(in crate::browser) struct TestContext(Kind);

    enum Kind {
        WebKit(wry::Context),
        Chromium(cef::Context),
    }

    fn profile(directory: PathBuf) -> Profile {
        Profile {
            directory,
            id: [0; 32],
        }
    }

    impl TestContext {
        pub fn new(directory: PathBuf) -> Self {
            Self(Kind::WebKit(wry::Context::new(
                profile(directory),
                Rc::default(),
            )))
        }

        /// Contexts of one Chromium, which the test needs `CEF_PATH` for.
        pub fn chromium<const N: usize>(directories: [PathBuf; N]) -> [Self; N] {
            let profiles = directories.map(profile);
            let chromium = cef::Chromium::start(&profiles[0]).unwrap();
            profiles.map(|profile| {
                Self(Kind::Chromium(cef::Context::new(
                    chromium.clone(),
                    &profile,
                    Rc::default(),
                )))
            })
        }

        pub fn page(
            &self,
            layer: &crate::native_layer::Layer,
            start: PageStart,
            events: PageEvents,
        ) -> Box<dyn PageView> {
            match &self.0 {
                Kind::WebKit(context) => Box::new(context.page_on(layer, start, events).unwrap()),
                Kind::Chromium(context) => Box::new(context.page_on(layer, start, events).unwrap()),
            }
        }
    }

    impl Default for PageEvents {
        fn default() -> Self {
            Self {
                navigation: Box::new(|_| true),
                new_window: Box::new(|_| {}),
                load: Box::new(|_| {}),
                message: Box::new(|_| {}),
                terminated: Box::new(|_| {}),
                download_started: Box::new(|_, _| true),
                download_finished: Box::new(|_, _, _| {}),
            }
        }
    }
}
