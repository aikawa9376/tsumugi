//! The pages the windows asked for. Everything here runs on Chromium's UI
//! thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use cef::*;
use tsumugi_cef::{Ask, PageId, Place, Tell};

use crate::devtools;
use crate::link::{Answer, Link};
use crate::renderer::{EVALUATE, MESSAGE, SCRIPTS};

/// The socket of the window that started the program.
pub static START: OnceLock<PathBuf> = OnceLock::new();

#[derive(Default)]
struct Page {
    /// None until Chromium has made it.
    browser: Option<Browser>,
    /// What was asked before that.
    waiting: Vec<Ask>,
    /// The evaluations sent to the page, by the frame that is to answer.
    calls: HashMap<u64, String>,
    /// Hears what Chromium's tools answer, once they were asked something.
    watch: Option<Registration>,
    /// The pictures and PDFs being made: the call each is for, by the number
    /// Chromium's tools were given.
    made: HashMap<i32, u64>,
    next_made: i32,
    /// Whether the window shows the page.
    shown: bool,
    /// The downloads running and where each is kept, by Chromium's number for
    /// them.
    downloads: HashMap<u32, (u64, PathBuf)>,
    /// The popups the page opened, by Chromium's number for them.
    popups: HashMap<i32, PageId>,
    /// Whether the window has given the page the keys and Chromium is still to
    /// take them.
    given: bool,
    /// Whether it may close: its window asked for it, or it is a popup, which
    /// closes itself.
    closes: bool,
    /// Whether it is to close once its downloads have ended.
    leaving: bool,
}

type Key = (u64, PageId);

/// The page that holds nothing.
const BLANK: &str = "about:blank";

#[derive(Default)]
struct Pages {
    links: Vec<u64>,
    open: HashMap<Key, Page>,
    /// The contexts made, one for a profile's directory.
    profiles: HashMap<PathBuf, RequestContext>,
}

thread_local! {
    // Never borrowed while Chromium is called, as it calls back.
    static PAGES: RefCell<Pages> = RefCell::default();
}

/// Serve the window listening on `socket`.
pub fn connect(socket: &Path) {
    match Link::open(socket) {
        Ok(link) => PAGES.with_borrow_mut(|pages| pages.links.push(link.id)),
        Err(error) => {
            eprintln!("tsumugi-cef: {}: {error}", socket.display());
            quit_if_idle();
        }
    }
}

/// The window of `link` has gone, and its pages go with it.
pub fn disconnected(link: &Arc<Link>) {
    let pages: Vec<PageId> = PAGES.with_borrow_mut(|pages| {
        pages.links.retain(|id| *id != link.id);
        let own = pages.open.keys().filter(|(owner, _)| *owner == link.id);
        own.map(|(_, page)| *page).collect()
    });
    for page in pages {
        asked(link, Ask::Close { page });
    }
    quit_if_idle();
    // A page whose X11 window was never made has nothing to close, and would
    // keep the program for ever.
    post_delayed_task(ThreadId::UI, Some(&mut Leave::new()), CLOSE_WITHIN_MS);
}

/// How long pages are given to close once no window is left.
const CLOSE_WITHIN_MS: i64 = 5000;

wrap_task! {
    struct Leave;

    impl Task {
        fn execute(&self) {
            if PAGES.with_borrow(|pages| pages.links.is_empty()) {
                quit_message_loop();
            }
        }
    }
}

fn quit_if_idle() {
    if PAGES.with_borrow(|pages| pages.links.is_empty() && pages.open.is_empty()) {
        quit_message_loop();
    }
}

pub fn asked(link: &Arc<Link>, ask: Ask) {
    let page = match &ask {
        Ask::Open { .. } => return open(link, ask),
        // Answers, which the link has passed on.
        Ask::Navigate { .. } | Ask::Popup { .. } | Ask::Download { .. } => return,
        Ask::Load { page, .. }
        | Ask::Reload { page, .. }
        | Ask::Back { page }
        | Ask::Forward { page }
        | Ask::Resize { page, .. }
        | Ask::Show { page, .. }
        | Ask::Focus { page, .. }
        | Ask::Run { page, .. }
        | Ask::Evaluate { page, .. }
        | Ask::Capture { page, .. }
        | Ask::Print { page, .. }
        | Ask::Close { page } => *page,
    };
    let own = Own {
        link: link.clone(),
        page,
    };
    let ready = PAGES.with_borrow_mut(|pages| {
        let page = pages.open.get_mut(&own.key())?;
        if page.browser.is_none() {
            page.waiting.push(ask.clone());
        }
        page.browser.clone()
    });
    if let Some(browser) = ready {
        act(&own, &browser, ask);
    }
}

