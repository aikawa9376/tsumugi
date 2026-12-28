//! The keys and menu entries the window takes: the hidden text area that
//! has the keys, what it receives turned into messages with what the window
//! knows of its programs, the menu bar's entries and Command keys, and an
//! action run where the keys are now.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::console::reader::Edge;
use tsumugi_core::console::{Probe, ReaderAt};
use tsumugi_core::content::{Area, Tab};
use tsumugi_core::keymap::{Editing, editing_keys, menu_letters};
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay;
use tsumugi_model::Key;

use crate::bridge::AppCtx;
use crate::shell::Ui;
use crate::{keys, menu_bar, nav, settings_window};

/// How long the window waits before it runs [`INPUT`] again, once the keys
/// it listened for are lost.
const RESTART_INPUT_AFTER: Duration = Duration::from_millis(200);

/// Whether the user is in this window. A browser page drawn by a program of its
/// own has the keys of the window in place of it.
pub(crate) fn in_front() -> bool {
    dioxus::desktop::window().is_focused() || crate::browser::has_focus()
}

/// Whether the user left the window from a browser page. GTK gives the page
/// the keys again by itself, and AppKit does not.
fn left_in_page(desktop: &dioxus::desktop::DesktopContext) -> bool {
    #[cfg(target_os = "linux")]
    {
        use dioxus::desktop::tao::platform::unix::WindowExtUnix;
        use dioxus::desktop::wry::WebViewExtUnix;
        use gtk::prelude::*;
        let focus = desktop.window.gtk_window().focused_widget();
        focus.is_some_and(|widget| widget != desktop.webview.webview())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = desktop;
        false
    }
}

/// How often the window looks whether its page has its keys.
const LOOK_FOR_KEYS_EVERY: Duration = Duration::from_millis(500);

/// Keeps the hidden text area focused, but while a text field has the keys,
/// and turns what it receives into messages. Text is taken from
/// `beforeinput` (from `keydown` while the text area is read-only), pastes
/// from `paste` and
/// input-method commits from `compositionend`, each stopped in JavaScript
/// before the text area changes: a default prevented from Rust arrives too late
/// once the event has crossed to the webview, and the stray character then
/// lands out of order. Other keys have their default stopped here for the same
/// reason; Rust reads them from `keydown`. Command keys the menu bar holds keep
/// their default, so the menu runs them, as it does copy, paste and quit:
/// `window.tsumugiHeld` lists them as [`menu_bar::left_to_menu`] names them.
const INPUT: &str = include_str!("../assets/js/input.js");

impl Ui {
    /// What the window knows of its programs now, which the view state
    /// routes a key and runs an action by.
    pub(crate) fn probe(&self) -> Probe {
        let pane = self.active_pane();
        let reader = self.consoles.reader.peek().clone().map(|r| {
            let screen = r.state().screen();
            ReaderAt {
                normal: r.state().mode() == "normal",
                edge: Edge {
                    line: self.consoles.reader_view.peek().0 + screen.cursor.map_or(0, |c| c.row),
                    lines: self.consoles.read_rows.peek().0,
                    page: screen.rows,
                },
            }
        });
        let inserting = self
            .consoles
            .nvim
            .peek()
            .as_ref()
            .is_some_and(|n| n.state().mode().starts_with("insert"));
        Probe {
            pane: pane.is_some(),
            scrolls_itself: pane.as_ref().is_some_and(|p| p.takes_mouse()),
            reader,
            inserting,
            rows: self.local.console_size.peek().rows,
        }
    }

    /// Run an action where the keys are now: what a binding runs, and what a
    /// click on a row's or a tab's menu runs. `key` is the key that ran it,
    /// which some actions pass on; a click has none.
    pub(crate) fn perform(&self, action: Action, key: Option<Key>) {
        let probe = Box::new(self.probe());
        self.app.dispatch(Msg::Perform { action, key, probe });
    }

