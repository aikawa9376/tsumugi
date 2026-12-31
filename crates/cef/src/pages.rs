//! The pages the windows asked for. Everything here runs on Chromium's UI
//! thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use cef::*;
use tsumugi_cef::{Ask, PageId, Place, Tell};

mod dialogs;
mod paint;
mod paste;
use crate::devtools;
use crate::link::{Answer, Link};
use crate::records::{Out, Records};
use crate::renderer::{COPY, EVALUATE, MESSAGE, SCRIPTS};

/// The socket of the window that started the program.
pub static START: OnceLock<PathBuf> = OnceLock::new();

#[derive(Default)]
struct Page {
    paste: Option<paste::Pending>,
    dialogs: HashMap<u64, dialogs::Pending>,
    view: paint::View,
    /// None until Chromium has made it.
    browser: Option<Browser>,
    /// Whether it does what it is asked. Until then it is at `BLANK`, unless
    /// it is a popup, and nothing is told of it.
    ready: bool,
    /// Whether it has loaded that, and whether its log follows it.
    prepared: [bool; 2],
    /// Chromium's name for the frame it is prepared in, until it leaves that.
    /// What the scripts there posted can come late.
    blank: Option<String>,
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
    records: Records,
    /// Whether the window shows the page.
    shown: bool,
    /// The downloads running and where each is kept, by Chromium's number for
    /// them.
    downloads: HashMap<u32, (u64, PathBuf)>,
    /// Popups awaiting creation or cancellation, by Chromium's number.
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

/// What a page is waited for, in `Page::prepared`.
const LOADED: usize = 0;
const FOLLOWED: usize = 1;

#[derive(Default)]
struct Pages {
    links: Vec<u64>,
    open: HashMap<Key, Page>,
    /// The contexts made, one for a profile's directory.
    profiles: HashMap<PathBuf, RequestContext>,
}

impl Pages {
    fn popup_created(&mut self, (link, page): Key) {
        // Only the cancellation callback gets Chromium's popup number.
        for ((owner, _), opener) in &mut self.open {
            if *owner == link {
                opener.popups.retain(|_, pending| *pending != page);
            }
        }
    }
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

/// How long a page is given to say what it did last before its log is read
/// without: it can be busy, or have crashed.
const CAUGHT_UP_WITHIN_MS: i64 = 1000;

wrap_task! {
    struct Overdue {
        own: Own,
        call: u64,
    }

    impl Task {
        fn execute(&self) {
            let answer = self.own.with(|page| page.records.answer(self.call)).flatten();
            if answer.is_some() {
                self.own.evaluated(self.call, answer);
            }
        }
    }
}

/// How long a page is waited for to be prepared. It takes some hundredths of a
/// second.
const PREPARED_WITHIN_MS: i64 = 3000;

wrap_task! {
    struct Unprepared {
        own: Own,
    }

    impl Task {
        fn execute(&self) {
            if !self.own.is_ready() {
                self.own.ready();
            }
        }
    }
}

wrap_task! {
    struct Sending {
        own: Own,
        messages: Vec<String>,
    }

    impl Task {
        fn execute(&self) {
            self.own.send(&self.messages);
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
        Ask::Input { page, .. }
        | Ask::Load { page, .. }
        | Ask::Reload { page, .. }
        | Ask::Back { page }
        | Ask::Forward { page }
        | Ask::Scale { page, .. }
        | Ask::Release { page, .. }
        | Ask::Resize { page, .. }
        | Ask::Show { page, .. }
        | Ask::Focus { page, .. }
        | Ask::Run { page, .. }
        | Ask::Evaluate { page, .. }
        | Ask::Capture { page, .. }
        | Ask::Print { page, .. }
        | Ask::Log { page, .. }
        | Ask::Close { page } => *page,
    };
    let ready = PAGES.with_borrow_mut(|pages| {
        let page = pages.open.get_mut(&(link.id, page))?;
        if !page.ready {
            page.waiting.push(ask.clone());
            return None;
        }
        page.browser.clone()
    });
    if let Some(browser) = ready {
        let own = Own {
            link: link.clone(),
            page,
            windowless: browser
                .host()
                .is_some_and(|host| host.is_window_rendering_disabled() != 0),
        };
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
        windowless: parent == 0,
        link: link.clone(),
        page,
    };
    // Chromium says nothing of what a page asked for before its log followed
    // it, and lets none be followed before it has loaded something.
    let first = Page {
        view: paint::View::new(size),
        waiting: vec![Ask::Load { page, url }],
        ..Page::default()
    };
    PAGES.with_borrow_mut(|pages| pages.open.insert(own.key(), first));
    let private = profile.as_os_str().is_empty();
    let kept = PAGES.with_borrow(|pages| pages.profiles.get(&profile).cloned());
    let mut context = kept.or_else(|| {
        let context = request_context_create_context(
            Some(&RequestContextSettings {
                cache_path: CefString::from(&*profile.to_string_lossy()),
                ..Default::default()
            }),
            None,
        )?;
        if !private {
            PAGES.with_borrow_mut(|pages| pages.profiles.insert(profile, context.clone()));
        }
        Some(context)
    });
    // File pages have no window IPC or clipboard bridge.
    let mut given = if private {
        None
    } else {
        dictionary_value_create()
    };
    if let (Some(given), Some(mut list)) = (&given, list_value_create()) {
        for (n, script) in scripts.iter().enumerate() {
            list.set_string(n, Some(&CefString::from(script.as_str())));
        }
        given.set_bool(
            Some(&CefString::from(crate::renderer::WINDOWLESS)),
            own.windowless.into(),
        );
        given.set_list(Some(&CefString::from(SCRIPTS)), Some(&mut list));
    }
    let mut settings = BrowserSettings::default();
    if own.windowless {
        windowless_settings(&mut settings)
    }
    let made = context.is_some()
        && browser_host_create_browser(
            Some(&inside(parent, size)),
            Some(&mut own.client()),
            Some(&CefString::from(BLANK)),
            Some(&settings),
            given.as_mut(),
            context.as_mut(),
        ) == 1;
    if !made {
        own.gone();
    }
}

/// Only a native X11 parent needs a child. Both egui backends consume pixels.
fn inside(parent: u64, [width, height]: [i32; 2]) -> WindowInfo {
    if parent == 0 {
        return WindowInfo {
            windowless_rendering_enabled: 1,
            runtime_style: RuntimeStyle::ALLOY,
            ..Default::default()
        };
    }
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
    // The window knows nothing of the document a page is prepared on.
    let nowhere = own.with(|page| page.blank.is_some()) == Some(true);
    if matches!(
        &ask,
        Ask::Show { on: false, .. }
            | Ask::Focus { on: false, .. }
            | Ask::Close { .. }
            | Ask::Load { .. }
            | Ask::Reload { .. }
            | Ask::Back { .. }
            | Ask::Forward { .. }
    ) {
        own.with(|page| page.paste = None);
    }
    match ask {
        Ask::Input {
            event: tsumugi_cef::Input::BeginPaste(id),
            ..
        } if own.windowless => own.begin_paste(browser, id),
        Ask::Input {
            event: tsumugi_cef::Input::Paste { id, lengths, data },
            ..
        } if own.windowless => own.write_paste(browser, id, lengths, data),
        Ask::Input {
            event: tsumugi_cef::Input::Reply { id, reply },
            ..
        } => own.reply(id, reply),
        Ask::Input { event, .. } => paint::input(&host, event),
        Ask::Run { .. } if nowhere => {}
        Ask::Evaluate { call, .. } if nowhere => own.evaluated(call, None),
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
        Ask::Scale { scale, .. } => {
            own.with(|p| p.view.scale = scale.clamp(1, 16));
            host.notify_screen_info_changed();
            host.was_resized();
        }
        Ask::Release { frame, .. } => {
            if let Some(kind) = own.with(|p| p.view.release(frame)).flatten() {
                host.invalidate(kind)
            }
        }
        Ask::Resize { size, .. } if own.windowless => {
            own.with(|p| p.view.size = size);
            host.was_resized();
        }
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
            let answers = name(&frame);
            own.with(|page| page.calls.insert(call, answers));
            frame.send_process_message(ProcessId::RENDERER, Some(&mut message));
        }
        Ask::Capture { call, whole, .. } => devtools::capture(own, &host, call, whole),
        Ask::Print { call, paper, .. } => devtools::print(own, &host, call, paper),
        Ask::Log { call, log, .. } => {
            own.record(|records| records.ask(call, log));
            let mut overdue = Overdue::new(own.clone(), call);
            post_delayed_task(ThreadId::UI, Some(&mut overdue), CAUGHT_UP_WITHIN_MS);
        }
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

/// Chromium's name for `frame`.
fn name(frame: &Frame) -> String {
    CefString::from(&frame.identifier()).to_string()
}

/// Whether the window a script opens goes on speaking to the page that opened
/// it, as a sign-in does that hands its result back: it asked for a window of
/// its own, or for an empty one to fill. Any other is a link to somewhere.
fn speaks_back(disposition: WindowOpenDisposition, url: &str) -> bool {
    disposition == WindowOpenDisposition::NEW_POPUP || url.is_empty() || url == BLANK
}

/// What was asked of a page, without the addresses it was sent on from: it
/// would say that it has loaded one of them.
fn without_overtaken(mut asks: Vec<Ask>) -> Vec<Ask> {
    let is_load = |ask: &Ask| matches!(ask, Ask::Load { .. });
    let last = asks.iter().rposition(is_load);
    let mut at = 0..;
    asks.retain(|ask| at.next() == last || !is_load(ask));
    asks
}

/// Which page of which window something is about.
#[derive(Clone)]
pub struct Own {
    windowless: bool,
    link: Arc<Link>,
    page: PageId,
}

impl Own {
    fn surface(&self, event: tsumugi_cef::Surface) {
        self.link.tell(&Tell::Surface {
            page: self.page,
            event,
        })
    }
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

    /// Do `f` with the page's log, and what comes of it.
    fn record(&self, f: impl FnOnce(&mut Records) -> Out) {
        let Some(out) = self.with(|page| f(&mut page.records)) else {
            return;
        };
        if !out.send.is_empty() {
            // Chromium can be in the middle of telling something, and holds a
            // frame for ever that is let go on before it has told of it.
            let mut sending = Sending::new(self.clone(), out.send);
            post_task(ThreadId::UI, Some(&mut sending));
        }
        for (call, answer) in out.answers {
            self.evaluated(call, Some(answer));
        }
        if out.followed {
            self.prepared(FOLLOWED);
        }
    }

    /// One of the two things the page waits for is there.
    fn prepared(&self, what: usize) {
        let all = self.with(|page| {
            page.prepared[what] = true;
            page.prepared == [true; 2]
        });
        if all == Some(true) {
            self.ready();
        }
    }

    /// Tell what a page does as it loads, once it loads what it was asked to.
    fn say(&self, tell: &Tell) {
        if self.is_ready() {
            self.link.tell(tell);
        }
    }

    fn is_ready(&self) -> bool {
        self.with(|page| page.ready) == Some(true)
    }

    /// Do what was asked of the page so far.
    fn ready(&self) {
        let waiting = self.with(|page| {
            page.ready = true;
            (page.browser.clone(), std::mem::take(&mut page.waiting))
        });
        if let Some((Some(browser), waiting)) = waiting {
            for ask in without_overtaken(waiting) {
                act(self, &browser, ask);
            }
        }
    }

    fn send(&self, messages: &[String]) {
        let browser = self.with(|page| page.browser.clone()).flatten();
        if let Some(host) = browser.and_then(|browser| browser.host()) {
            for message in messages {
                host.send_dev_tools_message(Some(message.as_bytes()));
            }
        }
    }

    /// Whether what Chromium's tools tell in `message` is about the page's
    /// log, which has taken it in then.
    pub fn heard(&self, message: &[u8]) -> bool {
        let mut own = true;
        self.record(|records| {
            let out = records.hear(message);
            own = out.is_some();
            out.unwrap_or_default()
        });
        own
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
            if self.windowless {
                host.was_hidden((!on).into());
                if on {
                    host.invalidate(PaintElementType::VIEW)
                }
            } else {
                show(host.window_handle(), on);
            }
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
        fn render_handler(&self) -> Option<RenderHandler> {
            self.own.windowless.then(|| paint::handler(self.own.clone()))
        }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            self.own.windowless.then(|| dialogs::Script::new(self.own.clone()))
        }
        fn dialog_handler(&self) -> Option<DialogHandler> {
            self.own.windowless.then(|| dialogs::Files::new(self.own.clone()))
        }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            self.own.windowless.then(|| dialogs::Menu::new(self.own.clone()))
        }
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
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let Some(message) = message else { return 0 };
            let Some(arguments) = message.argument_list() else {
                return 0;
            };
            let text = |n| CefString::from(&arguments.string(n)).to_string();
            match CefString::from(&message.name()).to_string().as_str() {
                crate::renderer::PASTE if self.own.windowless => {
                    if let Some(frame) = frame {
                        self.own.paste_reply(frame, &text(0));
                    }
                }
                COPY if self.own.windowless && frame.as_ref().is_some_and(|f| f.is_valid() == 1) => {
                    self.own.surface(tsumugi_cef::Surface::Copy(text(0)));
                }
                MESSAGE => {
                    let from = frame.map(|frame| name(frame));
                    let blank = self.own.with(|page| page.blank.clone()).flatten();
                    if blank.is_none() || blank != from {
                        self.own.say(&Tell::Message {
                            page: self.own.page,
                            text: text(0),
                        });
                    }
                }
                EVALUATE => {
                    let Ok(call) = text(0).parse() else { return 0 };
                    if self
                        .own
                        .with(|page| page.calls.remove(&call))
                        .flatten()
                        .is_some()
                    {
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
                self.own.with(|page| page.paste = None);
                self.own.say(&Tell::Address {
                    page: self.own.page,
                    url: url.map(CefString::to_string).unwrap_or_default(),
                });
            }
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: u64,
            kind: CursorType,
            _custom: Option<&CursorInfo>,
        ) -> i32 {
            if !self.own.windowless {
                return 0;
            }
            self.own
                .surface(tsumugi_cef::Surface::Cursor(dialogs::cursor(kind).into()));
            1
        }
        fn on_tooltip(&self, _browser: Option<&mut Browser>, text: Option<&mut CefString>) -> i32 {
            if !self.own.windowless {
                return 0;
            }
            self.own.surface(tsumugi_cef::Surface::Tooltip(
                text.map(|s| s.to_string()).unwrap_or_default(),
            ));
            1
        }
        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: i32) {
            if self.own.windowless {
                self.own
                    .surface(tsumugi_cef::Surface::Fullscreen(fullscreen != 0));
            }
        }
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.own.say(&Tell::Title {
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
        fn on_take_focus(&self, _browser: Option<&mut Browser>, next: i32) {
            if self.own.windowless {
                self.own.surface(tsumugi_cef::Surface::Traverse(next != 0));
            }
        }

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
                self.own.unanswered(Some(&name(old)));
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
            settings: Option<&mut BrowserSettings>,
            extra_info: Option<&mut Option<DictionaryValue>>,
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
            let answer = self.own.link.ask(|question| Tell::Popup {
                page,
                question,
                url,
                size,
            });
            let (Some(Answer::Popup(Some(Place { page, parent, size }))), Some(info), Some(client)) =
                (answer, window_info, client)
            else {
                return REFUSE;
            };
            let popup = Own {
                windowless: parent == 0,
                link: self.own.link.clone(),
                page,
            };
            PAGES.with_borrow_mut(|pages| {
                pages.open.insert(
                    popup.key(),
                    Page {
                        view: paint::View::new(size),
                        closes: true,
                        ..Page::default()
                    },
                )
            });
            self.own.with(|opener| opener.popups.insert(popup_id, page));
            *info = inside(parent, size);
            if popup.windowless
                && let Some(settings) = settings
            {
                windowless_settings(settings);
            }
            if popup.windowless && let Some(info) = extra_info {
                if info.is_none() {
                    *info = dictionary_value_create();
                }
                if let Some(info) = info {
                    info.set_bool(Some(&CefString::from(crate::renderer::WINDOWLESS)), 1);
                }
            }
            *client = Some(popup.client());
            0
        }

        fn on_before_popup_aborted(&self, _browser: Option<&mut Browser>, popup_id: i32) {
            if let Some(page) = self
                .own
                .with(|page| page.popups.remove(&popup_id))
                .flatten()
            {
                Own {
                    windowless: self.own.windowless,
                    link: self.own.link.clone(),
                    page,
                }
                .gone();
            }
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let popup = self.own.with(|page| {
                page.browser = Some(browser.clone());
                // A popup is in view from the start, and a page once it is told.
                page.shown = page.closes;
                page.closes
            });
            self.own.bring_into_view();
            // No agent reaches a popup.
            if popup == Some(true) {
                PAGES.with_borrow_mut(|pages| pages.popup_created(self.own.key()));
                return self.own.ready();
            }
            if popup.is_none() {
                return;
            }
            if let Some(host) = browser.host() {
                devtools::watch(&self.own, &host);
            }
            self.own.record(Records::start);
            let mut unprepared = Unprepared::new(self.own.clone());
            post_delayed_task(ThreadId::UI, Some(&mut unprepared), PREPARED_WITHIN_MS);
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
            if let Some(frame) = browser
                .filter(|_| waits)
                .and_then(|browser| browser.main_frame())
            {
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
            if let Some(frame) = frame.as_ref() {
                self.own.with(|page| {
                    if frame.is_main() == 1 || page.paste.as_ref().is_some_and(|p| p.frame == name(frame)) {
                        page.paste = None;
                    }
                });
            }
            if frame.is_some_and(|frame| frame.is_main() == 1) {
                self.own.say(&Tell::LoadStarted { page: self.own.page });
                if self.own.is_ready() {
                    self.own.with(|page| page.blank = None);
                    self.own.record(Records::moved);
                }
            }
        }

        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: i32,
        ) {
            if let Some(frame) = frame.filter(|frame| frame.is_main() == 1) {
                self.own.say(&Tell::LoadFinished { page: self.own.page });
                if !self.own.is_ready() {
                    self.own.with(|page| page.blank = Some(name(frame)));
                    self.own.prepared(LOADED);
                }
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
            // The window knows nothing of a page being prepared, and has let go
            // of one that waits for its downloads.
            if url == BLANK && self.own.with(|page| page.leaving || !page.ready) == Some(true) {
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

#[test]
fn a_parentless_page_uses_pixel_copies_and_an_x11_child_stays_native() {
    let page = inside(0, [640, 480]);
    assert_eq!(page.windowless_rendering_enabled, 1);
    assert_eq!(page.shared_texture_enabled, 0);
    let child = inside(42, [640, 480]);
    assert_eq!(child.windowless_rendering_enabled, 0);
    assert_eq!(child.parent_window, 42);
}

#[test]
fn windowless_pages_have_an_opaque_white_default_background() {
    let mut settings = BrowserSettings::default();
    windowless_settings(&mut settings);
    assert_eq!(settings.background_color, 0xffffffff);
}

fn windowless_settings(settings: &mut BrowserSettings) {
    settings.windowless_frame_rate = 60;
    settings.background_color = 0xffffffff;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_sent_on_before_it_is_ready_goes_only_where_it_was_sent_last() {
        let load = |url: &str| Ask::Load {
            page: 1,
            url: url.into(),
        };
        let show = Ask::Show { page: 1, on: true };
        let asked = vec![load(BLANK), show.clone(), load("http://a.test/")];
        let left = [show.clone(), load("http://a.test/")];
        assert_eq!(without_overtaken(asked), left);
        let asked = vec![load(BLANK), show];
        assert_eq!(without_overtaken(asked.clone()), asked);
    }

    #[test]
    fn a_created_popup_leaves_only_its_own_list_of_pending_popups() {
        let mut pages = Pages::default();
        for link in [1, 2] {
            let opener = pages.open.entry((link, 1)).or_default();
            opener.popups.extend([(10, 2), (11, 3)]);
        }

        pages.popup_created((1, 2));

        assert_eq!(pages.open[&(1, 1)].popups, HashMap::from([(11, 3)]));
        assert_eq!(pages.open[&(2, 1)].popups.len(), 2);
    }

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
