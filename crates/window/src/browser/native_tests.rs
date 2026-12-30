use super::engine::testing::TestContext;
use super::*;
use dioxus::desktop::wry::{
    PageLoadEvent, WebContext, WebView, WebViewBuilder, WebViewBuilderExtUnix,
};
use gtk::prelude::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::time::Instant;
use tsumugi_protocol::BrowserCommand;

struct Site {
    url: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Site {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(1)))
                        .unwrap();
                    let mut request = [0; 4096];
                    let _ = stream.read(&mut request);
                    let body = "<!doctype html><title>Browser fixture</title><p>BROWSER_FIXTURE</p><input id=field><input type=password value=private-secret><button id=save style='background:rgb(12,150,40);width:100px;height:40px;border:0'>Save</button><a href=/two>Next</a>";
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: frame-ancestors 'none'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes());
                } else {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        });
        Self {
            url,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}

pub(super) fn pump() {
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
    std::thread::sleep(Duration::from_millis(2));
}

/// What `js` gives in a page of the browser.
fn value(view: &dyn PageView, js: &str) -> serde_json::Value {
    answer(js, |tx| {
        view.evaluate_script_with_callback(
            js,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        )
        .unwrap();
    })
}

/// What `js` gives in a document of the window's own, which no engine of the
/// browser draws.
fn window_value(view: &WebView, js: &str) -> serde_json::Value {
    answer(js, |tx| {
        view.evaluate_script_with_callback(js, move |result| {
            let _ = tx.send(result);
        })
        .unwrap();
    })
}

fn answer(js: &str, ask: impl FnOnce(std::sync::mpsc::Sender<String>)) -> serde_json::Value {
    let (tx, rx) = std::sync::mpsc::channel();
    ask(tx);
    let start = Instant::now();
    loop {
        pump();
        match rx.try_recv() {
            Ok(result) => return serde_json::from_str(&result).unwrap_or_default(),
            // The page went on to another before it answered.
            Err(TryRecvError::Disconnected) => return serde_json::Value::Null,
            Err(TryRecvError::Empty) => {}
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "The page did not answer: {js}"
        );
    }
}

/// The event that sets `ready` once the page has loaded.
fn sets(ready: &Rc<Cell<bool>>) -> Box<dyn Fn(Load)> {
    let ready = ready.clone();
    Box::new(move |load| {
        if load == Load::Finished {
            ready.set(true);
        }
    })
}

fn loaded(view: &dyn PageView, path: &str) {
    let start = Instant::now();
    loop {
        if value(
            view,
            "document.body?.textContent.includes('BROWSER_FIXTURE') && location.pathname",
        ) == path
        {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "Page did not load: {path}"
        );
        pump();
    }
}

