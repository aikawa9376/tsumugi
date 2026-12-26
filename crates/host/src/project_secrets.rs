//! Private project entries. Only this store reads and replaces the files.
use crate::delegation::protocol::RunWithSecrets;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tsumugi_protocol::{Answer, Ask, ProjectSecret, ProjectSecretKind, Secret};

mod mask;
mod run;
#[cfg(all(test, unix))]
mod tests;

const OUTPUT_LIMIT: usize = 32 * 1024;
const MAX_VALUE: usize = 16 * 1024;
const MAX_COMMAND: usize = 4096;
pub(crate) type Entries = BTreeMap<String, Entry>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Entry {
    kind: ProjectSecretKind,
    description: String,
    allowed_commands: Vec<Vec<String>>,
    updated_ms: u64,
    value: Secret,
    // JSON object keys must be strings. A serialized argv preserves empty arguments.
    #[serde(default)]
    approvals: BTreeMap<String, Fingerprint>,
}

impl Entry {
    // A concurrent approval can add a fingerprint while the question is open.
    fn same_definition(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.description == other.description
            && self.allowed_commands == other.allowed_commands
            && self.updated_ms == other.updated_ms
            && self.value == other.value
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Fingerprint {
    cwd: PathBuf,
    program: PathBuf,
    files: Vec<(usize, PathBuf, String)>,
}

#[derive(Clone)]
pub(crate) struct Store(PathBuf);
impl Store {
    pub(crate) fn here() -> Self {
        Self(crate::paths::data_dir().join("project-secrets"))
    }
    fn path(&self, project: &str) -> PathBuf {
        self.0.join(format!(
            "{}.json",
            crate::mcp_servers::hex(&Sha256::digest(project.as_bytes()))
        ))
    }
    fn lock(&self, exclusive: bool) -> Result<std::fs::File, String> {
        crate::mcp_servers::locked(&self.0, exclusive)
    }
    fn load(&self, project: &str) -> Result<Entries, String> {
        match std::fs::read(self.path(project)) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| "Cannot read project secrets".into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Entries::new()),
            Err(_) => Err("Cannot open project secrets".into()),
        }
    }
    fn write(&self, project: &str, entries: &Entries) -> Result<(), String> {
        let data = serde_json::to_vec(entries).map_err(|_| "Cannot encode project secrets")?;
        tsumugi_sys::fs::replace(self.path(project), &data, 0o600)
            .map_err(|_| "Cannot save project secrets".into())
    }
    pub(crate) fn list(&self, project: &str) -> Result<Vec<ProjectSecret>, String> {
        let _lock = self.lock(false)?;
        Ok(public(self.load(project)?))
    }
    fn apply(&self, ask: Ask) -> Result<Answer, String> {
        let project = match &ask {
            Ask::ListProjectSecrets { project } => {
                return self
                    .list(project)
                    .map(|entries| Answer::ProjectSecrets { entries });
            }
            Ask::SaveProjectSecret { project, .. } | Ask::DeleteProjectSecret { project, .. } => {
                project.clone()
            }
            _ => unreachable!(),
        };
        let _lock = self.lock(true)?;
        let mut entries = self.load(&project)?;
        match ask {
            Ask::DeleteProjectSecret { name, .. } => {
                entries.remove(&name);
            }
            Ask::SaveProjectSecret {
                name,
                kind,
                description,
                allowed_commands,
                value,
                ..
            } => {
                validate_name(&name)?;
                for argv in &allowed_commands {
                    run::display(argv)?;
                }
                let old = entries.remove(&name);
                let value = value
                    .or_else(|| {
                        old.as_ref()
                            .filter(|e| e.kind == kind && kind == ProjectSecretKind::Secret)
                            .map(|e| e.value.clone())
                    })
                    .ok_or("A new value is required")?;
                validate_value(kind, &value)?;
                let approvals = old
                    .filter(|e| {
                        e.value == value && e.kind == kind && e.allowed_commands == allowed_commands
                    })
                    .map(|e| e.approvals)
                    .unwrap_or_default();
                let updated_ms = tsumugi_model::time::now_ms();
                entries.insert(
                    name,
                    Entry {
                        kind,
                        description,
                        allowed_commands,
                        updated_ms,
                        value,
                        approvals,
                    },
                );
            }
            _ => unreachable!(),
        }
        self.write(&project, &entries)?;
        Ok(Answer::ProjectSecrets {
            entries: public(entries),
        })
    }

