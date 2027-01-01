//! How this computer's window looks and behaves.
use super::widgets::Cx;
use eframe::egui::Ui;
#[cfg(any(target_os = "linux", test))]
use tsumugi_core::settings::BrowserEngine;
use tsumugi_core::{
    settings::{Settings, TabSwitchOrder},
    zoom::LEVELS,
};

#[cfg(any(target_os = "linux", test))]
fn failure(engine: BrowserEngine, reason: Option<&str>) -> String {
    match (engine, reason) {
        (BrowserEngine::Webkit, _) | (_, None) => String::new(),
        (_, Some(reason)) => format!(" Now Chromium cannot draw them: {reason}."),
    }
}

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    cx.toggle(
        ui,
        "Automatic scaling",
        "Enlarge the interface on high-resolution screens and adapt when moving between displays.",
        now.auto_scale,
        |s, on| s.auto_scale = on,
    );
    let says = if now.auto_scale {
        "Fine-tune the automatic size; 100% uses it as-is."
    } else {
        "Set the size of text and controls."
    };
    // The level the zoom is at, whose digits may differ from the zoom's own
    // in their last place.
    let at = LEVELS.iter().find(|l| (*l - now.zoom).abs() < 1e-9);
    let percent = |l: f64| format!("{}%", (l * 100.).round());
    cx.choice(
        ui,
        "Zoom adjustment",
        says,
        *at.unwrap_or(&now.zoom),
        LEVELS.map(|l| (l, percent(l))),
        |s, zoom| s.zoom = zoom,
    );
    cx.toggle(
        ui,
        "Notify when a session waits",
        "A notification when a session starts waiting on you while the window is not in front.",
        now.notify_waiting,
        |s, on| s.notify_waiting = on,
    );
    cx.toggle(
        ui,
        "Notify when a session fails",
        "A notification when a session fails while the window is not in front.",
        now.notify_failed,
        |s, on| s.notify_failed = on,
    );
    cx.toggle(
        ui,
        "Notify when a session finishes",
        "A notification when a session finishes its turn while the window is not in front.",
        now.notify_done,
        |s, on| s.notify_done = on,
    );
    cx.toggle(
        ui,
        "Notify when a usage limit runs low",
        "A notification when a limit of an agent account passes 80% used while the window is not in front.",
        now.notify_usage,
        |s, on| s.notify_usage = on,
    );
    cx.toggle(
        ui,
        "Show usage left",
        "Usage limits show what is left; off, what is used.",
        now.usage_left,
        |s, on| s.usage_left = on,
    );
    cx.toggle(
        ui,
        "Show the agent in the tree",
        "Each session in the tree shows its agent's icon beside its name; off, the details panel tells it.",
        now.agent_in_tree,
        |s, on| s.agent_in_tree = on,
    );
    let orders = [
        (TabSwitchOrder::Mru, "Recently used"),
        (TabSwitchOrder::Sequential, "As in the tab bar"),
    ];
    cx.choice(
        ui,
        "Tab switcher order",
        "How the switcher Ctrl+Tab opens lists the tabs.",
        now.tab_switch_order,
        orders.map(|(order, name)| (order, name.to_string())),
        |s, order| s.tab_switch_order = order,
    );
    #[cfg(target_os = "linux")]
    {
        let why = failure(now.browser.engine, crate::browser::failure().as_deref());
        cx.choice(
            ui,
            "Browser engine",
            &format!("What draws the pages of Tsumugi's browser. Automatic takes Chromium where it is installed for Tsumugi. Pages opened from now on use it; close and reopen one to change it. Each engine has its own cookies and website data.{why}"),
            now.browser.engine,
            BrowserEngine::ALL.map(|engine| {
                let name = match engine {
                    BrowserEngine::Auto => "Automatic",
                    BrowserEngine::Cef => "Chromium (CEF)",
                    BrowserEngine::Webkit => "WebKitGTK",
                };
                (engine, name.to_string())
            }),
            |s, engine| s.browser.engine = engine,
        );
    }
    cx.toggle(
        ui,
        "Open links in Tsumugi's browser",
        "Web links of conversations, pull requests, issues and documents open in a page of the browser; off, in the system's browser. Pressing a link with Shift and Ctrl (Shift and Cmd on macOS) sends that one link to the system's browser.",
        now.browser.open_links_in_app,
        |s, on| s.browser.open_links_in_app = on,
    );
    let (label, says) = if now.browser.open_links_in_app {
        (
            "Let the modifier choose the system's browser",
            "Shift and Ctrl (Shift and Cmd on macOS) pressed with a link opens that one link in the system's browser.",
        )
    } else {
        (
            "Let the modifier choose Tsumugi's browser",
            "Shift and Ctrl (Shift and Cmd on macOS) pressed with a link opens that one link in a page of Tsumugi's browser.",
        )
    };
    cx.toggle(ui, label, says, now.browser.modifier_inverts, |s, on| {
        s.browser.modifier_inverts = on
    });
    cx.toggle(
        ui,
        "Free pages not viewed for a while",
        "A page of the browser that is not shown frees its memory after it goes unviewed, and loads again at its address and scroll position when shown. Pages an agent is using, or that have unsent input, stay.",
        now.browser.memory_saver,
        |s, on| s.browser.memory_saver = on,
    );
    cx.number(
        ui,
        "Hours before a page is freed",
        "How long a page that is not shown goes unviewed before it is freed, from 1 to 168.",
        now.browser.memory_saver_hours,
        |s, n| s.browser.memory_saver_hours = n,
    );
}

#[test]
fn chromium_failure_explains_the_selected_engine_only() {
    assert_eq!(
        failure(BrowserEngine::Auto, Some("missing")),
        " Now Chromium cannot draw them: missing."
    );
    assert_eq!(
        failure(BrowserEngine::Cef, Some("missing")),
        " Now Chromium cannot draw them: missing."
    );
    assert_eq!(failure(BrowserEngine::Webkit, Some("missing")), "");
    assert_eq!(failure(BrowserEngine::Auto, None), "");
}
