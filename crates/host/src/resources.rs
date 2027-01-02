//! The resources each project keeps, told to every window as the sessions
//! are read, so what a session keeps through its tools shows without asking,
//! and what a window asks to keep, change or drop.
use std::path::{Path, PathBuf};

use tsumugi_model::{NewResource, Reach, SessionId};
use tsumugi_protocol::{Answer, TreeChange};

use crate::delegation::app::{root, with_store};
use crate::watch::Watched;

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    let resources = with_store(&root(), |store| store.resources(None))
        .await
        .map_err(|e| e.to_string())?;
    watched.record([TreeChange::Resources { resources }]);
    Ok(())
}

/// Keep `target` in the project holding `dir`.
pub(crate) async fn keep(
    watched: &Watched,
    dir: &Path,
    target: &str,
    label: Option<String>,
    note: Option<String>,
) -> Result<Answer, String> {
    let new = new_resource(dir, target, label, note).await?;
    with_store(&root(), move |store| store.add_resource(new))
        .await
        .map_err(|e| e.to_string())?;
    publish(watched).await?;
    Ok(Answer::Done)
}

/// Make a Markdown file for a new memo called `title` and keep it in the
/// project holding `dir`. The answer names the file, which the window opens
/// to write in.
pub(crate) async fn keep_memo(
    watched: &Watched,
    dir: &Path,
    title: &str,
    note: Option<String>,
) -> Result<Answer, String> {
    let data = crate::paths::data_dir();
    let new = new_memo(dir, title, note, &data).await?;
    let path = register_memo(&root(), new).await?;
    publish(watched).await?;
    Ok(Answer::Kept { path })
}

async fn register_memo(root: &Path, new: NewResource) -> Result<PathBuf, String> {
    let path = PathBuf::from(&new.target);
    if let Err(error) = with_store(root, move |store| store.add_resource(new)).await {
        let _ = std::fs::remove_file(&path);
        return Err(error.to_string());
    }
    Ok(path)
}