fn open(link: &Arc<Link>, ask: Ask) {
    let Ask::Open {
        page,
        parent,
        size,
        profile,
        url,
        scripts,
    } = ask
    else {
        return;
    };
    let own = Own {
        link: link.clone(),
        page,
    };
    PAGES.with_borrow_mut(|pages| pages.open.insert(own.key(), Page::default()));
    let kept = PAGES.with_borrow(|pages| pages.profiles.get(&profile).cloned());
    let mut context = kept.or_else(|| {
        let context = request_context_create_context(
            Some(&RequestContextSettings {
                cache_path: CefString::from(&*profile.to_string_lossy()),
                ..Default::default()
            }),
            None,
        )?;
        PAGES.with_borrow_mut(|pages| pages.profiles.insert(profile, context.clone()));
        Some(context)
    });
    let mut given = dictionary_value_create();
    if let (Some(given), Some(mut list)) = (&given, list_value_create()) {
        for (n, script) in scripts.iter().enumerate() {
            list.set_string(n, Some(&CefString::from(script.as_str())));
        }
        given.set_list(Some(&CefString::from(SCRIPTS)), Some(&mut list));
    }
    let made = context.is_some()
        && browser_host_create_browser(
            Some(&inside(parent, size)),
            Some(&mut own.client()),
            Some(&CefString::from(url.as_str())),
            Some(&BrowserSettings::default()),
            given.as_mut(),
            context.as_mut(),
        ) == 1;
    if !made {
        own.gone();
    }
}

/// Drawn by itself, without a browser's own toolbar, in the X11 window
/// `parent`.
fn inside(parent: u64, [width, height]: [i32; 2]) -> WindowInfo {
    WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(
        parent,
        &Rect {
            x: 0,
            y: 0,
            width: width.max(1),
            height: height.max(1),
        },
    )
}

fn act(own: &Own, browser: &Browser, ask: Ask) {
    let (Some(host), Some(frame)) = (browser.host(), browser.main_frame()) else {
        return;
    };
    match ask {
        Ask::Load { url, .. } => frame.load_url(Some(&CefString::from(url.as_str()))),
        Ask::Reload { bypass_cache, .. } => {
            if bypass_cache {
                browser.reload_ignore_cache();
            } else {
                browser.reload();
            }
        }
        Ask::Back { .. } => browser.go_back(),
        Ask::Forward { .. } => browser.go_forward(),
        Ask::Resize { size, .. } => resize(host.window_handle(), size),
        Ask::Show { on, .. } => {
            own.with(|page| page.shown = on);
            own.bring_into_view();
        }
        Ask::Focus { on, .. } => {
            own.with(|page| page.given = on);
            host.set_focus(on.into());
        }
        Ask::Run { script, .. } => {
            frame.execute_java_script(Some(&CefString::from(script.as_str())), None, 0);
        }
        Ask::Evaluate { call, script, .. } => {
            let Some(mut message) = process_message_create(Some(&CefString::from(EVALUATE))) else {
                return own.evaluated(call, None);
            };
            if let Some(arguments) = message.argument_list() {
                arguments.set_string(0, Some(&CefString::from(call.to_string().as_str())));
                arguments.set_string(1, Some(&CefString::from(script.as_str())));
            }
            let answers = CefString::from(&frame.identifier()).to_string();
            own.with(|page| page.calls.insert(call, answers));
            frame.send_process_message(ProcessId::RENDERER, Some(&mut message));
        }
        Ask::Capture { call, whole, .. } => devtools::capture(own, &host, call, whole),
        Ask::Print { call, paper, .. } => devtools::print(own, &host, call, paper),
        Ask::Close { .. } => {
            own.with(|page| page.closes = true);
            host.close_browser(1);
        }
        Ask::Open { .. } | Ask::Navigate { .. } | Ask::Popup { .. } | Ask::Download { .. } => {}
    }
}

