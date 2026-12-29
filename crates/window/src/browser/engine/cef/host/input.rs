use super::*;
use gtk::gdk::{EventMask, EventType, ModifierType as M, ScrollDirection};
use gtk::glib::Propagation::Stop;
use tsumugi_cef::{Input, Mouse};

fn modifiers(m: M) -> u32 {
    [
        (M::LOCK_MASK, 1),
        (M::SHIFT_MASK, 2),
        (M::CONTROL_MASK, 4),
        (M::MOD1_MASK, 8),
        (M::BUTTON1_MASK, 16),
        (M::BUTTON2_MASK, 32),
        (M::BUTTON3_MASK, 64),
        (M::SUPER_MASK, 128),
        (M::MOD2_MASK, 256),
    ]
    .into_iter()
    .filter(|(mask, _)| m.contains(*mask))
    .map(|(_, flag)| flag)
    .sum()
}

fn wheel(direction: ScrollDirection, delta: (f64, f64)) -> [i32; 2] {
    use ScrollDirection::*;
    match direction {
        Up => [0, 120],
        Down => [0, -120],
        Left => [120, 0],
        Right => [-120, 0],
        _ => [delta.0, delta.1].map(|d| (-120. * d).round() as i32),
    }
}

fn virtual_key(symbol: u32) -> i32 {
    match symbol {
        97..=122 => symbol as i32 - 32,
        48..=57 | 65..=90 | 32 => symbol as i32,
        0xff08 => 8,
        0xff09 | 0xfe20 => 9,
        0xff0d | 0xff8d => 13,
        0xffe1 | 0xffe2 => 16,
        0xffe3 | 0xffe4 => 17,
        0xffe9 | 0xffea => 18,
        0xff13 => 19,
        0xffe5 => 20,
        0xff1b => 27,
        0xff55 => 33,
        0xff56 => 34,
        0xff57 => 35,
        0xff50 => 36,
        0xff51..=0xff54 => 37 + (symbol - 0xff51) as i32,
        0xff63 => 45,
        0xff67 => 93,
        0xffff => 46,
        0xffeb => 91,
        0xffec => 92,
        0xffb0..=0xffb9 => 96 + (symbol - 0xffb0) as i32,
        0xffaa..=0xffaf => 106 + (symbol - 0xffaa) as i32,
        0xffbe..=0xffd5 => 112 + (symbol - 0xffbe) as i32,
        59 | 58 => 186,
        61 | 43 => 187,
        44 | 60 => 188,
        45 | 95 => 189,
        46 | 62 => 190,
        47 | 63 => 191,
        96 | 126 => 192,
        91 | 123 => 219,
        92 | 124 => 220,
        93 | 125 => 221,
        39 | 34 => 222,
        41 => 48,
        33 => 49,
        64 => 50,
        35 => 51,
        36 => 52,
        37 => 53,
        94 => 54,
        38 => 55,
        42 => 56,
        40 => 57,
        _ => 0,
    }
}

impl Keys {
    pub(super) fn input(&self, event: Input) {
        self.ask(|page| Ask::Input { page, event })
    }
    fn mouse(&self, (x, y): (f64, f64), state: M, action: Mouse) {
        let mut at = [x.floor() as i32, y.floor() as i32];
        if let Some(([left, top, w, h], [x, y])) = self.popup.get()
            && (0..w).contains(&(at[0] - x))
            && (0..h).contains(&(at[1] - y))
        {
            at[0] += left - x;
            at[1] += top - y;
        }
        self.input(Input::Mouse {
            at,
            modifiers: modifiers(state),
            action,
        });
    }
}

