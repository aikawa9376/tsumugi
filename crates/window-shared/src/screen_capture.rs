//! The operating system's ways to capture what its screens show, cutting the
//! chosen part into a PNG, and recording a part for a while.

use std::future::Future;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::contact_sheet::Frames;

pub use tsumugi_core::capture::CaptureRegion;

/// Waited at least before capturing, so the menu that asked for the capture
/// is drawn away first.
pub const SETTLE: Duration = Duration::from_millis(300);

/// A frame of a recording is asked for this long after the one before.
const FRAME_EVERY: Duration = Duration::from_millis(250);

/// So many frames failing in a row end a recording.
const MOST_FAILURES: u32 = 3;

/// What selecting a part of the desktop itself came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Selected(CaptureRegion),
    Cancelled,
    /// This system offers no selection on the desktop; take the screens whole.
    Unavailable,
}

/// A part of the desktop selected and captured at once.
pub enum Shot {
    Taken(image::RgbaImage),
    Cancelled,
    /// As [`Selection::Unavailable`].
    Unavailable,
}

/// The region in slurp's `x,y WxH`; the corner may be negative, a screen to
/// the left of or above the first.
pub fn parse_region(text: &str) -> Option<CaptureRegion> {
    let (corner, size) = text.trim().split_once(' ')?;
    let (x, y) = corner.split_once(',')?;
    let (width, height) = size.split_once('x')?;
    Some(CaptureRegion {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        width: width.parse().ok()?,
        height: height.parse().ok()?,
    })
}

/// slurp exits non-zero both when it is cancelled and when it cannot work,
/// and only what it says tells the two apart.
#[cfg(any(target_os = "linux", test))]
fn selection(success: bool, stdout: &str, stderr: &str) -> Selection {
    if !success {
        return if stderr.contains("selection cancelled") {
            Selection::Cancelled
        } else {
            Selection::Unavailable
        };
    }
    if stdout.trim().is_empty() {
        return Selection::Cancelled;
    }
    match parse_region(stdout) {
        // A click without a drag.
        Some(region) if region.width.min(region.height) < tsumugi_core::capture::LEAST_DRAG => {
            Selection::Cancelled
        }
        Some(region) => Selection::Selected(region),
        None => Selection::Unavailable,
    }
}

#[cfg(target_os = "linux")]
fn installed(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// A part of the desktop selected on it with slurp, on a Wayland compositor
/// that has both slurp and grim. Dropping the future ends slurp.
#[cfg(target_os = "linux")]
pub async fn select_region() -> Result<Selection, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() || !installed("grim") {
        return Ok(Selection::Unavailable);
    }
    let out = match tokio::process::Command::new("slurp")
        .args(["-f", "%x,%y %wx%h"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Selection::Unavailable),
        Err(e) => return Err(format!("slurp: {e}")),
    };
    Ok(selection(
        out.status.success(),
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    ))
}

#[cfg(not(target_os = "linux"))]
pub async fn select_region() -> Result<Selection, String> {
    Ok(Selection::Unavailable)
}

/// Where the part to record is to be had.
pub enum ClipSelection {
    Selected(CaptureRegion),
    /// The part is chosen on this still, whose pixels are the screen's own
    /// coordinates.
    Still(image::RgbaImage),
    Cancelled,
    /// This desktop offers no way to capture a part over and over.
    Unavailable,
}

/// Where the part of the desktop to record is chosen: selected on it, or on a
/// still where it is an X server's.
#[cfg(target_os = "linux")]
pub async fn select_clip() -> Result<ClipSelection, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        let image = tokio::task::spawn_blocking(|| x11(None))
            .await
            .map_err(|e| e.to_string())??;
        return Ok(ClipSelection::Still(image));
    }
    Ok(match select_region().await? {
        Selection::Selected(region) => ClipSelection::Selected(region),
        Selection::Cancelled => ClipSelection::Cancelled,
        Selection::Unavailable => ClipSelection::Unavailable,
    })
}

#[cfg(not(target_os = "linux"))]
pub async fn select_clip() -> Result<ClipSelection, String> {
    Ok(ClipSelection::Unavailable)
}

/// The frames of a recording, and how long it took.
pub struct Recording {
    pub frames: Frames,
    pub duration: Duration,
    /// The width and height of what was captured, in pixels.
    pub source: [u32; 2],
}

