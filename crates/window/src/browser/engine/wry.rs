//! The platform's own web view, through Wry: WKWebView on macOS, WebView2 on
//! Windows and WebKitGTK on Linux.

mod capture;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;

use dioxus::desktop::DesktopContext;
use dioxus::desktop::wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};

use super::{BrowserContext, Later, Load, Log, PageEvents, PageStart, PageView, Profile, Region};
#[cfg(target_os = "linux")]
use super::{Stage, Termination};

// WebKitGTK can abort in the compositor during a CSS view transition
// when the DMA-BUF renderer is disabled.
#[cfg(target_os = "linux")]
const WITHOUT_VIEW_TRANSITIONS_JS: &str = r#"(() => {
  try {
    if (typeof Document !== 'undefined' && 'startViewTransition' in Document.prototype) {
      delete Document.prototype.startViewTransition;
    }
    if (typeof Document !== 'undefined' && 'startViewTransition' in Document.prototype) {
      Object.defineProperty(Document.prototype, 'startViewTransition', {
        value: undefined,
        configurable: true,
        writable: true,
      });
    }
  } catch {}
})();"#;

pub(super) struct Context {
    web: Rc<RefCell<WebContext>>,
    #[cfg(target_os = "macos")]
    id: [u8; 32],
    #[cfg(target_os = "linux")]
    stage: Rc<Stage>,
    /// Whether a page of the context records its downloads already.
    #[cfg(target_os = "linux")]
    recording: std::cell::Cell<bool>,
}

impl Context {
    pub fn new(profile: Profile, #[cfg(target_os = "linux")] stage: Rc<Stage>) -> Self {
        Self {
            web: Rc::new(RefCell::new(WebContext::new(Some(profile.directory)))),
            #[cfg(target_os = "macos")]
            id: profile.id,
            #[cfg(target_os = "linux")]
            stage,
            #[cfg(target_os = "linux")]
            recording: std::cell::Cell::new(false),
        }
    }

    /// Whether the page made next takes the download handlers. WebKitGTK
    /// takes them on the context the pages share, so one page of a context
    /// records for all of them; the other engines take them on the page.
    fn records(&self) -> bool {
        #[cfg(target_os = "linux")]
        return !self.recording.replace(true);
        #[cfg(not(target_os = "linux"))]
        true
    }

    /// A page made with `start` that tells `events`, wherever `build` puts it.
    fn build(
        &self,
        start: PageStart,
        events: PageEvents,
        build: impl FnOnce(WebViewBuilder) -> dioxus::desktop::wry::Result<WebView>,
    ) -> Result<WebView, String> {
        let PageEvents {
            navigation,
            new_window,
            load,
            message,
            terminated,
            download_started,
            download_finished,
        } = events;
        let mut web = self.web.borrow_mut();
        let builder = WebViewBuilder::new_with_web_context(&mut web);
        #[cfg(target_os = "linux")]
        let builder = builder.with_initialization_script(WITHOUT_VIEW_TRANSITIONS_JS);
        let mut builder = builder
            .with_url(start.url)
            .with_visible(false)
            .with_navigation_handler(navigation)
            .with_new_window_req_handler(move |url, _| {
                new_window(url);
                NewWindowResponse::Deny
            })
            .with_on_page_load_handler(move |event, _| {
                load(match event {
                    PageLoadEvent::Started => Load::Started,
                    PageLoadEvent::Finished => Load::Finished,
                });
            })
            .with_ipc_handler(move |request| message(request.into_body()));
        for script in start.scripts {
            builder = builder.with_initialization_script(script);
        }
        if self.records() {
            builder = builder
                .with_download_started_handler(download_started)
                .with_download_completed_handler(download_finished);
        }
        #[cfg(target_os = "macos")]
        let builder = {
            use dioxus::desktop::wry::WebViewBuilderExtDarwin;
            use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};
            let persistent = NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(
                NSOperatingSystemVersion {
                    majorVersion: 14,
                    minorVersion: 0,
                    patchVersion: 0,
                },
            );
            builder
                .with_incognito(!persistent)
                .with_data_store_identifier(self.id[..16].try_into().expect("an id has 32 bytes"))
        };
        let view = build(builder).map_err(|e| e.to_string())?;
        #[cfg(target_os = "linux")]
        {
            watch_termination(&view, terminated);
            if media_would_abort() {
                without_media(&view);
            }
        }
        #[cfg(not(target_os = "linux"))]
        drop(terminated);
        Ok(view)
    }

    #[cfg(target_os = "linux")]
    pub fn page_on(
        &self,
        layer: &crate::native_layer::Layer,
        start: PageStart,
        events: PageEvents,
    ) -> Result<View, String> {
        use dioxus::desktop::wry::WebViewBuilderExtUnix;
        let child = layer.interactive_child();
        let view = self.build(start, events, |builder| builder.build_gtk(&child.widget))?;
        Ok(View {
            view,
            _context: self.web.clone(),
            child,
        })
    }
}