pub(super) fn listen(area: &gtk::DrawingArea, keys: &Rc<Keys>) -> gtk::IMMulticontext {
    let im = gtk::IMMulticontext::new();
    im.set_client_window(area.window().as_ref());
    let context = im.clone();
    area.connect_unrealize(move |_| context.set_client_window(None));
    let context = im.clone();
    area.connect_realize(move |area| context.set_client_window(area.window().as_ref()));
    let target = keys.clone();
    im.connect_preedit_changed(move |im| {
        let (text, _, position) = im.preedit_string();
        target.input(Input::Preedit {
            caret: caret(&text, position),
            text: text.to_string(),
        });
    });
    let target = keys.clone();
    let committed = Rc::new(Cell::new(None));
    let sent = committed.clone();
    let filtering = Rc::new(RefCell::new(None::<String>));
    let current = filtering.clone();

    im.connect_commit(move |_, text| {
        // The simple GTK context commits ordinary keys synchronously. Let
        // Chromium see those as keys so page shortcuts still fire.
        if current.borrow().as_deref() == Some(text) {
            sent.set(Some(true));
            return;
        }
        sent.set(Some(false));
        current.borrow_mut().take();
        target.input(Input::Commit(text.into()));
    });
    area.add_events(
        EventMask::BUTTON_PRESS_MASK
            | EventMask::BUTTON_RELEASE_MASK
            | EventMask::POINTER_MOTION_MASK
            | EventMask::LEAVE_NOTIFY_MASK
            | EventMask::SCROLL_MASK
            | EventMask::SMOOTH_SCROLL_MASK
            | EventMask::FOCUS_CHANGE_MASK
            | EventMask::KEY_PRESS_MASK
            | EventMask::KEY_RELEASE_MASK,
    );
    let target = keys.clone();
    let context = im.clone();
    area.connect_focus_in_event(move |_, _| {
        target.give(true);
        context.focus_in();
        gtk::glib::Propagation::Proceed
    });
    let target = keys.clone();
    let context = im.clone();
    area.connect_focus_out_event(move |_, _| {
        context.reset();
        context.focus_out();
        target.give(false);
        gtk::glib::Propagation::Proceed
    });
    // Chromium asks for a menu after GTK has finished dispatching the
    // press. Wayland needs that press to authorize the popup grab.
    let target = keys.clone();
    area.connect_event(move |_, event| {
        if matches!(
            event.event_type(),
            EventType::ButtonPress | EventType::KeyPress
        ) {
            target.menu_trigger.replace(Some(event.clone()));
        }
        gtk::glib::Propagation::Proceed
    });
    let count = Rc::new(RefCell::new(Clicks::default()));
    let (interval, distance) = area.settings().map_or((250, 5.), |s| {
        (
            s.gtk_double_click_time() as u32,
            f64::from(s.gtk_double_click_distance()),
        )
    });
    for up in [false, true] {
        let target = keys.clone();
        let clicks = count.clone();
        let button = move |area: &gtk::DrawingArea, e: &gtk::gdk::EventButton| {
            if !up {
                // GDK follows the ordinary press with another notification
                // for a double or triple click. CEF needs one press per click.
                if e.event_type() != EventType::ButtonPress {
                    return Stop;
                }
                area.grab_focus();
                clicks
                    .borrow_mut()
                    .press(e.button(), e.time(), e.position(), interval, distance);
            }
            target.mouse(
                e.position(),
                e.state(),
                Mouse::Click {
                    button: e.button(),
                    up,
                    count: clicks.borrow().count.max(1),
                },
            );
            Stop
        };
        if up {
            area.connect_button_release_event(button);
        } else {
            area.connect_button_press_event(button);
        }
        let target = keys.clone();
        let context = im.clone();
        let current = filtering.clone();

        let sent = committed.clone();
        let key = move |_: &gtk::DrawingArea, e: &gtk::gdk::EventKey| {
            let symbol = e.keyval();
            let code = virtual_key(*symbol);
            if !up
                && ((code == 86 && e.state().contains(M::CONTROL_MASK))
                    || (code == 45
                        && e.state().contains(M::SHIFT_MASK)
                        && !e.state().contains(M::CONTROL_MASK)))
                && !e.state().intersects(M::MOD1_MASK | M::SUPER_MASK)
            {
                target.paste(code == 86 && e.state().contains(M::SHIFT_MASK));
                return Stop;
            }
            let text: String = match code {
                13 => "\r".into(),
                _ => symbol
                    .to_unicode()
                    .filter(|c| !c.is_control())
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
            };
            if !up && !text.is_empty() && context.preedit_string().0.is_empty() {
                current.replace(Some(text.clone()));
            }
            sent.set(None);
            let filtered = context.filter_keypress(e);
            current.take();
            if !sent.take().unwrap_or(!filtered) {
                return Stop;
            }
            target.input(Input::Key {
                up,
                modifiers: modifiers(e.state()),
                native: e.hardware_keycode().into(),
                code,
                text,
            });
            Stop
        };
        if up {
            area.connect_key_release_event(key);
        } else {
            area.connect_key_press_event(key);
        }
    }
    let target = keys.clone();
    area.connect_motion_notify_event(move |_, e| {
        target.mouse(e.position(), e.state(), Mouse::Move { leave: false });
        Stop
    });
    let target = keys.clone();
    area.connect_leave_notify_event(move |_, e| {
        target.mouse(e.position(), e.state(), Mouse::Move { leave: true });
        Stop
    });
    let target = keys.clone();
    area.connect_scroll_event(move |_, e| {
        target.mouse(
            e.position(),
            e.state(),
            Mouse::Wheel(wheel(e.direction(), e.delta())),
        );
        Stop
    });
    im
}

fn caret(text: &str, position: i32) -> u32 {
    text.chars()
        .take(position.max(0) as usize)
        .map(char::len_utf16)
        .sum::<usize>() as u32
}