#[link(name = "X11")]
unsafe extern "C" {
    fn XResizeWindow(display: *mut std::ffi::c_void, window: u64, width: u32, height: u32) -> i32;
    fn XInternAtom(
        display: *mut std::ffi::c_void,
        name: *const std::ffi::c_char,
        only_if_exists: i32,
    ) -> std::ffi::c_ulong;
    fn XChangeProperty(
        display: *mut std::ffi::c_void,
        window: u64,
        property: std::ffi::c_ulong,
        kind: std::ffi::c_ulong,
        format: i32,
        mode: i32,
        data: *const std::ffi::c_ulong,
        count: i32,
    ) -> i32;
    fn XFlush(display: *mut std::ffi::c_void) -> i32;
}

fn resize(window: u64, [width, height]: [i32; 2]) {
    let display = get_xdisplay().cast::<std::ffi::c_void>();
    if display.is_null() || window == 0 {
        return;
    }
    // SAFETY: the display is Chromium's own on this thread, and an error over
    // a window gone meanwhile is ignored.
    unsafe {
        XResizeWindow(display, window, width.max(1) as u32, height.max(1) as u32);
        XFlush(display);
    }
}

/// Chromium takes its window for in view even while the one around it is not
/// mapped, and hears otherwise through the property that window managers set.
fn show(window: u64, on: bool) {
    const REPLACE: i32 = 0;
    let display = get_xdisplay().cast::<std::ffi::c_void>();
    if display.is_null() || window == 0 {
        return;
    }
    // SAFETY: as in `resize`; atoms are passed as the longs Xlib wants, and
    // none are read when the count is none.
    unsafe {
        let atom = |name: &std::ffi::CStr| XInternAtom(display, name.as_ptr(), 0);
        let hidden = atom(c"_NET_WM_STATE_HIDDEN");
        XChangeProperty(
            display,
            window,
            atom(c"_NET_WM_STATE"),
            atom(c"ATOM"),
            32,
            REPLACE,
            &hidden,
            (!on).into(),
        );
        XFlush(display);
    }
}

/// Whether the window a script opens goes on speaking to the page that opened
/// it, as a sign-in does that hands its result back: it asked for a window of
/// its own, or for an empty one to fill. Any other is a link to somewhere.
fn speaks_back(disposition: WindowOpenDisposition, url: &str) -> bool {
    disposition == WindowOpenDisposition::NEW_POPUP || url.is_empty() || url == BLANK
}

/// Which page of which window something is about.
#[derive(Clone)]
pub struct Own {
    link: Arc<Link>,
    page: PageId,
}

impl Own {
    fn key(&self) -> Key {
        (self.link.id, self.page)
    }

    fn with<T>(&self, f: impl FnOnce(&mut Page) -> T) -> Option<T> {
        PAGES.with_borrow_mut(|pages| pages.open.get_mut(&self.key()).map(f))
    }

    fn evaluated(&self, call: u64, result: Option<String>) {
        self.link.tell(&Tell::Evaluated {
            page: self.page,
            call,
            result,
        });
    }

    /// The calls sent to `frame`, or to any for none, are not answered.
    fn unanswered(&self, frame: Option<&str>) {
        let calls = self.with(|page| {
            let lost: Vec<u64> = page
                .calls
                .iter()
                .filter(|(_, asked)| frame.is_none_or(|frame| frame == *asked))
                .map(|(call, _)| *call)
                .collect();
            page.calls.retain(|call, _| !lost.contains(call));
            lost
        });
        for call in calls.unwrap_or_default() {
            self.evaluated(call, None);
        }
    }

    /// Whether what Chromium's tools answer about the page is heard.
    pub fn watched(&self) -> bool {
        self.with(|page| page.watch.is_some()) == Some(true)
    }

    pub fn watch(&self, watch: Option<Registration>) {
        self.with(|page| page.watch = watch);
    }

    /// The number to ask Chromium's tools for what `call` wants by.
    pub fn making(&self, call: u64) -> Option<i32> {
        let id = self.with(|page| {
            page.next_made += 1;
            page.made.insert(page.next_made, call);
            page.next_made
        });
        self.bring_into_view();
        id
    }

