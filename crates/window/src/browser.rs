//! Browsing belongs to the client window; an environment names its profile.

mod agent;
mod annotations;
mod capture;
mod card;
#[cfg(all(test, target_os = "linux"))]
mod chromium_native_tests;
mod closed;
mod downloads;
mod engine;
mod feedback;
mod find;
pub(crate) mod homes;
mod markup;
#[cfg(all(test, target_os = "linux"))]
mod native_tests;
mod profiles;
mod reach;
#[cfg(all(test, target_os = "linux"))]
mod reload_native_tests;
mod retention;
mod reuse;
mod viewport;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dioxus::core::{Runtime, RuntimeGuard};
use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::content::{BrowserId, Tab, WindowId};
use tsumugi_core::msg::Msg;
use tsumugi_model::EnvironmentId;

use crate::bridge::AppCtx;
use crate::components::{IconButton, InlineField};
use crate::icons::{Icon, IconView};
use engine::{
    BrowserContext, Engine, Kind, Load, PageEvents, PageStart, PageView, Profile, Termination,
};

thread_local! {
    // Settings runs in a separate virtual DOM on the same GTK thread.
    #[cfg(target_os = "linux")]
    static CURRENT_POOL: RefCell<std::rc::Weak<RefCell<Pool>>> = const { RefCell::new(std::rc::Weak::new()) };
    /// The address a page opened for one starts at, kept until its view is made.
    static START: RefCell<HashMap<BrowserId, String>> = RefCell::new(HashMap::new());
    // Native key handlers need the signal even outside the render runtime.
    static FOCUSED: Cell<Option<Signal<Option<BrowserId>>>> = const { Cell::new(None) };
}

pub(crate) use closed::{open_at, reopen};
#[cfg(target_os = "linux")]
pub(crate) fn chromium_installed() -> Result<(), String> {
    CURRENT_POOL.with_borrow(|pool| match pool.upgrade() {
        Some(pool) => pool.borrow().engine.chromium_status(),
        None => engine::chromium_installed(),
    })
}
/// The page of the window `window` is asked to open its search bar.
pub(crate) use find::ask as ask_find;

/// The page `id` goes to `url` once its view is made.
pub(crate) fn start_at(id: BrowserId, url: String) {
    START.with(|start| start.borrow_mut().insert(id, url));
}

pub(crate) fn has_focus() -> bool {
    FOCUSED
        .get()
        .is_some_and(|focused| focused.peek().is_some())
}

fn use_page_focus() {
    use_hook(|| FOCUSED.set(Some(Signal::new(None))));
    use_drop(|| FOCUSED.set(None));
}

fn next_focus(current: Option<BrowserId>, id: BrowserId, on: bool) -> Option<BrowserId> {
    if on {
        Some(id)
    } else {
        // A blur can arrive after another page has taken the keys.
        current.filter(|page| *page != id)
    }
}

fn set_focus(id: BrowserId, on: bool) {
    let Some(mut focused) = FOCUSED.get() else {
        return;
    };
    let current = *focused.peek();
    let next = next_focus(current, id, on);
    if current != next {
        focused.set(next);
    }
}

fn sync_visibility(current: &mut Option<bool>, wanted: bool) -> bool {
    current.replace(wanted) != Some(wanted)
}

fn show_page(page: &Page, id: BrowserId, wanted: bool) {
    let mut current = page.visible.get();
    if sync_visibility(&mut current, wanted) {
        page.visible.set(current);
        page.view.set_visible(wanted);
        if !wanted {
            set_focus(id, false);
        }
    }
}

/// What each page is called, by where it is: the tree and the tab bar show
/// it where the core, which knows no address, only says "Browser".
#[derive(Clone, Copy)]
struct Titles(Signal<HashMap<BrowserId, String>>);

/// The pages freed to save memory, which the tree marks.
#[derive(Clone, Copy)]
struct Freed(Signal<std::collections::HashSet<BrowserId>>);

/// Whether `tab` is a browser page freed to save memory.
pub(crate) fn is_freed(tab: &Tab) -> bool {
    let Tab::Browser { id, .. } = tab else {
        return false;
    };
    try_consume_context::<Freed>().is_some_and(|freed| freed.0.read().contains(id))
}

/// What `tab` is called when it is a browser page that has loaded something.
pub(crate) fn title(tab: &Tab) -> Option<String> {
    let Tab::Browser { id, .. } = tab else {
        return None;
    };
    try_consume_context::<Titles>().and_then(|titles| titles.0.read().get(id).cloned())
}

/// What a page at `url` is called: its site, without `www.`.
fn name_of(url: &str) -> String {
    let host = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .and_then(|authority| authority.rsplit('@').next())
        .map(|host| host.strip_prefix("www.").unwrap_or(host))
        .filter(|host| !host.is_empty());
    host.map_or_else(|| "New page".into(), str::to_string)
}

/// The numbers the page draws on the elements picked follow the notes.
fn sync_marks(page: &Page) {
    let keys = page
        .notes
        .borrow()
        .iter()
        .map(|note| note.key.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let _ = page
        .view
        .evaluate_script(&format!("window.tsumugiInspector?.marks([{keys}])"));
}

fn address(typed: &str) -> Result<String, &'static str> {
    let typed = typed.trim();
    if typed.is_empty() || typed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Enter a web address");
    }
    let lower = typed.to_ascii_lowercase();
    let url = if lower.starts_with("https://") || lower.starts_with("http://") {
        typed.to_string()
    } else if lower.starts_with("localhost:")
        || lower.starts_with("127.0.0.1:")
        || lower.starts_with("[::1]:")
        || lower == "localhost"
        || typed.split(['/', '?', '#']).next().is_some_and(|host| {
            host.rsplit_once(':').is_some_and(|(host, port)| {
                !host.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
            })
        })
    {
        format!("http://{typed}")
    } else if typed.contains(':') {
        return Err("Only HTTP and HTTPS addresses can be opened");
    } else {
        format!("https://{typed}")
    };
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .unwrap_or_default();
    if authority.is_empty() || authority.starts_with(':') || authority.contains('\\') {
        return Err("Enter a web address with a host");
    }
    Ok(url)
}

/// `url` with a loopback address's port swapped for the port of this
/// computer `forward` makes reach it: the loopback of an environment on a
/// work machine is that machine's, which a page here cannot reach.
fn through_forward(
    url: &str,
    forward: impl FnOnce(u16) -> Result<u16, String>,
) -> Result<String, String> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return Ok(url.to_string());
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let Some((host, port)) = authority.rsplit_once(':') else {
        return Ok(url.to_string());
    };
    let loopback = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]";
    let Some(port) = port.parse::<u16>().ok().filter(|_| loopback) else {
        return Ok(url.to_string());
    };
    let local = forward(port)?;
    Ok(format!("{scheme}://{host}:{local}{after}"))
}