#[test]
#[ignore = "requires a GTK display and WebKitGTK"]
fn browser_pages_keep_input_and_history_while_profiles_isolate_website_data() {
    gtk::init().unwrap();
    let site = Site::start();
    let data = tempfile::tempdir().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("Tsumugi browser integration check");
    window.set_default_size(800, 500);
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    parent.pack_start(&page, true, true, 0);
    window.add(&parent);
    let layer = crate::native_layer::Layer::over(&page).unwrap();
    assert!(layer.passes_input());
    let a = EnvironmentId::new("a");
    let a_context = TestContext::new(profiles::directory(data.path(), &a, None));
    let b_context = TestContext::new(profiles::directory(data.path(), &a, Some("Admin")));
    let messages = Rc::new(RefCell::new(Vec::<String>::new()));
    let build = |context: &TestContext| {
        let ready = Rc::new(Cell::new(false));
        let received = messages.clone();
        let view = context.page(
            &layer,
            PageStart {
                url: format!("{}/one", site.url),
                scripts: vec![include_str!(
                    "../../../window-shared/assets/js/browser-annotate.js"
                )],
            },
            PageEvents {
                navigation: Box::new(allowed),
                load: sets(&ready),
                message: Box::new(move |message| received.borrow_mut().push(message)),
                ..Default::default()
            },
        );
        view.set_bounds([0.0, 0.0, 800.0, 500.0]);
        view.set_visible(true);
        let start = Instant::now();
        while !ready.get() {
            pump();
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "Initial navigation did not finish"
            );
        }
        view
    };
    let a_view = build(&a_context);
    // What is placed on the layer last is the page made last.
    let a_child = layer.last_child();
    let b_view = build(&b_context);
    window.show_all();
    loaded(&*a_view, "/one");
    loaded(&*b_view, "/one");
    a_view.set_bounds([40.0, 60.0, 320.0, 240.0]);
    {
        let start = Instant::now();
        loop {
            pump();
            let (x, y) = a_child.translate_coordinates(&page, 0, 0).unwrap();
            let rect = (x, y, a_child.allocated_width(), a_child.allocated_height());
            if rect == (40, 60, 320, 240) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "Browser rectangle after GTK layout: {rect:?}"
            );
        }
    }
    value(
        &*a_view,
        "localStorage.setItem('workspace','A'); document.cookie='workspace=A; path=/'; document.getElementById('field').value='unfinished'; true",
    );
    assert_eq!(
        value(&*b_view, "localStorage.getItem('workspace')"),
        serde_json::Value::Null
    );
    assert_eq!(value(&*b_view, "document.cookie"), "");
    a_view.set_visible(false);
    b_view.set_visible(true);
    pump();
    b_view.set_visible(false);
    a_view.set_visible(true);
    assert_eq!(
        value(&*a_view, "document.getElementById('field').value"),
        "unfinished"
    );
    let description = value(
        &*a_view,
        "tsumugiInspector.describe(document.querySelector('#save'))",
    );
    let element: annotations::Element = serde_json::from_value(description.clone()).unwrap();
    assert_eq!(element.selector, "#save");
    assert_eq!(element.styles["background-color"], "rgb(12, 150, 40)");
    assert!(!element.nearby.contains("private-secret"));
    assert_eq!(element.text, "Save");
    value(
        &*a_view,
        "tsumugiInspector.set(true); document.querySelector('#save').click(); true",
    );
    assert!(
        messages.borrow().is_empty(),
        "A synthetic click must not select an element"
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let png = runtime.block_on(async {
        let image = capture::element(&*a_view, &element);
        tokio::pin!(image);
        loop {
            tokio::select! {
                result = &mut image => break result.unwrap(),
                _ = tokio::time::sleep(Duration::from_millis(2)) => pump(),
            }
        }
    });
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    assert!(
        image.width() > 50 && image.height() > 20,
        "An element image must have visible pixels"
    );
    let color = image.get_pixel(4, 4).0;
    assert_eq!(
        color,
        [12, 150, 40, 255],
        "Snapshot must contain the selected element's rendered color"
    );
    a_view.load_url(&format!("{}/two", site.url)).unwrap();
    loaded(&*a_view, "/two");
    a_view.go_back().unwrap();
    loaded(&*a_view, "/one");
    a_view.go_forward().unwrap();
    loaded(&*a_view, "/two");
    a_view.reload().unwrap();
    loaded(&*a_view, "/two");
    assert_eq!(value(&*a_view, "localStorage.getItem('workspace')"), "A");
    assert!(
        value(&*a_view, "document.cookie")
            .as_str()
            .unwrap()
            .contains("workspace=A")
    );
    drop(a_view);
    let a_view = build(&a_context);
    loaded(&*a_view, "/one");
    assert_eq!(value(&*a_view, "localStorage.getItem('workspace')"), "A");
    assert_eq!(
        value(&*b_view, "localStorage.getItem('workspace')"),
        serde_json::Value::Null
    );
    drop(a_view);
    drop(b_view);
    // SAFETY: this test owns the GTK window and every child on this thread.
    unsafe {
        window.destroy();
    }
    println!(
        "BROWSER_NATIVE_OK framing=true input=true history=true reload=true isolation=true reopen=true annotations=true screenshot=true"
    );
}

/// Wait until `done`, as the window's main loop goes on.
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        pump();
        assert!(start.elapsed() < Duration::from_secs(15), "{what}");
    }
}

/// The processes that run this test's pages.
fn page_processes() -> Vec<String> {
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let (name, rest) = stat.rsplit_once(") ")?;
            let parent = rest.split(' ').nth(1)?;
            (name.contains("(WebKitWebProces") && parent == std::process::id().to_string())
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
        .collect()
}

