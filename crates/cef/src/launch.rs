//! Starting the program that runs Chromium, from the window's side.

use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{CONNECT, DATA, PROTOCOL, Runtime, SCALE, Tell};

/// How long the program is given to start. It takes less than a second, and
/// the window waits for it.
const START_WITHIN: Duration = Duration::from_secs(10);
/// How long the program running already is given to take the window on, once
/// it was asked to.
const TAKEN_ON_WITHIN: Duration = Duration::from_secs(2);

/// Start the program, drawing for a window of `scale` on `wayland` or X11, and
/// wait until Chromium runs. What it writes of itself is shown when `heard`.
pub fn start(
    runtime: &Runtime,
    data: &Path,
    scale: i32,
    wayland: bool,
    heard: bool,
) -> std::io::Result<UnixStream> {
    std::fs::create_dir_all(data)?;
    // Only this user can reach the socket in it.
    let place = tempfile::Builder::new().prefix("tsumugi-cef-").tempdir()?;
    let socket = place.path().join("window.sock");
    let listener = UnixListener::bind(&socket)?;
    listener.set_nonblocking(true)?;
    let mut child = Command::new(runtime.program())
        .arg(format!("--{CONNECT}={}", socket.display()))
        .arg(format!("--{DATA}={}", data.display()))
        .arg(format!("--{SCALE}={}", scale))
        .env("GDK_BACKEND", if wayland { "wayland" } else { "x11" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(if heard {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .spawn()?;
    let mut handed_over = None;
    let connected = accept(&listener, wayland, || {
        // One that hands the window to the program of another window ends
        // well, and that one connects.
        match child.try_wait()? {
            Some(status) if !status.success() => {
                Err(std::io::Error::other(format!("it ended with {status}")))
            }
            Some(_) if handed_over.get_or_insert_with(Instant::now).elapsed() > TAKEN_ON_WITHIN => {
                Err(ErrorKind::ConnectionRefused.into())
            }
            _ => Ok(()),
        }
    });
    if connected.is_err() {
        let _ = child.kill();
    }
    // It can outlive this window, serving another.
    std::thread::spawn(move || child.wait());
    connected
}

fn accept(
    listener: &UnixListener,
    wayland: bool,
    mut running: impl FnMut() -> std::io::Result<()>,
) -> std::io::Result<UnixStream> {
    let started = Instant::now();
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
        running()?;
        if started.elapsed() > START_WITHIN {
            return Err(ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(START_WITHIN))?;
    // The program says nothing more until it is asked for a page.
    let mut line = Vec::new();
    BufReader::with_capacity(1, &stream).read_until(b'\n', &mut line)?;
    stream.set_read_timeout(None)?;
    match serde_json::from_slice(&line) {
        Ok(Tell::Ready {
            protocol: PROTOCOL,
            wayland: backend,
        }) if backend == wayland => Ok(stream),
        Ok(Tell::Ready {
            protocol: PROTOCOL, ..
        }) => Err(std::io::Error::other(
            "Chromium is already using this data directory on the other display backend (X11 or Wayland)",
        )),
        _ => Err(std::io::Error::other(
            "it was built for another version of Tsumugi",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    fn listener() -> (tempfile::TempDir, UnixListener, PathBuf) {
        let place = tempfile::tempdir().unwrap();
        let socket = place.path().join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        (place, listener, socket)
    }

    #[test]
    fn a_program_that_ends_before_it_connects_is_not_waited_for() {
        let (_place, listener, _) = listener();
        let ended = accept(&listener, false, || Err(std::io::Error::other("it ended")));
        assert_eq!(ended.unwrap_err().to_string(), "it ended");
    }

    #[test]
    fn a_program_of_another_version_or_display_is_refused() {
        for (said, taken) in [
            (
                format!("{{\"tell\":\"ready\",\"protocol\":{PROTOCOL},\"wayland\":false}}\n"),
                true,
            ),
            // Its pages are of the other display.
            (
                format!("{{\"tell\":\"ready\",\"protocol\":{PROTOCOL},\"wayland\":true}}\n"),
                false,
            ),
            ("{\"tell\":\"ready\",\"protocol\":0}\n".into(), false),
            ("{\"tell\":\"something\"}\n".into(), false),
        ] {
            let (_place, listener, socket) = listener();
            let mut program = UnixStream::connect(socket).unwrap();
            program.write_all(said.as_bytes()).unwrap();
            assert_eq!(accept(&listener, false, || Ok(())).is_ok(), taken, "{said}");
        }
    }
}
