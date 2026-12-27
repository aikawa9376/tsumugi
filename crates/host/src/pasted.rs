//! Images kept separately from the words written in each prompt.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;

use tsumugi_protocol::MAX_KEPT_FILE_BYTES;

use crate::paths::state_dir;

/// How long a pasted image is kept: a prompt can be set aside and sent
/// later, but the receiving agent has its own copy once it is sent.
pub const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Where pasted images are kept.
pub fn dir() -> PathBuf {
    crate::environment::current().map_or_else(
        || state_dir().join("tsumugi").join("pasted"),
        |c| c.root.join("state/pasted"),
    )
}

#[derive(Debug)]
pub enum Error {
    /// An image outside the supported attachment formats.
    Unsupported(String),
    Undecodable,
    /// A file larger than one ask carries.
    TooLarge,
    /// A file dropped could not be read.
    Unread(std::io::Error),
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported(mime) => {
                write!(f, "Images must be PNG, JPEG, GIF or WebP, not {mime}")
            }
            Error::Undecodable => write!(f, "The pasted image could not be read"),
            Error::TooLarge => write!(
                f,
                "The file is larger than {} KiB and cannot be attached from another computer",
                MAX_KEPT_FILE_BYTES / 1024
            ),
            Error::Unread(e) => write!(f, "The dropped image could not be read: {e}"),
            Error::Io(e) => write!(f, "The pasted image could not be saved: {e}"),
        }
    }
}

/// The file extension for a supported image MIME type.
fn extension(mime: &str) -> Option<&'static str> {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// Write the image of `mime`, given in base64, as a new file in `dir`,
/// named after `now`, and return its path.
pub fn save(dir: &Path, mime: &str, base64: &str, now: SystemTime) -> Result<PathBuf, Error> {
    let (ext, bytes) = decode_image(mime, base64)?;
    write(dir, ext, &bytes, now)
}

pub(crate) fn decode_image(mime: &str, base64: &str) -> Result<(&'static str, Vec<u8>), Error> {
    let ext = extension(mime).ok_or_else(|| Error::Unsupported(mime.to_string()))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64.trim())
        .map_err(|_| Error::Undecodable)?;
    Ok((ext, bytes))
}

/// Write the PDF given in base64 as a new file in `dir`, as [`save`] writes
/// an image, and return its path.
pub fn save_pdf(dir: &Path, base64: &str, now: SystemTime) -> Result<PathBuf, Error> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64.trim())
        .map_err(|_| Error::Undecodable)?;
    write(dir, "pdf", &bytes, now)
}

/// Copy the image file at `from`, of a kind its extension names, into `dir`
/// as [`save`] writes a pasted one, so the attachment stays what it was
/// though the file be changed or removed.
pub fn copy(dir: &Path, from: &Path, now: SystemTime) -> Result<PathBuf, Error> {
    let named = from
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = match named.as_str() {
        "jpeg" => "jpg",
        ext => extension(&format!("image/{ext}"))
            .ok_or_else(|| Error::Unsupported(format!(".{named} files")))?,
    };
    let bytes = std::fs::read(from).map_err(Error::Unread)?;
    write(dir, ext, &bytes, now)
}

/// Write `bytes` as a new file in `dir` with the extension `ext`, named
/// after `now`. A pasted image is often a screenshot, so the file and a `dir`
/// made for it are the user's alone.
fn write(dir: &Path, ext: &str, bytes: &[u8], now: SystemTime) -> Result<PathBuf, Error> {
    write_named(dir, bytes, now, |millis, n| match n {
        0 => format!("{millis}.{ext}"),
        n => format!("{millis}-{n}.{ext}"),
    })
}

pub(crate) fn create_dir(dir: &Path) -> Result<(), Error> {
    use tsumugi_sys::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(Error::Io)
}

/// Write `bytes` as a new file in `dir`, named by `name` from the moment in
/// milliseconds and the number of names taken already, so that no file is
/// overwritten.
fn write_named(
    dir: &Path,
    bytes: &[u8],
    now: SystemTime,
    name: impl Fn(u128, u32) -> String,
) -> Result<PathBuf, Error> {
    use tsumugi_sys::fs::OpenOptionsExt;
    create_dir(dir)?;
    let millis = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    for n in 0.. {
        let path = dir.join(name(millis, n));
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path);
        match created {
            Ok(mut file) => {
                file.write_all(bytes).map_err(Error::Io)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io(e)),
        }
    }
    unreachable!("some name is free")
}

/// The longest a kept file's name is, extension included, in bytes.
const NAME_BYTES: usize = 100;

/// The longest extension that is kept apart from a name's stem when it is
/// shortened.
const EXTENSION_BYTES: usize = 16;

