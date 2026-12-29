//! The pages Chromium draws, against the real program. `cargo xtask cef`
//! builds it, `CEF_PATH` names it and the display is X11 or Wayland.

use super::engine::testing::TestContext;
use super::native_tests::{
    block, pump, reads_and_acts, takes_turns_with_a_console, waits_reads_logs_and_photographs,
};
use super::*;
use gtk::gdk::{self, EventType};
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Instant;
use tsumugi_protocol::BrowserCommand;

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
                if let Some(file) = path.strip_prefix("/files/") {
                    return send_file(&stream, file);
                }
                let (kind, body) = match path {
                    "/early" => (
                        "text/html",
                        "<script>document.title = typeof window.ipc + window.first</script>early",
                    ),
                    "/signin" => (
                        "text/html",
                        "<script>opener.postMessage('token', '*'); window.close()</script>",
                    ),
                    // Pictures of its own site alone.
                    "/busy" => ("text/html\r\nContent-Security-Policy: img-src 'self'", BUSY),
                    "/other-frame" => (
                        "text/html",
                        "<script>console.log('other frame', {a: {b: 1}}); fetch('/of-other-frame'); const worker = new Worker('/nested.js')</script>",
                    ),
                    "/own-frame" => ("text/html", "<script>console.log('own frame')</script>"),
                    "/worker.js" => (
                        "text/javascript",
                        "console.log('worker', [1, {a: 2}]); fetch('/of-worker'); setTimeout(() => { throw new Error('worker broke') })",
                    ),
                    "/nested.js" => ("text/javascript", "console.log('nested worker')"),
                    "/service.js" => (
                        "text/javascript",
                        "console.log('service worker'); fetch('/of-service-worker')",
                    ),
                    _ => (
                        "text/html",
                        "<!doctype html><title>Fixture</title><p>FIXTURE<input id=field>",
                    ),
                };
                let _ = (&stream).write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    url
}

/// A page that writes to its console and asks for things itself, in frames of
/// its own site and of another, and in workers.
const BUSY: &str = "<!doctype html><body><script>
  const other = origin.replace('127.0.0.1', 'localhost');
  console.log('page', {a: 1});
  fetch('/of-page');
  fetch(other + '/kept-from-us').catch(() => {});
  new Image().src = other + '/picture';
  for (const address of [other + '/other-frame', '/own-frame']) {
    document.body.appendChild(document.createElement('iframe')).src = address;
  }
  const worker = new Worker('/worker.js');
  navigator.serviceWorker.register('/service.js');
  setTimeout(() => { throw new Error('page broke') });
  Promise.reject({why: 'late'});
</script>";

/// Send `file` as a download. A slow one comes in pieces over a second, and a
/// broken one stops before its end.
fn send_file(mut to: &std::net::TcpStream, file: &str) {
    let (slow, broken) = (file.starts_with("slow"), file.starts_with("broken"));
    let _ = to.write_all(
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{file}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            FILE.len()
        )
        .as_bytes(),
    );
    for (n, piece) in FILE.chunks(FILE.len() / 10).enumerate() {
        if broken && n == 5 {
            return;
        }
        if slow {
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = to.write_all(piece);
    }
}

/// What every file of the site holds.
const FILE: &[u8] = &[b'x'; 200_000];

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
    if !wayland() {
        return xdotool(&["key", key]);
    }
    let target = gtk::Window::list_toplevels()
        .into_iter()
        .filter(|w| w.is_visible())
        .find_map(|w| w.downcast::<gtk::Window>().ok()?.focused_widget())
        .unwrap();
    let (symbol, hardware) = match key {
        "a" => (97, 38),
        "b" => (98, 56),
        "c" => (99, 54),
        "Escape" => (0xff1b, 9),
        _ => panic!("unknown test key"),
    };
    for kind in [EventType::KeyPress, EventType::KeyRelease] {
        let mut event = gdk::Event::new(kind);
        let raw = event.downcast_mut::<gdk::EventKey>().unwrap().as_mut();
        raw.window = target.window().unwrap().to_glib_full();
        raw.keyval = symbol;
        raw.hardware_keycode = hardware;
        raw.send_event = 1;
        if let Some(keyboard) = target
            .display()
            .default_seat()
            .and_then(|seat| seat.keyboard())
        {
            event.set_device(Some(&keyboard))
        }
        target.event(&event);
    }
}