/// Take a frame by `capture` over and over, never two at a time, until `stop`
/// is sent or let go, or `length` has gone by. A stop waits for no capture.
pub async fn record<C, F>(
    mut capture: C,
    mut stop: oneshot::Receiver<()>,
    length: Duration,
) -> Result<Recording, String>
where
    C: FnMut() -> F,
    F: Future<Output = Result<image::RgbaImage, String>>,
{
    let start = Instant::now();
    let end = start + length;
    let mut frames = Frames::default();
    let mut source = [0, 0];
    let mut failures = 0;
    loop {
        let asked = Instant::now();
        let frame = tokio::select! {
            biased;
            _ = &mut stop => break,
            () = tokio::time::sleep_until(end) => break,
            frame = capture() => frame,
        };
        match frame {
            Ok(image) => {
                failures = 0;
                if frames.is_empty() {
                    source = [image.width(), image.height()];
                }
                let at = asked.duration_since(start).as_millis() as u64;
                frames = tokio::task::spawn_blocking(move || {
                    frames.push(at, image);
                    frames
                })
                .await
                .map_err(|e| e.to_string())?;
            }
            Err(error) => {
                failures += 1;
                if failures == MOST_FAILURES {
                    if frames.is_empty() {
                        return Err(error);
                    }
                    break;
                }
                tracing::warn!("{error}");
            }
        }
        tokio::select! {
            biased;
            _ = &mut stop => break,
            () = tokio::time::sleep_until((asked + FRAME_EVERY).min(end)) => {}
        }
        if Instant::now() >= end {
            break;
        }
    }
    let duration = start.elapsed().min(length);
    if frames.is_empty() {
        return Err("Nothing was recorded".into());
    }
    Ok(Recording {
        frames,
        duration,
        source,
    })
}

/// What the desktop shows in `region` now.
#[cfg(target_os = "linux")]
pub async fn capture_region(region: CaptureRegion) -> Result<image::RgbaImage, String> {
    let CaptureRegion {
        x,
        y,
        width,
        height,
    } = region;
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return tokio::task::spawn_blocking(move || x11(Some(region)))
            .await
            .map_err(|e| e.to_string())?;
    }
    let geometry = format!("{x},{y} {width}x{height}");
    grim_with(&["-g", &geometry])
        .await?
        .ok_or_else(|| "grim is not installed".into())
}

