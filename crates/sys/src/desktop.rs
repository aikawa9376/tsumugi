//! Linux desktop commands take literal arguments, never shell snippets.
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn clipboard_command(wayland: bool) -> Command {
    if wayland {
        Command::new("wl-copy")
    } else {
        let mut command = Command::new("xclip");
        command.args(["-selection", "clipboard", "-in"]);
        command
    }
}

fn copy_using(text: &str, command: &mut Command) -> io::Result<()> {
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    let written = child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(text.as_bytes());
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "clipboard helper exited with {status}"
        )))
    }
}

/// Copy UTF-8 text through the current session's clipboard helper.
pub fn copy_to_clipboard(text: &str) -> io::Result<()> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty());
    copy_using(text, &mut clipboard_command(wayland))
}

/// What the clipboard holds to paste: text, or an image of a media type with
/// its bytes when it holds no text.
#[derive(Debug, PartialEq, Eq)]
pub enum Clip {
    Text(String),
    Image { mime: String, bytes: Vec<u8> },
}

/// What of the types the clipboard offers is read.
#[derive(Debug, PartialEq, Eq)]
enum Wanted<'a> {
    Text(&'a str),
    Image(&'a str),
}

/// The text types Wayland's and X11's clipboards offer, the one read first
/// first: the rest may be in another encoding.
const TEXT_TYPES: &[&str] = &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// Text when the clipboard offers it, else an image, PNG before another type.
fn wanted<'a>(types: &[&'a str]) -> Option<Wanted<'a>> {
    let offered = |t: &str| types.iter().copied().find(|o| *o == t);
    TEXT_TYPES
        .iter()
        .find_map(|t| offered(t))
        .map(Wanted::Text)
        .or_else(|| offered("image/png").map(Wanted::Image))
        .or_else(|| {
            types
                .iter()
                .copied()
                .find(|t| t.starts_with("image/"))
                .map(Wanted::Image)
        })
}

/// The command that reads the clipboard: the types it offers, or with
/// `mime` what it holds of that type.
fn paste_command(wayland: bool, mime: Option<&str>) -> Command {
    if wayland {
        let mut command = Command::new("wl-paste");
        match mime {
            // wl-paste otherwise ends text with a newline of its own.
            Some(mime) => command.args(["--no-newline", "--type", mime]),
            None => command.arg("--list-types"),
        };
        command
    } else {
        let mut command = Command::new("xclip");
        command.args(["-selection", "clipboard", "-out", "-target"]);
        command.arg(mime.unwrap_or("TARGETS"));
        command
    }
}

fn read_using(mut command: Command) -> io::Result<Vec<u8>> {
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    // Both helpers fail on a clipboard that is empty, which pastes nothing.
    Ok(if output.status.success() {
        output.stdout
    } else {
        Vec::new()
    })
}

/// What the current session's clipboard holds to paste, if anything.
pub fn read_clipboard() -> io::Result<Option<Clip>> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty());
    let types = String::from_utf8_lossy(&read_using(paste_command(wayland, None))?).into_owned();
    let types: Vec<&str> = types.lines().map(str::trim).collect();
    Ok(match wanted(&types) {
        Some(Wanted::Text(mime)) => {
            let bytes = read_using(paste_command(wayland, Some(mime)))?;
            Some(Clip::Text(String::from_utf8_lossy(&bytes).into_owned()))
        }
        Some(Wanted::Image(mime)) => Some(Clip::Image {
            mime: mime.to_string(),
            bytes: read_using(paste_command(wayland, Some(mime)))?,
        }),
        None => None,
    })
}

/// The clipboard in the forms a page chooses among, each empty when it is not
/// offered.
#[derive(Debug, Default)]
pub struct Formats {
    pub text: String,
    pub html: String,
    /// The image's type and bytes.
    pub image: Option<(String, Vec<u8>)>,
}

pub fn read_clipboard_formats() -> io::Result<Formats> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty());
    let types = String::from_utf8_lossy(&read_using(paste_command(wayland, None))?).into_owned();
    let types: Vec<&str> = types.lines().map(str::trim).collect();
    let read = |mime: &str| read_using(paste_command(wayland, Some(mime)));
    let text = |mime: &str| read(mime).map(|b| String::from_utf8_lossy(&b).into_owned());
    let plain = TEXT_TYPES.iter().find(|t| types.contains(*t));
    let images: Vec<&str> = types
        .iter()
        .copied()
        .filter(|t| t.starts_with("image/"))
        .collect();
    let image = match wanted(&images) {
        Some(Wanted::Image(mime)) => Some((mime.to_owned(), read(mime)?)),
        _ => None,
    };
    Ok(Formats {
        text: plain.map_or(Ok(String::new()), |mime| text(mime))?,
        html: if types.contains(&"text/html") {
            text("text/html")?
        } else {
            String::new()
        },
        image,
    })
}