#[test]
#[ignore = "requires a GTK display and WebKitGTK"]
fn a_page_tells_of_new_windows_downloads_and_the_end_of_its_process() {
    gtk::init().unwrap();
    let site = Site::start();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(800, 500);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    host.pack_start(&page, true, true, 0);
    window.add(&host);
    let layer = crate::native_layer::Layer::over(&page).unwrap();
    let data = tempfile::tempdir().unwrap();
    let context = TestContext::new(data.path().join("profile"));
    let kept = data.path().join("kept.html");
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let ended = Rc::new(Cell::new(None));
    let started = Rc::new(RefCell::new(Vec::<String>::new()));
    let finished = Rc::new(RefCell::new(Vec::<bool>::new()));
    let build = || {
        let (asked, ended, kept) = (asked.clone(), ended.clone(), kept.clone());
        let (begun, done) = (started.clone(), finished.clone());
        let ready = Rc::new(Cell::new(false));
        let view = context.page(
            &layer,
            PageStart {
                url: format!("{}/one", site.url),
                scripts: Vec::new(),
            },
            PageEvents {
                load: sets(&ready),
                new_window: Box::new(move |url| asked.lock().unwrap().push(url)),
                terminated: Box::new(move |reason| ended.set(Some(reason))),
                download_started: Box::new(move |url, path| {
                    begun.borrow_mut().push(url);
                    *path = kept.clone();
                    true
                }),
                download_finished: Box::new(move |_, _, ok| done.borrow_mut().push(ok)),
                ..Default::default()
            },
        );
        wait_until("the page did not load", || ready.get());
        view
    };
    let first = build();
    let second = build();
    window.show_all();
    loaded(&*first, "/one");
    loaded(&*second, "/one");
    assert_eq!(value(&*first, "'startViewTransition' in document"), false);

    value(&*first, "window.open('/two'); 1");
    wait_until("no new window was asked for", || {
        !asked.lock().unwrap().is_empty()
    });
    assert_eq!(*asked.lock().unwrap(), [format!("{}/two", site.url)]);

    // The context's downloads are told once, whichever page asks for one.
    value(
        &*second,
        "const a = document.createElement('a'); a.href = '/file'; a.download = 'x'; document.body.append(a); a.click(); 1",
    );
    wait_until("the download did not finish", || {
        !finished.borrow().is_empty()
    });
    for _ in 0..50 {
        pump();
    }
    assert_eq!(*started.borrow(), [format!("{}/file", site.url)]);
    assert_eq!(*finished.borrow(), [true]);
    assert!(kept.exists());

    // A view closed is not a process that ended by itself.
    drop(second);
    for _ in 0..50 {
        pump();
    }
    assert_eq!(ended.get(), None);
    let processes = page_processes();
    assert!(!processes.is_empty());
    assert!(
        std::process::Command::new("kill")
            .arg("-KILL")
            .args(&processes)
            .status()
            .unwrap()
            .success()
    );
    wait_until("the end of the process was not told", || {
        ended.get().is_some()
    });
    assert_eq!(ended.get(), Some(Termination::Crashed));
    first.reload().unwrap();
    loaded(&*first, "/one");

    drop(first);
    // SAFETY: this test owns the GTK window and every child on this thread.
    unsafe {
        window.destroy();
    }
}

