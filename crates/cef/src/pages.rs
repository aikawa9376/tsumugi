//! The pages the windows asked for. Everything here runs on Chromium's UI
//! thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use cef::*;
use tsumugi_cef::{Ask, PageId, Place, Tell};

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
    /// The popups the page opened, by Chromium's number for them.
    popups: HashMap<i32, PageId>,
    /// Whether the window has given the page the keys and Chromium is still to
    /// take them.
    given: bool,
    /// Whether it may close: its window asked for it, or it is a popup, which
    /// closes itself.
    closes: bool,
}

type Key = (u64, PageId);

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
        Ask::Navigate { .. } | Ask::Popup { .. } => return,
        Ask::Load { page, .. }
        | Ask::Reload { page, .. }
        | Ask::Back { page }
        | Ask::Forward { page }
        | Ask::Resize { page, .. }
        | Ask::Focus { page, .. }
        | Ask::Run { page, .. }
        | Ask::Evaluate { page, .. }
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
        Ask::Close { .. } => {
            own.with(|page| page.closes = true);
            host.close_browser(1);
        }
        Ask::Open { .. } | Ask::Navigate { .. } | Ask::Popup { .. } => {}
    }
}

#[link(name = "X11")]
unsafe extern "C" {
    fn XResizeWindow(display: *mut std::ffi::c_void, window: u64, width: u32, height: u32) -> i32;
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

/// Whether the window a script opens goes on speaking to the page that opened
/// it, as a sign-in does that hands its result back: it asked for a window of
/// its own, or for an empty one to fill. Any other is a link to somewhere.
fn speaks_back(disposition: WindowOpenDisposition, url: &str) -> bool {
    disposition == WindowOpenDisposition::NEW_POPUP || url.is_empty() || url == "about:blank"
}

/// Which page of which window something is about.
#[derive(Clone)]
struct Own {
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

    /// The page is no more.
    fn gone(&self) {
        self.unanswered(None);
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
                std::mem::take(&mut page.waiting)
            });
            for ask in waiting.unwrap_or_default() {
                act(&self.own, browser, ask);
            }
        }

        /// Chromium lets a script close any page that has no history, as one
        /// in a tab has until it moves on.
        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            const REFUSE: i32 = 1;
            const CLOSE: i32 = 0;
            match self.own.with(|page| page.closes) {
                Some(false) => REFUSE,
                _ => CLOSE,
            }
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
            self.own.unanswered(None);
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
