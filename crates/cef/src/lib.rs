//! What the window and the program that draws its browser pages in Chromium
//! say to each other, and where the window finds that program.
//!
//! Each side writes messages as lines of JSON to one socket. The window
//! listens on it and starts the program with its address; the program
//! connects and says it is ready. A window's pages end with its connection.

#[cfg(target_os = "linux")]
pub mod launch;
#[cfg(target_os = "linux")]
pub mod pictures;
mod runtime;

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub use runtime::{PROGRAM, Runtime, find};

/// Raised with every change to the messages: a program of another build is
/// refused rather than misunderstood.
pub const PROTOCOL: u32 = 5;

/// The option naming the socket to connect to.
pub const CONNECT: &str = "tsumugi-connect";
/// The option of Chromium's own for how many device pixels a CSS pixel takes.
/// Left to itself Chromium reads the desktop's settings, and can come to
/// another number than the window its pages are in.
pub const SCALE: &str = "force-device-scale-factor";
/// The option naming the directory every profile's data is under.
pub const DATA: &str = "tsumugi-data";

/// Names a page for as long as its connection lasts. The window chooses it.
pub type PageId = u64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Input {
    BeginPaste(u64),
    Paste {
        id: u64,
        lengths: [usize; 3],
        #[serde(skip)]
        data: Vec<u8>,
    },
    Drag(Drag),
    Reply {
        id: u64,
        reply: Reply,
    },
    Preedit {
        text: String,
        caret: u32,
    },
    Commit(String),
    Mouse {
        at: [i32; 2],
        modifiers: u32,
        action: Mouse,
    },
    Key {
        up: bool,
        modifiers: u32,
        native: i32,
        code: i32,
        text: String,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Mouse {
    Move { leave: bool },
    Click { button: u32, up: bool, count: i32 },
    Wheel([i32; 2]),
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    pub text: String,
    pub url: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Drag {
    Enter(Content, [i32; 2]),
    Over([i32; 2]),
    Leave,
    Drop([i32; 2]),
    End([i32; 2], bool),
}

/// What the window asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    Input {
        page: PageId,
        event: Input,
    },
    Release {
        page: PageId,
        frame: u64,
    },
    Scale {
        page: PageId,
        scale: i32,
    },
    /// Draw a page `size` device pixels large. Zero `parent` requests pixels.
    Open {
        page: PageId,
        parent: u64,
        size: [i32; 2],
        /// The profile directory, or an empty path for a fresh memory-only context.
        profile: PathBuf,
        url: String,
        /// Run in the main frame of every document before its own.
        scripts: Vec<String>,
    },
    Load {
        page: PageId,
        url: String,
    },
    Reload {
        page: PageId,
        bypass_cache: bool,
    },
    Back {
        page: PageId,
    },
    Forward {
        page: PageId,
    },
    Resize {
        page: PageId,
        size: [i32; 2],
    },
    /// Whether the page is in view. A page is not until it is told so, and one
    /// out of view stops drawing.
    Show {
        page: PageId,
        on: bool,
    },
    /// Give the page the keys. X11 takes them away when the window takes its
    /// own input focus back.
    Focus {
        page: PageId,
        on: bool,
    },
    Run {
        page: PageId,
        script: String,
    },
    /// Run `script` and tell its result as `Evaluated` of `call`.
    Evaluate {
        page: PageId,
        call: u64,
        script: String,
    },
    /// Make a PNG of what the page shows, or of the whole document, `whole`
    /// CSS pixels large, and tell it as `Made` of `call`.
    Capture {
        page: PageId,
        call: u64,
        whole: Option<[f64; 2]>,
    },
    /// Print the page to a PDF on paper of `paper` inches, and tell it as
    /// `Made` of `call`.
    Print {
        page: PageId,
        call: u64,
        paper: [f64; 2],
    },
    /// Carry out `log` on what Chromium keeps of the page's console and
    /// requests, and tell what it gives as `Evaluated` of `call`.
    Log {
        page: PageId,
        call: u64,
        log: Log,
    },
    /// The page is told as `Closed` once its downloads have ended too.
    Close {
        page: PageId,
    },
    /// The answer to `Tell::Navigating`.
    Navigate {
        question: u64,
        allow: bool,
    },
    /// The answer to `Tell::Popup`: where to draw it, or none to refuse it.
    Popup {
        question: u64,
        place: Option<Place>,
    },
    /// The answer to `Tell::Downloading`: the file to keep it in, or none to
    /// refuse it.
    Download {
        question: u64,
        path: Option<PathBuf>,
    },
}

/// What is done with the log of a page. Each gives JSON of the form the
/// script `browser-agent.js` answers in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "log", rename_all = "snake_case")]
pub enum Log {
    /// Give the latest entries of the console, `limit` at most.
    Console { limit: Option<usize> },
    /// Give the latest requests, `limit` at most.
    Network { limit: Option<usize> },
    /// Empty the log and go on with it, or stop it.
    Capture { on: bool },
}

/// Where the window puts a popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub page: PageId,
    pub parent: u64,
    pub size: [i32; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Text(Option<String>),
    Files(Vec<String>),
    Command(Option<i32>),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Surface {
    Traverse(bool),
    Copy(String),
    Drag(Content, [i32; 2]),
    Cursor(String),
    Tooltip(String),
    Fullscreen(bool),
    Script {
        id: u64,
        origin: String,
        message: String,
        alert: bool,
        prompt: Option<String>,
    },
    Files {
        id: u64,
        title: String,
        default: String,
        folder: bool,
        save: bool,
        multiple: bool,
        filters: Vec<String>,
    },
    Menu {
        id: u64,
        at: [i32; 2],
        items: Vec<(i32, String, bool)>,
    },
    Popup(Option<[i32; 4]>),
    Caret([i32; 4]),
}

/// What the program tells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    Surface {
        page: PageId,
        event: Surface,
    },
    Picture {
        page: PageId,
        frame: u64,
        size: [i32; 2],
        popup: bool,
    },
    /// Chromium runs. Told once, before anything else.
    Ready {
        protocol: u32,
        wayland: bool,
    },
    /// The page is at `url`.
    Address {
        page: PageId,
        url: String,
    },
    Title {
        page: PageId,
        title: String,
    },
    /// May the page go to `url`? The page waits for the answer.
    Navigating {
        page: PageId,
        question: u64,
        url: String,
    },
    /// A script of `page` opens a window it will go on speaking to. The page
    /// waits for the answer.
    Popup {
        page: PageId,
        question: u64,
        url: String,
        /// The size asked for, if one was.
        size: Option<[i32; 2]>,
    },
    /// The page asked for a new window that has nothing to say back to it.
    NewWindow {
        page: PageId,
        url: String,
    },
    LoadStarted {
        page: PageId,
    },
    LoadFinished {
        page: PageId,
    },
    /// A script called `window.ipc.postMessage`.
    Message {
        page: PageId,
        text: String,
    },
    /// The JSON of what `Evaluate` gave, empty for none; `result` is none
    /// when the page could not answer.
    Evaluated {
        page: PageId,
        call: u64,
        result: Option<String>,
    },
    /// What `Capture` or `Print` made, in base64, or why it could not.
    Made {
        page: PageId,
        call: u64,
        result: Result<String, String>,
    },
    /// The page asks to download `url`, which calls the file `name`.
    /// `download` names it for as long as the program runs.
    Downloading {
        page: PageId,
        question: u64,
        download: u64,
        url: String,
        name: String,
    },
    /// The download ended, whole when `ok`.
    Downloaded {
        download: u64,
        ok: bool,
    },
    /// The page has taken the keys, as when it is clicked.
    Focused {
        page: PageId,
    },
    /// The process that runs the page ended by itself.
    Terminated {
        page: PageId,
        out_of_memory: bool,
    },
    /// The page is gone, asked to or by its own script, and its X11 window
    /// with it.
    Closed {
        page: PageId,
    },
}