impl BrowserContext for Context {
    fn page(
        &self,
        desktop: &DesktopContext,
        start: PageStart,
        events: PageEvents,
    ) -> Result<Box<dyn PageView>, String> {
        #[cfg(target_os = "linux")]
        let view = self.page_on(&*self.stage.layer(desktop)?, start, events)?;
        #[cfg(not(target_os = "linux"))]
        let view = View {
            view: self.build(start, events, |builder| {
                builder.build_as_child(desktop.window.as_ref())
            })?,
            _context: self.web.clone(),
        };
        Ok(Box::new(view))
    }
}

pub(super) struct View {
    view: WebView,
    // WebKit's context must outlive every view built with it.
    _context: Rc<RefCell<WebContext>>,
    #[cfg(target_os = "linux")]
    child: crate::native_layer::Child,
}

impl PageView for View {
    fn url(&self) -> Result<String, String> {
        self.view.url().map_err(|e| e.to_string())
    }

    fn load_url(&self, url: &str) -> Result<(), String> {
        self.view.load_url(url).map_err(|e| e.to_string())
    }

    fn reload(&self) -> Result<(), String> {
        self.view.reload().map_err(|e| e.to_string())
    }

    // Wry has no call for it, so each engine is asked its own way.
    fn reload_bypass_cache(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            use dioxus::desktop::wry::WebViewExtUnix;
            use gtk::glib::object::ObjectType;
            unsafe extern "C" {
                fn webkit_web_view_reload_bypass_cache(view: *mut gtk::glib::gobject_ffi::GObject);
            }
            let webview = self.view.webview();
            // SAFETY: the view is alive, and the call only asks it to load again.
            unsafe { webkit_web_view_reload_bypass_cache(webview.as_ptr().cast()) };
            Ok(())
        }
        #[cfg(target_os = "macos")]
        {
            use dioxus::desktop::wry::WebViewExtMacOS;
            // SAFETY: `reloadFromOrigin` takes no argument and returns the
            // navigation it starts, which is let go.
            let _: Option<objc2::rc::Retained<objc2::runtime::AnyObject>> =
                unsafe { objc2::msg_send![&*self.view.webview(), reloadFromOrigin] };
            Ok(())
        }
        // The page itself is fetched again past the cache before it is
        // loaded; what it draws on is not, as the engine offers no way here.
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        self.evaluate_script(
            "fetch(location.href,{cache:'reload'}).catch(()=>{}).finally(()=>location.reload())",
        )
    }

    fn go_back(&self) -> Result<(), String> {
        self.evaluate_script("history.back()")
    }

    fn go_forward(&self) -> Result<(), String> {
        self.evaluate_script("history.forward()")
    }

    fn set_bounds(&self, rect: [f64; 4]) {
        #[cfg(target_os = "linux")]
        self.child.set_bounds(rect);
        #[cfg(not(target_os = "linux"))]
        {
            let [x, y, w, h] = rect;
            let _ = self.view.set_bounds(dioxus::desktop::wry::Rect {
                position: dioxus::desktop::LogicalPosition::new(x, y).into(),
                size: dioxus::desktop::LogicalSize::new(w, h).into(),
            });
        }
    }

    fn set_visible(&self, on: bool) {
        #[cfg(target_os = "linux")]
        {
            use dioxus::desktop::wry::WebViewExtUnix;
            use gtk::prelude::*;
            if let Some(parent) = self.view.webview().parent() {
                parent.set_visible(on);
            }
        }
        let _ = self.view.set_visible(on);
    }

    fn evaluate_script(&self, script: &str) -> Result<(), String> {
        self.view.evaluate_script(script).map_err(|e| e.to_string())
    }

    fn evaluate_script_with_callback(
        &self,
        script: &str,
        done: Box<dyn FnOnce(String) + Send>,
    ) -> Result<(), String> {
        let done = Mutex::new(Some(done));
        self.view
            .evaluate_script_with_callback(script, move |answer| {
                let done = done.lock().expect("script result lock").take();
                if let Some(done) = done {
                    done(answer);
                }
            })
            .map_err(|e| e.to_string())
    }

    fn log(&self, _log: Log, _done: Box<dyn FnOnce(String) + Send>) -> bool {
        false
    }

    fn capture_snapshot(&self, region: Region) -> Later<'_, image::DynamicImage> {
        Box::pin(capture::snapshot(&self.view, region))
    }

    fn print_to_pdf(&self) -> Later<'_, Vec<u8>> {
        Box::pin(capture::export(&self.view))
    }
}