/// What a name sent with a file may be kept as: only its last part, with
/// nothing that could name another place or confuse a shell, a dialog or a
/// path in a prompt, and no longer than [`NAME_BYTES`], its extension kept.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let replaced: String = last
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = replaced.trim_start_matches('.');
    let (stem, ext) = match trimmed.rfind('.') {
        Some(at) if at > 0 && trimmed.len() - at <= EXTENSION_BYTES => trimmed.split_at(at),
        _ => (trimmed, ""),
    };
    let room = NAME_BYTES.saturating_sub(ext.len());
    let mut end = stem.len().min(room);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = &stem[..end];
    if stem.is_empty() {
        return "file".into();
    }
    format!("{stem}{ext}")
}

/// Write the file given in base64, whatever its kind, as a new file in `dir`
/// named after `now` and a safe form of `name`, and return its path. A file
/// of more than [`MAX_KEPT_FILE_BYTES`] is refused and nothing is written.
pub fn save_file(dir: &Path, name: &str, base64: &str, now: SystemTime) -> Result<PathBuf, Error> {
    let bytes = decode_file(base64)?;
    let name = safe_name(name);
    write_named(dir, &bytes, now, |millis, n| match n {
        0 => format!("{millis}-{name}"),
        n => format!("{millis}-{n}-{name}"),
    })
}