/// The browser-markup script, run against a stand-in for the channel the
/// workspace gives it, in a real WebKit: drawing a box on a white still must
/// leave red where its edge is, in an image as large as the still.
#[test]
#[ignore = "requires a GTK display and WebKitGTK"]
fn drawing_on_a_still_exports_the_still_with_the_marks() {
    use base64::Engine;
    gtk::init().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(500, 400);
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    parent.pack_start(&page, true, true, 0);
    window.add(&parent);
    let layer = crate::native_layer::Layer::over(&page).unwrap();
    let child = layer.interactive_child();
    child.set_bounds([0.0, 0.0, 500.0, 400.0]);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        800,
        600,
        image::Rgba([255, 255, 255, 255]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    let still = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
    let html = format!(
        "<!doctype html><body style='margin:0'><div style='position:relative;width:400px;height:300px'>\
         <img id='browser-markup-base-7' src='data:image/png;base64,{still}' style='position:absolute;inset:0;width:100%;height:100%'>\
         <canvas id='browser-markup-canvas-7' style='position:absolute;inset:0;width:100%;height:100%'></canvas></div>\
         <script>window.__sent=[];window.__inbox=[];window.__waiter=null;\
         window.dioxus={{send:(m)=>window.__sent.push(m),recv:()=>new Promise((r)=>{{if(window.__inbox.length)r(window.__inbox.shift());else window.__waiter=r;}})}};\
         window.__push=(m)=>{{if(window.__waiter){{const w=window.__waiter;window.__waiter=null;w(m);}}else window.__inbox.push(m);}};</script>"
    );
    let mut context = WebContext::new(None);
    let ready = Rc::new(Cell::new(false));
    let finished = ready.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(html)
        .with_on_page_load_handler(move |event, _| {
            if matches!(event, PageLoadEvent::Finished) {
                finished.set(true);
            }
        })
        .build_gtk(&child.widget)
        .unwrap();
    window.show_all();
    let start = Instant::now();
    while !ready.get() {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "page did not load"
        );
        pump();
    }
    let start = Instant::now();
    while window_value(
        &view,
        "document.getElementById('browser-markup-base-7')?.complete === true",
    ) != true
    {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "still did not load"
        );
        pump();
    }
    // An eval's script is the body of an async function.
    let script = include_str!("../../assets/js/browser-markup.js");
    let _ = view.evaluate_script(&format!("(async () => {{{script}\n}})()"));
    let _ = view.evaluate_script("window.__push({window:'7'})");
    for _ in 0..50 {
        pump();
    }
    let event = |kind: &str, x: u32, y: u32| {
        format!(
            "document.getElementById('browser-markup-canvas-7').dispatchEvent(new PointerEvent('{kind}',{{clientX:{x},clientY:{y},button:0,pointerId:1,bubbles:true}}))"
        )
    };
    let _ = view.evaluate_script("window.__push({color:'#ff0000',width:4})");
    for js in [
        event("pointerdown", 50, 50),
        event("pointermove", 150, 120),
        event("pointerup", 150, 120),
    ] {
        let _ = view.evaluate_script(&js);
        for _ in 0..20 {
            pump();
        }
    }
    let _ = view.evaluate_script("window.__push({tool:'rect'})");
    for _ in 0..20 {
        pump();
    }
    for js in [
        event("pointerdown", 50, 50),
        event("pointermove", 150, 120),
        event("pointerup", 150, 120),
    ] {
        let _ = view.evaluate_script(&js);
        for _ in 0..20 {
            pump();
        }
    }
    let _ = view.evaluate_script("window.__push({export:true})");
    let start = Instant::now();
    let exported = loop {
        let sent = window_value(
            &view,
            "JSON.stringify(window.__sent.filter((m)=>m.png).map((m)=>m.png))",
        );
        if let Some(text) = sent.as_str()
            && let Ok(list) = serde_json::from_str::<Vec<String>>(text)
            && let Some(png) = list.first()
        {
            break png.clone();
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "no image exported"
        );
        pump();
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(exported)
        .unwrap();
    let out = image::load_from_memory(&bytes).unwrap().to_rgba8();
    // The still is twice the size of the box it is shown in.
    assert_eq!((out.width(), out.height()), (800, 600));
    let left_edge = out.get_pixel(100, 170);
    assert!(
        left_edge[0] > 200 && left_edge[1] < 80 && left_edge[2] < 80,
        "the rectangle's left edge should be red, not {left_edge:?}"
    );
    assert_eq!(out.get_pixel(700, 500).0, [255, 255, 255, 255]);
    drop(view);
    // SAFETY: this test owns the GTK window and every child on this thread.
    unsafe {
        window.destroy();
    }
}

#[test]
#[ignore = "requires a GTK display and WebKitGTK"]
fn an_agent_reads_a_page_by_references_and_acts_on_them_without_reading_a_password() {
    reads_and_acts(TestContext::new);
}

