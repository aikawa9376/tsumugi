//! The pages Chromium draws, against the real program. `cargo xtask cef`
//! builds it, `CEF_PATH` names it and the display is an X11 one.

use super::engine::testing::TestContext;
use super::native_tests::pump;
use super::*;
use gtk::prelude::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Instant;

/// An address of Chromium's own, whose page ends its process.
const CRASH: &str = "chrome://crash";

/// A site of a few pages, served until the test ends.
fn site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut line = String::new();
                let mut from = BufReader::new(&stream);
                let _ = from.read_line(&mut line);
                let mut rest = String::new();
                while from.read_line(&mut rest).is_ok_and(|n| n > 2) {
                    rest.clear();
                }
                let path = line.split(' ').nth(1).unwrap_or("/");
                let body = match path {
                    "/early" => {
                        "<script>document.title = typeof window.ipc + window.first</script>early"
                    }
                    "/signin" => {
                        "<script>opener.postMessage('token', '*'); window.close()</script>"
                    }
                    _ => "<!doctype html><title>Fixture</title><p>FIXTURE<input id=field>",
                };
                let _ = (&stream).write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    url
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        pump();
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
    }
}

/// What `js` gives; none when the page could not say.
fn value(view: &dyn PageView, js: &str) -> Option<serde_json::Value> {
    let (tx, rx) = mpsc::channel();
    let done = Box::new(move |json: String| {
        let _ = tx.send(json);
    });
    view.evaluate_script_with_callback(js, done).unwrap();
    let mut answer = None;
    until(js, || match rx.try_recv() {
        Ok(json) => {
            answer = Some(serde_json::from_str(&json).unwrap_or_default());
            true
        }
        Err(mpsc::TryRecvError::Disconnected) => true,
        Err(mpsc::TryRecvError::Empty) => false,
    });
    answer
}

fn xdotool(args: &[&str]) {
    let mut run = std::process::Command::new("xdotool");
    assert!(run.args(args).status().unwrap().success());
}

/// Let what was asked for happen, where nothing tells that it did.
fn a_moment() {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(100) {
        pump();
    }
}

/// Type `key` once X had the time to move the focus that was asked for.
fn key_after_a_moment(key: &str) {
    a_moment();
    xdotool(&["key", key]);
}

/// Click the page, which runs `js` for it: Chromium opens no window that the
/// user did not ask for.
fn click_opens(view: &dyn PageView, js: &str) {
    value(view, &format!("document.onclick = () => {{ {js} }}; 1"));
    // The page is under the middle of the window from its top left corner.
    let at = value(view, "[screenX + 100, screenY + 100].map(String)").unwrap();
    let at = |n: usize| at[n].as_str().unwrap().to_owned();
    xdotool(&["mousemove", &at(0), &at(1)]);
    xdotool(&["click", "1"]);
}

/// What a page told the window.
#[derive(Default)]
struct Heard {
    messages: RefCell<Vec<String>>,
    refused: RefCell<Vec<String>>,
    loads: Cell<u32>,
    ended: Cell<u32>,
}

fn listen(heard: &Rc<Heard>, windows: &Arc<Mutex<Vec<String>>>) -> PageEvents {
    let (navigating, loading, posting, ending) =
        (heard.clone(), heard.clone(), heard.clone(), heard.clone());
    let windows = windows.clone();
    PageEvents {
        navigation: Box::new(move |url| {
            let to = url.starts_with(CRASH) || allowed(url.clone()) && !url.ends_with("/refused");
            if !to {
                navigating.refused.borrow_mut().push(url);
            }
            to
        }),
        new_window: Box::new(move |url| windows.lock().unwrap().push(url)),
        load: Box::new(move |load| {
            if load == Load::Finished {
                loading.loads.set(loading.loads.get() + 1);
            }
        }),
        message: Box::new(move |text| posting.messages.borrow_mut().push(text)),
        terminated: Box::new(move |_| ending.ended.set(ending.ended.get() + 1)),
        ..Default::default()
    }
}