/// `url` as the environment itself writes it: a loopback port that a forward
/// made here is swapped back for the port of the work machine it reaches, so
/// that the address shown goes through the forward again when entered.
fn shown_address(url: &str, work_port: impl FnOnce(u16) -> Option<u16>) -> String {
    through_forward(url, |local| Ok(work_port(local).unwrap_or(local)))
        .unwrap_or_else(|_| url.to_string())
}

// A crash can leave the view blank before it reports the requested URL.
fn remember_address(
    home: &RefCell<String>,
    url: &str,
    work_port: impl FnOnce(u16) -> Option<u16>,
) -> String {
    let shown = shown_address(url, work_port);
    *home.borrow_mut() = shown.clone();
    shown
}

/// Where a page goes for `typed`, an address typed or one given whole: the
/// address of a web page, with a loopback port swapped for the one `forward`
/// makes reach the environment's own loopback. Every way to point a page at an
/// address comes here, so none reaches this computer's loopback by mistake.
fn target(typed: &str, forward: impl FnOnce(u16) -> Result<u16, String>) -> Result<String, String> {
    address(typed)
        .map_err(str::to_string)
        .and_then(|url| through_forward(&url, forward))
}

fn load_pending<E: std::fmt::Display>(
    pending: &Mutex<Option<String>>,
    load: impl FnOnce(&str) -> Result<(), E>,
) -> Option<String> {
    // Release the lock before the webview can request another navigation.
    let url = pending.lock().expect("browser navigation lock").take()?;
    Some(match load(&url) {
        Ok(()) => String::new(),
        Err(e) => e.to_string(),
    })
}

/// Load `page` again. A page that went through a forward goes through one
/// made again, as the one it was loaded through went with the connection that
/// made it; any other is reloaded as it is, past the cache when `hard`.
fn reload_page(app: AppCtx, page: &Page, mut error: Signal<String>, hard: bool) {
    page.visible.set(None);
    let home = page.home.borrow().clone();
    let url = page.view.url().unwrap_or_default();
    let blank = url.is_empty() || url == "about:blank";
    let reach::Reload::Through(home) = reach::reload(&home, blank) else {
        error.set(String::new());
        if hard {
            let _ = page.view.reload_bypass_cache();
        } else {
            let _ = page.view.reload();
        }
        return;
    };
    match target(home, |port| app.forward_port(&page.environment, port)) {
        Ok(url) => match page.view.load_url(&url) {
            Ok(()) => error.set(String::new()),
            Err(e) => error.set(e),
        },
        Err(message) => error.set(message),
    }
}

fn allowed(url: String) -> bool {
    url == "about:blank" || address(&url).is_ok_and(|a| a == url)
}

fn termination_message(reason: Termination) -> &'static str {
    match reason {
        Termination::Crashed => "The page process crashed — click Reload to open it again",
        Termination::OutOfMemory => "The page ran out of memory — click Reload to open it again",
    }
}

/// What runs in every page before its own scripts.
fn scripts() -> Vec<&'static str> {
    vec![
        include_str!("../assets/js/browser.js"),
        include_str!("../assets/js/browser-annotate.js"),
        find::SCRIPT,
        include_str!("../assets/js/browser-agent.js"),
    ]
}

#[derive(Default)]
struct Notes {
    items: RefCell<Vec<annotations::Note>>,
    version: Cell<u64>,
}

impl Notes {
    fn borrow(&self) -> std::cell::Ref<'_, Vec<annotations::Note>> {
        self.items.borrow()
    }

    fn borrow_mut(&self) -> std::cell::RefMut<'_, Vec<annotations::Note>> {
        let items = self.items.borrow_mut();
        self.version.set(self.version.get().wrapping_add(1));
        items
    }
}

struct Page {
    environment: EnvironmentId,
    view: Box<dyn PageView>,
    visible: Cell<Option<bool>>,
    /// Why the page's process ended, until the page's loop says so.
    terminated: Rc<Cell<Option<Termination>>>,
    /// Whether the user has typed into the page since it loaded; such a page
    /// is not freed.
    edited: Rc<Cell<bool>>,
    /// Where the page is scrolled to, as the page last said.
    scroll: Rc<Cell<[f64; 2]>>,
    /// Where to scroll the page once it has loaded, after it was freed.
    restore: Cell<Option<[f64; 2]>>,
    /// The address the page shows as its environment writes it, kept while
    /// the page is away from its work machine and for reloading it through
    /// a forward made again.
    home: RefCell<String>,
    ports: RefCell<reach::Ports>,
    /// How many loads of this page have finished, which a command that
    /// points it elsewhere waits on.
    loads: Rc<Cell<u64>>,
    pending: Arc<Mutex<Option<String>>>,
    selection: Rc<RefCell<annotations::Selection>>,
    notes: Notes,
    /// What the page was asked to download, which the shelf lists.
    downloads: Rc<RefCell<downloads::Shelf>>,
    next_note: Cell<u64>,
}

/// What the pages of one environment share: the engine's context, which
/// keeps their website data, and the downloads they were asked for.
struct Site {
    context: Rc<dyn BrowserContext>,
    downloads: Rc<RefCell<downloads::Shelf>>,
}

#[derive(Default)]
struct Pool {
    pages: HashMap<BrowserId, Rc<Page>>,
    /// By profile, and by engine, whose data are apart.
    contexts: HashMap<(EnvironmentId, Option<String>, Kind), Site>,
    engine: Engine,
}

#[derive(Clone, Default)]
struct Browsers(Rc<RefCell<Pool>>);