    /// A key the hidden text area received: to what is drawn over the
    /// window while something is, else routed by the view state.
    fn handle_key(&self, key: Key) {
        let app = self.app;
        if key.key == "Process"
            || key.key == "Dead"
            || key.key == "Unidentified"
            || keys::held_alone(&key)
        {
            return;
        }
        if app.bulk_issues.peek().is_some() {
            return;
        }
        // What is drawn over the window holds the keys while it is.
        if let Some(holder) = app.held().first().copied() {
            keys::trace(|| format!("to the {holder:?}"));
            if holder == overlay::Holder::Adding {
                crate::adding::take_key(app, key);
                return;
            }
            app.dispatch(Msg::HeldKey(key));
            return;
        }
        let area = app.focus();
        if area == Area::Sidebar && crate::bulk_issues::tree_key(app, &key) {
            return;
        }
        let probe = self.probe();
        keys::trace(|| format!("area={area:?} {probe:?}"));
        app.dispatch(Msg::Key {
            key,
            probe: Box::new(probe),
        });
    }
}

/// Take the keys, the text and the menu bar's entries for as long as the
/// window is open.
pub(crate) fn use_input(ui: &Ui) {
    let app = ui.app;
    // What a menu entry runs, once the view state has selected what it was
    // opened on.
    use_hook({
        let ui = RefCell::new(ui.clone());
        move || {
            app.hand_perform(move |action, key| {
                if let Ok(ui) = ui.try_borrow_mut() {
                    ui.perform(action, key);
                }
            })
        }
    });
    use_menu_bar(ui);
    crate::settings_window::use_asks(app);
    // Whether the page has the keys, and whether an input method composes
    // there, as it last told.
    let page_focused = use_hook(|| Rc::new(Cell::new(true)));
    let composing = use_hook(|| Rc::new(Cell::new(false)));
    let input_focused = use_signal(|| false);
    // What was told last of whether the user is in this window.
    let front = use_hook(|| Rc::new(Cell::new(in_front())));
    #[cfg(target_os = "linux")]
    crate::input_context::use_input_context(ui, input_focused);
    // The keys macOS gave the window that the page has not told of.
    let unreached = use_hook(|| Rc::new(RefCell::new(keys::Unreached::default())));
    #[cfg(target_os = "macos")]
    use_hook({
        let unreached = unreached.clone();
        move || Rc::new(KeyMonitor::watch(&dioxus::desktop::window(), unreached))
    });
    // The window made key again gives the keys to its page, whatever in the
    // window took them meanwhile: AppKit sends them to the first responder,
    // and with anything but the page there no key reaches the window. Not
    // while a composition is open, which a new first responder ends.
    dioxus::desktop::use_wry_event_handler({
        let desktop = dioxus::desktop::window();
        let composing = composing.clone();
        let front = front.clone();
        move |event, _| {
            use dioxus::desktop::tao::event::Event;
            if let Event::WindowEvent {
                window_id,
                event: dioxus::desktop::WindowEvent::Focused(on),
                ..
            } = event
                && *window_id == desktop.window.id()
            {
                if *on || !crate::browser::has_focus() {
                    front.set(*on);
                    app.dispatch(Msg::WindowFocused(*on));
                }
                if *on
                    && !composing.get()
                    && !crate::browser::has_focus()
                    && !left_in_page(&desktop)
                {
                    keys::trace(|| "window made key: the page takes the keys");
                    let _ = desktop.webview.focus();
                }
            }
        }
    });
    use_hook({
        let ui = ui.clone();
        let page_focused = page_focused.clone();
        let unreached = unreached.clone();
        move || {
            spawn(listen(
                ui,
                page_focused,
                composing,
                unreached,
                input_focused,
            ));
        }
    });
    // A window that has the keys while its page has not, past a moment, gives
    // them back to the page: nothing else in the window uses them, and with
    // them elsewhere every key is lost while the window looks as it should.
    // Keys macOS gave the window that never reached the page, as when the
    // input method leaves one unanswered and WebKit holds every key after
    // it, restart the input method.
    use_hook(move || {
        let desktop = dioxus::desktop::window();
        spawn(async move {
            let mut watch = keys::Watch::default();
            loop {
                tokio::time::sleep(LOOK_FOR_KEYS_EVERY).await;
                // The keys of the window can go to a browser page, and the
                // user can leave from there.
                if front.get() != in_front() {
                    front.set(!front.get());
                    app.dispatch(Msg::WindowFocused(front.get()));
                }
                let key = desktop.window.is_focused();
                if watch.look(
                    key,
                    page_focused.get() || crate::browser::has_focus(),
                    desktop.webview.is_devtools_open(),
                ) {
                    keys::trace(|| "the page lost the keys of the window: giving them back");
                    let _ = desktop.webview.focus();
                }
                let stalled = unreached.borrow_mut().stalled(std::time::Instant::now());
                if let Some(n) = stalled {
                    lost(&format!(
                        "{n} keys macOS gave the window never reached the page: restarting the input method"
                    ));
                    reset_input_method(&desktop);
                }
            }
        });
    });
}