/// The program that keeps its data in `data`, by its process.
fn programs(data: &std::path::Path) -> Vec<i32> {
    let data = data.to_string_lossy().into_owned();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_string_lossy().parse().ok()?;
            let line = std::fs::read(entry.path().join("cmdline")).ok()?;
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            // Chromium's other processes say what they are for.
            (line.contains(tsumugi_cef::PROGRAM)
                && line.contains(&data)
                && !line.contains("--type="))
            .then_some(pid)
        })
        .collect()
}

fn kill(pids: &[i32]) {
    assert!(!pids.is_empty(), "nothing to end");
    for pid in pids {
        // SAFETY: the processes belong to this test's own program.
        unsafe { libc::kill(*pid, libc::SIGKILL) };
    }
}

#[test]
#[ignore = "requires an X11 display and the CEF program CEF_PATH names"]
fn chromium_draws_the_pages_and_comes_back_after_it_ends() {
    gtk::init().unwrap();
    let site = site();
    let data = tempfile::tempdir().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(800, 500);
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    parent.pack_start(&page, true, true, 0);
    let entry = gtk::Entry::new();
    parent.pack_start(&entry, false, false, 0);
    window.add(&parent);
    let layer = crate::native_layer::Layer::wrap(&page).unwrap();
    window.show_all();
    let environment = EnvironmentId::new("a");
    let [here, admin] = TestContext::chromium([
        profiles::directory(data.path(), &environment, None),
        profiles::directory(data.path(), &environment, Some("Admin")),
    ]);
    // Another window of Tsumugi's with the same data is taken on by the
    // program that has it.
    let root = data.path().join("chromium");
    let [again] = TestContext::chromium([profiles::directory(data.path(), &environment, None)]);
    assert_eq!(programs(&root).len(), 1);
    let heard = Rc::new(Heard::default());
    let windows = Arc::new(Mutex::new(Vec::new()));
    let open = |context: &TestContext, path: &str, heard: &Rc<Heard>| {
        let view = context.page(
            &layer,
            PageStart {
                url: format!("{site}{path}"),
                scripts: vec![
                    "window.first = 1; addEventListener('message', e => ipc.postMessage(e.data))",
                    "window.ipc.postMessage('at ' + location.pathname)",
                ],
            },
            listen(heard, &windows),
        );
        view.set_bounds([0.0, 0.0, 640.0, 400.0]);
        view.set_visible(true);
        view
    };

    // The scripts run before the document's own, which find `ipc`.
    let view = open(&here, "/early", &heard);
    until("the first load", || heard.loads.get() == 1);
    assert_eq!(value(&*view, "document.title"), Some("object1".into()));
    assert_eq!(heard.messages.borrow().as_slice(), ["at /early"]);
    assert_eq!(view.url().unwrap(), format!("{site}/early"));
    until("its size", || {
        value(&*view, "[innerWidth, innerHeight]") == Some(serde_json::json!([640, 400]))
    });
    view.set_bounds([0.0, 0.0, 500.0, 300.0]);
    until("the new size", || {
        value(&*view, "innerWidth") == Some(500.into())
    });
    assert_eq!(value(&*view, "undefined"), Some(serde_json::Value::Null));
    assert_eq!(
        value(&*view, "no.such.thing"),
        Some(serde_json::Value::Null)
    );

    // Going on, back, forward, and nowhere the window refuses.
    view.load_url(&format!("{site}/two")).unwrap();
    until("the second page", || heard.loads.get() == 2);
    view.evaluate_script("location.href = '/refused'").unwrap();
    until("the refusal", || heard.refused.borrow().len() == 1);
    assert_eq!(value(&*view, "location.pathname"), Some("/two".into()));
    view.go_back().unwrap();
    until("back", || view.url().unwrap().ends_with("/early"));
    view.go_forward().unwrap();
    until("forward", || view.url().unwrap().ends_with("/two"));

    // A sign-in's window hands its result back and closes; a link's new
    // window is left to the browser.
    heard.messages.borrow_mut().clear();
    click_opens(&*view, "open('/signin', 'signin', 'width=400,height=300')");
    until("the popup's result", || {
        heard.messages.borrow().contains(&"token".to_string())
    });
    until("the popup to close", || {
        let shown = gtk::Window::list_toplevels();
        shown.iter().filter(|top| top.is_visible()).count() == 1
    });
    click_opens(&*view, "open('/linked')");
    until("the new window", || !windows.lock().unwrap().is_empty());
    assert_eq!(*windows.lock().unwrap(), [format!("{site}/linked")]);
    assert_eq!(view.url().unwrap(), format!("{site}/two"));

    // The keys go where the user went last, and stay there.
    let typed = "document.getElementById('field').value";
    for (n, key) in ["a", "b", "c"].into_iter().enumerate() {
        click_opens(&*view, "field.focus()");
        until("the page's focus", || {
            value(&*view, "document.hasFocus()") == Some(true.into())
        });
        key_after_a_moment(key);
        until("the page's key", || {
            value(&*view, typed).is_some_and(|v| v == "abc"[..=n])
        });
        entry.grab_focus_without_selecting();
        until("the window's focus", || {
            value(&*view, "document.hasFocus()") == Some(false.into())
        });
        key_after_a_moment(key);
        until("the window's key", || entry.text() == "abc"[..=n]);
    }
    assert_eq!(value(&*view, typed), Some("abc".into()));

    // A page that cannot be reached is at its address all the same.
    let shut = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = format!("http://{}/", shut.local_addr().unwrap());
    drop(shut);
    let loads = heard.loads.get();
    view.load_url(&nowhere).unwrap();
    until("the failure", || heard.loads.get() > loads);
    assert_eq!(view.url().unwrap(), nowhere);
    let loads = heard.loads.get();
    view.go_back().unwrap();
    until("the page before", || heard.loads.get() > loads);
    assert_eq!(view.url().unwrap(), format!("{site}/two"));

    // Profiles share nothing, and pages of one profile share it all.
    value(
        &*view,
        "localStorage.setItem('who', 'a'); document.cookie = 'who=a'",
    );
    let other = Rc::new(Heard::default());
    let apart = open(&admin, "/two", &other);
    let beside = open(&again, "/two", &other);
    until("both pages", || other.loads.get() == 2);
    // The one in front is drawn, and the one behind once it is not covered.
    let drawn = |view: &dyn PageView| {
        value(view, "[innerWidth, innerHeight, document.visibilityState]")
            == Some(serde_json::json!([640, 400, "visible"]))
    };
    until("the page in front", || drawn(&*beside));
    beside.set_visible(false);
    until("the page behind", || drawn(&*apart));
    let who = "[localStorage.getItem('who'), document.cookie]";
    assert_eq!(value(&*apart, who), Some(serde_json::json!([null, ""])));
    assert_eq!(
        value(&*beside, who),
        Some(serde_json::json!(["a", "who=a"]))
    );
    drop(apart);

    // Only a window a page opened closes by a script.
    beside.evaluate_script("window.close()").unwrap();
    a_moment();
    assert_eq!(value(&*beside, "location.pathname"), Some("/two".into()));
    drop(beside);

    // A page's process ends: the page says so and is loaded again.
    view.load_url(CRASH).unwrap();
    until("the page's end", || heard.ended.get() == 1);
    let loads = heard.loads.get();
    view.reload().unwrap();
    until("the page again", || heard.loads.get() > loads);
    assert_eq!(value(&*view, "location.pathname"), Some("/two".into()));

    // The whole program ends.
    kill(&programs(&root));
    until("the program's end", || heard.ended.get() == 2);
    assert_eq!(value(&*view, "1"), None);
    let loads = heard.loads.get();
    view.reload().unwrap();
    until("the page from a new program", || heard.loads.get() > loads);
    assert_eq!(view.url().unwrap(), format!("{site}/two"));

    // Closed pages end nothing by themselves, and the program ends with the
    // last window.
    drop(view);
    drop((here, admin, again));
    until("the program's leave", || programs(&root).is_empty());
    assert_eq!(heard.ended.get(), 2);
}