#[test]
fn ime_offsets_count_surrogate_pairs_twice() {
    assert_eq!(caret("あ𠮷い", 2), 3);
    assert_eq!(caret("あ", -1), 0);
}

impl Keys {
    pub(super) fn paste(&self, plain_only: bool) {
        let Some((link, page)) = self.page.borrow().clone() else {
            return;
        };
        use gtk::gdk;
        use std::sync::atomic::{AtomicU64, Ordering};
        use tsumugi_cef::pictures::{LIMIT, paste};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.input(Input::BeginPaste(id));
        let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
        clipboard.request_text(move |clipboard, text| {
            let text = text.unwrap_or_default();
            if text.len() > LIMIT {
                return;
            }
            let text = text.to_owned();
            let send = move |html: &str, png: &[u8]| {
                if let Some(link) = link.upgrade()
                    && let Ok((ask, file)) = paste(page, id, &text, html, png)
                {
                    link.paste(&ask, &file);
                }
            };
            if plain_only {
                send("", &[]);
                return;
            }
            clipboard.request_contents(
                &gdk::Atom::intern("text/html"),
                move |clipboard, selection| {
                    if selection.length() > LIMIT as i32 {
                        send("", &[]);
                        return;
                    }
                    let html = if selection.length() > 0 {
                        selection.data()
                    } else {
                        Vec::new()
                    };
                    request_png(clipboard, move |png| {
                        let html = std::str::from_utf8(&html)
                            .unwrap_or_default()
                            .trim_end_matches('\0');
                        send(html, png);
                    });
                },
            );
        });
    }
}

fn request_png(clipboard: &gtk::Clipboard, send: impl FnOnce(&[u8]) + 'static) {
    use gtk::{gdk, gio};
    use tsumugi_cef::pictures::LIMIT;
    // Screenshots already offered as PNG need no GTK-thread decode.
    clipboard.request_contents(
        &gdk::Atom::intern("image/png"),
        move |clipboard, selection| match selection.length() {
            n if n > LIMIT as i32 => send(&[]),
            n if n > 0 => send(&selection.data()),
            _ => clipboard.request_image(move |_, image| {
                let Some(image) = image else { return send(&[]) };
                let stream = gio::MemoryOutputStream::new_resizable();
                let output = stream.clone();
                image.save_to_streamv_async(
                    &stream,
                    "png",
                    &[],
                    gio::Cancellable::NONE,
                    move |result| {
                        if result.is_ok() && output.close(gio::Cancellable::NONE).is_ok() {
                            send(&output.steal_as_bytes());
                        } else {
                            send(&[]);
                        }
                    },
                );
            }),
        },
    );
}

#[test]
fn repeated_clicks_count_once_per_press_and_reset_on_motion_or_delay() {
    let mut clicks = Clicks::default();
    assert_eq!(clicks.press(1, 100, (10., 10.), 250, 4.), 1);
    assert_eq!(clicks.press(1, 150, (12., 9.), 250, 4.), 2);
    assert_eq!(clicks.press(1, 200, (12., 9.), 250, 4.), 3);
    assert_eq!(clicks.press(1, 210, (12., 9.), 250, 4.), 1);
    assert_eq!(clicks.press(1, 510, (12., 9.), 250, 4.), 1);
    assert_eq!(clicks.press(1, 511, (12., 20.), 250, 4.), 1);
    assert_eq!(clicks.press(3, 512, (12., 20.), 250, 4.), 1);
}

