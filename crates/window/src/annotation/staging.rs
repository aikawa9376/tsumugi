//! Client-side copies of images attached to drafts on a remote work machine.

use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use dioxus::prelude::ReadableExt;
use tsumugi_core::{attach::Input, viewers::media_type};
use tsumugi_model::{EnvironmentId, paths::instance_state};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;

const PREFIX: &str = ".tsumugi-client-image";
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn directory() -> PathBuf {
    instance_state().join("draft-images")
}

pub(crate) fn local_source(path: &Path) -> Option<PathBuf> {
    let suffix = path.strip_prefix(PREFIX).ok()?;
    let mut parts = suffix.components();
    let Component::Normal(name) = parts.next()? else {
        return None;
    };
    if parts.next().is_some()
        || !name.to_str()?.starts_with("image-")
        || !tsumugi_core::attach::is_picture(suffix)
    {
        return None;
    }
    Some(directory().join(name))
}

fn stage_in(dir: &Path, mime: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let extension = match mime {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        _ => return Err("Unsupported image format".into()),
    };
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let mut file = tempfile::Builder::new()
        .prefix("image-")
        .suffix(extension)
        .tempfile_in(dir)
        .map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    let (_, path) = file.keep().map_err(|error| error.to_string())?;
    let name = path.file_name().ok_or("The draft image has no file name")?;
    Ok(Path::new(PREFIX).join(name))
}

fn stage(mime: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = directory();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let expired = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age > MAX_AGE);
            if expired && local_source(&Path::new(PREFIX).join(entry.file_name())).is_some() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    stage_in(&dir, mime, bytes)
}

async fn stage_encoded(mime: String, data: String) -> Result<PathBuf, String> {
    tokio::task::spawn_blocking(move || {
        let bytes = STANDARD.decode(data).map_err(|error| error.to_string())?;
        stage(&mime, &bytes)
    })
    .await
    .map_err(|error| error.to_string())?
}

pub(crate) async fn stage_file(path: PathBuf) -> Result<PathBuf, String> {
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
        stage(media_type(&path), &bytes)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn keep_ask(input: Input, mime: String, data: String) -> Ask {
    match input {
        Input::Prompt => Ask::KeepImage { mime, data },
        _ => Ask::KeepAttachment { mime, data },
    }
}

pub(crate) async fn keep_or_stage(
    app: AppCtx,
    environment: &EnvironmentId,
    input: Input,
    mime: String,
    data: String,
) -> Result<PathBuf, String> {
    if !app.hosts.peek().is_local(environment) {
        return stage_encoded(mime, data).await;
    }
    kept_image(app.ask_in(environment, keep_ask(input, mime, data)).await)
}

pub(crate) fn kept_image(answer: Answer) -> Result<PathBuf, String> {
    match answer {
        Answer::Kept { path } => Ok(path),
        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
        answer => Err(format!("The work host answered {answer:?}")),
    }
}

pub(crate) async fn attachment_bytes(
    app: AppCtx,
    environment: &EnvironmentId,
    path: &Path,
) -> Result<Arc<[u8]>, String> {
    let source = local_source(path).or_else(|| {
        app.hosts
            .peek()
            .is_local(environment)
            .then(|| path.to_path_buf())
    });
    if let Some(source) = source {
        return tokio::task::spawn_blocking(move || std::fs::read(source).map(Arc::from))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string());
    }
    match app
        .ask_in(
            environment,
            Ask::Picture {
                path: path.to_path_buf(),
                whole: true,
            },
        )
        .await
    {
        Answer::Picture { url: Some(url) } => {
            let (_, data) = url
                .split_once(',')
                .ok_or("The work host returned an invalid image")?;
            STANDARD
                .decode(data)
                .map(Arc::from)
                .map_err(|error| error.to_string())
        }
        _ => Err("The work machine could not read the attached image".into()),
    }
}

pub(super) async fn save_png(
    app: AppCtx,
    environment: &EnvironmentId,
    input: Input,
    png: Vec<u8>,
) -> Result<PathBuf, String> {
    if !app.hosts.peek().is_local(environment) {
        return tokio::task::spawn_blocking(move || stage("image/png", &png))
            .await
            .map_err(|error| error.to_string())?;
    }
    let file = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let mut file = tempfile::Builder::new()
            .prefix("annotation-")
            .suffix(".png")
            .tempfile()?;
        file.write_all(&png)?;
        Ok(file)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let path = file.path().to_path_buf();
    let ask = if input == Input::Prompt {
        Ask::KeepImageFile { path }
    } else {
        Ask::KeepAttachmentFile { path }
    };
    kept_image(app.ask_in(environment, ask).await)
}

/// Resolve client copies to work-host paths only when their draft is submitted.
/// References for other files and links pass through in the same position.
pub(crate) async fn send_paths(
    app: AppCtx,
    environment: &EnvironmentId,
    input: Input,
    paths: &[PathBuf],
) -> Result<Vec<PathBuf>, String> {
    let mut ready = Vec::with_capacity(paths.len());
    for path in paths {
        let Some(source) = local_source(path) else {
            ready.push(path.clone());
            continue;
        };
        let mime = media_type(path);
        let data = tokio::task::spawn_blocking(move || -> Result<String, String> {
            let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
            if bytes.len().div_ceil(3) * 4 > tsumugi_protocol::client::MAX_FRAME - 1024 {
                return Err("The attached image is too large to send to the work machine".into());
            }
            Ok(STANDARD.encode(bytes))
        })
        .await
        .map_err(|error| error.to_string())??;
        let path = kept_image(
            app.ask_in(environment, keep_ask(input, mime.into(), data))
                .await,
        )?;
        ready.push(path);
    }
    Ok(ready)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staged_image_is_a_preserved_client_copy_with_an_opaque_draft_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = stage_in(dir.path(), "image/jpeg", b"source").unwrap();
        assert_eq!(path.parent(), Some(Path::new(PREFIX)));
        assert_eq!(path.extension().unwrap(), "jpg");
        assert_eq!(
            std::fs::read(dir.path().join(path.file_name().unwrap())).unwrap(),
            b"source"
        );
        assert!(local_source(&path).is_some());
        assert!(local_source(&Path::new(PREFIX).join("../image-other.png")).is_none());
        assert!(local_source(Path::new("/work/host.png")).is_none());
    }
}