#[cfg(target_os = "macos")]
pub async fn capture_region(region: CaptureRegion) -> Result<image::RgbaImage, String> {
    let CaptureRegion {
        x,
        y,
        width,
        height,
    } = region;
    let area = format!("{x},{y},{width},{height}");
    screencapture(&["-R", &area])
        .await?
        .ok_or_else(|| "screencapture wrote nothing".into())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub async fn capture_region(_region: CaptureRegion) -> Result<image::RgbaImage, String> {
    Err("Capturing the screen is not available on this system".into())
}

/// Select a part of the desktop and capture it. Dropping the future ends the
/// selection.
#[cfg(target_os = "linux")]
pub async fn capture_interactive() -> Result<Shot, String> {
    Ok(match select_region().await? {
        Selection::Selected(region) => {
            // The compositor fades slurp's dim layer out.
            tokio::time::sleep(SETTLE).await;
            match capture_region(region).await {
                Ok(image) => Shot::Taken(image),
                // A compositor grim cannot capture may still have a portal.
                Err(error) => {
                    tracing::warn!("{error}");
                    Shot::Unavailable
                }
            }
        }
        Selection::Cancelled => Shot::Cancelled,
        Selection::Unavailable => Shot::Unavailable,
    })
}

#[cfg(target_os = "macos")]
pub async fn capture_interactive() -> Result<Shot, String> {
    Ok(match screencapture(&["-i"]).await? {
        Some(image) => Shot::Taken(image),
        None => Shot::Cancelled,
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub async fn capture_interactive() -> Result<Shot, String> {
    Ok(Shot::Unavailable)
}

/// One picture by `screencapture` under `args`, none where it wrote no file,
/// as when its selection is cancelled.
#[cfg(target_os = "macos")]
async fn screencapture(args: &[&str]) -> Result<Option<image::RgbaImage>, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = dir.path().join("region.png");
    tokio::process::Command::new("/usr/sbin/screencapture")
        .args(args)
        .args(["-x", "-tpng"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .status()
        .await
        .map_err(|e| format!("screencapture: {e}"))?;
    if !file.exists() {
        return Ok(None);
    }
    image::open(&file)
        .map(|i| Some(i.into_rgba8()))
        .map_err(|e| e.to_string())
}

/// `part` of `image`, its left, top, width and height, as a PNG; what lies
/// outside the image is left out.
pub fn crop(image: &image::RgbaImage, part: [u32; 4]) -> Result<Vec<u8>, String> {
    let [left, top, width, height] = part;
    let left = left.min(image.width());
    let top = top.min(image.height());
    let width = width.min(image.width() - left);
    let height = height.min(image.height() - top);
    if width == 0 || height == 0 {
        return Err("The part chosen holds nothing of the screen".into());
    }
    let part = image::imageops::crop_imm(image, left, top, width, height).to_image();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(part)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

/// Every screen of the machine, as the system captures it: one image of all
/// of them where the system captures them together.
#[cfg(target_os = "linux")]
pub async fn screens() -> Result<Vec<image::RgbaImage>, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        let image = tokio::task::spawn_blocking(|| x11(None))
            .await
            .map_err(|e| e.to_string())??;
        return Ok(vec![image]);
    }
    // The desktop portal is how a Wayland compositor lets applications
    // capture its screens; wlroots compositors without one offer grim.
    if let Some(image) = portal().await? {
        return Ok(vec![image]);
    }
    if let Some(image) = grim().await? {
        return Ok(vec![image]);
    }
    Err(
        "This desktop lets no application capture its screens: install a desktop portal with \
         screenshots for it, or grim"
            .into(),
    )
}

#[cfg(target_os = "macos")]
pub async fn screens() -> Result<Vec<image::RgbaImage>, String> {
    // `screencapture` writes one file for each screen, as many as it is given.
    const MOST: usize = 16;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let files: Vec<_> = (0..MOST)
        .map(|n| dir.path().join(format!("{n}.png")))
        .collect();
    let status = tokio::process::Command::new("/usr/sbin/screencapture")
        .arg("-x")
        .arg("-tpng")
        .args(&files)
        .status()
        .await
        .map_err(|e| format!("screencapture: {e}"))?;
    if !status.success() {
        return Err(format!("screencapture: {status}"));
    }
    let images: Vec<_> = files
        .iter()
        .filter(|file| file.exists())
        .map(|file| {
            image::open(file)
                .map(|i| i.into_rgba8())
                .map_err(|e| e.to_string())
        })
        .collect::<Result<_, _>>()?;
    if images.is_empty() {
        // Without the screen recording permission nothing is written.
        return Err(
            "Tsumugi may not record the screen: allow it in System Settings, Privacy & Security, \
             Screen & System Audio Recording"
                .into(),
        );
    }
    Ok(images)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub async fn screens() -> Result<Vec<image::RgbaImage>, String> {
    Err("Capturing the screen is not available on this system".into())
}

/// The screens as the X server's root window shows them, or only `region` of
/// it, as far as that lies on the window.
#[cfg(target_os = "linux")]
fn x11(region: Option<CaptureRegion>) -> Result<image::RgbaImage, String> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{self, ImageFormat, ImageOrder};

    let (conn, screen_num) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let setup = conn.setup();
    let screen = setup
        .roots
        .get(screen_num)
        .ok_or("There is no screen to capture")?;
    let [x, y, width, height] = on_root(region, [screen.width_in_pixels, screen.height_in_pixels])
        .ok_or("The part chosen holds nothing of the screen")?;
    let reply = xproto::get_image(
        &conn,
        ImageFormat::Z_PIXMAP,
        screen.root,
        // Within the root window, whose sides are u16 and fit.
        x as i16,
        y as i16,
        width,
        height,
        u32::MAX,
    )
    .map_err(|e| e.to_string())?
    .reply()
    .map_err(|e| e.to_string())?;
    let format = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == reply.depth)
        .ok_or("The screen's pixel format is unsupported")?;
    let visual = screen
        .allowed_depths
        .iter()
        .flat_map(|d| &d.visuals)
        .find(|v| v.visual_id == reply.visual)
        .ok_or("The screen's colour visual is unsupported")?;
    decode_x11_zpixmap(
        width,
        height,
        format.bits_per_pixel,
        format.scanline_pad,
        setup.image_byte_order == ImageOrder::MSB_FIRST,
        [visual.red_mask, visual.green_mask, visual.blue_mask],
        &reply.data,
    )
}

/// The left, top, width and height of `region` on a root window of `size`,
/// the whole of it without one, none where they do not meet.
#[cfg(any(target_os = "linux", test))]
fn on_root(region: Option<CaptureRegion>, size: [u16; 2]) -> Option<[u16; 4]> {
    let Some(region) = region else {
        return Some([0, 0, size[0], size[1]]);
    };
    let span = |start: i32, length: u32, most: u16| {
        let end = (i64::from(start) + i64::from(length)).clamp(0, i64::from(most));
        let start = i64::from(start).clamp(0, i64::from(most));
        (end > start).then_some((start as u16, (end - start) as u16))
    };
    let (x, width) = span(region.x, region.width, size[0])?;
    let (y, height) = span(region.y, region.height, size[1])?;
    Some([x, y, width, height])
}

#[cfg(any(target_os = "linux", test))]
fn decode_x11_zpixmap(
    width: u16,
    height: u16,
    bpp: u8,
    scanline_pad: u8,
    msb_first: bool,
    masks: [u32; 3],
    data: &[u8],
) -> Result<image::RgbaImage, String> {
    let bytes_per_pixel = match bpp {
        24 => 3usize,
        32 => 4usize,
        other => return Err(format!("Unsupported X11 pixel depth ({other} bpp)")),
    };
    let pad = usize::from(scanline_pad / 8).max(1);
    let row_bytes = (usize::from(width) * bytes_per_pixel).div_ceil(pad) * pad;
    let needed = row_bytes.saturating_mul(usize::from(height));
    if data.len() < needed {
        return Err("The X11 screen capture ended early".into());
    }
    let channel = |pixel: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 0;
        }
        let shift = mask.trailing_zeros();
        let value = (pixel & mask) >> shift;
        let max = mask >> shift;
        if max == 255 {
            value as u8
        } else {
            ((u64::from(value) * 255) / u64::from(max)) as u8
        }
    };
    let mut out = image::RgbaImage::new(u32::from(width), u32::from(height));
    for y in 0..usize::from(height) {
        let row = &data[y * row_bytes..];
        for x in 0..usize::from(width) {
            let at = x * bytes_per_pixel;
            let pixel = match (bytes_per_pixel, msb_first) {
                (4, false) => u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]),
                (4, true) => u32::from_be_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]),
                (3, false) => u32::from_le_bytes([row[at], row[at + 1], row[at + 2], 0]),
                (3, true) => u32::from_be_bytes([0, row[at], row[at + 1], row[at + 2]]),
                _ => unreachable!(),
            };
            out.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    channel(pixel, masks[0]),
                    channel(pixel, masks[1]),
                    channel(pixel, masks[2]),
                    255,
                ]),
            );
        }
    }
    Ok(out)
}

