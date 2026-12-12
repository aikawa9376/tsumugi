use super::*;

fn set_at(file: &Path, edit: Edit, probe: &impl Probe) -> Result<ObsidianVault, String> {
    let selected = match edit {
        Edit::Select { path } => Some(select(path, probe)?),
        Edit::Clear => None,
    };
    commit(file, selected)
}

struct Filesystem {
    mount: Option<Mount>,
    read: Result<(), Status>,
    save: Result<(), Status>,
}

impl Probe for Filesystem {
    fn mount(&self, _: &Path) -> Result<Mount, Status> {
        self.mount.clone().ok_or(Status::Missing)
    }

    fn access(&self, _: &Path, intent: Intent) -> Result<(), Status> {
        match intent {
            Intent::Read => self.read,
            Intent::Save => self.save,
        }
    }
}

fn mounted(point: &Path) -> Filesystem {
    Filesystem {
        mount: Some(Mount {
            point: point.to_owned(),
            source: b"test volume".to_vec(),
            root: b"/".to_vec(),
            kind: b"test filesystem".to_vec(),
            id: Some("test id".into()),
        }),
        read: Ok(()),
        save: Ok(()),
    }
}

struct Fixture {
    temp: tempfile::TempDir,
    config: PathBuf,
    vault: PathBuf,
    filesystem: Filesystem,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let point = root.join("drive");
        let vault = point.join("My Vault");
        std::fs::create_dir_all(&vault).unwrap();
        Self {
            temp,
            config: root.join("config/vault.json"),
            vault,
            filesystem: mounted(&point),
        }
    }

    fn select(&self) -> Result<ObsidianVault, String> {
        self.edit(Edit::Select {
            path: self.vault.clone(),
        })
    }

    fn edit(&self, edit: Edit) -> Result<ObsidianVault, String> {
        set_at(&self.config, edit, &self.filesystem)
    }

    fn read(&self) -> ObsidianVault {
        read_at(&self.config, &self.filesystem).unwrap()
    }

    fn lookup(&self, intent: Intent) -> Resolution {
        lookup_at(&self.config, intent, &self.filesystem).unwrap()
    }
}

#[test]
fn obsidian_vault_keeps_the_last_selection_and_clears_an_unavailable_reference() {
    let mut f = Fixture::new();
    assert_eq!(f.read().status, Status::Unset);
    assert_eq!(f.select().unwrap().status, Status::Ready);
    let missing = f.temp.path().join("absent");
    assert!(
        f.edit(Edit::Select {
            path: missing.clone()
        })
        .is_err()
    );
    assert!(!missing.exists());
    let file = f.temp.path().join("file");
    std::fs::write(&file, "").unwrap();
    assert!(f.edit(Edit::Select { path: file }).is_err());
    assert_eq!(f.lookup(Intent::Read).path, Some(f.vault.clone()));
    let replacement = f.vault.with_file_name("another vault");
    std::fs::create_dir(&replacement).unwrap();
    f.edit(Edit::Select {
        path: replacement.clone(),
    })
    .unwrap();
    assert_eq!(f.lookup(Intent::Read).path, Some(replacement.clone()));
    f.filesystem.mount = None;
    assert_eq!(f.read().path.as_ref(), Some(&replacement));
    assert_eq!(f.edit(Edit::Clear).unwrap().status, Status::Unset);
    assert_eq!(f.read().status, Status::Unset);
    assert!(f.vault.is_dir());
}

#[tokio::test]
async fn obsidian_vault_is_read_again_after_restart_and_isolated_by_host_environment() {
    use crate::environment::{Environment, run};

    let f = Fixture::new();
    let work = Environment::at("work", f.temp.path()).unwrap();
    run(Some(work), async {
        set_at(
            &config_file(),
            Edit::Select {
                path: f.vault.clone(),
            },
            &f.filesystem,
        )
        .unwrap();
    })
    .await;
    let other = Environment::at("other", f.temp.path()).unwrap();
    run(Some(other), async {
        assert_eq!(
            read_at(&config_file(), &f.filesystem).unwrap().status,
            Status::Unset
        );
    })
    .await;
    let reopened = Environment::at("work", f.temp.path()).unwrap();
    run(Some(reopened), async {
        assert_eq!(
            lookup_at(&config_file(), Intent::Read, &f.filesystem)
                .unwrap()
                .path,
            Some(f.vault)
        );
    })
    .await;
}