    fn selected(&self, project: &str, names: &[String]) -> Result<(Entries, Vec<String>), String> {
        if names.is_empty() {
            return Err("Select at least one Secret or Variable".into());
        }
        names.iter().try_for_each(|name| not_loading(name))?;
        let mut entries = self.load(project)?;
        let mut missing: Vec<_> = names
            .iter()
            .filter(|n| !entries.contains_key(*n))
            .cloned()
            .collect();
        missing.sort();
        missing.dedup();
        if missing.len() > 8 || missing.iter().any(|n| validate_name(n).is_err()) {
            return Err(format!("Unknown project entries: {}", missing.join(", ")));
        }
        entries.retain(|name, _| names.contains(name));
        Ok((entries, missing))
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .enumerate()
            .all(|(i, c)| c == b'_' || c.is_ascii_uppercase() || i > 0 && c.is_ascii_digit())
    {
        return Err(
            "A name has only the letters A to Z, digits and _, and does not start with a digit"
                .into(),
        );
    }
    not_loading(name)
}

fn not_loading(name: &str) -> Result<(), String> {
    if crate::env::reserved_delegation(name) || LOADING.contains(&name) {
        return Err(format!(
            "{name} changes how commands run or act. Choose another name"
        ));
    }
    Ok(())
}

/// Names that change which code an approved command runs.
const LOADING: [&str; 8] = [
    "PATH",
    "BASH_ENV",
    "LD_PRELOAD",
    "LD_AUDIT",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
];

fn validate_value(kind: ProjectSecretKind, value: &Secret) -> Result<(), String> {
    let text = value.expose();
    if text.contains('\0')
        || text.len() > MAX_VALUE
        || kind == ProjectSecretKind::Secret && text.len() < 4
    {
        return Err(
            "Values cannot contain NUL or exceed 16384 bytes. Secrets need at least four bytes"
                .into(),
        );
    }

    Ok(())
}

#[derive(Clone)]
pub(crate) struct Request {
    pub names: Vec<String>,
    pub until: tokio::time::Instant,
    pub store: Store,
    pub project: String,
}

impl Request {
    pub fn prepare(
        &self,
        values: BTreeMap<String, Secret>,
    ) -> Result<(std::fs::File, Entries), String> {
        if values.keys().ne(self.names.iter()) {
            return Err("Supply exactly the requested Secrets".into());
        }
        let mut added = Entries::new();
        for (name, value) in values {
            validate_value(ProjectSecretKind::Secret, &value)?;
            added.insert(
                name,
                Entry {
                    kind: ProjectSecretKind::Secret,
                    description: String::new(),
                    allowed_commands: vec![],
                    updated_ms: tsumugi_model::time::now_ms(),
                    value,
                    approvals: BTreeMap::new(),
                },
            );
        }
        Ok((self.store.lock(true)?, added))
    }
    pub fn save(&self, added: Entries) -> Result<Entries, String> {
        let mut entries = self.store.load(&self.project)?;
        if added.keys().any(|n| entries.contains_key(n)) {
            return Err("A requested key already exists. No Secrets were saved".into());
        }
        entries.extend(added.clone());
        self.store.write(&self.project, &entries)?;
        Ok(added)
    }
}

fn public(entries: Entries) -> Vec<ProjectSecret> {
    entries
        .into_iter()
        .map(|(name, e)| ProjectSecret {
            name,
            kind: e.kind,
            description: e.description,
            allowed_commands: e.allowed_commands,
            updated_ms: e.updated_ms,
            set: true,
            value: (e.kind == ProjectSecretKind::Variable).then(|| e.value.expose().to_owned()),
        })
        .collect()
}

pub(crate) async fn answer(ask: Ask) -> Result<Answer, String> {
    use crate::delegation::app::{root, with_store};
    with_store(&root(), move |db| {
        let (Ask::ListProjectSecrets { project }
        | Ask::SaveProjectSecret { project, .. }
        | Ask::DeleteProjectSecret { project, .. }) = &ask
        else {
            unreachable!()
        };
        db.project(project)?;
        Ok(Store::here().apply(ask))
    })
    .await
    .map_err(|e| e.message)?
}

pub(crate) fn within_project(dir: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let dir = dir.canonicalize().ok()?;
    (dir.is_dir()
        && roots
            .iter()
            .any(|root| root.canonicalize().is_ok_and(|root| dir.starts_with(root))))
    .then_some(dir)
}

pub(crate) struct Run {
    pub project_name: String,
    pub agent: tsumugi_model::Agent,
    pub store: Store,
    pub project: String,
    pub session: String,
    pub name: String,
    pub roots: Vec<PathBuf>,
    pub cwd: PathBuf,
    pub read_only: bool,
}