/// Keys, text, pastes and input-method commits from the hidden text area.
/// Keys with a modifier and keys that type nothing come as keys; plain
/// characters come as text.
async fn listen(
    ui: Ui,
    page_focused: Rc<Cell<bool>>,
    composing: Rc<Cell<bool>>,
    unreached: Rc<RefCell<keys::Unreached>>,
    mut input_focused: Signal<bool>,
) {
    let app = ui.app;
    let run = || {
        let editing: serde_json::Map<String, serde_json::Value> = editing_keys()
            .iter()
            .map(|(key, edit)| (key.to_string(), serde_json::json!(edit)))
            .collect();
        document::eval(&format!(
            "window.tsumugiHeld ??= {:?};\nwindow.tsumugiEditing = {};\nwindow.tsumugiDebugKeys = {};\n{INPUT}",
            menu_letters(),
            serde_json::Value::Object(editing),
            *keys::TRACED
        ))
    };
    let mut input = run();
    let desktop = dioxus::desktop::window();
    let mut unanswered = keys::Unanswered::default();
    let mut composed_in = std::sync::Weak::<tsumugi_term::Pane>::new();
    loop {
        let message = match keys::after(input.recv::<keys::Message>().await) {
            keys::Next::Handle(message) => message,
            keys::Next::Skip => {
                keys::trace(|| "passed over a message that cannot be read");
                continue;
            }
            keys::Next::Restart => {
                input_focused.set(false);
                keys::trace(|| "the keys were lost: running the script again");
                // A script that cannot keep its channel is not run again at
                // once, over and over.
                tokio::time::sleep(RESTART_INPUT_AFTER).await;
                input = run();
                continue;
            }
        };
        if message.tells_of_a_key() {
            unreached.borrow_mut().heard();
        }
        if let Some(key) = message.key() {
            keys::trace(|| format!("received {key:?}"));
            ui.handle_key(key);
            continue;
        }
        match message {
            keys::Message::Trace { text } => keys::trace(|| format!("js {text}")),
            keys::Message::Focused { on } => page_focused.set(on),
            keys::Message::Routing { on } => input_focused.set(on),
            keys::Message::Composing { on } => composing.set(on),
            keys::Message::Composed { text } => {
                let pane = app
                    .active()
                    .and_then(|t| ui.hub.panes.borrow().get(&t).cloned());
                // A composition ends in the console it began in, though
                // another is shown by then.
                let over = pane.as_ref().map(Arc::downgrade).unwrap_or_default();
                let before = std::mem::replace(&mut composed_in, over);
                if let Some(before) = before.upgrade()
                    && !pane.as_ref().is_some_and(|p| Arc::ptr_eq(p, &before))
                {
                    before.compose(String::new());
                }
                if let Some(pane) = pane {
                    pane.compose(text);
                }
            }
            keys::Message::Caret { x, y, height } => {
                keys::trace(|| format!("caret at {x},{y}, {height} tall"));
                #[cfg(target_os = "linux")]
                tell_caret(
                    &desktop,
                    [x, y, height].map(|v| v * crate::scaling::current()),
                );
            }
            keys::Message::Dropped { answered } => match unanswered.dropped(answered) {
                keys::Lost::Nothing => {
                    keys::trace(|| format!("left to the input method, answered={answered}"))
                }
                keys::Lost::Ended(n) => lost(&format!(
                    "{n} keys left to the input method went unanswered by the input method"
                )),
                keys::Lost::Reset(n) => {
                    lost(&format!(
                        "{n} keys in a row left to the input method went unanswered by the input method: resetting it"
                    ));
                    composing.set(false);
                    reset_input_method(&desktop);
                }
            },
            keys::Message::Paste { text } => {
                keys::trace(|| format!("text {text:?} pasted=true"));
                app.dispatch(Msg::Text { text, pasted: true });
            }
            keys::Message::Image { mime, data } => {
                app.dispatch(Msg::ImagePasted { mime, data });
            }
            keys::Message::Text { text } if text.chars().count() == 1 => {
                ui.handle_key(Key::new(&text));
            }
            keys::Message::Text { text } => {
                keys::trace(|| format!("text {text:?} pasted=false"));
                app.dispatch(Msg::Text {
                    text,
                    pasted: false,
                });
            }
            keys::Message::Released => app.dispatch(Msg::SwitcherRelease),
            keys::Message::Edit { edit, field } => {
                keys::trace(|| format!("edit {edit:?} field={field}"));
                ui.edit(edit, field);
            }
            keys::Message::Copy { text } => copied(app, &text),
            keys::Message::Key { .. } | keys::Message::Lost | keys::Message::Seen => {}
        }
    }
}

