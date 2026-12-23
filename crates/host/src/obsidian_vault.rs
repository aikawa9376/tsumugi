//! The work environment's Obsidian Vault reference and its current availability.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tsumugi_protocol::{ObsidianVault, ObsidianVaultEdit as Edit, ObsidianVaultStatus as Status};
#[cfg(unix)]
use tsumugi_sys::fs::{O_NOFOLLOW, O_NONBLOCK, OpenOptionsExt};

use crate::delegation::protocol::VaultIntent as Intent;

mod mount;
#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Resolution {
    /// The resolved directory, provided only when usable for the requested operation.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    status: Status,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Mount {
    point: PathBuf,
    source: Vec<u8>,
    root: Vec<u8>,
    kind: Vec<u8>,
    id: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Selection {
    path: PathBuf,
    resolved: PathBuf,
    mount: Mount,
}

trait Probe {
    fn mount(&self, path: &Path) -> Result<Mount, Status>;
    fn access(&self, path: &Path, intent: Intent) -> Result<(), Status>;
}

impl Resolution {
    /// The vault's folder, or why it cannot be used as it was asked for.
    pub(crate) fn usable(self) -> Result<PathBuf, String> {
        self.path.ok_or_else(|| match self.status {
            Status::Unset => "No default Obsidian vault is set on this work machine".into(),
            status => format!("The default Obsidian vault cannot be written: {status:?}"),
        })
    }
}

pub(crate) async fn read() -> Result<ObsidianVault, String> {
    let kept = crate::environment::spawn_blocking(|| load(&config_file()))
        .await
        .map_err(|error| error.to_string())??;
    let Some(kept) = kept else {
        return Ok(ObsidianVault {
            path: None,
            status: Status::Unset,
        });
    };
    let path = kept.path.clone();
    let status = check(move || Ok(assess(&kept, &mount::Native)))
        .await
        .unwrap_or(Status::Unavailable);
    Ok(ObsidianVault {
        path: Some(path),
        status,
    })
}

pub(crate) async fn set(edit: Edit) -> Result<ObsidianVault, String> {
    let selected = match edit {
        Edit::Select { path } => Some(check(move || select(path, &mount::Native)).await?),
        Edit::Clear => None,
    };
    // Only the completed validation reaches the atomic write. Clearing needs no probe.
    crate::environment::spawn_blocking(move || commit(&config_file(), selected))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) async fn lookup(intent: Intent) -> Result<Resolution, String> {
    check(move || lookup_at(&config_file(), intent, &mount::Native)).await
}

async fn check<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    static PROBES: Semaphore = Semaphore::const_new(8);
    let permit = PROBES
        .try_acquire()
        .map_err(|_| "Too many Obsidian Vault availability checks are still running".to_owned())?;
    let worker = crate::environment::spawn_blocking(move || {
        // A filesystem call can outlast the caller's timeout.
        let _permit = permit;
        operation()
    });
    tokio::time::timeout(Duration::from_secs(3), worker)
        .await
        .map_err(|_| "The Obsidian Vault availability check timed out".to_owned())?
        .map_err(|error| error.to_string())?
}

fn config_file() -> PathBuf {
    crate::paths::config_dir().join("obsidian-vault.json")
}

fn load(file: &Path) -> Result<Option<Selection>, String> {
    match read_record(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("Cannot read the saved Obsidian Vault setting: {error}")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read the Obsidian Vault setting: {error}")),
    }
}

fn read_record(path: &Path) -> io::Result<Vec<u8>> {
    #[cfg(unix)]
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)?;
    #[cfg(windows)]
    let file = tsumugi_sys::fs::open_regular_no_follow(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("the record is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(256 * 1024).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
fn read_at(file: &Path, probe: &impl Probe) -> Result<ObsidianVault, String> {
    Ok(match load(file)? {
        Some(kept) => ObsidianVault {
            status: assess(&kept, probe),
            path: Some(kept.path),
        },
        None => ObsidianVault {
            path: None,
            status: Status::Unset,
        },
    })
}

fn select(path: PathBuf, probe: &impl Probe) -> Result<(Selection, Status), String> {
    if !path.is_absolute() {
        return Err("Choose an absolute folder path on the work machine".into());
    }
    (|| {
        let resolved = directory(&path)?;
        let mount = probe.mount(&resolved)?;
        let kept = Selection {
            path,
            resolved,
            mount,
        };
        let status = assess(&kept, probe);
        match status {
            Status::Ready | Status::ReadOnly | Status::WriteDenied => Ok((kept, status)),
            _ => Err(status),
        }
    })()
    .map_err(|status| match status {
        Status::Missing => "The selected path is missing or is not a folder",
        Status::Unmounted => "The selected folder's backing mount is unavailable",
        Status::PermissionDenied => "The work host cannot read the selected folder",
        Status::Unsupported => {
            "This work host does not support verifying the folder's backing mount"
        }
        _ => "The work host could not verify the selected folder",
    })
    .map_err(str::to_owned)
}

fn commit(file: &Path, selected: Option<(Selection, Status)>) -> Result<ObsidianVault, String> {
    let text = serde_json::to_string(&selected.as_ref().map(|(kept, _)| kept))
        .map_err(|error| error.to_string())?;
    crate::config::write_owned(file, &text)
        .map_err(|error| format!("Cannot save the Obsidian Vault setting: {error}"))?;
    Ok(match selected {
        Some((kept, status)) => ObsidianVault {
            path: Some(kept.path),
            status,
        },
        None => ObsidianVault {
            path: None,
            status: Status::Unset,
        },
    })
}

fn lookup_at(file: &Path, intent: Intent, probe: &impl Probe) -> Result<Resolution, String> {
    let Some(kept) = load(file)? else {
        return Ok(Resolution {
            path: None,
            status: Status::Unset,
        });
    };
    let status = assess(&kept, probe);
    let usable = status == Status::Ready
        || matches!(intent, Intent::Read)
            && matches!(status, Status::ReadOnly | Status::WriteDenied);
    Ok(Resolution {
        path: usable.then_some(kept.resolved),
        status,
    })
}

fn directory(path: &Path) -> Result<PathBuf, Status> {
    let resolved = tsumugi_sys::fs::canonicalize(path).map_err(status_of)?;
    if std::fs::metadata(&resolved).map_err(status_of)?.is_dir() {
        Ok(resolved)
    } else {
        Err(Status::Missing)
    }
}

fn status_of(error: io::Error) -> Status {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Status::Missing,
        io::ErrorKind::PermissionDenied => Status::PermissionDenied,
        _ => Status::Unavailable,
    }
}

fn assess(kept: &Selection, probe: &impl Probe) -> Status {
    let checked = (|| {
        // A directory covered by a departed mount can look like a valid vault.
        match probe.mount(&kept.mount.point) {
            Ok(now) if now == kept.mount => {}
            Ok(_) | Err(Status::Missing) => return Err(Status::Unmounted),
            Err(status) => return Err(status),
        }
        if directory(&kept.path)? != kept.resolved {
            return Err(Status::Missing);
        }
        probe.access(&kept.resolved, Intent::Read)?;
        let save = probe.access(&kept.resolved, Intent::Save);
        if probe.mount(&kept.resolved)? != kept.mount {
            return Err(Status::Unmounted);
        }
        save
    })();
    checked.err().unwrap_or(Status::Ready)
}