#[cfg(target_os = "linux")]
fn portal_absent(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::MethodError(name, _, _) => matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
                | "org.freedesktop.DBus.Error.UnknownMethod"
                | "org.freedesktop.DBus.Error.UnknownInterface"
                | "org.freedesktop.DBus.Error.UnknownObject"
        ),
        zbus::Error::FDO(fdo) => matches!(
            fdo.as_ref(),
            zbus::fdo::Error::ServiceUnknown(_)
                | zbus::fdo::Error::NameHasNoOwner(_)
                | zbus::fdo::Error::UnknownMethod(_)
                | zbus::fdo::Error::UnknownInterface(_)
                | zbus::fdo::Error::UnknownObject(_)
        ),
        _ => false,
    }
}

#[cfg(any(target_os = "linux", test))]
fn file_uri_to_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            decoded.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        Some(std::path::PathBuf::from(std::ffi::OsString::from_vec(
            decoded,
        )))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(decoded)
            .ok()
            .map(std::path::PathBuf::from)
    }
}

#[cfg(any(target_os = "linux", test))]
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The screens through the desktop portal, none where the desktop has no
/// portal that takes screenshots.
#[cfg(target_os = "linux")]
async fn portal() -> Result<Option<image::RgbaImage>, String> {
    use std::collections::HashMap;
    use std::pin::Pin;
    use zbus::export::futures_core::Stream as _;
    use zbus::zvariant::{OwnedValue, Value};

    const DESKTOP: &str = "org.freedesktop.portal.Desktop";
    // Without a bus there is no portal either.
    let Ok(conn) = zbus::Connection::session().await else {
        return Ok(None);
    };
    let Some(sender) = conn.unique_name() else {
        return Ok(None);
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let token = format!("tsumugi{}_{nanos}", std::process::id());
    // The portal answers on a request named by the caller and the token: it
    // is listened to before asking, so the answer cannot come first.
    let request = format!(
        "/org/freedesktop/portal/desktop/request/{}/{token}",
        sender.as_str().trim_start_matches(':').replace('.', "_")
    );
    let proxy = zbus::Proxy::new(
        &conn,
        DESKTOP,
        request.as_str(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut signals = match proxy.receive_signal("Response").await {
        Ok(stream) => stream,
        Err(error) if portal_absent(&error) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("interactive", Value::from(false));
    if let Err(error) = conn
        .call_method(
            Some(DESKTOP),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Screenshot"),
            "Screenshot",
            &("", options),
        )
        .await
    {
        return if portal_absent(&error) {
            Ok(None)
        } else {
            Err(error.to_string())
        };
    }
    // The desktop may ask the user first.
    let next = std::future::poll_fn(|cx| Pin::new(&mut signals).poll_next(cx));
    let message = tokio::time::timeout(Duration::from_secs(120), next)
        .await
        .map_err(|_| "The desktop did not answer the capture".to_string())?
        .ok_or_else(|| "The desktop did not answer the capture".to_string())?;
    let (response, mut results): (u32, HashMap<String, OwnedValue>) = message
        .body()
        .deserialize()
        .map_err(|_| "The desktop's answer to the capture is not understood".to_string())?;
    match response {
        0 => {}
        1 => return Err("The capture of the screen was cancelled".into()),
        _ => return Err("The desktop refused to capture the screen".into()),
    }
    let uri: String = results
        .remove("uri")
        .and_then(|v| String::try_from(v).ok())
        .ok_or("The desktop's capture names no file")?;
    let path = file_uri_to_path(&uri).ok_or("The desktop's capture is not a file")?;
    image::open(&path)
        .map(|i| Some(i.into_rgba8()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The screens through grim, none where it is not installed.
#[cfg(target_os = "linux")]
async fn grim() -> Result<Option<image::RgbaImage>, String> {
    grim_with(&[]).await
}

#[cfg(target_os = "linux")]
async fn grim_with(args: &[&str]) -> Result<Option<image::RgbaImage>, String> {
    let out = match tokio::process::Command::new("grim")
        .args(args)
        .args(["-t", "png", "-l", "0", "-"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("grim: {e}")),
    };
    if !out.status.success() {
        return Err(format!(
            "grim: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png)
        .map(|i| Some(i.into_rgba8()))
        .map_err(|e| format!("grim: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(png: &[u8]) -> image::RgbaImage {
        image::load_from_memory(png).unwrap().into_rgba8()
    }

    fn screen() -> image::RgbaImage {
        image::RgbaImage::from_fn(40, 30, |x, y| image::Rgba([x as u8, y as u8, 0, 255]))
    }

    #[test]
    fn the_part_kept_is_cut_from_the_screen_where_it_was_chosen() {
        let part = decoded(&crop(&screen(), [10, 5, 20, 15]).unwrap());

        assert_eq!(part.dimensions(), (20, 15));
        assert_eq!(part.get_pixel(0, 0).0, [10, 5, 0, 255]);
    }

    #[test]
    fn a_part_past_the_screen_keeps_only_what_lies_on_it() {
        let part = decoded(&crop(&screen(), [30, 20, 50, 50]).unwrap());

        assert_eq!(part.dimensions(), (10, 10));
    }

    #[test]
    fn a_part_off_the_screen_keeps_nothing() {
        assert!(crop(&screen(), [40, 0, 5, 5]).is_err());
    }

    fn region(x: i32, y: i32, width: u32, height: u32) -> CaptureRegion {
        CaptureRegion {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn slurp_output_is_read_as_a_region_with_a_corner_possibly_negative() {
        assert_eq!(
            parse_region("10,20 300x40\n"),
            Some(region(10, 20, 300, 40))
        );
        assert_eq!(
            parse_region("-1920,-5 300x40"),
            Some(region(-1920, -5, 300, 40))
        );
    }

    #[test]
    fn output_that_is_no_region_is_not_read_as_one() {
        for text in ["", "10,20", "10 20 30x40", "a,b 3x4", "1,2 -3x4", "1,2 3*4"] {
            assert_eq!(parse_region(text), None, "{text}");
        }
    }

    #[test]
    fn a_selection_is_cancelled_only_when_slurp_says_so() {
        assert_eq!(
            selection(false, "", "selection cancelled\n"),
            Selection::Cancelled
        );
        assert_eq!(
            selection(
                false,
                "",
                "compositor doesn't support zwlr_layer_shell_v1\n"
            ),
            Selection::Unavailable
        );
    }

    #[test]
    fn a_click_and_an_empty_answer_select_nothing_and_cancel() {
        assert_eq!(selection(true, "5,5 1x1\n", ""), Selection::Cancelled);
        assert_eq!(selection(true, "5,5 0x300\n", ""), Selection::Cancelled);
        assert_eq!(selection(true, "", ""), Selection::Cancelled);
        assert_eq!(selection(true, "nonsense", ""), Selection::Unavailable);
        assert_eq!(
            selection(true, "5,5 20x30\n", ""),
            Selection::Selected(region(5, 5, 20, 30))
        );
    }

    #[test]
    fn a_region_is_cut_to_what_lies_on_the_root_window() {
        assert_eq!(on_root(None, [100, 50]), Some([0, 0, 100, 50]));
        assert_eq!(
            on_root(Some(region(-10, 40, 30, 30)), [100, 50]),
            Some([0, 40, 20, 10])
        );
        assert_eq!(on_root(Some(region(100, 0, 5, 5)), [100, 50]), None);
    }

    /// Takes frames, each unlike the one before, until told to fail.
    fn camera(
        fails: impl Fn(u32) -> bool,
    ) -> impl FnMut() -> std::future::Ready<Result<image::RgbaImage, String>> {
        let mut taken = 0u32;
        move || {
            taken += 1;
            std::future::ready(if fails(taken) {
                Err("no picture".into())
            } else {
                let shade = (taken % 2 * 200) as u8;
                Ok(image::RgbaImage::from_pixel(4, 4, image::Rgba([shade; 4])))
            })
        }
    }

    const LENGTH: Duration = Duration::from_secs(15);

    #[tokio::test(start_paused = true)]
    async fn a_recording_ends_of_itself_when_its_length_has_gone_by() {
        let (_stop, stopped) = oneshot::channel();
        let recording = record(camera(|_| false), stopped, LENGTH).await.unwrap();

        assert_eq!(recording.duration, LENGTH);
        assert_eq!(recording.source, [4, 4]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_ends_a_recording_with_the_frames_there_are() {
        let (stop, stopped) = oneshot::channel();
        let run = tokio::spawn(record(camera(|_| false), stopped, LENGTH));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        stop.send(()).unwrap();

        let recording = run.await.unwrap().unwrap();

        assert!(recording.duration < Duration::from_secs(2));
        assert!(!recording.frames.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn three_failures_in_a_row_end_a_recording() {
        let (_stop, stopped) = oneshot::channel();
        let failed = record(camera(|_| true), stopped, LENGTH).await;
        assert_eq!(failed.err().as_deref(), Some("no picture"));

        let (_stop, stopped) = oneshot::channel();
        let recording = record(camera(|n| n > 4), stopped, LENGTH).await.unwrap();
        assert!(recording.duration < Duration::from_secs(2));

        let (_stop, stopped) = oneshot::channel();
        let recording = record(camera(|n| n % 3 != 0), stopped, LENGTH)
            .await
            .unwrap();
        assert_eq!(recording.duration, LENGTH);
    }

    #[test]
    fn file_uris_decode_percent_encoded_paths() {
        assert_eq!(
            file_uri_to_path("file:///tmp/my%20shot%231.png"),
            Some(std::path::PathBuf::from("/tmp/my shot#1.png"))
        );
        assert_eq!(
            file_uri_to_path("file://localhost/tmp/a.png"),
            Some(std::path::PathBuf::from("/tmp/a.png"))
        );
        assert_eq!(file_uri_to_path("https://example.com/a.png"), None);
    }

    #[test]
    fn x11_zpixmap_decodes_32bit_and_24bit_rows() {
        // 2x1 32-bit BGRA LSB-first with standard RGB masks.
        let bgra = [10u8, 20, 30, 0, 40, 50, 60, 0];
        let img =
            decode_x11_zpixmap(2, 1, 32, 32, false, [0xff0000, 0x00ff00, 0x0000ff], &bgra).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [30, 20, 10, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [60, 50, 40, 255]);

        // 1x2 24-bit padded to 4-byte scanline.
        let bgr = [1u8, 2, 3, 0, 4, 5, 6, 0];
        let img24 =
            decode_x11_zpixmap(1, 2, 24, 32, false, [0xff0000, 0x00ff00, 0x0000ff], &bgr).unwrap();
        assert_eq!(img24.get_pixel(0, 0).0, [3, 2, 1, 255]);
        assert_eq!(img24.get_pixel(0, 1).0, [6, 5, 4, 255]);
    }
}
