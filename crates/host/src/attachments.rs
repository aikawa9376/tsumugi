//! The images attached to a task's request or a local issue's description,
//! kept for as long as the work host keeps its data: the text names them, and
//! the session that works on it may start long after it was written.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tsumugi_protocol::Answer;

use crate::pasted;

/// Where attachments are kept.
pub fn dir() -> PathBuf {
    crate::paths::data_dir().join("attachments")
}

/// Keep the image pasted, of `mime`, given in base64, in `into`.
fn keep_in(into: &Path, mime: &str, data: &str, now: SystemTime) -> Result<PathBuf, String> {
    pasted::save(into, mime, data, now).map_err(|e| e.to_string())
}

/// Keep a copy of the image file at `from` in `into`.
fn keep_file_in(into: &Path, from: &Path, now: SystemTime) -> Result<PathBuf, String> {
    pasted::copy(into, from, now).map_err(|e| e.to_string())
}

/// Keep the image pasted, of `mime`, given in base64, among the attachments.
pub(crate) fn keep(mime: &str, data: &str) -> Result<Answer, String> {
    keep_in(&dir(), mime, data, SystemTime::now()).map(|path| Answer::Kept { path })
}

/// Keep a copy of the image file at `from` among the attachments.
pub(crate) fn keep_file(from: &Path) -> Result<Answer, String> {
    keep_file_in(&dir(), from, SystemTime::now()).map(|path| Answer::Kept { path })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn an_attachment_is_kept_past_the_week_a_pasted_image_is() {
        let root = tempfile::tempdir().unwrap();
        let into = root.path().join("attachments");
        let then = SystemTime::now() - pasted::KEPT_FOR - Duration::from_secs(60);
        let kept = keep_in(&into, "image/png", "iVBORw0KGgo=", then).unwrap();
        let copied = keep_file_in(&into, &kept, then).unwrap();
        // Nothing prunes the attachments as the prompt's images are pruned.
        keep_in(&into, "image/png", "iVBORw0KGgo=", SystemTime::now()).unwrap();
        assert!(kept.starts_with(&into) && kept.exists());
        assert!(copied.exists() && copied != kept);
        assert!(keep_in(&into, "image/tiff", "AAAA", then).is_err());
    }
}