#[test]
fn obsidian_vault_does_not_resolve_an_unmounted_or_replaced_drive() {
    let mut f = Fixture::new();
    f.select().unwrap();
    let original = f.filesystem.mount.take().unwrap();
    assert!(f.vault.is_dir());
    assert_eq!(f.read().status, Status::Unmounted);
    assert_eq!(f.lookup(Intent::Read).path, None);
    f.filesystem.mount = Some(Mount {
        id: Some("different drive".into()),
        ..original.clone()
    });
    assert_eq!(f.read().status, Status::Unmounted);
    assert_eq!(f.lookup(Intent::Save).path, None);
    f.filesystem.mount = Some(original);
    assert_eq!(f.lookup(Intent::Save).path, Some(f.vault.clone()));
    std::fs::remove_dir(&f.vault).unwrap();
    assert_eq!(f.read().status, Status::Missing);
}

#[cfg(unix)]
#[test]
fn obsidian_vault_preserves_the_selected_spelling_and_reports_a_dangling_link() {
    let f = Fixture::new();
    let alias = f.temp.path().join("alias");
    std::os::unix::fs::symlink(&f.vault, &alias).unwrap();
    assert_eq!(
        f.edit(Edit::Select {
            path: alias.clone()
        })
        .unwrap()
        .path,
        Some(alias.clone())
    );
    assert_eq!(f.lookup(Intent::Read).path, Some(f.vault.clone()));
    std::fs::remove_dir(&f.vault).unwrap();
    assert_eq!(
        f.read(),
        ObsidianVault {
            path: Some(alias),
            status: Status::Missing
        }
    );
}

#[test]
fn obsidian_vault_distinguishes_read_denial_write_denial_and_a_read_only_mount() {
    let mut f = Fixture::new();
    f.filesystem.save = Err(Status::ReadOnly);
    assert_eq!(f.select().unwrap().status, Status::ReadOnly);
    assert_eq!(f.lookup(Intent::Read).path, Some(f.vault.clone()));
    assert_eq!(
        f.lookup(Intent::Save),
        Resolution {
            path: None,
            status: Status::ReadOnly
        }
    );

    f.filesystem.save = Err(Status::WriteDenied);
    assert_eq!(f.read().status, Status::WriteDenied);
    assert_eq!(f.lookup(Intent::Read).path, Some(f.vault.clone()));
    assert_eq!(
        f.lookup(Intent::Save),
        Resolution {
            path: None,
            status: Status::WriteDenied
        }
    );

    f.filesystem.read = Err(Status::PermissionDenied);
    assert_eq!(f.read().status, Status::PermissionDenied);
    assert_eq!(
        f.lookup(Intent::Read),
        Resolution {
            path: None,
            status: Status::PermissionDenied
        }
    );
}

#[cfg(unix)]
#[test]
fn obsidian_vault_never_reads_or_replaces_the_target_of_a_record_link() {
    let f = Fixture::new();
    let unrelated = f.temp.path().join("unrelated");
    std::fs::write(&unrelated, "original bytes").unwrap();
    std::fs::create_dir_all(f.config.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&unrelated, &f.config).unwrap();
    assert!(read_record(&f.config).is_err());
    assert_eq!(f.edit(Edit::Clear).unwrap().status, Status::Unset);
    assert_eq!(
        std::fs::read_to_string(&unrelated).unwrap(),
        "original bytes"
    );
    assert!(!std::fs::symlink_metadata(&f.config).unwrap().is_symlink());
}