/// Translate the window's open/reveal/edit requests to a freedesktop opener.
pub fn open_command(args: &[OsString]) -> Option<Command> {
    let target = match args {
        [how, path] if how == "-R" => Path::new(path).parent()?.as_os_str().to_owned(),
        [how, path] if how == "-t" => path.clone(),
        [target] => target.clone(),
        _ => return None,
    };
    let target = if target.to_string_lossy().starts_with('-') {
        Path::new(".").join(target).into_os_string()
    } else {
        target
    };
    let mut command = Command::new("xdg-open");
    command.arg(target);
    Some(command)
}

/// A desktop notification with literal summary and escaped body markup.
pub fn notification_command(name: &str, why: &str) -> Command {
    let body = why
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut command = Command::new("notify-send");
    command.args(["--app-name=Tsumugi", "--icon=tsumugi", "--", name, &body]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::process::Command;

    fn args(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn copying_uses_the_active_display_protocol() {
        let wayland = clipboard_command(true);
        assert_eq!(wayland.get_program(), "wl-copy");
        let x11 = clipboard_command(false);
        assert_eq!(x11.get_program(), "xclip");
        assert_eq!(args(&x11), ["-selection", "clipboard", "-in"]);
    }

    #[test]
    fn pasting_takes_text_before_an_image_and_nothing_else() {
        let wayland = ["image/png", "text/plain;charset=utf-8", "text/plain"];
        assert_eq!(
            wanted(&wayland),
            Some(Wanted::Text("text/plain;charset=utf-8"))
        );
        let x11 = ["TARGETS", "image/png", "UTF8_STRING", "STRING"];
        assert_eq!(wanted(&x11), Some(Wanted::Text("UTF8_STRING")));
        assert_eq!(wanted(&["text/plain"]), Some(Wanted::Text("text/plain")));
        assert_eq!(
            wanted(&["TARGETS", "image/jpeg", "image/png"]),
            Some(Wanted::Image("image/png"))
        );
        assert_eq!(wanted(&["image/jpeg"]), Some(Wanted::Image("image/jpeg")));
        assert_eq!(wanted(&["application/x-kde-cutselection"]), None);
        assert_eq!(wanted(&[]), None);
    }

    #[test]
    fn pasting_reads_the_clipboard_through_the_active_display_protocol() {
        let wayland = paste_command(true, None);
        assert_eq!(wayland.get_program(), "wl-paste");
        assert_eq!(args(&wayland), ["--list-types"]);
        let text = paste_command(true, Some("text/plain"));
        assert_eq!(args(&text), ["--no-newline", "--type", "text/plain"]);
        let x11 = paste_command(false, None);
        assert_eq!(x11.get_program(), "xclip");
        assert_eq!(
            args(&x11),
            ["-selection", "clipboard", "-out", "-target", "TARGETS"]
        );
        let image = paste_command(false, Some("image/png"));
        assert_eq!(
            args(&image),
            ["-selection", "clipboard", "-out", "-target", "image/png"]
        );
    }

    #[test]
    fn revealing_a_file_opens_its_parent_and_editing_opens_the_file() {
        let path = OsString::from("/tmp/日本語 folder/config.toml");
        let reveal = open_command(&["-R".into(), path.clone()]).unwrap();
        assert_eq!(reveal.get_program(), "xdg-open");
        assert_eq!(args(&reveal), ["/tmp/日本語 folder"]);
        assert_eq!(
            args(&open_command(&["-t".into(), path]).unwrap()),
            ["/tmp/日本語 folder/config.toml"]
        );
        assert!(open_command(&[]).is_none());
    }

    #[test]
    fn open_targets_are_literal_and_cannot_become_options() {
        assert_eq!(
            args(&open_command(&["-strange.pdf".into()]).unwrap()),
            ["./-strange.pdf"]
        );
        let url = "https://example.com/?q=$(touch%20/tmp/unwanted)";
        assert_eq!(args(&open_command(&[url.into()]).unwrap()), [url]);
    }

    #[test]
    fn notification_text_stays_literal_and_markup_is_escaped() {
        let command = notification_command("-dangerous", "<b>日本語</b> & waiting");
        assert_eq!(command.get_program(), "notify-send");
        assert_eq!(
            args(&command),
            [
                "--app-name=Tsumugi",
                "--icon=tsumugi",
                "--",
                "-dangerous",
                "&lt;b&gt;日本語&lt;/b&gt; &amp; waiting"
            ]
        );
    }

    #[test]
    fn a_failed_clipboard_helper_is_reported() {
        assert!(copy_using("hello", &mut Command::new("false")).is_err());
    }
}
