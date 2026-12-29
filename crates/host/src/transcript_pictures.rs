//! The pictures the user's messages carried and the agent's calls returned,
//! kept as files so the phone can ask for each by its path as it asks for any
//! image.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use tsumugi_agents::links::{Picture, Pictures};
use tsumugi_protocol::MessagePictures;

use crate::paths::state_dir;

/// Where the pictures of conversations are kept.
pub fn dir() -> PathBuf {
    crate::environment::current().map_or_else(
        || state_dir().join("tsumugi").join("transcript-pictures"),
        |c| c.root.join("state/transcript-pictures"),
    )
}

/// Write the pictures not kept before into `dir`, then say where each
/// message's are. A picture is named by what it is made of, so one already
/// there is left as it is. One named by a whole path is the agent's own file,
/// told by that path.
pub fn kept(dir: &Path, pictures: Pictures) -> Vec<MessagePictures> {
    for picture in &pictures.fresh {
        let _ = keep(dir, picture);
    }
    pictures
        .by_message
        .into_iter()
        .map(|(message, names)| MessagePictures {
            stamps: Default::default(),
            message,
            paths: names.into_iter().map(|name| dir.join(name)).collect(),
        })
        .collect()
}

fn keep(dir: &Path, picture: &Picture) -> std::io::Result<()> {
    use tsumugi_sys::fs::{DirBuilderExt, OpenOptionsExt};
    // A name is a hash and an extension; nothing else is written under it.
    if picture.name.contains(['/', '\\']) {
        return Ok(());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(picture.data.trim())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(&picture.name));
    match created {
        Ok(mut file) => file.write_all(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

fn cached(name: &str) -> bool {
    let Some((hash, rest)) = name.split_once('-') else {
        return false;
    };
    let Some((len, ext)) = rest.split_once('.') else {
        return false;
    };
    hash.len() == 16
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && len.parse::<usize>().is_ok_and(|n| n.to_string() == len)
        && matches!(ext, "png" | "jpg" | "webp" | "gif")
}

pub(crate) fn prune(dir: &Path, active: &HashSet<PathBuf>, limit: u64) {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = dir.read_dir() else { return };
    let mut total = 0u64;
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(cached) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        total = total.saturating_add(meta.len());
        if !active.contains(&entry.path())
            && let Ok(time) = meta.modified()
        {
            candidates.push((time, entry.path(), meta.len()));
        }
    }
    candidates.sort_unstable();
    for (time, path, size) in candidates {
        if total <= limit && time.elapsed().unwrap_or_default() <= Duration::from_secs(30 * 86400) {
            break;
        }
        if path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.modified().ok() == Some(time))
            && std::fs::remove_file(path).is_ok()
        {
            total = total.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_message_s_pictures_are_written_once_and_told_by_path() {
        let dir = tempfile::tempdir().unwrap();
        let pictures = || Pictures {
            by_message: vec![
                (1, vec!["a.png".into(), "b.jpg".into()]),
                (3, vec!["a.png".into()]),
                (4, vec!["/agent/own.jpg".into()]),
            ],
            fresh: vec![
                Picture {
                    name: "a.png".into(),
                    data: "iVBORw0KGgo=".into(),
                },
                Picture {
                    name: "b.jpg".into(),
                    data: "/9j/".into(),
                },
                Picture {
                    name: "../out.png".into(),
                    data: "iVBORw0KGgo=".into(),
                },
            ],
        };
        let told = kept(dir.path(), pictures());
        assert_eq!(told.len(), 3);
        // One the agent keeps itself stays where it is.
        assert_eq!(told[2].paths, [Path::new("/agent/own.jpg")]);
        assert_eq!(told[0].message, 1);
        assert_eq!(
            told[0].paths,
            [dir.path().join("a.png"), dir.path().join("b.jpg")]
        );
        assert_eq!(
            std::fs::read(dir.path().join("a.png")).unwrap(),
            b"\x89PNG\r\n\x1a\n"
        );
        assert_eq!(
            std::fs::read(dir.path().join("b.jpg")).unwrap(),
            [0xff, 0xd8, 0xff]
        );
        assert!(!dir.path().parent().unwrap().join("out.png").exists());
        // Kept again, nothing is written over.
        std::fs::write(dir.path().join("a.png"), b"changed").unwrap();
        kept(dir.path(), pictures());
        assert_eq!(std::fs::read(dir.path().join("a.png")).unwrap(), b"changed");
    }
}

#[test]
fn cleanup_keeps_open_pictures_and_unrelated_files_and_restores_evicted_data() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let name = "abcdef1234567890-4.png";
    let pictures = || Pictures {
        by_message: vec![(1, vec![name.into()])],
        fresh: vec![Picture {
            name: name.into(),
            data: "YWJj".into(),
        }],
    };
    let path = kept(d, pictures())[0].paths[0].clone();
    let old = d.join("abcdef1234567891-4.jpg");
    let expired = d.join("abcdef1234567892-4.gif");
    let other = d.join("notes.png");
    let active = d.join("abcdef1234567893-4.webp");
    for (file, days) in [(&old, 1), (&expired, 31), (&other, 40), (&active, 40)] {
        std::fs::write(file, b"abc").unwrap();
        std::fs::File::open(file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86400))
            .unwrap();
    }
    #[cfg(unix)]
    let link = d.join("abcdef1234567894-4.jpg");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, &link).unwrap();
    prune(d, &[active.clone()].into(), 6);
    assert!(active.exists() && other.exists() && path.exists());
    assert!(!expired.exists() && !old.exists());
    prune(d, &Default::default(), 0);
    #[cfg(unix)]
    assert!(link.is_symlink());
    assert!(!path.exists());
    kept(d, pictures());
    assert_eq!(std::fs::read(path).unwrap(), b"abc");
}