pub(super) fn reads_and_acts(context: impl FnOnce(PathBuf) -> TestContext) {
    gtk::init().unwrap();
    let site = Site::start();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(800, 500);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    host.pack_start(&page, true, true, 0);
    window.add(&host);
    let layer = crate::native_layer::Layer::over(&page).unwrap();
    let data = tempfile::tempdir().unwrap();
    let context = context(data.path().join("profile"));
    let ready = Rc::new(Cell::new(false));
    let view = context.page(
        &layer,
        PageStart {
            url: format!("{}/one", site.url),
            scripts: vec![include_str!(
                "../../../window-shared/assets/js/browser-agent.js"
            )],
        },
        PageEvents {
            load: sets(&ready),
            ..Default::default()
        },
    );
    view.set_bounds([0.0, 0.0, 800.0, 500.0]);
    view.set_visible(true);
    window.show_all();
    let start = Instant::now();
    while !ready.get() {
        pump();
        assert!(start.elapsed() < Duration::from_secs(15), "no load");
    }
    // A script answers with the JSON text of its object.
    let said = |js: &str| -> serde_json::Value {
        let text = value(&*view, js);
        serde_json::from_str(text.as_str().unwrap()).unwrap()
    };
    let read = said("window.tsumugiAgent.snapshot({})");
    let tree = read["snapshot"].as_str().unwrap();
    assert!(tree.contains(r#"textbox [ref=@e1]"#), "{tree}");
    assert!(tree.contains("value=(hidden)"), "{tree}");
    assert!(!tree.contains("private-secret"), "{tree}");
    assert!(tree.contains(r#"button "Save""#), "{tree}");
    assert_eq!(
        said(r#"window.tsumugiAgent.fill("@e1", "typed")"#)["filled"],
        "@e1"
    );
    assert_eq!(
        value(&*view, "document.getElementById('field').value"),
        "typed"
    );
    assert!(
        said(r#"window.tsumugiAgent.click("@e9")"#)["error"]
            .as_str()
            .unwrap()
            .contains("stale")
    );
    let link = tree
        .lines()
        .find(|line| line.contains(r#"link "Next""#))
        .and_then(|line| line.split("[ref=").nth(1))
        .and_then(|rest| rest.split(']').next())
        .unwrap()
        .to_string();
    said(&format!(r#"window.tsumugiAgent.click("{link}")"#));
    loaded(&*view, "/two");
    drop(view);
    // SAFETY: this test owns the GTK window and every child on this thread.
    unsafe {
        window.destroy();
    }
}

/// Run `future` while the GTK main loop goes on, as the window's own does.
/// What is seen in the middle of `window`, whoever drew it.
fn seen(window: &gtk::Window) -> [u8; 3] {
    let around = window.window().unwrap();
    let picture = around.pixbuf(320, 200, 1, 1).unwrap();
    let bytes = picture.read_pixel_bytes();
    [bytes[0], bytes[1], bytes[2]]
}

#[test]
#[ignore = "requires an X11 display and WebKitGTK"]
fn a_console_and_a_page_are_seen_in_turn_in_one_window() {
    takes_turns_with_a_console(TestContext::new);
}

pub(super) fn takes_turns_with_a_console(context: impl FnOnce(PathBuf) -> TestContext) {
    use crate::native_layer::Layer;
    const WORKSPACE: [u8; 3] = [0, 0, 255];
    const CONSOLE: [u8; 3] = [0, 128, 0];
    const PAGE: [u8; 3] = [255, 200, 0];
    let paints = |widget: &gtk::Widget, color: [u8; 3]| {
        widget.connect_draw(move |_, cairo| {
            let [r, g, b] = color.map(|c| f64::from(c) / 255.0);
            cairo.set_source_rgb(r, g, b);
            cairo.paint().unwrap();
            gtk::glib::Propagation::Stop
        });
    };
    gtk::init().unwrap();
    let data = tempfile::tempdir().unwrap();
    let context = context(data.path().join("profile"));
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(640, 400);
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // The workspace draws all the time, which must not show over the others.
    let workspace = gtk::DrawingArea::new();
    paints(workspace.upcast_ref(), WORKSPACE);
    parent.pack_start(&workspace, true, true, 0);
    window.add(&parent);
    window.show_all();
    let redrawn = workspace.clone();
    let redrawing = gtk::glib::timeout_add_local(Duration::from_millis(10), move || {
        redrawn.queue_draw();
        gtk::glib::ControlFlow::Continue
    });
    // Held for a while, so that a later drawing of another is noticed.
    let stays = |what: &str, color: [u8; 3]| {
        wait_until(what, || seen(&window) == color);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(300) {
            pump();
            assert_eq!(seen(&window), color, "{what} did not stay");
        }
    };
    let page = || {
        let view = context.page(
            &Layer::over(&workspace).unwrap(),
            PageStart {
                url: "data:text/html,<body style='background:rgb(255,200,0)'>".into(),
                scripts: Vec::new(),
            },
            PageEvents::default(),
        );
        view.set_bounds([0.0, 0.0, 640.0, 400.0]);
        view
    };
    stays("the workspace", WORKSPACE);

    // The console is what kitty is embedded in.
    let console = gtk::Socket::new();
    paints(console.upcast_ref(), CONSOLE);
    console.set_size_request(640, 400);
    Layer::over(&workspace).unwrap().fixed.put(&console, 0, 0);
    console.show();
    stays("the console", CONSOLE);

    for round in ["first", "second"] {
        let view = page();
        for _ in 0..2 {
            console.hide();
            view.set_visible(true);
            stays(&format!("the {round} page"), PAGE);
            view.set_visible(false);
            console.show();
            stays(&format!("the console after the {round} page"), CONSOLE);
        }
        console.hide();
        view.set_visible(true);
        stays(&format!("the {round} page before it is closed"), PAGE);
        drop(view);
        console.show();
        stays(
            &format!("the console with the {round} page closed"),
            CONSOLE,
        );
    }
    redrawing.remove();
    // SAFETY: the window is this test's own, on GTK's thread.
    unsafe { window.destroy() };
}

pub(super) fn block<T>(future: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut future = Box::pin(future);
        loop {
            match tokio::time::timeout(Duration::from_millis(5), &mut future).await {
                Ok(out) => return out,
                Err(_) => pump(),
            }
        }
    })
}

#[test]
#[ignore = "requires a GTK display and WebKitGTK"]
fn an_agent_waits_for_a_page_reads_what_it_logged_and_photographs_it_though_it_is_not_shown() {
    waits_reads_logs_and_photographs(TestContext::new);
}

pub(super) fn waits_reads_logs_and_photographs(context: impl FnOnce(PathBuf) -> TestContext) {
    gtk::init().unwrap();
    let site = Site::start();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(800, 500);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = gtk::DrawingArea::new();
    host.pack_start(&page, true, true, 0);
    window.add(&host);
    let layer = crate::native_layer::Layer::over(&page).unwrap();
    let data = tempfile::tempdir().unwrap();
    let context = context(data.path().join("profile"));
    let ready = Rc::new(Cell::new(false));
    let view = context.page(
        &layer,
        PageStart {
            url: format!("{}/one", site.url),
            scripts: vec![include_str!(
                "../../../window-shared/assets/js/browser-agent.js"
            )],
        },
        PageEvents {
            load: sets(&ready),
            ..Default::default()
        },
    );
    view.set_bounds([0.0, 0.0, 800.0, 500.0]);
    view.set_visible(true);
    window.show_all();
    let start = Instant::now();
    while !ready.get() {
        pump();
        assert!(start.elapsed() < Duration::from_secs(15), "no load");
    }
    let said = |js: &str| -> serde_json::Value {
        let text = value(&*view, js);
        serde_json::from_str(text.as_str().unwrap()).unwrap()
    };

    // As an agent asks, whoever keeps the log.
    let ask = |command| block(agent::in_place(&*view, &command)).unwrap();
    let console = |limit| ask(BrowserCommand::Console { limit: Some(limit) });

    // Chromium itself has something to say of a password outside a form.
    let own = console(500);
    let own = own["total"].as_u64().unwrap();

    // What the page logs is kept, in order, with its level.
    value(
        &*view,
        "console.log('hello', {a: 1}); console.warn('careful'); console.error(new Error('boom').message); 1",
    );
    let logged = console(3);
    let entries = logged["entries"].as_array().unwrap();
    assert_eq!(logged["total"], own + 3, "{logged}");
    assert_eq!(
        entries[0],
        serde_json::json!({"level": "log", "text": "hello {\"a\":1}"})
    );
    assert_eq!(entries[1]["level"], "warning");
    assert_eq!(entries[2]["text"], "boom");
    // Only the latest entries are given.
    assert_eq!(console(1)["entries"][0]["text"], "boom");
    assert_eq!(console(1)["total"], own + 3);

    // The page's requests are kept with their status and kind, and no body.
    value(
        &*view,
        "fetch('/two').then(() => { window.fetched = true; }); 1",
    );
    let start = Instant::now();
    while value(&*view, "window.fetched === true") != true {
        pump();
        assert!(start.elapsed() < Duration::from_secs(15), "no fetch");
    }
    let requests = ask(BrowserCommand::Network { limit: Some(50) });
    let entries = requests["entries"].as_array().unwrap();
    let document = &entries[0];
    assert_eq!(document["method"], "GET");
    assert!(
        document["url"].as_str().unwrap().ends_with("/one"),
        "{document}"
    );
    let fetched = entries
        .iter()
        .find(|entry| entry["url"].as_str().unwrap().ends_with("/two"))
        .unwrap_or_else(|| panic!("no /two in {requests}"));
    assert_eq!(fetched["status"], 200);
    assert_eq!(fetched["mimeType"], "text/html");

    // A stopped capture keeps what it has; a started one begins afresh.
    assert_eq!(ask(BrowserCommand::CaptureStop)["capturing"], false);
    value(&*view, "console.log('after stop'); 1");
    assert_eq!(console(10)["total"], own + 3);
    assert_eq!(ask(BrowserCommand::CaptureStart)["capturing"], true);
    assert_eq!(console(10)["total"], 0);

    // A wait looks at what the page shows, and never at what a field holds.
    let check = |wanted: serde_json::Value| {
        said(&format!("window.tsumugiAgent.check({wanted})"))["met"].clone()
    };
    assert_eq!(check(serde_json::json!({"text": "BROWSER_FIXTURE"})), true);
    assert_eq!(check(serde_json::json!({"text": "private-secret"})), false);
    assert_eq!(check(serde_json::json!({"text": "Save"})), true);
    assert_eq!(check(serde_json::json!({"selector": "#save"})), true);
    assert_eq!(
        check(serde_json::json!({"selector": "#save", "state": "hidden"})),
        false
    );
    assert_eq!(check(serde_json::json!({"selector": "#absent"})), false);
    assert_eq!(
        check(serde_json::json!({"selector": "#absent", "state": "hidden"})),
        true
    );
    assert_eq!(check(serde_json::json!({"load": "load"})), true);
    assert_eq!(check(serde_json::json!({"load": "domcontentloaded"})), true);
    assert!(said("window.tsumugiAgent.check({selector: '!!'})")["error"].is_string());
    // A page that has made no request for half a second is idle.
    let start = Instant::now();
    while check(serde_json::json!({"load": "networkidle"})) != true {
        pump();
        assert!(start.elapsed() < Duration::from_secs(15), "never idle");
    }

    // The whole page is taller than the part in view.
    value(&*view, "document.body.style.height = '3000px'; 1");
    let size = said("window.tsumugiAgent.size()");
    assert!(size["height"].as_f64().unwrap() >= 3000.0, "{size}");
    let url = view.url().unwrap();
    let shown = block(capture::page(&*view, &url)).unwrap().0;
    let whole = block(capture::whole(
        &*view,
        &url,
        [
            size["width"].as_f64().unwrap(),
            size["height"].as_f64().unwrap(),
        ],
    ))
    .unwrap();
    assert!(
        whole.height() > shown.height() * 2,
        "{} {}",
        whole.height(),
        shown.height()
    );
    let jpeg = capture::encode_as(&whole, tsumugi_protocol::ImageFormat::Jpeg).unwrap();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);

    // The page is a PDF.
    let pdf = block(capture::pdf(&*view)).unwrap();
    assert_eq!(&pdf[..5], b"%PDF-", "{:?}", &pdf[..pdf.len().min(16)]);

    // A page that is not shown can still be photographed and exported.
    view.set_visible(false);
    pump();
    wait_until("the page does not know that it is hidden", || {
        value(&*view, "document.visibilityState") == "hidden"
    });
    let hidden = block(capture::page(&*view, &url));
    let hidden_whole = block(capture::whole(&*view, &url, [800.0, 3000.0]));
    let hidden_pdf = block(capture::pdf(&*view));
    assert!(hidden.is_ok(), "hidden screenshot: {:?}", hidden.err());
    assert!(
        hidden_whole.is_ok(),
        "hidden full: {:?}",
        hidden_whole.err()
    );
    assert!(hidden_pdf.is_ok(), "hidden pdf: {:?}", hidden_pdf.err());
    let hidden = hidden.unwrap().0.to_rgba8();
    assert!(
        hidden
            .pixels()
            .any(|p| p.0 != [0, 0, 0, 0] && p != hidden.get_pixel(0, 0)),
        "the hidden page's picture is blank"
    );
    view.set_visible(true);
    wait_until("the page does not know that it is shown", || {
        value(&*view, "document.visibilityState") == "visible"
    });
    drop(view);
    // SAFETY: this test owns the GTK window and every child on this thread.
    unsafe {
        window.destroy();
    }
}

#[test]
#[ignore = "requires a GTK display and WebKitGTK"]
fn bulk_issues_click_and_dismiss_return_to_the_list_keys() {
    gtk::init().unwrap();
    let data = tempfile::tempdir().unwrap();
    let mut context = WebContext::new(Some(data.path().to_path_buf()));
    let window = gtk::OffscreenWindow::new();
    window.set_default_size(400, 300);
    let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.add(&host);
    let ready = Rc::new(Cell::new(false));
    let loaded = ready.clone();
    let html = format!(
        "<!doctype html>
         <textarea id='tsumugi-keys' data-takes-text='no'></textarea>
         <input type='checkbox' id='tree-check' tabindex='-1' data-tree-issue-checkbox>
         <div class='dialog' id='sheet'>
           <button id='local-issue-list-keys'>Issue list</button>
           <input id='local-issue-title'>
         </div>
         <div class='dialog bulk-issue-dialog' id='actions' tabindex='-1'>Issue actions</div>
         <script>
          window.received = [];
          window.dioxus = {{send: message => received.push(message)}};
          window.key = (key, code) => document.activeElement.dispatchEvent(
            new KeyboardEvent('keydown', {{key, code, bubbles: true, cancelable: true}}));
         </script><script>{}</script>",
        include_str!("../../assets/js/input.js")
    );
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(html)
        .with_on_page_load_handler(move |event, _| {
            if matches!(event, PageLoadEvent::Finished) {
                loaded.set(true);
            }
        })
        .build_gtk(&host)
        .unwrap();
    window.show_all();
    let start = Instant::now();
    while !ready.get() {
        pump();
        assert!(start.elapsed() < Duration::from_secs(15), "no load");
    }
    assert_eq!(
        window_value(
            &view,
            r#"
            document.getElementById('tree-check').focus();
            document.getElementById('tree-check').click();
            const focused = document.activeElement.id;
            key('j', 'KeyJ');
            key(' ', 'Space');
            key('*', 'Digit8');
            key('F2', 'F2');
            key('Escape', 'Escape');
            [focused, document.getElementById('tree-check').checked,
             received.filter(m => m.kind === 'text' || m.kind === 'key').map(m => m.text ?? m.key)]
        "#
        ),
        serde_json::json!(["tsumugi-keys", true, ["j", " ", "*", "F2", "Escape"]])
    );
    assert_eq!(
        window_value(
            &view,
            r#"
            received.length = 0;
            document.getElementById('local-issue-title').focus();
            const native = key('j', 'KeyJ') && key(' ', 'Space');
            [native, document.activeElement.id,
             received.filter(m => m.kind === 'text' || m.kind === 'key').length]
        "#
        ),
        serde_json::json!([true, "local-issue-title", 0])
    );
    use crate::bulk_issues::ListFocus;
    use tsumugi_core::{overlay::LocalIssues, tree::Place};

    let place = Place::at(&EnvironmentId::new("work"), "/work");
    let sheet = LocalIssues {
        place: place.clone(),
        selected: None,
        leader: false,
        attached: Vec::new(),
        editing: None,
        edit_attached: Vec::new(),
        trail: Vec::new(),
    };
    let sheet_focus = ListFocus::Sheet(place);
    assert!(sheet_focus.script(false, None).is_none());
    assert!(ListFocus::Tree.script(false, Some(&sheet)).is_none());
    for (script, expected) in [
        (
            ListFocus::Tree.script(true, None).unwrap(),
            serde_json::json!(["tsumugi-keys", ["j"]]),
        ),
        (
            sheet_focus.script(false, Some(&sheet)).unwrap(),
            serde_json::json!(["local-issue-list-keys", []]),
        ),
    ] {
        assert_eq!(
            window_value(
                &view,
                &format!(
                    r#"
                (() => {{
                    const actions = document.getElementById('actions');
                    actions.focus();
                    actions.remove();
                    {script}
                    received.length = 0;
                    key('j', 'KeyJ');
                    const focus = document.activeElement.id;
                    document.body.appendChild(actions);
                    return [focus, received.filter(m => m.kind === 'text').map(m => m.text)];
                }})()
            "#
                )
            ),
            expected
        );
    }
    assert_eq!(
        window_value(
            &view,
            &format!(
                "document.getElementById('local-issue-list-keys').remove(); {} document.activeElement.id",
                sheet_focus.script(false, Some(&sheet)).unwrap()
            )
        ),
        "local-issue-title"
    );
    drop(view);
    // SAFETY: this test owns the GTK window and every child on this thread.
    unsafe {
        window.destroy();
    }
}
