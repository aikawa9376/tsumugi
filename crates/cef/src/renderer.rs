//! The part that runs in the process of a page: the window's scripts, the
//! `window.ipc` they speak through, and the scripts whose result is wanted.

use std::cell::RefCell;
use std::collections::HashMap;

use cef::*;

/// The scripts of a page, given to the process with the page.
pub const SCRIPTS: &str = "scripts";
pub const WINDOWLESS: &str = "windowless";
/// To the window: what a script posted.
pub const MESSAGE: &str = "message";
pub const PASTE: &str = "paste";
pub const COPY: &str = "copy";
/// To the page: a call's number and the script to run for it. Back: the
/// number and the JSON.
pub const EVALUATE: &str = "evaluate";

/// Defines `window.ipc` through the function it is given, and gives back the
/// page's `JSON.stringify` as it was before any script of the page ran.
const PREPARE: &str = "(post => {
  Object.defineProperty(window, 'ipc', {
    value: Object.freeze({ postMessage: message => post(String(message)) }),
  });
  const { stringify } = JSON;
  return value => stringify(value);
})";

thread_local! {
    static PASTES: RefCell<HashMap<String,V8Value>> = RefCell::default();
    static OFFSCREEN: RefCell<std::collections::HashSet<i32>> = RefCell::default();
    /// The scripts of each page of this process that has some.
    static PAGES: RefCell<HashMap<i32, Vec<String>>> = RefCell::default();
    /// The `JSON.stringify` of the document in each main frame, by the frame:
    /// a page can have a new frame before the last one has gone.
    static STRINGIFY: RefCell<HashMap<String, V8Value>> = RefCell::default();
}

pub fn handler() -> RenderProcessHandler {
    Renderer::new()
}

fn send(frame: &Frame, name: &str, fill: impl FnOnce(&ListValue)) {
    let Some(mut message) = process_message_create(Some(&CefString::from(name))) else {
        return;
    };
    if let Some(arguments) = message.argument_list() {
        fill(&arguments);
    }
    frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
}

fn eval(context: &V8Context, script: &str) -> Option<V8Value> {
    let mut value = None;
    let ran = context.eval(
        Some(&CefString::from(script)),
        None,
        0,
        Some(&mut value),
        Some(&mut None),
    );
    value.filter(|_| ran == 1)
}

/// Prepare the document of `context` for the window's scripts and run them.
fn prepare(frame: &Frame, context: &V8Context, scripts: &[String]) -> Option<V8Value> {
    let mut post = v8_value_create_function(
        Some(&CefString::from("postMessage")),
        Some(&mut Post::new(frame.clone(), MESSAGE)),
    );
    let stringify = eval(context, PREPARE)?.execute_function(None, Some(&[post.take()]))?;
    for script in scripts {
        // One that fails does not keep the others from running.
        eval(context, script);
    }
    Some(stringify)
}

fn name(frame: &Frame) -> String {
    CefString::from(&frame.identifier()).to_string()
}

/// The JSON of what `script` gives, empty for nothing or an error.
fn evaluate(frame: &Frame, script: &str) -> String {
    let stringify = STRINGIFY.with_borrow(|kept| kept.get(&name(frame)).cloned());
    let (Some(context), Some(stringify)) = (frame.v8_context(), stringify) else {
        return String::new();
    };
    if context.enter() != 1 {
        return String::new();
    }
    let json = eval(&context, script)
        .filter(|value| value.is_undefined() == 0)
        .and_then(|value| stringify.execute_function(None, Some(&[Some(value)])))
        .filter(|json| json.is_string() == 1)
        .map(|json| CefString::from(&json.string_value()).to_string());
    context.exit();
    json.unwrap_or_default()
}

fn paste(frame: &Frame, args: &ListValue) {
    let handler = PASTES.with_borrow(|kept| kept.get(&name(frame)).cloned());
    let (Some(context), Some(handler)) = (frame.v8_context(), handler) else {
        return;
    };
    if frame.is_focused() != 1 || context.enter() != 1 {
        return;
    }
    let string = |i| v8_value_create_string(Some(&CefString::from(&args.string(i))));
    let png = if args.size() > 4 {
        args.binary(4).and_then(|binary| {
            let mut bytes = vec![0; binary.size()];
            if binary.data(Some(&mut bytes), 0) != bytes.len() {
                return None;
            }
            v8_value_create_array_buffer_with_copy(bytes.as_mut_ptr(), bytes.len())
        })
    } else {
        v8_value_create_null()
    };
    if let Some(png) = png {
        handler.execute_function(
            None,
            Some(&[
                string(0),
                string(1),
                string(2),
                Some(png),
                v8_value_create_bool(args.bool(3)),
            ]),
        );
    }
    context.exit();
}