pub(crate) fn decode_file(base64: &str) -> Result<Vec<u8>, Error> {
    let base64 = base64.trim();
    if base64.len() > (MAX_KEPT_FILE_BYTES as usize).div_ceil(3) * 4 {
        return Err(Error::TooLarge);
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64)
        .map_err(|_| Error::Undecodable)?;
    if bytes.len() > MAX_KEPT_FILE_BYTES as usize {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}

/// Remove the images in `dir` pasted longer than [`KEPT_FOR`] before `now`.
pub fn prune(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > KEPT_FOR));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_BASE64: &str = "iVBORw0KGgo=";

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn a_pasted_image_is_saved_with_its_bytes_under_an_extension_for_its_kind() {
        let dir = tempfile::tempdir().unwrap();

        let path = save(dir.path(), "image/png", PNG_BASE64, at(1_000)).unwrap();

        assert_eq!(path.parent(), Some(dir.path()));
        assert_eq!(path.extension().unwrap(), "png");
        assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn an_exported_pdf_is_saved_as_a_pdf_and_is_no_pasted_image() {
        let dir = tempfile::tempdir().unwrap();

        let path = save_pdf(dir.path(), "JVBERi0=", at(1_000)).unwrap();

        assert_eq!(path.extension().unwrap(), "pdf");
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-");
        assert!(save_pdf(dir.path(), "not base64!", at(1_000)).is_err());
        assert!(matches!(
            save(dir.path(), "application/pdf", "JVBERi0=", at(1)),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    #[cfg_attr(windows, ignore = "checks Unix file modes")]
    fn a_pasted_image_and_the_folder_it_is_kept_in_are_open_to_no_one_else() {
        use tsumugi_sys::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("pasted");

        let path = save(&dir, "image/png", PNG_BASE64, at(1)).unwrap();

        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn claude_code_s_kinds_of_image_are_taken_and_no_other() {
        let dir = tempfile::tempdir().unwrap();
        for (mime, ext) in [
            ("image/png", "png"),
            ("image/jpeg", "jpg"),
            ("image/gif", "gif"),
            ("image/webp", "webp"),
        ] {
            let path = save(dir.path(), mime, PNG_BASE64, at(1)).unwrap();
            assert_eq!(path.extension().unwrap(), ext, "{mime}");
        }
        for mime in ["image/tiff", "image/heic", "video/mp4"] {
            assert!(
                matches!(
                    save(dir.path(), mime, PNG_BASE64, at(1)),
                    Err(Error::Unsupported(_))
                ),
                "{mime}"
            );
        }
    }

    #[test]
    fn a_dropped_image_file_is_copied_as_a_pasted_one_is_and_another_kind_refused() {
        let from = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let shot = from.path().join("Shot.JPEG");
        std::fs::write(&shot, b"\x89PNG\r\n\x1a\n").unwrap();

        let path = copy(dir.path(), &shot, at(1)).unwrap();

        assert_eq!(path.parent(), Some(dir.path()));
        assert_eq!(path.extension().unwrap(), "jpg");
        assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
        std::fs::remove_file(&shot).unwrap();
        assert!(path.exists(), "the copy outlives the file dropped");

        let notes = from.path().join("notes.txt");
        std::fs::write(&notes, "hi").unwrap();
        assert!(matches!(
            copy(dir.path(), &notes, at(1)),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(
            copy(dir.path(), &from.path().join("gone.png"), at(1)),
            Err(Error::Unread(_))
        ));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn images_pasted_at_the_same_moment_are_kept_apart() {
        let dir = tempfile::tempdir().unwrap();

        let first = save(dir.path(), "image/png", PNG_BASE64, at(5)).unwrap();
        let second = save(dir.path(), "image/png", PNG_BASE64, at(5)).unwrap();

        assert_ne!(first, second);
        assert!(first.exists() && second.exists());
    }

    #[test]
    fn bytes_that_are_not_base64_are_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();

        let saved = save(dir.path(), "image/png", "not base64!", at(1));

        assert!(matches!(saved, Err(Error::Undecodable)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn images_older_than_they_are_kept_for_are_removed_and_newer_ones_stay() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let old = save(dir.path(), "image/png", PNG_BASE64, at(1)).unwrap();
        let recent = save(dir.path(), "image/png", PNG_BASE64, at(2)).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(now - KEPT_FOR - Duration::from_secs(60))
            .unwrap();

        prune(dir.path(), now);

        assert!(!old.exists());
        assert!(recent.exists());
    }

    #[test]
    fn a_name_keeps_only_its_last_part_and_nothing_that_names_another_place() {
        for (sent, kept) in [
            ("../../etc/passwd", "passwd"),
            ("/etc/shadow", "shadow"),
            ("C:\\Users\\me\\report.pdf", "report.pdf"),
            ("a/b\\c/notes.txt", "notes.txt"),
            ("..", "file"),
            (".", "file"),
            ("dir/", "file"),
            ("", "file"),
            ("...", "file"),
            ("..hidden.txt", "hidden.txt"),
            (".bashrc", "bashrc"),
            ("a..b", "a..b"),
        ] {
            assert_eq!(safe_name(sent), kept, "{sent:?}");
        }
    }

    #[test]
    fn control_characters_and_unsafe_ones_in_a_name_are_replaced() {
        assert_eq!(safe_name("a\0b\nc\x1b[0m.txt"), "a_b_c__0m.txt");
        assert_eq!(safe_name("my file (1)*?.md"), "my_file__1___.md");
        assert_eq!(safe_name("日本語のメモ.txt"), "日本語のメモ.txt");
    }

    #[test]
    fn a_long_name_is_shortened_on_a_character_and_keeps_its_extension() {
        let long = format!("{}.tar.gz", "あ".repeat(100));
        let kept = safe_name(&long);
        assert!(kept.len() <= NAME_BYTES, "{}", kept.len());
        assert!(kept.ends_with(".gz") && kept.starts_with('あ'));
        let ascii = format!("{}.pdf", "x".repeat(300));
        assert_eq!(safe_name(&ascii).len(), NAME_BYTES);
        assert!(safe_name(&ascii).ends_with(".pdf"));
        let no_extension = "y".repeat(300);
        assert_eq!(safe_name(&no_extension).len(), NAME_BYTES);
    }

    #[test]
    fn a_file_is_saved_with_its_bytes_under_its_safe_name_inside_the_folder() {
        let dir = tempfile::tempdir().unwrap();

        let path = save_file(dir.path(), "../x/Notes v2.txt", "aGk=", at(1_000)).unwrap();

        assert_eq!(path.parent(), Some(dir.path()));
        assert_eq!(path.file_name().unwrap(), "1000000-Notes_v2.txt");
        assert_eq!(std::fs::read(&path).unwrap(), b"hi");
    }

    #[test]
    fn files_of_one_name_sent_at_the_same_moment_are_kept_apart() {
        let dir = tempfile::tempdir().unwrap();

        let first = save_file(dir.path(), "a.txt", "aGk=", at(5)).unwrap();
        let second = save_file(dir.path(), "a.txt", "aGk=", at(5)).unwrap();

        assert_ne!(first, second);
        assert!(first.exists() && second.exists());
        assert_eq!(second.extension().unwrap(), "txt");
    }

    #[test]
    fn a_file_over_the_limit_or_not_base64_is_refused_and_nothing_is_written() {
        use base64::Engine;
        let dir = tempfile::tempdir().unwrap();
        let encode = |n: usize| base64::engine::general_purpose::STANDARD.encode(vec![0u8; n]);

        let limit = MAX_KEPT_FILE_BYTES as usize;
        let largest = save_file(dir.path(), "big.bin", &encode(limit), at(1)).unwrap();
        assert_eq!(std::fs::metadata(largest).unwrap().len(), limit as u64);
        let over = save_file(dir.path(), "big.bin", &encode(limit + 1), at(2));
        assert!(matches!(over, Err(Error::TooLarge)));
        let junk = save_file(dir.path(), "a.txt", "not base64!", at(3));
        assert!(matches!(junk, Err(Error::Undecodable)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn files_kept_for_a_prompt_are_removed_after_a_week_with_the_images() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let old = save_file(dir.path(), "old.txt", "aGk=", at(1)).unwrap();
        let recent = save_file(dir.path(), "new.txt", "aGk=", at(2)).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(now - KEPT_FOR - Duration::from_secs(60))
            .unwrap();

        prune(dir.path(), now);

        assert!(!old.exists());
        assert!(recent.exists());
    }
}