/// Click the page, which runs `js` for it: Chromium opens no window that the
/// user did not ask for.
fn click_opens(view: &dyn PageView, js: &str) {
    value(view, &format!("document.onclick = () => {{ {js} }}; 1"));
    if wayland() {
        let area = view.test_area().unwrap();
        for kind in [EventType::ButtonPress, EventType::ButtonRelease] {
            let mut event = gdk::Event::new(kind);
            let raw = event.downcast_mut::<gdk::EventButton>().unwrap().as_mut();
            raw.window = area.window().unwrap().to_glib_full();
            raw.x = 100.;
            raw.y = 100.;
            raw.button = 1;
            raw.send_event = 1;
            if let Some(pointer) = area
                .display()
                .default_seat()
                .and_then(|seat| seat.pointer())
            {
                event.set_device(Some(&pointer))
            }
            area.event(&event);
        }
        return;
    }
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
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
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
    let layer = crate::native_layer::Layer::over(&page).unwrap();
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
    if window.display().type_().name() == "GdkWaylandDisplay" {
        entry.grab_focus();
        view.focus_after_address();
        until("the page takes the keys after address entry", || {
            value(&*view, "document.hasFocus()") == Some(true.into())
        });
    }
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

/// A window with a layer to place pages on, and a field beside it.
fn desk() -> (gtk::Window, crate::native_layer::Layer) {
    gtk::init().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(800, 500);
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    parent.pack_start(&page, true, true, 0);
    window.add(&parent);
    let layer = crate::native_layer::Layer::over(&page).unwrap();
    window.show_all();
    (window, layer)
}

fn chromium(directory: PathBuf) -> TestContext {
    let [context] = TestContext::chromium([directory]);
    context
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_are_read_and_acted_on_by_an_agent() {
    reads_and_acts(chromium);
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_are_photographed_and_printed_though_they_are_not_shown() {
    waits_reads_logs_and_photographs(chromium);
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_and_a_console_are_seen_in_turn_in_one_window() {
    gtk::init().unwrap();
    if !wayland() {
        return takes_turns_with_a_console(chromium);
    }
    // Wayland does not let the client read back a composited window.
    let (_window, layer) = desk();
    let data = tempfile::tempdir().unwrap();
    let context = chromium(data.path().join("profile"));
    let console = gtk::DrawingArea::new();
    console.set_size_request(640, 400);
    layer.fixed.put(&console, 0, 0);
    let view = context.page(
        &layer,
        PageStart {
            url: "data:text/html,<body style='background:orange'>".into(),
            scripts: vec![],
        },
        PageEvents::default(),
    );
    view.set_bounds([0., 0., 640., 400.]);
    for _ in 0..3 {
        console.hide();
        view.set_visible(true);
        until("a picture on the page", || view.test_attached(false));
        view.set_visible(false);
        console.show();
        until("the console uncovered", || {
            console.is_mapped() && !view.test_attached(false)
        });
    }
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_are_photographed_though_they_were_never_shown() {
    let (_window, layer) = desk();
    let site = site();
    let data = tempfile::tempdir().unwrap();
    let context = chromium(data.path().join("profile"));
    let open = |url: String| PageStart {
        url,
        scripts: Vec::new(),
    };
    // An agent opens its tab behind the user's, and goes on there.
    let view = context.page(&layer, open(format!("{site}/one")), PageEvents::default());
    until("the page loads", || {
        value(&*view, "document.readyState").is_some_and(|state| state == "complete")
    });
    let photographed = || {
        let url = view.url().unwrap();
        block(capture::page(&*view, &url)).map(|(image, _)| image.to_rgba8())
    };
    let first = photographed().unwrap();
    assert!(first.pixels().any(|p| p != first.get_pixel(0, 0)));
    // Another site's page comes in a process of its own, with nothing drawn.
    let elsewhere = site.replace("127.0.0.1", "localhost");
    view.load_url(&format!("{elsewhere}/two")).unwrap();
    until("the other site loads", || {
        value(&*view, "location.hostname + document.readyState")
            .is_some_and(|state| state == "localhostcomplete")
    });
    let second = photographed().unwrap();
    assert!(second.pixels().any(|p| p != second.get_pixel(0, 0)));
    // It is still out of view once they are taken.
    until("the page is hidden again", || {
        value(&*view, "document.visibilityState").is_some_and(|state| state == "hidden")
    });
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_say_how_each_of_their_downloads_ended() {
    let (_window, layer) = desk();
    let site = site();
    let data = tempfile::tempdir().unwrap();
    let context = chromium(data.path().join("profile"));
    let folder = data.path().join("kept");
    let shelf = Rc::new(RefCell::new(downloads::Shelf::default()));
    let loads = Rc::new(Cell::new(0));
    let open = || {
        let (begun, ended, loading) = (shelf.clone(), shelf.clone(), loads.clone());
        let folder = folder.clone();
        let before = loads.get();
        let view = context.page(
            &layer,
            PageStart {
                url: format!("{site}/one"),
                scripts: Vec::new(),
            },
            PageEvents {
                load: Box::new(move |load| {
                    if load == Load::Finished {
                        loading.set(loading.get() + 1);
                    }
                }),
                download_started: Box::new(move |url, path| {
                    *path = folder.join(path.file_name().unwrap());
                    if url.contains("refused") {
                        return false;
                    }
                    begun.borrow_mut().started(url, path, |path| path.exists());
                    true
                }),
                download_finished: Box::new(move |url, path, ok| {
                    ended.borrow_mut().finished(&url, path, ok);
                }),
                ..Default::default()
            },
        );
        view.set_bounds([0.0, 0.0, 640.0, 400.0]);
        view.set_visible(true);
        until("the page", || loads.get() > before);
        view
    };
    let rows = || {
        let rows = shelf.borrow().since(&mut u64::MAX.clone()).unwrap();
        rows.into_iter()
            .map(|row| (row.name, row.state))
            .collect::<Vec<_>>()
    };
    let settled = |what: &str, count: usize| {
        let now = rows();
        until(&format!("{what} in {now:?}"), || {
            let rows = rows();
            rows.len() == count && rows.iter().all(|(_, s)| *s != downloads::State::Running)
        });
    };
    let download = |view: &dyn PageView, file: &str| {
        view.evaluate_script(&format!("location.href = '/files/{file}'"))
            .unwrap();
    };
    use downloads::State::{Done, Failed, Running};

    // The same file twice is two files, and what is refused is not kept.
    let view = open();
    download(&*view, "refused.bin");
    a_moment();
    for count in 1..=2 {
        download(&*view, "a.bin");
        settled("the file", count);
    }
    assert_eq!(rows(), [("a.bin".into(), Done), ("a (1).bin".into(), Done)]);
    for name in ["a.bin", "a (1).bin"] {
        assert_eq!(std::fs::read(folder.join(name)).unwrap(), FILE);
    }
    assert!(!folder.join("refused.bin").exists());
    // The page the link was on is still there.
    assert_eq!(value(&*view, "location.pathname"), Some("/one".into()));

    // One that breaks off says so.
    download(&*view, "broken.bin");
    settled("the broken file", 3);
    assert_eq!(rows()[2], ("broken.bin".into(), Failed));

    // One running goes on after its page has closed, and is told to end.
    download(&*view, "slow.bin");
    until("the slow file", || rows().len() == 4);
    drop(view);
    assert_eq!(rows()[3].1, Running);
    settled("the file of the closed page", 4);
    assert_eq!(rows()[3], ("slow.bin".into(), Done));
    assert_eq!(std::fs::read(folder.join("slow.bin")).unwrap(), FILE);

    // One running when Chromium ends has failed.
    let view = open();
    download(&*view, "slow2.bin");
    until("the last file", || rows().len() == 5);
    kill(&programs(&data.path().join("chromium")));
    settled("the file Chromium left", 5);
    assert_eq!(rows()[4], ("slow2.bin".into(), Failed));
    drop(view);
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_pass_on_what_is_done_in_them_and_picks_and_are_searched() {
    let (_window, layer) = desk();
    let site = site();
    let data = tempfile::tempdir().unwrap();
    let context = chromium(data.path().join("profile"));
    let heard = Rc::new(Heard::default());
    let view = context.page(
        &layer,
        PageStart {
            url: format!("{site}/one"),
            scripts: scripts(),
        },
        listen(&heard, &Arc::default()),
    );
    view.set_bounds([0.0, 0.0, 640.0, 400.0]);
    view.set_visible(true);
    until("the page", || heard.loads.get() == 1);
    let told = |what: &str| {
        until(what, || {
            let mut heard = heard.messages.borrow_mut();
            let at = heard.iter().position(|message| message == what);
            at.map(|at| heard.remove(at)).is_some()
        });
    };

    click_opens(&*view, "field.focus()");
    told("focus");
    until("the page's focus", || {
        value(&*view, "document.hasFocus()") == Some(true.into())
    });
    // The browser's own keys, with Ctrl held, are not typed here: XWayland takes what is held
    // from the compositor's keyboard, not from `xdotool`.
    key_after_a_moment("a");
    told("edited");

    // Where the page is scrolled to, for when it is freed.
    value(
        &*view,
        "document.body.style.height = '3000px'; scrollTo(0, 700); 1",
    );
    told("scroll:0,700");
    value(&*view, "scrollTo(0, 0); 1");
    told("scroll:0,0");

    // An element picked with the pointer, with a picture of it.
    value(
        &*view,
        "document.body.insertAdjacentHTML('beforeend', '<div id=red style=\"position:fixed;inset:80px 400px 220px 80px;background:rgb(200,10,20)\">RED</div>'); window.tsumugiInspector.set(true); 1",
    );
    click_opens(&*view, "window.reached = true");
    until("the pick", || {
        heard.messages.borrow().iter().any(|m| m.starts_with('{'))
    });
    assert_eq!(value(&*view, "window.reached === true"), Some(false.into()));
    let mut picks = annotations::Selection {
        armed: true,
        ..Default::default()
    };
    for message in heard.messages.borrow().iter() {
        picks.receive(message);
    }
    let pick = picks.pending.pop_front().unwrap();
    assert_eq!(pick.element.selector, "#red");
    let png = block(capture::element(&*view, &pick.element)).unwrap();
    let picture = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(picture.get_pixel(60, 90).0, [200, 10, 20, 255]);
    // Its number is drawn on it, and Escape ends the picking.
    value(
        &*view,
        &format!("window.tsumugiInspector.marks([{}]); 1", pick.key),
    );
    let marked = block(capture::element(&*view, &pick.element)).unwrap();
    assert_ne!(marked, png);
    key_after_a_moment("Escape");
    told("annotation-cancel");

    // The page's text is searched forward and back.
    value(
        &*view,
        "document.body.insertAdjacentHTML('afterbegin', '<p>needle one</p><p>Needle two</p>'); 1",
    );
    for (backwards, fresh, label) in [
        (false, true, "1 of 2"),
        (false, false, "2 of 2"),
        (false, false, "1 of 2"),
        (true, false, "2 of 2"),
    ] {
        let found = block(find::search(&*view, "needle", backwards, fresh)).unwrap();
        assert_eq!(found.label(), label);
    }
    let none = block(find::search(&*view, "haystack", false, true)).unwrap();
    assert_eq!(none.label(), "No matches");
    find::stop(&*view);
}

/// What `command` of an agent's gives of the page.
fn said(view: &dyn PageView, command: BrowserCommand) -> serde_json::Value {
    block(agent::in_place(view, &command)).unwrap()
}

/// The lines of the page's console, each after its level.
fn lines(view: &dyn PageView) -> Vec<String> {
    let console = said(view, BrowserCommand::Console { limit: Some(500) });
    let entries = console["entries"].as_array().unwrap();
    assert_eq!(console["total"], entries.len());
    let text = |entry: &serde_json::Value, key: &str| entry[key].as_str().unwrap().to_owned();
    entries
        .iter()
        .map(|entry| format!("{}: {}", text(entry, "level"), text(entry, "text")))
        .collect()
}

/// The page's requests: the status, the method and the address of each.
fn requests(view: &dyn PageView) -> Vec<String> {
    let network = said(view, BrowserCommand::Network { limit: Some(500) });
    let entries = network["entries"].as_array().unwrap();
    entries
        .iter()
        .map(|entry| {
            let (method, url) = (&entry["method"], &entry["url"]);
            let (method, url) = (method.as_str().unwrap(), url.as_str().unwrap());
            format!("{} {method} {url}", entry["status"])
        })
        .collect()
}

#[test]
#[ignore = "requires an X11 or Wayland display and the CEF program CEF_PATH names"]
fn chromium_pages_keep_a_log_of_their_frames_and_workers_and_of_what_chromium_says() {
    let (_window, layer) = desk();
    let site = site();
    let other = site.replace("127.0.0.1", "localhost");
    let data = tempfile::tempdir().unwrap();
    let context = chromium(data.path().join("profile"));
    let heard = Rc::new(Heard::default());
    let view = context.page(
        &layer,
        PageStart {
            url: format!("{site}/busy"),
            scripts: scripts(),
        },
        listen(&heard, &Arc::default()),
    );
    until("the page", || heard.loads.get() == 1);
    // The blank page it was prepared on is not in its history.
    assert_eq!(value(&*view, "history.length"), Some(1.into()));

    // Each is told of once, though the page's own script keeps a log too.
    let sorted = |mut list: Vec<String>| {
        list.sort();
        list
    };
    let written = sorted(vec![
        "log: page {\"a\":1}".into(),
        "log: own frame".into(),
        "log: other frame {\"a\":{\"b\":1}}".into(),
        "log: worker [1,{\"a\":2}]".into(),
        "log: nested worker".into(),
        "log: service worker".into(),
        format!("error: Uncaught Error: page broke ({site}/busy)"),
        format!("error: Uncaught (in promise) {{\"why\":\"late\"}} ({site}/busy)"),
        format!("error: Uncaught Error: worker broke ({site}/worker.js:1)"),
        format!(
            "error: Loading the image '{other}/picture' violates the following Content Security Policy directive: \"img-src 'self'\". The action has been blocked. ({site}/busy)"
        ),
        format!(
            "error: Access to fetch at '{other}/kept-from-us' from origin '{site}' has been blocked by CORS policy: No 'Access-Control-Allow-Origin' header is present on the requested resource. ({site}/busy)"
        ),
        format!("error: Failed to load resource: net::ERR_FAILED ({other}/kept-from-us)"),
    ]);
    let mut asked = vec![
        format!("null GET {other}/kept-from-us"),
        format!("null GET {other}/picture"),
    ];
    for path in ["other-frame", "of-other-frame", "nested.js"] {
        asked.push(format!("200 GET {other}/{path}"));
    }
    for path in [
        "busy",
        "of-page",
        "own-frame",
        "worker.js",
        "of-worker",
        "service.js",
        "of-service-worker",
    ] {
        asked.push(format!("200 GET {site}/{path}"));
    }
    let asked = sorted(asked);
    // Chromium asks for the site's icon when it likes.
    let asked_now = || {
        let mut requests = requests(&*view);
        requests.retain(|request| !request.ends_with("/favicon.ico"));
        requests
    };
    // Nor is Chromium of one mind about the line in the page.
    let lines_now = || {
        let lines = lines(&*view).into_iter();
        let line = |line: String| match line.split_once("/busy:") {
            Some((line, _)) => format!("{line}/busy)"),
            None => line,
        };
        lines.map(line).collect::<Vec<_>>()
    };
    until("all of it", || {
        lines_now().len() >= written.len() && asked_now().len() >= asked.len()
    });
    until("the answers", || {
        let waiting = asked_now().iter().filter(|r| r.starts_with("null")).count();
        waiting == 2
    });
    a_moment();
    assert_eq!(sorted(lines_now()), written);
    assert_eq!(sorted(asked_now()), asked);

    // What the page has just done is told of.
    said(&*view, BrowserCommand::CaptureStart);
    assert_eq!(lines(&*view), [""; 0]);
    value(
        &*view,
        "console.warn('now', {deep: {list: [1]}}); fetch('/two'); 1",
    );
    assert_eq!(lines(&*view), ["warning: now {\"deep\":{\"list\":[1]}}"]);
    until("the request", || {
        asked_now() == [format!("200 GET {site}/two")]
    });
    said(&*view, BrowserCommand::CaptureStop);
    value(&*view, "console.log('unheard'); 1");
    assert_eq!(lines(&*view).len(), 1);

    // Another document begins the log anew, one gone back to as well, and one
    // whose process ended.
    let goes = |what: &str, go: &dyn Fn()| {
        let loads = heard.loads.get();
        go();
        until(what, || heard.loads.get() > loads);
    };
    goes("another page", &|| {
        view.load_url(&format!("{site}/one")).unwrap()
    });
    value(&*view, "console.log('one'); 1");
    assert_eq!(lines(&*view), ["log: one"]);
    assert_eq!(asked_now(), [format!("200 GET {site}/one")]);
    goes("another site", &|| {
        view.load_url(&format!("{other}/one")).unwrap()
    });
    assert_eq!(lines(&*view), [""; 0]);
    assert_eq!(asked_now(), [format!("200 GET {other}/one")]);
    let shut = TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = format!("http://{}/", shut.local_addr().unwrap());
    drop(shut);
    goes("the failure", &|| view.load_url(&nowhere).unwrap());
    assert_eq!(asked_now(), [format!("null GET {nowhere}")]);
    goes("the page before", &|| view.go_back().unwrap());
    // Chromium can have kept the page, and then asks for nothing.
    let [again] = &asked_now()[..] else {
        panic!("{:?}", asked_now())
    };
    assert!(again.ends_with(&format!(" GET {other}/one")), "{again}");
    assert_eq!(lines(&*view), [""; 0]);

    // A page opened blank and sent somewhere at once, as `goto` does.
    let other_page = Rc::new(Heard::default());
    let fresh = context.page(
        &layer,
        PageStart {
            url: "about:blank".into(),
            scripts: scripts(),
        },
        listen(&other_page, &Arc::default()),
    );
    fresh.load_url(&format!("{site}/one")).unwrap();
    until("the fresh page", || other_page.loads.get() == 1);
    assert_eq!(fresh.url().unwrap(), format!("{site}/one"));
    assert_eq!(requests(&*fresh)[0], format!("200 GET {site}/one"));
    drop(fresh);

    // The log of a page whose process ended is there to read, and begins anew
    // with the next.
    view.load_url(CRASH).unwrap();
    until("the page's end", || heard.ended.get() == 1);
    assert_eq!(asked_now().len(), 1);
    goes("the page again", &|| view.reload().unwrap());
    value(&*view, "console.log({back: true}); 1");
    assert_eq!(lines(&*view), ["log: {\"back\":true}"]);
    assert_eq!(asked_now(), [format!("200 GET {other}/one")]);
}

fn wayland() -> bool {
    gdk::Display::default().is_some_and(|display| display.type_().name() == "GdkWaylandDisplay")
}

#[test]
#[ignore = "requires a Wayland display and the CEF program CEF_PATH names"]
fn chromium_receives_wheel_and_select_input_from_gtk() {
    gtk::init().unwrap();
    if !wayland() {
        return;
    }
    let (_window, layer) = desk();
    let data = tempfile::tempdir().unwrap();
    let context = chromium(data.path().join("profile"));
    let view = context.page(
        &layer,
        PageStart {
            url: format!("{}/one", site()),
            scripts: vec![],
        },
        PageEvents::default(),
    );
    view.set_bounds([0., 0., 640., 400.]);
    view.set_visible(true);
    until("the page", || {
        view.test_attached(false)
            && value(&*view, "!!document.getElementById('field')") == Some(true.into())
    });
    value(&*view, "document.body.style.height='3000px';1");
    // A step that comes before the longer page is drawn has nowhere to go.
    a_moment();
    let area = view.test_area().unwrap();
    let mut event = gdk::Event::new(EventType::Scroll);
    let raw = event.downcast_mut::<gdk::EventScroll>().unwrap().as_mut();
    raw.window = area.window().unwrap().to_glib_full();
    raw.direction = gdk::ffi::GDK_SCROLL_DOWN;
    raw.x = 100.;
    raw.y = 100.;
    area.event(&event);
    until("a wheel step", || {
        value(&*view, "scrollY>0") == Some(true.into())
    });
    value(
        &*view,
        "document.body.innerHTML='<select style=position:fixed;inset:50px;width:150px;height:80px><option>One</option><option>Two</option></select>';1",
    );
    a_moment();
    click_opens(&*view, "");
    until("the select list", || view.test_attached(true));
    key_after_a_moment("Escape");
    until("the list to go away", || !view.test_attached(true));
}