impl Pool {
    fn page(
        &mut self,
        browser: BrowserId,
        environment: &EnvironmentId,
        app: AppCtx,
    ) -> Result<Rc<Page>, String> {
        if let Some(page) = self.pages.get(&browser) {
            return Ok(page.clone());
        }
        let desktop = dioxus::desktop::window();
        let profile = profiles::chosen(browser);
        let directory = profiles::directory(
            &crate::paths::data_dir().join("tsumugi/browser"),
            environment,
            profile.as_deref(),
        );
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let keeps = Profile {
            directory,
            id: profiles::digest(environment, profile.as_deref()),
        };
        let kind = self.engine.kind(app.browser_engine(), &keeps)?;
        let site = self
            .contexts
            .entry((environment.clone(), profile.clone(), kind))
            .or_insert_with(|| Site {
                context: self.engine.context(kind, keeps),
                downloads: Default::default(),
            });
        let context = site.context.clone();
        let downloads = site.downloads.clone();
        let return_to = desktop.clone();
        // The engine's events arrive outside Dioxus's event dispatch.
        let runtime = Runtime::current();
        let pending = Arc::new(Mutex::new(None));
        let new_window = pending.clone();
        let selection = Rc::new(RefCell::new(annotations::Selection::default()));
        let receive = selection.clone();
        let loading = selection.clone();
        let terminated = Rc::new(Cell::new(None));
        let ended = terminated.clone();
        let loads = Rc::new(Cell::new(0));
        let loaded = loads.clone();
        let edited = Rc::new(Cell::new(false));
        let (edit_seen, edit_reset) = (edited.clone(), edited.clone());
        let scroll = Rc::new(Cell::new([0.0, 0.0]));
        let scroll_seen = scroll.clone();
        // A page freed to save memory loads again where it was, through a
        // forward made again; while its work machine is away it waits blank
        // for the retry.
        let saved = retention::take(browser);
        let start = saved
            .as_ref()
            .and_then(|saved| {
                target(&saved.address, |port| app.forward_port(environment, port)).ok()
            })
            .unwrap_or_else(|| "about:blank".into());
        let download_started = downloads.clone();
        let download_finished = downloads.clone();
        let start = PageStart {
            url: start,
            scripts: scripts(),
        };
        let ending = runtime.clone();
        let events = PageEvents {
            navigation: Box::new(allowed),
            new_window: Box::new(move |url| {
                if allowed(url.clone()) {
                    *new_window.lock().expect("browser navigation lock") = Some(url);
                }
            }),
            // The picking goes on across pages; what was picked on the
            // last one has gone with it.
            load: Box::new(move |load| match load {
                Load::Started => {
                    loading.borrow_mut().pending.clear();
                    edit_reset.set(false);
                }
                Load::Finished => loaded.set(loaded.get() + 1),
            }),
            message: Box::new(move |message| {
                let _guard = RuntimeGuard::new(runtime.clone());
                // A page kept hidden runs its scripts too, so it is the page shown
                // that the keys and focus answer to, in whichever window shows it.
                let shown = app.content.peek().window_of_page(browser);
                match (message.as_str(), shown) {
                    ("focus" | "workspace" | "address" | "find" | "reopen", None) => {}
                    ("focus", Some(window)) => {
                        set_focus(browser, true);
                        app.dispatch(Msg::WindowFocus(window));
                        app.dispatch(Msg::Focus(tsumugi_core::content::Area::Console));
                    }
                    ("find" | "reopen", Some(_)) => {
                        set_focus(browser, false);
                        let _ = return_to.webview.focus();
                        app.perform(
                            if message == "find" {
                                Action::BrowserFind
                            } else {
                                Action::BrowserReopen
                            },
                            None,
                        );
                    }
                    ("blur", _) => set_focus(browser, false),
                    ("workspace", Some(_)) => {
                        set_focus(browser, false);
                        let _ = return_to.webview.focus();
                    }
                    ("address", Some(window)) => {
                        set_focus(browser, false);
                        let _ = return_to.webview.focus();
                        let _ = return_to.webview.evaluate_script(&format!(
                            "document.querySelector('#browser-toolbar-{window} input')?.focus()"
                        ));
                    }
                    ("annotation-cancel", _) => receive.borrow_mut().stop(),
                    ("edited", _) => edit_seen.set(true),
                    (message, _) if message.starts_with("scroll:") => {
                        if let Some(at) = retention::scrolled(message) {
                            scroll_seen.set(at);
                        }
                    }
                    (message, _) => {
                        receive.borrow_mut().receive(message);
                    }
                }
            }),
            terminated: Box::new(move |reason| {
                let _guard = RuntimeGuard::new(ending.clone());
                set_focus(browser, false);
                ended.set(Some(reason));
            }),
            download_started: Box::new(move |url, path| {
                download_started
                    .borrow_mut()
                    .started(url, path, |path| path.exists());
                true
            }),
            download_finished: Box::new(move |url, path, ok| {
                download_finished.borrow_mut().finished(&url, path, ok);
            }),
        };
        let view = context.page(&desktop, start, events)?;
        let page = Rc::new(Page {
            environment: environment.clone(),
            view,
            visible: Cell::new(None),
            terminated,
            edited,
            scroll,
            restore: Cell::new(saved.as_ref().map(|saved| saved.scroll)),
            home: RefCell::new(saved.map(|saved| saved.address).unwrap_or_default()),
            ports: RefCell::default(),
            loads,
            pending,
            selection,
            notes: Default::default(),
            downloads,
            next_note: Cell::new(1),
        });
        self.pages.insert(browser, page.clone());
        Ok(page)
    }
}

pub(crate) use agent::enqueue;

fn prune_pages(
    open: &[BrowserId],
    mut titles: Signal<HashMap<BrowserId, String>>,
    live: impl IntoIterator<Item = BrowserId>,
    freed: impl IntoIterator<Item = BrowserId>,
    mut close: impl FnMut(BrowserId) -> Option<String>,
) {
    let gone = |id: &BrowserId| open.binary_search(id).is_err();
    let mut ids: std::collections::HashSet<_> =
        live.into_iter().chain(freed).filter(gone).collect();
    ids.extend(closed::unlisted(open));
    START.with(|start| ids.extend(start.borrow().keys().copied().filter(gone)));
    ids.extend(titles.peek().keys().copied().filter(gone));
    profiles::prune(open);
    viewport::prune(open);
    for id in ids {
        let pending = START.with(|start| start.borrow_mut().remove(&id));
        closed::closing_at(id, close(id).or(pending).unwrap_or_default());
        reuse::forget(id);
        if titles.peek().contains_key(&id) {
            titles.write().remove(&id);
        }
    }
}

