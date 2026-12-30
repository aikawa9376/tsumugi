//! Telling the user, outside the window, that a session waits on them.

/// The AppleScript that shows a notification, its words quoted so none can
/// end the string they are in.
#[cfg(any(test, target_os = "macos"))]
fn script(title: &str, subtitle: &str, body: &str) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    format!(
        "display notification {} with title {} subtitle {}",
        q(body),
        q(title),
        q(subtitle)
    )
}

/// Show a notification that the session `name` waits, for `why`, once the
/// future it gives is run.
#[cfg(target_os = "macos")]
pub fn notify_waiting(name: &str, why: &str) -> impl std::future::Future<Output = ()> + use<> {
    let mut cmd = tokio::process::Command::new("osascript");
    cmd.args(["-e", &script("Tsumugi", name, why)])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    async move {
        let _ = cmd.status().await;
    }
}

/// Nothing shown: Windows has no notification a program can show without
/// registering as an app, and the window still marks the session waiting.
#[cfg(windows)]
pub fn notify_waiting(_: &str, _: &str) -> impl std::future::Future<Output = ()> + use<> {
    std::future::ready(())
}

/// Ask the notification daemon of the Linux desktop session over its bus, so
/// that no other program needs to be installed for it.
#[cfg(target_os = "linux")]
pub fn notify_waiting(name: &str, why: &str) -> impl std::future::Future<Output = ()> + use<> {
    let (name, why) = (name.to_owned(), markup(why));
    async move {
        if let Err(error) = notify(&name, &why).await {
            tracing::warn!(%error, "desktop notification could not be delivered");
        }
    }
}

/// `text` as a notification's body, which a daemon may read as markup.
#[cfg(target_os = "linux")]
fn markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(target_os = "linux")]
async fn notify(name: &str, body: &str) -> zbus::Result<()> {
    use std::collections::HashMap;
    let bus = zbus::Connection::session().await?;
    let hints = HashMap::<&str, zbus::zvariant::Value<'_>>::new();
    let actions = Vec::<&str>::new();
    bus.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Tsumugi", 0_u32, "tsumugi", name, body, actions, hints, -1_i32,
        ),
    )
    .await?;
    Ok(())
}

#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
#[cfg(unix)]
use tsumugi_model::paths::window_socket;
/// The numbers of the windows open in `windows`, lowest first: those whose
/// socket takes a connection.
#[cfg(unix)]
pub fn open_numbers(windows: &Path) -> Vec<u32> {
    let mut numbers: Vec<u32> = std::fs::read_dir(windows)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".sock")?.parse().ok())
        .filter(|n| UnixStream::connect(window_socket(windows, *n)).is_ok())
        .collect();
    numbers.sort_unstable();
    numbers
}

/// None: no window here answers on a socket.
#[cfg(windows)]
pub fn open_numbers(_: &Path) -> Vec<u32> {
    Vec::new()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_notification_s_body_is_not_read_as_markup() {
        assert_eq!(
            markup("<b>日本語</b> & waiting"),
            "&lt;b&gt;日本語&lt;/b&gt; &amp; waiting"
        );
    }

    #[test]
    fn a_notification_s_words_cannot_break_out_of_the_script() {
        assert_eq!(
            script("Tsumugi", "say \"hi\"", "a\\b"),
            r#"display notification "a\\b" with title "Tsumugi" subtitle "say \"hi\"""#
        );
    }
}