wrap_render_process_handler! {
    struct Renderer;

    impl RenderProcessHandler {
        fn on_browser_created(
            &self,
            browser: Option<&mut Browser>,
            extra_info: Option<&mut DictionaryValue>,
        ) {
            if let (Some(browser), Some(info)) = (browser.as_ref(), extra_info.as_ref())
                && info.bool(Some(&CefString::from(WINDOWLESS))) != 0
            {
                OFFSCREEN.with_borrow_mut(|ids| ids.insert(browser.identifier()));
            }
            let scripts = extra_info.and_then(|info| info.list(Some(&CefString::from(SCRIPTS))));
            if let (Some(browser), Some(scripts)) = (browser, scripts) {
                let scripts = (0..scripts.size())
                    .map(|n| CefString::from(&scripts.string(n)).to_string())
                    .collect();
                PAGES.with_borrow_mut(|pages| pages.insert(browser.identifier(), scripts));
            }
        }

        fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                OFFSCREEN.with_borrow_mut(|ids| ids.remove(&browser.identifier()));
                PAGES.with_borrow_mut(|pages| pages.remove(&browser.identifier()));
            }
        }

        fn on_context_created(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let (Some(browser), Some(frame), Some(context)) = (browser, frame, context) else {
                return;
            };
            let windowless = OFFSCREEN.with_borrow(|ids| ids.contains(&browser.identifier()));
            if windowless
                && let Some(install) = eval(context, include_str!("paste.js"))
                && let Some(reply) = v8_value_create_function(
                    Some(&CefString::from(PASTE)),
                    Some(&mut Post::new(frame.clone(), PASTE)),
                )
                && let Some(paste) = install.execute_function(None, Some(&[Some(reply)]))
            {
                PASTES.with_borrow_mut(|kept| kept.insert(name(frame), paste));
            }
            // Subframes and OAuth popups can copy, but they must not gain
            // the main document's IPC or the window's other scripts.
            if windowless
                && let Some(install) = eval(context, include_str!("clipboard.js"))
                && let Some(copy) = v8_value_create_function(
                    Some(&CefString::from(COPY)),
                    Some(&mut Post::new(frame.clone(), COPY)),
                )
            {
                install.execute_function(None, Some(&[Some(copy)]));
            }
            if frame.is_main() != 1 {
                return;
            }
            let id = browser.identifier();
            let Some(scripts) = PAGES.with_borrow(|pages| pages.get(&id).cloned()) else {
                return;
            };
            if let Some(stringify) = prepare(frame, context, &scripts) {
                STRINGIFY.with_borrow_mut(|kept| kept.insert(name(frame), stringify));
            }
        }

        fn on_context_released(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _context: Option<&mut V8Context>,
        ) {
            if let Some(frame) = frame {
                PASTES.with_borrow_mut(|kept| kept.remove(&name(frame)));
                STRINGIFY.with_borrow_mut(|kept| kept.remove(&name(frame)));
            }
        }

        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let (Some(frame), Some(message)) = (frame, message) else {
                return 0;
            };
            let arguments = message.argument_list();
            if CefString::from(&message.name()).to_string() == PASTE {
                if let Some(args) = arguments {
                    paste(frame, &args);
                }
                return 1;
            }
            let Some(arguments) = arguments
                .filter(|_| CefString::from(&message.name()).to_string() == EVALUATE)
            else {
                return 0;
            };
            let call = arguments.string(0);
            let script = CefString::from(&arguments.string(1)).to_string();
            let json = evaluate(frame, &script);
            send(frame, EVALUATE, |reply| {
                reply.set_string(0, Some(&CefString::from(&call)));
                reply.set_string(1, Some(&CefString::from(json.as_str())));
            });
            1
        }
    }
}

wrap_v8_handler! {
    struct Post {
        frame: Frame,
        channel: &'static str,
    }

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> i32 {
            if let Some([Some(text), ..]) = arguments {
                send(&self.frame, self.channel, |message| {
                    message.set_string(0, Some(&CefString::from(&text.string_value())));
                });
            }
            1
        }
    }
}