    /// Have Chromium draw the page while the window shows it or something is
    /// made of it: a page that was never drawn gives no picture.
    fn bring_into_view(&self) {
        let seen = self.with(|page| (page.browser.clone(), page.shown || !page.made.is_empty()));
        if let Some((Some(browser), on)) = seen
            && let Some(host) = browser.host()
        {
            show(host.window_handle(), on);
        }
    }

    /// What was asked for by the number `id` is made, or is not.
    pub fn made(&self, id: i32, result: Result<String, String>) {
        if let Some(call) = self.with(|page| page.made.remove(&id)).flatten() {
            self.link.tell(&Tell::Made {
                page: self.page,
                call,
                result,
            });
            self.bring_into_view();
        }
    }

    /// Nothing asked of the page's process so far is answered any more.
    fn ended(&self) {
        self.unanswered(None);
        let making = self.with(|page| page.made.keys().copied().collect::<Vec<_>>());
        for id in making.unwrap_or_default() {
            self.made(id, Err("The page ended".into()));
        }
    }

    /// The page is no more.
    fn gone(&self) {
        self.ended();
        let left = self.with(|page| std::mem::take(&mut page.downloads));
        for (download, _) in left.unwrap_or_default().into_values() {
            self.link.tell(&Tell::Downloaded {
                download,
                ok: false,
            });
        }
        PAGES.with_borrow_mut(|pages| pages.open.remove(&self.key()));
        self.link.tell(&Tell::Closed { page: self.page });
        quit_if_idle();
    }

    fn client(&self) -> Client {
        PageClient::new(self.clone())
    }
}

wrap_client! {
    struct PageClient {
        own: Own,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Display::new(self.own.clone()))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(Downloads::new(self.own.clone()))
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(Focus::new(self.own.clone()))
        }

        fn frame_handler(&self) -> Option<FrameHandler> {
            Some(Frames::new(self.own.clone()))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new(self.own.clone()))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Loads::new(self.own.clone()))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(Permissions::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requests::new(self.own.clone()))
        }

        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let Some(message) = message else { return 0 };
            let Some(arguments) = message.argument_list() else { return 0 };
            let text = |n| CefString::from(&arguments.string(n)).to_string();
            match CefString::from(&message.name()).to_string().as_str() {
                MESSAGE => self.own.link.tell(&Tell::Message {
                    page: self.own.page,
                    text: text(0),
                }),
                EVALUATE => {
                    let Ok(call) = text(0).parse() else { return 0 };
                    if self.own.with(|page| page.calls.remove(&call)).flatten().is_some() {
                        self.own.evaluated(call, Some(text(1)));
                    }
                }
                _ => return 0,
            }
            1
        }
    }
}

wrap_display_handler! {
    struct Display {
        own: Own,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|frame| frame.is_main() == 1) {
                self.own.link.tell(&Tell::Address {
                    page: self.own.page,
                    url: url.map(CefString::to_string).unwrap_or_default(),
                });
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.own.link.tell(&Tell::Title {
                page: self.own.page,
                title: title.map(CefString::to_string).unwrap_or_default(),
            });
        }
    }
}

/// Names a download among those of every page.
fn new_download() -> u64 {
    static DOWNLOADS: AtomicU64 = AtomicU64::new(1);
    DOWNLOADS.fetch_add(1, Ordering::Relaxed)
}