pub(crate) fn use_browsers(app: AppCtx) {
    use_page_focus();
    let browsers = use_context_provider(Browsers::default);
    #[cfg(target_os = "linux")]
    CURRENT_POOL.with_borrow_mut(|current| *current = Rc::downgrade(&browsers.0));
    let titles = use_context_provider(|| Titles(Signal::new(HashMap::new()))).0;
    let mut freed = use_context_provider(|| Freed(Signal::new(Default::default()))).0;
    use_context_provider(|| Moves(Signal::new(0)));
    use_hook(move || {
        spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                // A page stays open with its worktree's layout put away, and is
                // told apart by its own identity: layouts number their windows
                // each from 1.
                let listed = app.content.peek().pages();
                closed::track(&listed);
                // Content::pages sorts by id, so each map can use binary search.
                let open: Vec<BrowserId> = listed.iter().map(|(_, page)| page.id).collect();
                let mut pool = browsers.0.borrow_mut();
                let live = pool
                    .pages
                    .keys()
                    .copied()
                    .filter(|id| open.binary_search(id).is_err())
                    .collect::<Vec<_>>();
                prune_pages(&open, titles, live, retention::freed(), |id| {
                    let saved = retention::forget(id);
                    let Some(page) = pool.pages.remove(&id) else {
                        return saved;
                    };
                    let url = page.view.url().unwrap_or_default();
                    Some(
                        page.ports
                            .borrow_mut()
                            .shown(&url, |local| app.work_port(&page.environment, local)),
                    )
                });
                retention::sweep(app, &mut pool, &open);
                drop(pool);
                let now = retention::freed();
                if *freed.peek() != now {
                    freed.set(now);
                }
                for (environment, call) in agent::take() {
                    let browsers = browsers.clone();
                    spawn(agent::run(app, browsers, environment, call));
                }
            }
        })
    });
}

/// How many times a page was moved to another profile, which builds its view
/// again: the engine fixes a view's website data when it is made.
#[derive(Clone, Copy)]
struct Moves(Signal<u64>);

fn view_key(id: BrowserId, profile: &str) -> String {
    format!("{id}:{profile}")
}

/// `view`, made again when `key` is another. Dioxus compares the keys of a
/// list's items only, so it is a list of one.
fn anew(key: &str, view: Element) -> Element {
    rsx! {
        for key in [key] {
            Fragment { key: "{key}", {view.clone()} }
        }
    }
}

/// The page `id`, shown by its own view in the profile it is in.
#[component]
pub(crate) fn BrowserWindow(
    window: WindowId,
    environment: EnvironmentId,
    worktree: PathBuf,
    id: BrowserId,
) -> Element {
    // A moved page is a new view; the old one goes with its component.
    let _ = use_context::<Moves>().0();
    let profile = profiles::chosen(id).unwrap_or_default();
    let key = view_key(id, &profile);
    anew(
        &key,
        rsx! { BrowserView { window, environment, worktree, id } },
    )
}