/// Whether this computer's GStreamer can play sound. WebKitGTK aborts its
/// whole page process when a page starts media and no audio sink exists,
/// which Google's search results do, so such a computer browses without
/// media.
#[cfg(target_os = "linux")]
fn media_would_abort() -> bool {
    let dirs = std::env::var("GST_PLUGIN_SYSTEM_PATH_1_0")
        .or_else(|_| std::env::var("GST_PLUGIN_SYSTEM_PATH"))
        .map(|paths| {
            paths
                .split(':')
                .map(std::path::PathBuf::from)
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|_| {
            [
                "/usr/lib/gstreamer-1.0",
                "/usr/lib64/gstreamer-1.0",
                "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
                "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
                "/usr/local/lib/gstreamer-1.0",
            ]
            .map(std::path::PathBuf::from)
            .to_vec()
        });
    !dirs
        .iter()
        .any(|dir| dir.join("libgstautodetect.so").exists())
}

/// Why the page's process ended, for the reason WebKit gives; none when it was
/// ended through the API.
#[cfg(target_os = "linux")]
fn termination(reason: i32) -> Option<Termination> {
    match reason {
        0 => Some(Termination::Crashed),
        1 => Some(Termination::OutOfMemory),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn watch_termination(view: &WebView, terminated: Box<dyn Fn(Termination)>) {
    use dioxus::desktop::wry::WebViewExtUnix;
    use gtk::glib::{EnumValue, object::ObjectExt};

    view.webview()
        .connect_local("web-process-terminated", false, move |args| {
            if let Some((_, reason)) = EnumValue::from_value(&args[1])
                && let Some(reason) = termination(reason.value())
            {
                terminated(reason);
            }
            None
        });
}

/// Turn off media in `view`.
#[cfg(target_os = "linux")]
fn without_media(view: &WebView) {
    use dioxus::desktop::wry::WebViewExtUnix;
    use gtk::glib::object::ObjectType;
    // The WebKit dependency is owned by Wry; these stable C entry points
    // avoid a second binding just for two settings.
    unsafe extern "C" {
        fn webkit_web_view_get_settings(
            view: *mut gtk::glib::gobject_ffi::GObject,
        ) -> *mut std::ffi::c_void;
        fn webkit_settings_set_enable_media(settings: *mut std::ffi::c_void, on: i32);
        fn webkit_settings_set_enable_webaudio(settings: *mut std::ffi::c_void, on: i32);
    }
    let webview = view.webview();
    // SAFETY: the view is alive, and the settings it returns are borrowed
    // from it only for these calls.
    unsafe {
        let settings = webkit_web_view_get_settings(webview.as_ptr().cast());
        if !settings.is_null() {
            webkit_settings_set_enable_media(settings, 0);
            webkit_settings_set_enable_webaudio(settings, 0);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_process_ended_through_the_api_is_not_reported() {
        assert_eq!(termination(0), Some(Termination::Crashed));
        assert_eq!(termination(1), Some(Termination::OutOfMemory));
        assert_eq!(termination(2), None);
    }
}