impl Ui {
    /// Do what a key the window edits with itself does, where the keys are:
    /// in a text field when `field` has them.
    fn edit(&self, edit: Editing, field: bool) {
        let app = self.app;
        let cut = match edit {
            Editing::Paste => {
                spawn(paste(app, field));
                return;
            }
            // A text field selects and copies in the page itself.
            Editing::SelectAll => return,
            Editing::Copy => false,
            Editing::Cut => true,
        };
        if field {
            return;
        }
        // The prompt's or the reader's visual selection; the reader, being
        // only read, is copied from when cut.
        let nvim = match app.focus() {
            Area::Prompt => self.consoles.nvim.peek().clone().map(|n| (n, cut)),
            Area::Console => self.consoles.reader.peek().clone().map(|n| (n, false)),
            _ => None,
        };
        let Some((nvim, cut)) = nvim else {
            return;
        };
        spawn(async move {
            if let Ok(Some(text)) = nvim.selection(cut).await {
                copied(app, &text);
            }
        });
    }
}

/// Put `text` on the clipboard, telling how much was copied.
fn copied(app: AppCtx, text: &str) {
    if text.is_empty() {
        return;
    }
    let lines = text.trim_end_matches('\n').split('\n').count();
    match crate::clipboard::copy_to_clipboard(text) {
        Ok(()) if lines == 1 => app.notice("Copied a line".into()),
        Ok(()) => app.notice(format!("Copied {lines} lines")),
        Err(e) => app.notice(format!("cannot copy: {e}")),
    }
}

/// Paste what the clipboard holds where the keys are: text into the text
/// field that has them when `field`, else text or an image as a paste from
/// the hidden text area is.
async fn paste(app: AppCtx, field: bool) {
    let clip = match read_clipboard().await {
        Ok(Some(clip)) => clip,
        Ok(None) => return,
        Err(e) => {
            app.notice(format!("cannot paste: {e}"));
            return;
        }
    };
    match clip {
        Clip::Text(text) if field => {
            let text = serde_json::Value::from(text);
            document::eval(&format!("window.tsumugiInput?.insert?.({text});"));
        }
        Clip::Text(text) => app.dispatch(Msg::Text { text, pasted: true }),
        // A form's field takes an image as an attachment of the form.
        Clip::Image { .. } if field && !form_open(app) => {}
        Clip::Image { mime, bytes } => {
            use base64::Engine;
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            app.dispatch(Msg::ImagePasted { mime, data });
        }
    }
}

#[cfg(target_os = "linux")]
use tsumugi_sys::desktop::Clip;

