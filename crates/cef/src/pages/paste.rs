use super::*;
use crate::renderer::PASTE;

pub(super) struct Pending {
    id: u64,
    pub(super) frame: String,
    payload: Option<Payload>,
}

struct Payload {
    text: String,
    html: String,
    png: Vec<u8>,
}

impl Payload {
    fn send(&self, frame: &Frame, id: u64, fallback: bool) {
        let Some(mut message) = process_message_create(Some(&CefString::from(PASTE))) else {
            return;
        };
        let Some(args) = message.argument_list() else {
            return;
        };
        args.set_string(0, Some(&CefString::from(id.to_string().as_str())));
        args.set_string(1, Some(&CefString::from(self.text.as_str())));
        args.set_string(2, Some(&CefString::from(self.html.as_str())));
        args.set_bool(3, fallback.into());
        if !self.png.is_empty() {
            let Some(mut png) = binary_value_create(Some(&self.png)) else {
                return;
            };
            if args.set_binary(4, Some(&mut png)) != 1 {
                return;
            }
        }
        frame.send_process_message(ProcessId::RENDERER, Some(&mut message));
    }
}

impl Own {
    pub(super) fn begin_paste(&self, browser: &Browser, id: u64) {
        let pending = browser.focused_frame().map(|frame| Pending {
            id,
            frame: name(&frame),
            payload: None,
        });
        self.with(|page| page.paste = pending);
        // Chromium lets a page write its clipboard for only some seconds after
        // the last key or click it saw, and the paste key is kept from it.
        if let Some(host) = browser.host() {
            for type_ in [KeyEventType::RAWKEYDOWN, KeyEventType::KEYUP] {
                host.send_key_event(Some(&KeyEvent {
                    type_,
                    windows_key_code: 0x87, // F24
                    native_key_code: 202,
                    ..Default::default()
                }));
            }
        }
    }

    pub(super) fn write_paste(
        &self,
        browser: &Browser,
        id: u64,
        [plain, rich, _]: [usize; 3],
        mut data: Vec<u8>,
    ) {
        let Some(frame) = browser.focused_frame() else {
            return;
        };
        let target = name(&frame);
        let png = data.split_off(plain + rich);
        let html = data.split_off(plain);
        let (Ok(text), Ok(html)) = (String::from_utf8(data), String::from_utf8(html)) else {
            return;
        };
        let payload = Payload { text, html, png };
        if self.with(|page| {
            page.paste
                .as_ref()
                .is_some_and(|p| p.id == id && p.frame == target && p.payload.is_none())
        }) != Some(true)
        {
            return;
        }
        // Chromium decodes and re-encodes the image before acknowledging it.
        let timeout = if payload.png.is_empty() { 1000 } else { 5000 };
        payload.send(&frame, id, false);
        self.with(|page| {
            if let Some(p) = &mut page.paste {
                p.payload = Some(payload)
            }
        });
        post_delayed_task(
            ThreadId::UI,
            Some(&mut Expired::new(self.clone(), id)),
            timeout,
        );
    }

    pub(super) fn paste_reply(&self, frame: &Frame, reply: &str) {
        let token = reply.strip_prefix('!').unwrap_or(reply);
        if let Ok(id) = token.parse() {
            self.finish_paste(id, Some(name(frame)), token == reply);
        }
    }

    fn finish_paste(&self, id: u64, from: Option<String>, written: bool) {
        let Some((browser, pending)) = self
            .with(|page| {
                let pending = page.paste.as_ref()?;
                if pending.id != id || from.as_ref().is_some_and(|f| f != &pending.frame) {
                    return None;
                }
                Some((page.browser.clone()?, page.paste.take()?))
            })
            .flatten()
        else {
            return;
        };
        let (Some(frame), Some(payload)) = (browser.focused_frame(), pending.payload) else {
            return;
        };
        if frame.is_valid() != 1 || name(&frame) != pending.frame {
            return;
        }
        if written {
            frame.paste();
        } else if !payload.png.is_empty() {
            payload.send(&frame, id, true);
        } else if !payload.text.is_empty()
            && let Some(host) = browser.host()
        {
            paint::input(&host, tsumugi_cef::Input::Commit(payload.text));
        }
    }
}

wrap_task! {
    struct Expired {
        own: Own,
        id: u64,
    }
    impl Task {
        fn execute(&self) {
            self.own.finish_paste(self.id, None, false);
        }
    }
}
