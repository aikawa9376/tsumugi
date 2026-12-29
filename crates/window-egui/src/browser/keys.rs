//! What Chromium calls the keys, buttons and modifiers egui tells of.
use eframe::egui::{Key, Modifiers, PointerButton};

pub const CTRL: u32 = 4;

pub fn modifiers(m: Modifiers) -> u32 {
    [(m.shift, 2), (m.ctrl, CTRL), (m.alt, 8), (m.mac_cmd, 128)]
        .into_iter()
        .filter_map(|(on, flag)| on.then_some(flag))
        .sum()
}

/// The number of a button and the flag that it is held.
pub fn button(b: PointerButton) -> (u32, u32) {
    match b {
        PointerButton::Primary => (1, 16),
        PointerButton::Middle => (2, 32),
        PointerButton::Secondary => (3, 64),
        PointerButton::Extra1 => (8, 0),
        PointerButton::Extra2 => (9, 0),
    }
}

/// The Windows code of the key, by which pages know their shortcuts.
pub fn code(key: Key) -> i32 {
    use Key::*;
    match key {
        Backspace => 8,
        Tab => 9,
        Enter => 13,
        ShiftLeft | ShiftRight => 16,
        ControlLeft | ControlRight => 17,
        AltLeft | AltRight => 18,
        SuperLeft => 91,
        SuperRight => 92,
        Escape => 27,
        Space => 32,
        PageUp => 33,
        PageDown => 34,
        End => 35,
        Home => 36,
        ArrowLeft => 37,
        ArrowUp => 38,
        ArrowRight => 39,
        ArrowDown => 40,
        Insert => 45,
        Delete => 46,
        Semicolon | Colon => 186,
        Equals | Plus => 187,
        Comma => 188,
        Minus => 189,
        Period => 190,
        Slash | Questionmark => 191,
        Backtick => 192,
        OpenBracket | OpenCurlyBracket => 219,
        Backslash | Pipe => 220,
        CloseBracket | CloseCurlyBracket => 221,
        Quote => 222,
        Exclamationmark => 49,
        _ => named(key.name()),
    }
}

fn named(name: &str) -> i32 {
    match name.as_bytes() {
        [one] if one.is_ascii_alphanumeric() => one.to_ascii_uppercase().into(),
        [b'F', rest @ ..] => std::str::from_utf8(rest)
            .ok()
            .and_then(|n| n.parse::<i32>().ok())
            .map_or(0, |n| 111 + n),
        _ => 0,
    }
}

/// The code the keyboard itself gives the key at that place, which pages
/// read as `code`.
pub fn native(key: Key) -> i32 {
    use Key::*;
    let row = |keys: &str, first: i32| {
        let name = key.name();
        (name.len() == 1)
            .then(|| keys.find(name))
            .flatten()
            .map(|at| first + at as i32)
    };
    match key {
        Escape => 9,
        Minus => 20,
        Equals => 21,
        Backspace => 22,
        Tab => 23,
        OpenBracket => 34,
        CloseBracket => 35,
        Enter => 36,
        ShiftLeft => 50,
        ShiftRight => 62,
        ControlLeft => 37,
        ControlRight => 105,
        AltLeft => 64,
        AltRight => 108,
        SuperLeft => 133,
        SuperRight => 134,
        Semicolon => 47,
        Quote => 48,
        Backtick => 49,
        Backslash => 51,
        Comma => 59,
        Period => 60,
        Slash => 61,
        Space => 65,
        F11 => 95,
        F12 => 96,
        Home => 110,
        ArrowUp => 111,
        PageUp => 112,
        ArrowLeft => 113,
        ArrowRight => 114,
        End => 115,
        ArrowDown => 116,
        PageDown => 117,
        Insert => 118,
        Delete => 119,
        _ => row("1234567890", 10)
            .or_else(|| row("QWERTYUIOP", 24))
            .or_else(|| row("ASDFGHJKL", 38))
            .or_else(|| row("ZXCVBNM", 52))
            .unwrap_or_else(|| match named(key.name()) {
                f @ 112..=121 => 67 + f - 112,
                _ => 0,
            }),
    }
}

/// How many times the button was pressed in the same place, for selecting by
/// words and lines.
#[derive(Default)]
pub struct Clicks {
    button: u32,
    at: f64,
    place: [i32; 2],
    pub count: i32,
}

impl Clicks {
    pub fn press(&mut self, button: u32, at: f64, place: [i32; 2]) -> i32 {
        let near = (0..2).all(|i| (self.place[i] - place[i]).abs() <= 5);
        let again = self.button == button && self.count < 3 && at - self.at <= 0.4 && near;
        *self = Self {
            button,
            at,
            place,
            count: if again { self.count + 1 } else { 1 },
        };
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_goes_by_the_key_and_a_game_by_its_place() {
        assert_eq!((code(Key::A), native(Key::A)), (65, 38));
        assert_eq!((code(Key::Num1), native(Key::Num1)), (49, 10));
        assert_eq!((code(Key::F5), native(Key::F5)), (116, 71));
        assert_eq!((code(Key::F12), native(Key::F12)), (123, 96));
        assert_eq!((code(Key::ArrowUp), native(Key::ArrowUp)), (38, 111));
        assert_eq!(code(Key::Plus), 187);
    }

    #[test]
    fn clicks_in_one_place_count_to_three() {
        let mut clicks = Clicks::default();
        let counts: Vec<_> = [0.0, 0.1, 0.2, 0.3]
            .map(|at| clicks.press(1, at, [5, 5]))
            .into();
        assert_eq!(counts, [1, 2, 3, 1]);
        assert_eq!(clicks.press(1, 0.35, [50, 5]), 1);
        assert_eq!(clicks.press(1, 2.0, [50, 5]), 1);
    }
}