/// Whether a form that takes attachments is open over the window.
fn form_open(app: AppCtx) -> bool {
    let overlays = app.overlays.peek();
    overlays.new_task.is_some()
        || overlays
            .local_issues
            .as_ref()
            .is_some_and(|l| l.selected.is_none() && !l.leader)
}

#[cfg(target_os = "linux")]
async fn read_clipboard() -> std::io::Result<Option<Clip>> {
    tokio::task::spawn_blocking(tsumugi_sys::desktop::read_clipboard)
        .await
        .map_err(std::io::Error::other)?
}

/// Only Linux sends the keys that paste to the window; elsewhere the menu
/// pastes.
#[cfg(not(target_os = "linux"))]
enum Clip {
    Text(String),
    Image { mime: String, bytes: Vec<u8> },
}

#[cfg(not(target_os = "linux"))]
async fn read_clipboard() -> std::io::Result<Option<Clip>> {
    Ok(None)
}

/// Tell the input method where its composition and candidates belong, in the
/// window's pixels. WebKitGTK tells it of a caret only as a selection or focus
/// changes, so a text area moved under its caret leaves it where it was.
#[cfg(target_os = "linux")]
fn tell_caret(desktop: &dioxus::desktop::DesktopContext, [x, y, height]: [f64; 3]) {
    use dioxus::desktop::wry::WebViewExtUnix;
    use gtk::glib::{gobject_ffi::GObject, object::ObjectType};
    use gtk::prelude::WidgetExt;
    // WebKit's binding is Wry's own, as where media is turned off.
    unsafe extern "C" {
        fn webkit_web_view_get_input_method_context(view: *mut GObject) -> *mut GObject;
        fn webkit_input_method_context_notify_cursor_area(
            context: *mut GObject,
            x: std::ffi::c_int,
            y: std::ffi::c_int,
            width: std::ffi::c_int,
            height: std::ffi::c_int,
        );
    }
    let webview = desktop.webview.webview();
    let place = webview.allocation();
    // SAFETY: the view is alive on this, its own thread, and the context it
    // returns is borrowed from it only for these calls.
    unsafe {
        let context = webkit_web_view_get_input_method_context(webview.as_ptr().cast());
        if !context.is_null() {
            webkit_input_method_context_notify_cursor_area(
                context,
                place.x() + x.round() as i32,
                place.y() + y.round() as i32,
                1,
                (height.round() as i32).max(1),
            );
        }
    }
}

/// Tell of keys the input method lost, on the standard error and in the
/// lost keys' log, whether keys are traced or not.
fn lost(what: &str) {
    tracing::warn!(lost = %what, "the input method lost keys");
    let _ = keys::record(&keys::lost_log(), what, keys::LOST_LOG_LIMIT);
}

/// Reset the input method, which stopped answering the keys: the page empties
/// its text area and gives it focus again, the composition's marked text is
/// discarded, and the page loses first responder and takes it back.
fn reset_input_method(desktop: &dioxus::desktop::DesktopContext) {
    document::eval("window.tsumugiInput?.reset?.();");
    #[cfg(target_os = "macos")]
    resign_first_responder(desktop);
    let _ = desktop.webview.focus();
}

#[cfg(target_os = "macos")]
fn resign_first_responder(desktop: &dioxus::desktop::DesktopContext) {
    use dioxus::desktop::tao::platform::macos::WindowExtMacOS;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSTextInputContext, NSWindow};
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // Deactivated and activated again, as choosing an input source in the
    // menu bar does, the input method answers the keys it left waiting.
    if let Some(context) = NSTextInputContext::currentInputContext(mtm) {
        context.discardMarkedText();
        context.deactivate();
        context.activate();
    }
    // SAFETY: tao hands out the window's NSWindow, alive as long as
    // `desktop`.
    let window = unsafe { &*(desktop.window.ns_window() as *const NSWindow) };
    window.makeFirstResponder(None);
}

