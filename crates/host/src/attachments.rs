//! The images attached to a task's request or a local issue's description,
//! kept for as long as the work host keeps its data: the text names them, and
//! the session that works on it may start long after it was written.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use tsumugi_protocol::Answer;

use crate::pasted;

/// Where attachments are kept.
pub fn dir() -> PathBuf {
    crate::paths::data_dir().join("attachments")
}

/// A retry rebuilds the issue body from these paths. Publish only complete
/// files so a concurrent retry cannot acknowledge a partially written upload.
fn keep_upload(into: &Path, suffix: &str, bytes: &[u8]) -> Result<PathBuf, pasted::Error> {
    let digest = crate::mcp_servers::hex(&Sha256::digest(bytes));
    let path = into.join(format!("{digest}{suffix}"));
    if path.is_file() {
        return Ok(path);
    }
    pasted::create_dir(into)?;
    let mut file = tempfile::NamedTempFile::new_in(into).map_err(pasted::Error::Io)?;
    file.write_all(bytes).map_err(pasted::Error::Io)?;
    match file.persist_noclobber(&path) {
        Ok(_) => Ok(path),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists && path.is_file() => Ok(path),
        Err(e) => Err(pasted::Error::Io(e.error)),
    }
}

fn keep_in(into: &Path, mime: &str, data: &str) -> Result<PathBuf, pasted::Error> {
    let (ext, bytes) = pasted::decode_image(mime, data)?;
    keep_upload(into, &format!(".{ext}"), &bytes)
}

/// Keep a copy of the image file at `from` in `into`.
fn keep_file_in(into: &Path, from: &Path, now: SystemTime) -> Result<PathBuf, String> {
    pasted::copy(into, from, now).map_err(|e| e.to_string())
}

/// Keep the file given in base64, under a safe form of `name`, in `into`.
fn keep_bytes_in(into: &Path, name: &str, data: &str) -> Result<PathBuf, pasted::Error> {
    let bytes = pasted::decode_file(data)?;
    keep_upload(into, &format!("-{}", pasted::safe_name(name)), &bytes)
}

/// Keep a file of any kind given in base64 among the attachments.
pub(crate) fn keep_bytes(name: &str, data: &str) -> Result<Answer, String> {
    keep_bytes_in(&dir(), name, data)
        .map_err(|e| e.to_string())
        .map(|path| Answer::Kept { path })
}

/// Keep the image pasted, of `mime`, given in base64, among the attachments.
pub(crate) fn keep(mime: &str, data: &str) -> Result<Answer, String> {
    keep_in(&dir(), mime, data)
        .map_err(|e| e.to_string())
        .map(|path| Answer::Kept { path })
}

/// Keep a copy of the image file at `from` among the attachments.
pub(crate) fn keep_file(from: &Path) -> Result<Answer, String> {
    keep_file_in(&dir(), from, SystemTime::now()).map(|path| Answer::Kept { path })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::delegation::store::tests::prepared_at;
    use tsumugi_model::{NewLocalIssue, SessionId, references::with_references};

    fn draft(dir: &Path) -> NewLocalIssue {
        NewLocalIssue {
            id: SessionId::new().to_string(),
            dir: dir.to_owned(),
            title: "Check report".into(),
            body: "Original".into(),
            project: None,
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        }
    }

    fn upload(into: &Path) -> [PathBuf; 2] {
        [
            keep_in(into, "image/png", "iVBORw0KGgo=").unwrap(),
            keep_bytes_in(into, "notes.txt", "aGk=").unwrap(),
        ]
    }

    #[test]
    fn retrying_an_issue_after_a_lost_reply_keeps_one_issue_and_one_copy_of_each_upload() {
        let root = tempfile::tempdir().unwrap();
        let mut store = prepared_at(&root.path().join("state.sqlite3"));
        let into = root.path().join("attachments");
        let mut issue = draft(root.path());
        let paths = upload(&into);
        issue.body = with_references("Check", &paths);
        store.add_local_issue(issue.clone()).unwrap();

        issue.body = with_references("Check", &upload(&into));
        store.add_local_issue(issue.clone()).unwrap();
        let saved = store.local_issues().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].body, with_references("Check", &paths));
        assert_eq!(std::fs::read_dir(&into).unwrap().count(), 2);

        let mut other = draft(root.path());
        other.body = with_references("Also check", &upload(&into));
        store.add_local_issue(other).unwrap();
        store.delete_local_issue(&issue.id).unwrap();
        assert!(paths.iter().all(|path| path.exists()));
        assert_eq!(std::fs::read_dir(&into).unwrap().count(), 2);
    }

    #[test]
    fn retrying_an_issue_edit_keeps_the_same_body_and_files() {
        let root = tempfile::tempdir().unwrap();
        let mut store = prepared_at(&root.path().join("state.sqlite3"));
        let into = root.path().join("attachments");
        let issue = draft(root.path());
        store.add_local_issue(issue.clone()).unwrap();
        let mut edit = || {
            let body = with_references("Edited", &upload(&into));
            store
                .edit_local_issue(&issue.id, None, Some(body))
                .unwrap()
                .1
                .body
        };
        let saved = edit();
        assert!(saved.ends_with("-notes.txt"));
        assert_eq!(edit(), saved);
        assert_eq!(std::fs::read_dir(&into).unwrap().count(), 2);
    }

    #[test]
    fn a_changed_upload_with_the_same_name_keeps_the_original_intact() {
        let root = tempfile::tempdir().unwrap();
        let keep = |data| keep_bytes_in(root.path(), "notes.txt", data).unwrap();
        let original = keep("aGk=");
        let changed = keep("Ynll");
        assert_eq!(std::fs::read(original).unwrap(), b"hi");
        assert_eq!(std::fs::read(changed).unwrap(), b"bye");
    }

    #[test]
    fn an_attachment_is_kept_past_the_week_a_pasted_image_is() {
        let root = tempfile::tempdir().unwrap();
        let into = root.path().join("attachments");
        let then = SystemTime::now() - pasted::KEPT_FOR - Duration::from_secs(60);
        let kept = keep_in(&into, "image/png", "iVBORw0KGgo=").unwrap();
        let copied = keep_file_in(&into, &kept, then).unwrap();
        // Nothing prunes the attachments as the prompt's images are pruned.
        keep_in(&into, "image/png", "iVBORw0KGgo=").unwrap();
        assert!(kept.starts_with(&into) && kept.exists());
        assert!(copied.exists() && copied != kept);
        assert!(keep_in(&into, "image/tiff", "AAAA").is_err());
    }

    #[test]
    fn a_file_kept_to_outlast_a_prompt_is_not_pruned_with_the_prompt_s_files() {
        let root = tempfile::tempdir().unwrap();
        let into = root.path().join("attachments");
        let then = SystemTime::now() - pasted::KEPT_FOR - Duration::from_secs(60);
        let kept = keep_bytes_in(&into, "notes.txt", "aGk=").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&kept)
            .unwrap()
            .set_modified(then)
            .unwrap();

        let modified = || std::fs::metadata(&kept).unwrap().modified().unwrap();
        let before = modified();
        assert_eq!(keep_bytes_in(&into, "notes.txt", "aGk=").unwrap(), kept);
        assert_eq!(modified(), before);
        keep_bytes_in(&into, "other.txt", "aGk=").unwrap();

        assert!(kept.starts_with(&into) && kept.exists());
    }
}