wrap_download_handler! {
    struct Downloads {
        own: Own,
    }

    impl DownloadHandler {
        /// The window is asked once the name of the file is known.
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> i32 {
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            // One whose callback is let go is cancelled.
            const HANDLED: i32 = 1;
            let (Some(item), Some(callback)) = (download_item, callback) else {
                return HANDLED;
            };
            let goes_on = |path: &Path| {
                callback.cont(Some(&CefString::from(&*path.to_string_lossy())), 0);
                HANDLED
            };
            // One that broke off is asked about again as Chromium takes it up.
            let known = self.own.with(|page| page.downloads.get(&item.id()).cloned());
            if let Some((_, path)) = known.flatten() {
                return goes_on(&path);
            }
            let page = self.own.page;
            let download = new_download();
            let url = CefString::from(&item.url()).to_string();
            let name = suggested_name.map(CefString::to_string).unwrap_or_default();
            let answer = self.own.link.ask(|question| Tell::Downloading {
                page,
                question,
                download,
                url,
                name,
            });
            let Some(Answer::Download(Some(path))) = answer else {
                return HANDLED;
            };
            let kept = (download, path.clone());
            self.own.with(|page| page.downloads.insert(item.id(), kept));
            goes_on(&path)
        }

        fn on_download_updated(
            &self,
            browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else { return };
            let ok = item.is_complete() == 1;
            let interrupted = item.is_interrupted() == 1;
            if !ok && !interrupted && item.is_canceled() != 1 {
                return;
            }
            let ended = self.own.with(|page| page.downloads.remove(&item.id())).flatten();
            let Some((download, _)) = ended else { return };
            // Else Chromium can take it up again, with nobody told.
            if let Some(callback) = callback.filter(|_| interrupted) {
                callback.cancel();
            }
            self.own.link.tell(&Tell::Downloaded { download, ok });
            let leaves = self.own.with(|page| page.leaving && page.downloads.is_empty());
            if let (Some(true), Some(host)) = (leaves, browser.and_then(|browser| browser.host())) {
                host.close_browser(1);
            }
        }
    }
}

wrap_focus_handler! {
    struct Focus {
        own: Own,
    }

    impl FocusHandler {
        /// The page takes the keys only when its window gives them. CEF would
        /// as well once a page has loaded, and once X tells it that the keys
        /// go to the window under the pointer: under Wayland that is when the
        /// user left for another application, and the compositor and CEF would
        /// take the keys from each other for ever.
        fn on_set_focus(&self, _browser: Option<&mut Browser>, _source: FocusSource) -> i32 {
            const REFUSE: i32 = 1;
            const TAKE: i32 = 0;
            match self.own.with(|page| std::mem::take(&mut page.given)) {
                Some(true) => TAKE,
                _ => REFUSE,
            }
        }

        fn on_got_focus(&self, _browser: Option<&mut Browser>) {
            self.own.link.tell(&Tell::Focused { page: self.own.page });
        }
    }
}

wrap_frame_handler! {
    struct Frames {
        own: Own,
    }

    impl FrameHandler {
        fn on_main_frame_changed(
            &self,
            _browser: Option<&mut Browser>,
            old_frame: Option<&mut Frame>,
            _new_frame: Option<&mut Frame>,
        ) {
            if let Some(old) = old_frame {
                let old = CefString::from(&old.identifier()).to_string();
                self.own.unanswered(Some(&old));
            }
        }
    }
}

wrap_life_span_handler! {
    struct Life {
        own: Own,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            const REFUSE: i32 = 1;
            let page = self.own.page;
            let url = target_url.map(CefString::to_string).unwrap_or_default();
            if !speaks_back(target_disposition, &url) {
                self.own.link.tell(&Tell::NewWindow { page, url });
                return REFUSE;
            }
            let size = popup_features
                .filter(|asked| asked.width_set == 1 && asked.height_set == 1)
                .map(|asked| [asked.width, asked.height]);
            let answer = self.own.link.ask(|question| Tell::Popup { page, question, url, size });
            let (Some(Answer::Popup(Some(Place { page, parent, size }))), Some(info), Some(client)) =
                (answer, window_info, client)
            else {
                return REFUSE;
            };
            let popup = Own { link: self.own.link.clone(), page };
            PAGES.with_borrow_mut(|pages| pages.open.insert(popup.key(), Page { closes: true, ..Page::default() }));
            self.own.with(|opener| opener.popups.insert(popup_id, page));
            *info = inside(parent, size);
            *client = Some(popup.client());
            0
        }

        fn on_before_popup_aborted(&self, _browser: Option<&mut Browser>, popup_id: i32) {
            if let Some(page) = self.own.with(|page| page.popups.remove(&popup_id)).flatten() {
                Own { link: self.own.link.clone(), page }.gone();
            }
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let waiting = self.own.with(|page| {
                page.browser = Some(browser.clone());
                // A popup is in view from the start, and a page once it is told.
                page.shown = page.closes;
                std::mem::take(&mut page.waiting)
            });
            self.own.bring_into_view();
            for ask in waiting.unwrap_or_default() {
                act(&self.own, browser, ask);
            }
        }

        /// Chromium lets a script close any page that has no history, as one
        /// in a tab has until it moves on. It tells nothing more of the
        /// downloads of a page that closed, so one with some is only emptied
        /// until they end.
        fn do_close(&self, browser: Option<&mut Browser>) -> i32 {
            const REFUSE: i32 = 1;
            const CLOSE: i32 = 0;
            let (closes, waits) = self
                .own
                .with(|page| {
                    let waits = page.closes && !page.downloads.is_empty();
                    page.leaving |= waits;
                    (page.closes, waits)
                })
                .unwrap_or((true, false));
            if let Some(frame) = browser.filter(|_| waits).and_then(|browser| browser.main_frame()) {
                frame.load_url(Some(&CefString::from(BLANK)));
            }
            if closes && !waits { CLOSE } else { REFUSE }
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            self.own.gone();
        }
    }
}