/// Counts each key macOS gives the window, so keys that never reach its page
/// are found, for as long as it is kept. A Command key is left out, as the
/// menu bar may take it before the page does.
#[cfg(target_os = "macos")]
struct KeyMonitor(objc2::rc::Retained<objc2::runtime::AnyObject>);

#[cfg(target_os = "macos")]
impl KeyMonitor {
    fn watch(
        desktop: &dioxus::desktop::DesktopContext,
        unreached: Rc<RefCell<keys::Unreached>>,
    ) -> Option<Self> {
        use dioxus::desktop::tao::platform::macos::WindowExtMacOS;
        use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSWindow};
        // SAFETY: tao hands out the window's NSWindow, alive as long as
        // `desktop`.
        let window = unsafe { &*(desktop.window.ns_window() as *const NSWindow) };
        let number = window.windowNumber();
        let block = block2::RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| {
            // SAFETY: AppKit hands the monitor an event alive while it runs.
            let e = unsafe { event.as_ref() };
            if e.windowNumber() == number
                && !e.modifierFlags().contains(NSEventModifierFlags::Command)
                && let Ok(mut u) = unreached.try_borrow_mut()
            {
                u.pressed(std::time::Instant::now());
            }
            event.as_ptr()
        });
        // SAFETY: the block returns the event it is given, so the event goes
        // on as it would without the monitor.
        unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
        }
        .map(Self)
    }
}

#[cfg(target_os = "macos")]
impl Drop for KeyMonitor {
    fn drop(&mut self) {
        // SAFETY: the monitor is the one AppKit returned for it.
        unsafe { objc2_app_kit::NSEvent::removeMonitor(&self.0) };
    }
}

/// The menu bar shows the Command keys in force, and runs what an entry
/// names where the keys are now.
fn use_menu_bar(ui: &Ui) {
    let app = ui.app;
    let keymap = use_memo(move || app.chrome.read().keymap.clone());
    // The page leaves the menu bar's keys to it, so a key runs once, from
    // the menu.
    use_effect(move || {
        let map = keymap();
        menu_bar::show_shortcuts(&map);
        let held = serde_json::to_string(&menu_bar::left_to_menu(&map)).unwrap_or_default();
        document::eval(&format!("window.tsumugiHeld = {held};"));
    });
    // The page learns which Option keys count as Alt, now and as the settings
    // change.
    let as_alt = use_memo(move || app.config.read().settings.console.option_as_alt.name());
    use_effect(move || {
        let as_alt = as_alt();
        document::eval(&format!("window.tsumugiOptionAsAlt = '{as_alt}';"));
    });
    // Run what a menu bar entry names where the keys are now, as its key
    // would: not behind the picker, a dialog or a name being typed, which
    // hold the keys. The entries act on this window whichever of tsumugi's is
    // in front, and bring it forward to show what they did.
    dioxus::desktop::use_muda_event_handler({
        let ui = ui.clone();
        let desktop = dioxus::desktop::window();
        move |event| {
            let Some(action) = menu_bar::action_of(&event.id().0) else {
                return;
            };
            // Closing acts on the window in front, as macOS's own Close does,
            // so it does not reach behind Settings to a tab.
            if matches!(action, Action::TabClose | Action::WindowClose)
                && settings_window::close_in_front()
            {
                return;
            }
            if overlay::holds_menu_bar(&app.held()) {
                return;
            }
            // Settings opens a window of its own, which takes the focus.
            if action != Action::SettingsOpen {
                desktop.window.set_focus();
            }
            app.dispatch(Msg::KeysHelpClose);
            app.dispatch(Msg::MenuClose);
            app.dispatch(Msg::SequenceDropped);
            ui.perform(action, None);
        }
    });
}

/// How the session the focused window shows stands to the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Answering {
    /// The focused window shows a session.
    pub session_shown: bool,
    /// That session shows a dialog of its agent's own.
    pub in_dialog: bool,
    /// Every key answers it: a dialog, or the choice it waits on.
    pub answering: bool,
}