/// Write `message` as one line.
pub fn write(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line)
}

/// The next message, or none once the other side has closed the socket.
pub fn read<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    if from.read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&line)?))
}

/// The messages in what has been read of a socket so far.
#[derive(Default)]
pub struct Lines(Vec<u8>);

impl Lines {
    /// Take in `bytes` and give the messages they complete, in order.
    pub fn push<T: DeserializeOwned>(&mut self, bytes: &[u8]) -> io::Result<Vec<T>> {
        // Only what is new can hold the end of a line.
        let seen = self.0.len();
        self.0.extend_from_slice(bytes);
        let Some(last) = self.0[seen..].iter().rposition(|b| *b == b'\n') else {
            return Ok(Vec::new());
        };
        let rest = self.0.split_off(seen + last + 1);
        let whole = std::mem::replace(&mut self.0, rest);
        whole
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice(line).map_err(io::Error::from))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_one_line_whatever_it_holds() {
        let ask = Ask::Run {
            page: 7,
            script: "a\nb\r\n\"日本語\"\u{2028}".into(),
        };
        let mut wire = Vec::new();
        write(&mut wire, &ask).unwrap();
        write(&mut wire, &Ask::Close { page: 7 }).unwrap();
        assert_eq!(wire.iter().filter(|b| **b == b'\n').count(), 2);
        let mut from = wire.as_slice();
        assert_eq!(read(&mut from).unwrap(), Some(ask));
        assert_eq!(read(&mut from).unwrap(), Some(Ask::Close { page: 7 }));
        assert_eq!(read::<Ask>(&mut from).unwrap(), None);
    }

    #[test]
    fn messages_are_found_however_the_socket_cuts_them() {
        let told = [
            Tell::Ready {
                protocol: PROTOCOL,
                wayland: true,
            },
            Tell::Title {
                page: 1,
                title: "つむぎ".into(),
            },
            Tell::Closed { page: 1 },
        ];
        let mut wire = Vec::new();
        for tell in &told {
            write(&mut wire, tell).unwrap();
        }
        for size in 1..=wire.len() {
            let mut lines = Lines::default();
            let heard: Vec<Tell> = wire
                .chunks(size)
                .flat_map(|bytes| lines.push(bytes).unwrap())
                .collect();
            assert_eq!(heard, told, "in pieces of {size}");
        }
    }

    #[test]
    fn what_is_not_a_message_is_an_error() {
        assert!(Lines::default().push::<Tell>(b"hello\n").is_err());
        assert!(read::<Tell>(&mut b"{\"tell\":\"unheard_of\"}\n".as_slice()).is_err());
    }
}