wrap_load_handler! {
    struct Loads {
        own: Own,
    }

    impl LoadHandler {
        fn on_load_start(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition_type: TransitionType,
        ) {
            if frame.is_some_and(|frame| frame.is_main() == 1) {
                self.own.link.tell(&Tell::LoadStarted { page: self.own.page });
            }
        }

        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: i32,
        ) {
            if frame.is_some_and(|frame| frame.is_main() == 1) {
                self.own.link.tell(&Tell::LoadFinished { page: self.own.page });
            }
        }

        /// The page that says so is no change of address to Chromium.
        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            _error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            if error_code != Errorcode::ABORTED && frame.is_some_and(|frame| frame.is_main() == 1) {
                self.own.link.tell(&Tell::Address {
                    page: self.own.page,
                    url: failed_url.map(CefString::to_string).unwrap_or_default(),
                });
            }
        }
    }
}

wrap_permission_handler! {
    struct Permissions;

    impl PermissionHandler {
        /// A page may download several files at once, each of which the window
        /// is asked about. Chromium would drop all but the first, and refuses
        /// whatever else a page asks for, as nothing here asks the user.
        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            _requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            const HANDLED: i32 = 1;
            const UNHANDLED: i32 = 0;
            let downloads = *PermissionRequestTypes::MULTIPLE_DOWNLOADS.as_ref() as u32;
            match callback.filter(|_| requested_permissions == downloads) {
                Some(callback) => {
                    callback.cont(PermissionRequestResult::ACCEPT);
                    HANDLED
                }
                None => UNHANDLED,
            }
        }
    }
}

wrap_request_handler! {
    struct Requests {
        own: Own,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: i32,
            _is_redirect: i32,
        ) -> i32 {
            let (Some(frame), Some(request)) = (frame, request) else { return 1 };
            // What a page frames is the page's own affair.
            if frame.is_main() != 1 {
                return 0;
            }
            let page = self.own.page;
            let url = CefString::from(&request.url()).to_string();
            // The window has let go of a page that waits for its downloads.
            if url == BLANK && self.own.with(|page| page.leaving) == Some(true) {
                return 0;
            }
            let answer = self.own.link.ask(|question| Tell::Navigating { page, question, url });
            (!matches!(answer, Some(Answer::Navigate(true)))).into()
        }

        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            status: TerminationStatus,
            _error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            self.own.ended();
            self.own.link.tell(&Tell::Terminated {
                page: self.own.page,
                out_of_memory: status == TerminationStatus::PROCESS_OOM,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_is_a_window_of_its_own_and_a_link_to_a_new_tab_is_not() {
        for (disposition, url, own) in [
            (WindowOpenDisposition::NEW_POPUP, "https://sso.test/", true),
            (
                WindowOpenDisposition::NEW_FOREGROUND_TAB,
                "about:blank",
                true,
            ),
            (WindowOpenDisposition::NEW_FOREGROUND_TAB, "", true),
            (
                WindowOpenDisposition::NEW_FOREGROUND_TAB,
                "https://a.test/",
                false,
            ),
            (
                WindowOpenDisposition::NEW_BACKGROUND_TAB,
                "https://a.test/",
                false,
            ),
            (WindowOpenDisposition::NEW_WINDOW, "https://a.test/", false),
        ] {
            assert_eq!(speaks_back(disposition, url), own, "{disposition:?} {url}");
        }
    }
}