/// How the session the focused window shows stands to the keys, read so a
/// component follows it.
pub(crate) fn answering(app: AppCtx) -> Answering {
    let active = app.content.read().active().cloned();
    let session_shown = matches!(active, Some(Tab::Session(_, _)));
    let in_dialog = session_shown && app.console.read().dialog;
    let answering = match &active {
        Some(Tab::Session(environment, id)) => {
            let hosts = app.hosts.read();
            let tree = tsumugi_core::tree::listed(hosts.work(environment));
            in_dialog || nav::find(tree, id).is_some_and(|(_, s)| s.state.takes_every_key())
        }
        _ => false,
    };
    Answering {
        session_shown,
        in_dialog,
        answering,
    }
}

fn takes_text(
    area: Area,
    prompt: &tsumugi_core::prompt::PromptView,
    passing: bool,
    answer: Answering,
    held: &[overlay::Holder],
) -> bool {
    match area {
        _ if overlay::takes_text_away(held) => false,
        Area::Console => passing || answer.answering || !answer.session_shown,
        Area::Prompt => {
            answer.answering
                || (prompt.selected.is_none() && matches!(prompt.mode.0, "insert" | "cmd"))
        }
        Area::Sidebar | Area::Details => false,
    }
}

/// The hidden text area that has the keys, which takes text, as an input
/// method composes it, only while what has the keys takes text.
#[component]
pub(crate) fn KeysField() -> Element {
    let app = use_context::<AppCtx>();
    let takes_text = use_memo(move || {
        takes_text(
            app.content.read().focus,
            &app.prompt.read(),
            app.console.read().direct,
            answering(app),
            &overlay::holding(&app.overlays.read(), &app.picker.read(), &app.chrome.read()),
        )
    });
    let takes_text = takes_text();
    rsx! {
        // The script makes it read-only, once no composition is open.
        textarea {
            id: "tsumugi-keys",
            autofocus: true,
            "data-takes-text": if takes_text { "yes" } else { "no" },
        }
    }
}

#[cfg(test)]
pub(crate) mod redraw {
    use super::*;
    use tsumugi_core::state::ViewState;

    type Change = fn(&mut ViewState);
    struct Probe<T> {
        state: Cell<Option<Signal<ViewState>>>,
        draws: Cell<usize>,
        project: fn(&ViewState) -> T,
    }

    fn frame<T: PartialEq + 'static>() -> Element {
        let probe = use_context::<Rc<Probe<T>>>();
        let state = use_signal(ViewState::default);
        probe.state.set(Some(state));
        let project = probe.project;
        let view = use_memo(move || project(&state.read()));
        let _ = view.read();
        probe.draws.set(probe.draws.get() + 1);
        rsx! { div {} }
    }

    pub(crate) fn check<T: PartialEq + 'static>(
        project: fn(&ViewState) -> T,
        changes: &[(Change, usize)],
    ) {
        let probe = Rc::new(Probe {
            state: Cell::new(None),
            draws: Cell::new(0),
            project,
        });
        let mut dom = VirtualDom::new(frame::<T>).with_root_context(probe.clone());
        dom.rebuild_in_place();
        let mut state = probe.state.get().unwrap();
        for (index, (change, expected)) in changes.iter().enumerate() {
            probe.draws.set(0);
            dom.in_runtime(|| change(&mut state.write()));
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(probe.draws.get(), *expected, "change {index}");
        }
    }

    pub(crate) fn select(state: &mut ViewState) {
        state.tree.selected = Some(nav::Item::Session(
            state.hosts.environment.clone(),
            "other".into(),
        ));
    }

    pub(crate) fn toast(state: &mut ViewState) {
        state.chrome.status.line = Some("Saved".into());
    }

    #[tokio::test]
    async fn keys_field_redraws_only_when_text_input_changes() {
        check(
            |s| {
                takes_text(
                    s.content.focus,
                    &s.prompt,
                    s.console.direct,
                    Answering {
                        session_shown: false,
                        in_dialog: false,
                        answering: false,
                    },
                    &overlay::holding(&s.overlays, &s.picker, &s.chrome),
                )
            },
            &[(toast, 0), (|s| s.content.focus = Area::Console, 1)],
        );
    }
}
