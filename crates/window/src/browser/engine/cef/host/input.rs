#[cfg(test)]
mod tests {
    use super::*;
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
}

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
    fn input(&self, event: Input) {
        self.ask(|page| Ask::Input { page, event })
    }
    fn mouse(&self, (x, y): (f64, f64), state: M, action: Mouse) {
        self.input(Input::Mouse {
            at: [x.floor() as i32, y.floor() as i32],
            modifiers: modifiers(state),
            action,
        });
    }
}

pub(super) fn listen(area: &gtk::DrawingArea, keys: &Rc<Keys>) {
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
    area.connect_focus_in_event(move |_, _| {
        target.give(true);
        gtk::glib::Propagation::Proceed
    });
    let target = keys.clone();
    area.connect_focus_out_event(move |_, _| {
        target.give(false);
        gtk::glib::Propagation::Proceed
    });
    let count = Rc::new(Cell::new(1));
    for up in [false, true] {
        let target = keys.clone();
        let clicks = count.clone();
        let button = move |area: &gtk::DrawingArea, e: &gtk::gdk::EventButton| {
            if !up {
                area.grab_focus();
                clicks.set(match e.event_type() {
                    EventType::DoubleButtonPress => 2,
                    EventType::TripleButtonPress => 3,
                    _ => 1,
                });
            }
            target.mouse(
                e.position(),
                e.state(),
                Mouse::Click {
                    button: e.button(),
                    up,
                    count: clicks.get(),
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
        let key = move |_: &gtk::DrawingArea, e: &gtk::gdk::EventKey| {
            let symbol = e.keyval();
            let code = virtual_key(*symbol);
            let text = match code {
                13 => "\r".into(),
                _ => symbol
                    .to_unicode()
                    .filter(|c| !c.is_control())
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
            };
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
}

#[test]
fn ime_offsets_count_surrogate_pairs_twice(){
 assert_eq!(caret("あ𠮷い",2),3);
 assert_eq!(caret("あ",-1),0);
}