#[component]
fn BrowserView(
    window: WindowId,
    environment: EnvironmentId,
    worktree: PathBuf,
    id: BrowserId,
) -> Element {
    let app = use_context::<AppCtx>();
    let prompts = use_context::<crate::shell::Ui>().consoles.prompts;
    let browsers = use_context::<Browsers>();
    let mut titles = use_context::<Titles>().0;
    let page_environment = environment.clone();
    let building = browsers.clone();
    let page = use_hook(move || building.0.borrow_mut().page(id, &page_environment, app));
    let mut searching = find::use_find();
    let mut size = use_signal(move || viewport::chosen(id).unwrap_or("responsive"));
    // What was typed and not entered stays with the page, so that putting
    // the page away or freeing it does not lose it.
    let mut typed = use_signal(move || retention::typed(id).unwrap_or_default());
    let mut current = use_signal(String::new);
    let mut error = use_signal(String::new);
    let mut route = use_signal(|| reach::Route::Here);
    let mut shelf = use_signal(Vec::<downloads::Row>::new);
    let moves = use_context::<Moves>().0;
    let mut naming = use_signal(|| false);
    let mut profile_typed = use_signal(String::new);
    let mut inspecting = use_signal(|| false);
    let mut grabbing = use_signal(|| false);
    // The element picked and waiting for its instruction, and the page
    // being drawn on: either keeps a still of the page where the page
    // itself, a native view, cannot be drawn over.
    let mut draft = use_signal(|| None::<Rc<card::Draft>>);
    let mut drawing = use_signal(|| None::<Rc<markup::Still>>);
    let sending = feedback::Sending {
        busy: use_signal(|| false),
        error: use_signal(String::new),
        notes: use_signal(|| {
            page.as_ref()
                .map(|page| page.notes.borrow().clone())
                .unwrap_or_default()
        }),
        chosen: use_signal(String::new),
    };
    let page = match page {
        Ok(page) => page,
        Err(message) => {
            return rsx! { div { class: "browser-error", "Browser could not start: {message}" } };
        }
    };
    // Shown from the page freed until it has loaded again where it was.
    let mut restoring = use_signal({
        let page = page.clone();
        move || page.restore.get().is_some()
    });
    use_hook({
        let page = page.clone();
        let starting = environment.clone();
        move || {
            if let Some(url) = START.with(|start| start.borrow_mut().remove(&id)) {
                match target(&url, |port| app.forward_port(&starting, port)) {
                    Ok(url) => {
                        let shown = remember_address(&page.home, &url, |local| {
                            app.work_port(&starting, local)
                        });
                        reuse::at(id, shown.clone());
                        typed.set(shown);
                        *page.pending.lock().expect("browser navigation lock") = Some(url);
                    }
                    Err(message) => error.set(message),
                }
            }
        }
    });
    use_drop({
        let page = page.clone();
        move || {
            page.selection.borrow_mut().stop();
            let _ = page
                .view
                .evaluate_script("window.tsumugiInspector?.set(false)");
            show_page(&page, id, false);
            page.visible.set(None);
        }
    });
    let listed = environment.clone();
    use_hook({
        let page = page.clone();
        move || {
            spawn(async move {
                let mut bounds = None;
                let mut ticks = 0u32;
                let mut keeps_typed = retention::typed(id).is_some();
                let mut downloads_seen = 0;
                loop {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    ticks = ticks.wrapping_add(1);
                    let (armed, grab) = {
                        let selection = page.selection.borrow();
                        (selection.armed, selection.grab)
                    };
                    if *inspecting.peek() != (armed && !grab) {
                        inspecting.set(armed && !grab);
                    }
                    if *grabbing.peek() != (armed && grab) {
                        grabbing.set(armed && grab);
                    }
                    // A page that has just loaded starts without the picker.
                    if armed && ticks.is_multiple_of(10) {
                        let _ = page
                            .view
                            .evaluate_script("window.tsumugiInspector?.set(true)");
                    }
                    // One element at a time waits for its instruction.
                    let selected = if draft.peek().is_none() {
                        page.selection.borrow_mut().pending.pop_front()
                    } else {
                        None
                    };
                    if let Some(annotations::Pick { key, element }) = selected {
                        // Capture before the page changes under the tray, and
                        // without the markers of earlier picks.
                        let _ = page
                            .view
                            .evaluate_script("window.tsumugiInspector?.cover(true)");
                        tokio::time::sleep(Duration::from_millis(60)).await;
                        let shot = capture::page(&*page.view, &element.url).await;
                        let _ = page
                            .view
                            .evaluate_script("window.tsumugiInspector?.cover(false)");
                        let (image, image_error, still) = match shot {
                            Ok((whole, png)) => {
                                use base64::Engine;
                                let (image, image_error) = match capture::crop(&whole, &element) {
                                    Ok(image) => (Some(image), None),
                                    Err(error) => (None, Some(error)),
                                };
                                (
                                    image,
                                    image_error,
                                    Some(base64::engine::general_purpose::STANDARD.encode(png)),
                                )
                            }
                            Err(error) => (None, Some(error), None),
                        };
                        if grab {
                            let note = page.next_note.get();
                            page.next_note.set(note + 1);
                            page.notes.borrow_mut().push(annotations::Note {
                                id: note,
                                key,
                                element,
                                comment: String::new(),
                                intent: annotations::Intent::Change,
                                grab: true,
                                image,
                                image_error,
                            });
                            sync_marks(&page);
                            page.selection.borrow_mut().stop();
                            let _ = page
                                .view
                                .evaluate_script("window.tsumugiInspector?.set(false)");
                        } else {
                            draft.set(Some(Rc::new(card::Draft {
                                key,
                                element,
                                image,
                                image_error,
                                still,
                            })));
                        }
                        set_focus(id, false);
                        let _ = dioxus::desktop::window().webview.focus();
                    }
                    // An agent can choose the size of the page too.
                    let chosen = viewport::chosen(id).unwrap_or("responsive");
                    if *size.peek() != chosen {
                        size.set(chosen);
                    }
                    if let Some(rows) = page.downloads.borrow().since(&mut downloads_seen) {
                        shelf.set(rows);
                    }
                    if find::take(window) {
                        searching.open.set(true);
                        searching.asked += 1;
                    }
                    if let Some(message) =
                        load_pending(&page.pending, |url| page.view.load_url(url))
                    {
                        error.set(message);
                    }
                    if let Some(reason) = page.terminated.take() {
                        page.visible.set(None);
                        bounds = None;
                        error.set(termination_message(reason).into());
                    }
                    let shown_url = page.view.url().unwrap_or_default();
                    let blank = shown_url.is_empty() || shown_url == "about:blank";
                    // A page freed to save memory is scrolled back once it has
                    // loaded where it was.
                    if let Some(at) = page.restore.get()
                        && !blank
                        && page.loads.get() > 0
                    {
                        page.restore.set(None);
                        restoring.set(false);
                        let _ = page
                            .view
                            .evaluate_script(&format!("window.scrollTo({}, {})", at[0], at[1]));
                    }
                    // What the page shows is the environment's own address, kept
                    // while its work machine is away, as is how it is reached.
                    if !blank {
                        let address = page
                            .ports
                            .borrow_mut()
                            .shown(&shown_url, |local| app.work_port(&listed, local));
                        if *page.home.borrow() != address {
                            *page.home.borrow_mut() = address;
                        }
                    }
                    let reached =
                        reach::route(app.remote_status_of(&listed).as_ref(), &page.home.borrow());
                    if *route.peek() != reached {
                        let was_away = route.peek().is_away();
                        route.set(reached.clone());
                        // The forward the page was loaded through went with the
                        // connection: once it is back, load the page through one
                        // made again.
                        if was_away && !reached.is_away() {
                            reload_page(app, &page, error, false);
                        }
                    }
                    if !app.held().is_empty()
                        || app.content.peek().moving.is_some()
                        || app.content.peek().drag.is_some()
                        || app.chrome.peek().panels.drag.is_some()
                        || draft.peek().is_some()
                        || drawing.peek().is_some()
                        || route.peek().is_away()
                    {
                        show_page(&page, id, false);
                        continue;
                    }
                    let mut query = document::eval(&format!(
                        "const e=document.getElementById('browser-{window}');const r=e?.getBoundingClientRect();dioxus.send(r ? [r.x,r.y,r.width,r.height] : null);"
                    ));
                    let rect = query.recv::<Option<[f64; 4]>>().await.ok().flatten();
                    if !app.held().is_empty() || draft.peek().is_some() || drawing.peek().is_some()
                    {
                        show_page(&page, id, false);
                        continue;
                    }
                    if let Some(rect) =
                        rect.filter(|r| r.iter().all(|v| v.is_finite()) && r[2] > 1.0 && r[3] > 1.0)
                    {
                        let zoom = crate::scaling::current();
                        let rect = rect.map(|v| v * zoom);
                        let rect =
                            viewport::fit(rect, viewport::chosen(id).and_then(viewport::preset));
                        if bounds != Some(rect) {
                            page.view.set_bounds(rect);
                            bounds = Some(rect);
                        }
                        show_page(&page, id, true);
                    } else {
                        show_page(&page, id, false);
                    }
                    if let Ok(url) = page.view.url()
                        && url != "about:blank"
                        && *current.peek() != url
                    {
                        let address = page
                            .ports
                            .borrow_mut()
                            .shown(&url, |local| app.work_port(&listed, local));
                        titles.write().insert(id, name_of(&address));
                        reuse::at(id, address.clone());
                        // The page the address was typed for is the one shown
                        // for the first time since it was put away: what was
                        // typed is not replaced by where the page is.
                        if !std::mem::take(&mut keeps_typed) {
                            typed.set(address);
                            retention::type_into(id, None);
                        }
                        current.set(url);
                    }
                }
            })
        }
    });
    let navigate = {
        let page = page.clone();
        let navigating = environment.clone();
        move || {
            let entered = typed.peek().clone();
            match target(&entered, |port| app.forward_port(&navigating, port)) {
                Ok(url) => match page.view.load_url(&url) {
                    Ok(()) => {
                        page.view.focus_after_address();
                        error.set(String::new());
                        retention::type_into(id, None);
                        typed.set(remember_address(&page.home, &url, |local| {
                            app.work_port(&navigating, local)
                        }));
                    }
                    Err(e) => error.set(e),
                },
                Err(e) => error.set(e),
            }
        }
    };
    let shelves = page.clone();
    // Move the page to `to`, the default profile for none, at the address it
    // is at: its website data is the profile's, so its view is made again.
    let move_to = {
        let page = page.clone();
        let moving = environment.clone();
        Rc::new(move |to: Option<String>| {
            let url = page.view.url().unwrap_or_default();
            if !url.is_empty() && url != "about:blank" {
                start_at(
                    id,
                    shown_address(&url, |local| app.work_port(&moving, local)),
                );
            }
            profiles::choose(id, to);
            browsers.0.borrow_mut().pages.remove(&id);
            let mut moves = moves;
            moves += 1;
        })
    };
    let in_profile = profiles::chosen(id);
    let made = profiles::made();
    let (picked, named) = (move_to.clone(), move_to.clone());
    let back = page.clone();
    let forward = page.clone();
    let reload = page.clone();
    let elsewhere = page.clone();
    let retry = page.clone();
    let retrying = environment.clone();
    let annotate = page.clone();
    let grab = page.clone();
    let cancel = page.clone();
    let draw = page.clone();
    let add = page.clone();
    let finish = page.clone();
    let withdraw = page.clone();
    let picks = move |page: &Page, grabbing: bool, on: bool| {
        if on && page.notes.borrow().len() >= 20 {
            return Err("Remove an annotation before selecting more elements");
        }
        {
            let mut selection = page.selection.borrow_mut();
            if on {
                selection.armed = true;
                selection.grab = grabbing;
            } else {
                selection.stop();
            }
        }
        let _ = page
            .view
            .evaluate_script(&format!("window.tsumugiInspector?.set({on})"));
        Ok(())
    };
    let hint = if *grabbing.read() {
        "Click an element to add it to the prompt as it is."
    } else if sending.notes.read().is_empty() {
        "Click an element to add feedback for the agent."
    } else {
        "Select another element, or send the annotations."
    };
    let picking = inspecting() || grabbing();
    // Moving through the tree shows each browser it passes; the address only
    // takes the keys when the browser is where the user went, not passed by.
    let take_keys = app.content.peek().focus != tsumugi_core::content::Area::Sidebar;
    let (add_environment, add_worktree) = (environment.clone(), worktree.clone());
    rsx! {
        div { class: "browser",
            div { id: "browser-toolbar-{window}", class: "browser-toolbar",
                IconButton { icon: Icon::SquareArrowLeft, title: "Back", onclick: move |_| { let _ = back.view.go_back(); } }
                IconButton { icon: Icon::SquareArrowRight, title: "Forward", onclick: move |_| { let _ = forward.view.go_forward(); } }
                IconButton {
                    icon: Icon::Refresh,
                    title: "Reload (Shift-click or right-click: past the cache)",
                    onmousedown: {
                        let page = reload.clone();
                        move |e: MouseEvent| {
                            if e.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                reload_page(app, &page, error, true);
                            }
                        }
                    },
                    onclick: move |e: MouseEvent| reload_page(app, &reload, error, e.modifiers().shift()),
                }
                IconButton {
                    icon: Icon::ArrowUpRight,
                    title: "Open this page in the system's browser",
                    onclick: move |_| {
                        let url = elsewhere.view.url().unwrap_or_default();
                        if address(&url).is_ok() {
                            crate::bridge::open([url]);
                        }
                    },
                }
                if let reach::Route::Through { host, connected } = route() {
                    span {
                        class: if connected { "browser-host" } else { "browser-host offline" },
                        title: if connected { "Browsing through {host}" } else { "{host} is not connected" },
                        IconView { icon: Icon::Server, size: 15 }
                    }
                }
                InlineField {
                    class: "browser-address", aria_label: "Web address", placeholder: "Enter a URL, e.g. localhost:3000", value: typed(),
                    focus: take_keys, contained: true,
                    oninput: move |value: String| {
                        retention::type_into(id, Some(value.clone()));
                        typed.set(value);
                    },
                    onenter: move |_| navigate.clone()(),
                }
                select {
                    class: "browser-profile", aria_label: "Profile",
                    title: "The profile whose cookies and website data the page uses",
                    value: in_profile.as_ref().map_or_else(|| "d".to_string(), |name| format!("p:{name}")),
                    onchange: move |e| match e.value().as_str() {
                        "n" => { profile_typed.set(String::new()); naming.set(true); }
                        "d" => picked(None),
                        other => picked(other.strip_prefix("p:").map(str::to_string)),
                    },
                    option { value: "d", "{profiles::DEFAULT}" }
                    for name in made {
                        option { value: "p:{name}", "{name}" }
                    }
                    option { value: "n", "New profile…" }
                }
                if naming() {
                    InlineField {
                        class: "browser-profile-name", aria_label: "Profile name", placeholder: "Profile name", value: profile_typed(),
                        focus: true, contained: true,
                        oninput: move |value| profile_typed.set(value),
                        onescape: move |_| naming.set(false),
                        onenter: move |_| match profiles::make(&profile_typed.peek()) {
                            Ok(name) => { naming.set(false); error.set(String::new()); named(Some(name)); }
                            Err(message) => error.set(message),
                        },
                    }
                }
                select {
                    class: "browser-viewport", aria_label: "Page size",
                    title: "Show the page at the size of a device",
                    value: size(),
                    onchange: move |e| {
                        viewport::choose(id, &e.value());
                        size.set(viewport::chosen(id).unwrap_or("responsive"));
                    },
                    option { value: "responsive", "Responsive" }
                    for preset in viewport::PRESETS {
                        option { value: preset.id, "{preset.label}" }
                    }
                }
                div { class: "browser-tools", role: "group", aria_label: "Page tools",
                    button {
                        class: if inspecting() { "tool active" } else { "tool" },
                        r#type: "button", aria_pressed: inspecting(),
                        title: "Annotate: pick page elements and write what to change for each (Escape finishes)",
                        onmousedown: move |e| e.prevent_default(),
                        onclick: move |_| {
                            let on = !*inspecting.peek();
                            match picks(&annotate, false, on) {
                                Ok(()) => { error.set(String::new()); inspecting.set(on); grabbing.set(false); }
                                Err(message) => error.set(message.into()),
                            }
                        },
                        IconView { icon: Icon::Crosshair, size: 15 }
                        span { "Annotate" }
                    }
                    button {
                        class: if grabbing() { "tool active" } else { "tool" },
                        r#type: "button", aria_pressed: grabbing(),
                        title: "Grab: pick one element and add it to the prompt as it is",
                        onmousedown: move |e| e.prevent_default(),
                        onclick: move |_| {
                            let on = !*grabbing.peek();
                            match picks(&grab, true, on) {
                                Ok(()) => { error.set(String::new()); grabbing.set(on); inspecting.set(false); }
                                Err(message) => error.set(message.into()),
                            }
                        },
                        IconView { icon: Icon::Pointer, size: 15 }
                        span { "Grab" }
                    }
                    button {
                        class: if drawing().is_some() { "tool active" } else { "tool" },
                        r#type: "button", aria_pressed: drawing().is_some(),
                        title: "Draw on a screenshot of the page and add it to the prompt",
                        onmousedown: move |e| e.prevent_default(),
                        onclick: move |_| {
                            if drawing.peek().is_some() { return; }
                            let _ = picks(&draw, false, false);
                            inspecting.set(false);
                            grabbing.set(false);
                            let page = draw.clone();
                            spawn(async move {
                                let url = page.view.url().unwrap_or_default();
                                if url.is_empty() || url == "about:blank" {
                                    error.set("Open a page to draw on".into());
                                    return;
                                }
                                match capture::page(&*page.view, &url).await {
                                    Ok((_, png)) => {
                                        use base64::Engine;
                                        error.set(String::new());
                                        drawing.set(Some(Rc::new(markup::Still {
                                            png: base64::engine::general_purpose::STANDARD.encode(png),
                                            url,
                                        })));
                                    }
                                    Err(message) => error.set(message),
                                }
                            });
                        },
                        IconView { icon: Icon::Pencil, size: 15 }
                        span { "Draw" }
                    }
                }
                if FOCUSED.get().is_some_and(|focused| focused() == Some(id)) {
                    span { class: "browser-hint", "Ctrl+Shift+Esc: workspace" }
                }
            }
            if picking && draft().is_none() {
                div { class: "browser-banner",
                    IconView { icon: Icon::Crosshair, size: 13 }
                    span { class: "banner-text", "{hint}" }
                    button { class: "banner-cancel", r#type: "button",
                        onmousedown: move |e| e.prevent_default(),
                        onclick: move |_| {
                            let _ = picks(&cancel, false, false);
                            inspecting.set(false);
                            grabbing.set(false);
                        },
                        "Cancel"
                    }
                }
            }
            if *searching.open.read() {
                find::Bar { window, page: find::Searched(page.clone()), find: searching }
            }
            if !error().is_empty() { div { class: "browser-error", "{error}" } }
            if !shelf.read().is_empty() {
                downloads::Rows {
                    rows: shelf(),
                    on_open: {
                        let page = shelves.clone();
                        move |id| {
                            if let Some(row) = page.downloads.borrow().row(id) {
                                crate::bridge::open([row.path.to_string_lossy().into_owned()]);
                            }
                        }
                    },
                    on_show: {
                        let page = shelves.clone();
                        move |id| {
                            if let Some(row) = page.downloads.borrow().row(id) {
                                crate::bridge::open(["-R".into(), row.path.to_string_lossy().into_owned()]);
                            }
                        }
                    },
                    on_dismiss: {
                        let page = shelves.clone();
                        move |id| page.downloads.borrow_mut().dismiss(id)
                    },
                }
            }
            if !sending.error.read().is_empty() && drawing().is_some() { div { class: "browser-error", "{sending.error}" } }
            if restoring() {
                div { class: "browser-notice",
                    IconView { icon: Icon::Refresh, size: 13 }
                    span { "Loading again a page that was freed to save memory" }
                }
            }
            div { id: "browser-{window}", class: "browser-page",
                if let reach::Route::Through { host, connected: false } = route() {
                    div { class: "browser-offline",
                        IconView { icon: Icon::Server, size: 22 }
                        div { class: "offline-title", "Can't reach the work machine" }
                        div { class: "offline-text", "This page loads through {host}, which isn't connected right now. It loads again when the connection returns." }
                        button { class: "button", r#type: "button",
                            onclick: move |_| {
                                app.retry_remote(&retrying);
                                reload_page(app, &retry, error, false);
                            },
                            "Retry"
                        }
                    }
                }
                if let Some(pending) = draft() {
                    card::Card {
                        draft: pending.clone(),
                        on_add: {
                            let page = add.clone();
                            let pending = pending.clone();
                            let mut notes = sending.notes;
                            move |(comment, intent): (String, annotations::Intent)| {
                                let note = page.next_note.get();
                                page.next_note.set(note + 1);
                                page.notes.borrow_mut().push(annotations::Note {
                                    id: note,
                                    key: pending.key,
                                    element: pending.element.clone(),
                                    comment,
                                    intent,
                                    grab: false,
                                    image: pending.image.clone(),
                                    image_error: pending.image_error.clone(),
                                });
                                notes.set(page.notes.borrow().clone());
                                sync_marks(&page);
                                draft.set(None);
                            }
                        },
                        on_cancel: {
                            let page = withdraw.clone();
                            move |()| {
                                // The page forgets an element that has no note.
                                sync_marks(&page);
                                draft.set(None);
                            }
                        },
                    }
                }
                if let Some(still) = drawing() {
                    markup::Markup {
                        window,
                        still: still.clone(),
                        busy: *sending.busy.read(),
                        on_cancel: move |()| drawing.set(None),
                        on_done: {
                            let page = finish.clone();
                            let environment = add_environment.clone();
                            let worktree = add_worktree.clone();
                            let still = still.clone();
                            move |png: Vec<u8>| {
                                let after: Box<dyn FnOnce()> = Box::new(move || drawing.set(None));
                                feedback::deliver(
                                    app,
                                    prompts,
                                    page.clone(),
                                    environment.clone(),
                                    worktree.clone(),
                                    sending,
                                    feedback::Delivery {
                                        text: format!(
                                            "The user drew on a screenshot of {}. The attached image shows the page with their marks; apply what the marks point at.",
                                            still.url
                                        ),
                                        images: vec![png],
                                        sent: Vec::new(),
                                        after: Some(after),
                                    },
                                );
                            }
                        },
                    }
                }
            }
            feedback::Feedback { window, browser: id, environment, worktree, state: sending }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_is_applied_once_per_transition() {
        let mut current = None;
        for wanted in [false, true, false] {
            assert!(sync_visibility(&mut current, wanted));
            assert!(!sync_visibility(&mut current, wanted));
        }
        current = None;
        assert!(sync_visibility(&mut current, true));
    }

    #[test]
    fn notes_change_version_on_writes_only() {
        let notes = Notes::default();
        let seen = notes.version.get();
        assert!(notes.borrow().is_empty());
        assert_eq!(notes.version.get(), seen);
        notes.borrow_mut().clear();
        assert_ne!(notes.version.get(), seen);
    }

    #[test]
    fn only_the_page_that_took_the_keys_can_give_them_back() {
        let (a, b) = (BrowserId::new(), BrowserId::new());
        assert_eq!(next_focus(None, a, false), None);
        let first = next_focus(None, a, true);
        assert_eq!(first, Some(a));
        let second = next_focus(first, b, true);
        assert_eq!(second, Some(b));
        assert_eq!(next_focus(second, a, false), Some(b));
        assert_eq!(next_focus(second, b, false), None);
    }

    #[test]
    fn the_toolbar_and_native_key_handler_follow_the_same_page() {
        let seen = Rc::new(Cell::new(None::<BrowserId>));
        let mut dom = VirtualDom::new(|| {
            use_page_focus();
            let seen = use_context::<Rc<Cell<Option<BrowserId>>>>();
            seen.set(FOCUSED.get().unwrap()());
            rsx! {}
        })
        .with_root_context(seen.clone());
        dom.rebuild_in_place();
        assert!(!has_focus());
        let (a, b) = (BrowserId::new(), BrowserId::new());
        for (id, on, expected) in [
            (a, true, Some(a)),
            (b, true, Some(b)),
            (a, false, Some(b)),
            (b, false, None),
        ] {
            dom.in_runtime(|| set_focus(id, on));
            assert_eq!(has_focus(), expected.is_some());
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(seen.get(), expected);
        }
    }

    #[test]
    fn a_page_whose_process_ended_says_why_and_how_to_open_it_again() {
        for (reason, message) in [
            (
                Termination::Crashed,
                "The page process crashed — click Reload to open it again",
            ),
            (
                Termination::OutOfMemory,
                "The page ran out of memory — click Reload to open it again",
            ),
        ] {
            assert_eq!(termination_message(reason), message);
        }
    }

    #[test]
    fn reload_after_a_crash_before_the_first_load_uses_the_shown_address() {
        let home = RefCell::new(String::new());
        let shown = remember_address(&home, "http://localhost:41000/", |_| Some(3000));
        assert_eq!(shown, "http://localhost:3000/");
        assert_eq!(
            reach::reload(&home.borrow(), true),
            reach::Reload::Through(&shown)
        );
    }

    #[test]
    fn view_keys_distinguish_pages_and_profiles() {
        let id = BrowserId::new();
        assert_ne!(view_key(id, ""), view_key(BrowserId::new(), ""));
        assert_ne!(view_key(id, ""), view_key(id, "work"));
    }

    #[test]
    fn a_page_moved_to_another_profile_is_made_again() {
        thread_local! {
            static PROFILE: Cell<&'static str> = const { Cell::new("") };
            static MADE: Cell<u32> = const { Cell::new(0) };
        }
        #[component]
        fn View() -> Element {
            use_hook(|| MADE.set(MADE.get() + 1));
            rsx! {}
        }
        let mut dom = VirtualDom::new(|| anew(PROFILE.get(), rsx! { View {} }));
        dom.rebuild_in_place();
        for (profile, made) in [("", 1), ("work", 2), ("work", 2), ("", 3)] {
            PROFILE.set(profile);
            dom.mark_dirty(ScopeId::APP);
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(MADE.get(), made, "{profile:?}");
        }
    }

    #[test]
    fn pending_navigation_loads_once_and_reports_each_attempt() {
        let pending = Mutex::new(Some("https://example.org".to_owned()));
        let result = load_pending(&pending, |url| {
            assert_eq!(url, "https://example.org");
            *pending.try_lock().unwrap() = Some("https://example.org/next".to_owned());
            Err("load failed")
        });
        assert_eq!(result.as_deref(), Some("load failed"));
        let result = load_pending(&pending, |url| {
            assert_eq!(url, "https://example.org/next");
            Ok::<(), &str>(())
        });
        assert_eq!(result.as_deref(), Some(""));
        assert_eq!(load_pending(&pending, |_| Err("unexpected retry")), None);
    }

    #[test]
    fn addresses_accept_web_pages_and_local_development_servers() {
        for (typed, expected) in [
            (" example.com/docs ", "https://example.com/docs"),
            ("localhost:3000/a", "http://localhost:3000/a"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("[::1]:3000", "http://[::1]:3000"),
            ("dev.local:5173/a", "http://dev.local:5173/a"),
            ("https://example.com", "https://example.com"),
            ("http://localhost", "http://localhost"),
        ] {
            assert_eq!(address(typed).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn a_loopback_address_goes_through_the_forward_and_any_other_stays_as_it_is() {
        let forwarded = |url: &str| through_forward(url, |port| Ok(port + 1000));
        for (url, want) in [
            (
                "http://localhost:3000/a?b=1#c",
                "http://localhost:4000/a?b=1#c",
            ),
            ("http://127.0.0.1:8080", "http://127.0.0.1:9080"),
            ("http://[::1]:5173/", "http://[::1]:6173/"),
            ("http://example.com:3000/", "http://example.com:3000/"),
            ("https://example.com/", "https://example.com/"),
            ("http://localhost/", "http://localhost/"),
        ] {
            assert_eq!(forwarded(url).as_deref(), Ok(want), "{url}");
        }
        assert_eq!(
            through_forward("http://localhost:3000", |_| Err("not connected".into())),
            Err("not connected".into())
        );
    }

    #[test]
    fn an_address_a_page_is_opened_at_reaches_the_work_machine_as_a_typed_one_does() {
        // The details panel and resources open pages at addresses already
        // whole; on a remote environment `localhost` there is the work
        // machine's, not this computer's.
        let remote = |url: &str| target(url, |port| Ok(port + 1000));
        assert_eq!(
            remote("http://localhost:3000/a").as_deref(),
            Ok("http://localhost:4000/a")
        );
        assert_eq!(
            remote("https://example.com/").as_deref(),
            Ok("https://example.com/")
        );
        assert!(remote("file:///etc/passwd").is_err());
        let here = |url: &str| target(url, Ok);
        assert_eq!(
            here("http://localhost:3000/").as_deref(),
            Ok("http://localhost:3000/")
        );
        assert_eq!(
            target("localhost:3000", |_| Err("not connected".into())),
            Err("not connected".into())
        );
    }

    #[test]
    fn a_forwarded_address_is_shown_as_the_work_machines_own() {
        // So that entering the address again forwards the work machine's port,
        // not a port of the work machine that happens to equal the local one.
        let shown = |url: &str| shown_address(url, |local| (local == 41000).then_some(3000));
        assert_eq!(
            shown("http://localhost:41000/a?b#c"),
            "http://localhost:3000/a?b#c"
        );
        for url in [
            "http://localhost:5173/",
            "http://example.com:41000/",
            "https://example.com/",
            "about:blank",
        ] {
            assert_eq!(shown(url), url, "{url}");
        }
    }

    #[test]
    fn a_page_is_called_by_its_site() {
        for (url, name) in [
            ("https://www.google.com/search?q=rust", "google.com"),
            ("http://localhost:3000/a#b", "localhost:3000"),
            ("https://user@example.com/", "example.com"),
            ("about:blank", "New page"),
            ("", "New page"),
        ] {
            assert_eq!(name_of(url), name, "{url}");
        }
    }

    #[test]
    fn an_address_cannot_run_script_or_open_the_clients_files() {
        for typed in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "about:config",
            "https://",
            "https://a b",
            "https://a\nb",
        ] {
            assert!(address(typed).is_err(), "{typed}");
        }
    }
}