/// The memo `title` of the project holding `dir`, already a file under `data`
/// that opens with its title as the heading.
async fn new_memo(
    dir: &Path,
    title: &str,
    note: Option<String>,
    data: &Path,
) -> Result<NewResource, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A memo needs a title".to_owned());
    }
    let mut new = new_resource(dir, "memo", Some(title.to_owned()), note).await?;
    let path = tsumugi_model::memo_path(data, &new.id);
    new.target = path.to_string_lossy().into_owned();
    if let Some(reason) = tsumugi_model::refuse(&new) {
        return Err(reason.to_owned());
    }
    {
        let (path, text) = (path.clone(), format!("# {title}\n\n"));
        crate::environment::spawn_blocking(move || {
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
            std::fs::write(&path, text)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    }
    Ok(new)
}

/// Remove the file of the memo kept at `target` when it is one under `data`;
/// any other target is left as it is.
pub(crate) fn forget_memo_file(data: &Path, id: &str, target: &str) {
    let path = Path::new(target);
    if path == tsumugi_model::memo_path(data, id) {
        let _ = std::fs::remove_file(path);
    }
}

/// Keep the PNG `data` as a file of its own and as a resource of the
/// project holding `dir`. The file is the user's to keep: nothing prunes it.
pub(crate) async fn keep_screenshot(
    watched: &Watched,
    dir: &Path,
    data: &str,
    label: Option<String>,
    note: Option<String>,
) -> Result<Answer, String> {
    let into = crate::paths::data_dir().join("screenshots");
    let saved = {
        let data = data.to_owned();
        crate::environment::spawn_blocking(move || save_screenshot(&into, &data))
            .await
            .map_err(|e| e.to_string())??
    };
    keep(watched, dir, &saved.to_string_lossy(), label, note).await
}

/// Write the base64 PNG or JPEG `data` as a new file in `into`.
fn save_screenshot(into: &Path, data: &str) -> Result<std::path::PathBuf, String> {
    // A clip too large for a PNG comes as a JPEG, whose first bytes, `FF D8
    // FF`, read `/9j/` in base64.
    let mime = if data.starts_with("/9j/") {
        "image/jpeg"
    } else {
        "image/png"
    };
    crate::pasted::save(into, mime, data, std::time::SystemTime::now()).map_err(|e| e.to_string())
}

/// Replace the label and the note of the resource of `id`.
pub(crate) async fn describe(
    watched: &Watched,
    id: String,
    label: Option<String>,
    note: Option<String>,
) -> Result<Answer, String> {
    with_store(&root(), move |store| {
        store.describe_resource(&id, label, note)
    })
    .await
    .map_err(|e| e.to_string())?;
    publish(watched).await?;
    Ok(Answer::Done)
}

/// Keep the resource of `id` no more; a memo's file goes with it.
pub(crate) async fn drop(watched: &Watched, id: String) -> Result<Answer, String> {
    let removed = with_store(&root(), move |store| {
        let resource = store
            .resources(None)?
            .into_iter()
            .find(|resource| resource.id == id);
        store.remove_resource(&id)?;
        Ok(resource)
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Some(resource) = removed {
        forget_memo_file(&crate::paths::data_dir(), &resource.id, &resource.target);
    }
    publish(watched).await?;
    Ok(Answer::Done)
}

/// What keeping `target` in the project holding `dir` keeps: a relative path
/// is taken from `dir`, an address as it is.
async fn new_resource(
    dir: &Path,
    target: &str,
    label: Option<String>,
    note: Option<String>,
) -> Result<NewResource, String> {
    let dir = tsumugi_sys::fs::canonicalize(dir)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| "Choose an existing directory on the work machine".to_owned())?;
    let target = target.trim();
    let target = match Reach::of(target) {
        Reach::Path if !Path::new(target).is_absolute() && !target.is_empty() => {
            dir.join(target).to_string_lossy().into_owned()
        }
        _ => target.to_owned(),
    };
    Ok(NewResource {
        id: SessionId::new().to_string(),
        project: crate::projects::resource_owner(&dir).await,
        target,
        label,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_relative_path_is_taken_from_the_directory_it_is_kept_from() {
        let dir = tempfile::tempdir().unwrap();
        let canonical = tsumugi_sys::fs::canonicalize(dir.path()).unwrap();

        let new = new_resource(dir.path(), " docs/a.md ", Some("A".into()), None)
            .await
            .unwrap();

        assert_eq!(
            new.target,
            canonical.join("docs/a.md").to_string_lossy().into_owned()
        );
        assert_eq!(new.project, canonical);
        assert_eq!(new.label.as_deref(), Some("A"));
    }

    #[tokio::test]
    async fn an_address_and_an_absolute_path_are_kept_as_they_are() {
        let dir = tempfile::tempdir().unwrap();

        for target in ["https://example.com/a?b=c", "/etc/hosts"] {
            let new = new_resource(dir.path(), target, None, None).await.unwrap();
            assert_eq!(new.target, target);
        }
    }

    #[test]
    fn a_screenshot_is_written_as_a_png_file_of_its_own_each_time() {
        use base64::Engine;
        let dir = tempfile::tempdir().unwrap();
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        let data = base64::engine::general_purpose::STANDARD.encode(png);

        let first = save_screenshot(dir.path(), &data).unwrap();
        let second = save_screenshot(dir.path(), &data).unwrap();

        assert_ne!(first, second);
        assert_eq!(first.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(std::fs::read(&first).unwrap(), png);
    }

    #[test]
    fn a_picture_sent_as_jpeg_bytes_is_named_as_one() {
        use base64::Engine;
        let dir = tempfile::tempdir().unwrap();
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        let data = base64::engine::general_purpose::STANDARD.encode(jpeg);

        let saved = save_screenshot(dir.path(), &data).unwrap();

        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("jpg"));
    }

    #[test]
    fn what_is_not_base64_is_not_kept_as_a_screenshot() {
        let dir = tempfile::tempdir().unwrap();

        assert!(save_screenshot(dir.path(), "not base64 !!").is_err());
    }

    #[tokio::test]
    async fn a_memo_is_a_file_of_its_title_in_the_data_directory_kept_as_a_resource() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();

        let new = new_memo(dir.path(), " Release plan ", None, data.path())
            .await
            .unwrap();

        let path = PathBuf::from(&new.target);
        assert!(tsumugi_model::is_memo_path(&path));
        assert_eq!(
            path.parent(),
            Some(tsumugi_model::memo_dir(data.path()).as_path())
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# Release plan\n\n"
        );
        assert_eq!(new.label.as_deref(), Some("Release plan"));
    }

    #[tokio::test]
    async fn a_memo_without_a_title_is_refused_and_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();

        assert!(new_memo(dir.path(), "  ", None, data.path()).await.is_err());
        assert!(!tsumugi_model::memo_dir(data.path()).exists());
    }

    #[tokio::test]
    async fn an_oversized_memo_title_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let title = "x".repeat(257);
        assert!(
            new_memo(dir.path(), &title, None, data.path())
                .await
                .is_err()
        );
        assert!(!tsumugi_model::memo_dir(data.path()).exists());
    }

    #[tokio::test]
    async fn a_failed_memo_registration_removes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let new = new_memo(dir.path(), "Title", None, data.path())
            .await
            .unwrap();
        let path = PathBuf::from(&new.target);
        assert!(register_memo(&path, new).await.is_err());
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn dropping_a_memo_removes_its_file_and_no_other_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let memo = new_memo(dir.path(), "A", None, data.path()).await.unwrap();
        let outside = dir.path().join("b.memo.md");
        std::fs::write(&outside, "kept").unwrap();

        forget_memo_file(data.path(), &memo.id, &memo.target);
        forget_memo_file(data.path(), &memo.id, &outside.to_string_lossy());

        assert!(!Path::new(&memo.target).exists());
        assert!(outside.exists());
    }

    #[tokio::test]
    async fn nothing_is_kept_from_a_directory_that_is_not_there() {
        let dir = tempfile::tempdir().unwrap();

        let refused = new_resource(&dir.path().join("gone"), "/etc/hosts", None, None).await;

        assert!(refused.is_err());
    }
}