#[derive(Default)]
struct Clicks {
    button: u32,
    time: u32,
    position: (f64, f64),
    count: i32,
}
impl Clicks {
    fn press(
        &mut self,
        button: u32,
        time: u32,
        position: (f64, f64),
        interval: u32,
        distance: f64,
    ) -> i32 {
        let repeated = self.button == button
            && self.count < 3
            && time.wrapping_sub(self.time) <= interval
            && (position.0 - self.position.0).abs() <= distance
            && (position.1 - self.position.1).abs() <= distance;
        let count = if repeated { self.count + 1 } else { 1 };
        *self = Self {
            button,
            time,
            position,
            count,
        };
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_and_shift_f10_reach_chromium_as_context_menu_keys() {
        assert_eq!(virtual_key(0xff67), 93);
        assert_eq!(virtual_key(0xffc7), 121);
        assert_eq!(modifiers(M::SHIFT_MASK), 2);
    }

    #[test]
    fn shortcut_codes_follow_the_key_even_when_shift_changes_its_text() {
        assert_eq!(virtual_key(0x71), 81);
        assert_eq!(virtual_key(0x51), 81);
        assert_eq!(virtual_key(0x2b), 187);
        assert_eq!(virtual_key(0xff51), 37);
        assert_eq!(virtual_key(0xffbe), 112);
    }
    #[test]
    fn wheel_steps_and_smooth_motion_have_the_same_direction() {
        assert_eq!(wheel(ScrollDirection::Down, (0., 0.)), [0, -120]);
        assert_eq!(wheel(ScrollDirection::Smooth, (0.5, -0.25)), [-60, 30]);
    }

    #[test]
    #[ignore = "requires Wayland and CEF_PATH"]
    fn chromium_pastes_desktop_formats_into_the_focused_frame() {
        use crate::browser::{
            engine::{PageEvents, PageStart, testing::TestContext},
            native_tests::pump,
        };
        use gtk::{
            gdk,
            gdk_pixbuf::{Colorspace, Pixbuf},
        };
        gtk::init().unwrap();
        if gdk::Display::default().unwrap().type_().name() != "GdkWaylandDisplay" {
            return;
        }
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_default_size(800, 500);
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let canvas = gtk::DrawingArea::new();
        parent.pack_start(&canvas, true, true, 0);
        window.add(&parent);
        let layer = crate::native_layer::Layer::over(&canvas).unwrap();
        window.show_all();
        let data = tempfile::tempdir().unwrap();
        let body = r#"<input><textarea></textarea><div contenteditable></div><iframe srcdoc="<input>"></iframe>
    <script>
    onload = () => {
      const sub = frames[0].document;
      for (const doc of [document, sub]) doc.onpaste = e => {
        e.preventDefault();
        const d = e.clipboardData;
        ipc.postMessage([e.target === target, e.isTrusted,
          [d.getData('text/plain'), d.getData('text/html').includes('rich') && 'html', d.files[0]?.type].filter(Boolean).join('+')].join('/'));
      };
      const fields = [...document.querySelectorAll('input,textarea,div'), sub.querySelector('input')];
      window.choose = i => { window.target = fields[i]; target.focus(); ipc.postMessage('focused'); };
      ipc.postMessage('ready');
    };
    </script>"#;
        // Chromium refuses its clipboard to a page of a file.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 4096]);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let [context] = TestContext::chromium([data.path().join("profile")]);
        let (tx, rx) = std::sync::mpsc::channel();
        let view = context.page(
            &layer,
            PageStart {
                url,
                scripts: vec![],
            },
            PageEvents {
                message: Box::new(move |s| {
                    let _ = tx.send(s);
                }),
                ..Default::default()
            },
        );
        view.set_bounds([0., 0., 640., 400.]);
        view.set_visible(true);
        let expect = |want: &str| {
            let start = Instant::now();
            loop {
                pump();
                if let Ok(s) = rx.try_recv() {
                    assert_eq!(s, want);
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(10), "missing {want}");
            }
        };
        expect("ready");
        let area = view.test_area().unwrap();
        area.grab_focus();
        let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
        let image = Pixbuf::new(Colorspace::Rgb, true, 8, 2, 2).unwrap();
        image.fill(0xff0000ff);
        for i in 0..4 {
            view.evaluate_script(&format!("choose({i})")).unwrap();
            expect("focused");
            for kind in ["plain", "html", "image/png", "html+image/png"] {
                match kind {
                    "plain" => clipboard.set_text(kind),
                    "html" => assert!(clipboard.set_with_data(
                        &[gtk::TargetEntry::new(
                            "text/html",
                            gtk::TargetFlags::empty(),
                            0
                        )],
                        |_, s, _| s.set(&gdk::Atom::intern("text/html"), 8, b"<b>rich</b>")
                    )),
                    "image/png" => clipboard.set_image(&image),
                    _ => {
                        let png = image.clone();
                        assert!(clipboard.set_with_data(
                            &[
                                gtk::TargetEntry::new("text/html", gtk::TargetFlags::empty(), 0),
                                gtk::TargetEntry::new("image/png", gtk::TargetFlags::empty(), 1),
                            ],
                            move |_, s, format| {
                                if format == 0 {
                                    s.set(&gdk::Atom::intern("text/html"), 8, b"<b>rich</b>");
                                } else {
                                    assert!(s.set_pixbuf(&png));
                                }
                            }
                        ));
                    }
                }
                let mut e = gdk::Event::new(EventType::KeyPress);
                let raw = e.downcast_mut::<gdk::EventKey>().unwrap().as_mut();
                raw.window = area.window().unwrap().to_glib_full();
                raw.keyval = if i % 2 == 0 { 118 } else { 0xff63 };
                raw.state = if i % 2 == 0 {
                    M::CONTROL_MASK
                } else {
                    M::SHIFT_MASK
                }
                .bits();
                area.event(&e);
                expect(&format!("true/true/{kind}"));
            }
        }
    }
}
