//! The environment a window is opened in.
use std::path::Path;

use tsumugi_connect::environments::{Catalog, Environment};
use tsumugi_model::{EnvironmentId, paths};

/// What the user calls the environment this process works in.
pub fn active_name() -> String {
    let binding = tsumugi_connect::environments::active().ok().flatten();
    binding.map_or_else(
        || "This computer".into(),
        |binding| {
            Catalog::load(&Catalog::path())
                .ok()
                .and_then(|c| {
                    c.environments
                        .into_iter()
                        .find(|p| p.id == binding.environment)
                })
                .map_or(binding.name, |p| p.name)
        },
    )
}

/// Where the work of this window's environment keeps its data on this
/// computer.
pub fn work_data_dir() -> Result<std::path::PathBuf, String> {
    let data = paths::data_dir();
    tsumugi_connect::environments::active()?.map_or(Ok(data.clone()), |binding| {
        binding.local_data_dir(&paths::state_dir(), &data)
    })
}

/// Archive `environment` in the catalog at `path`, refusing to when another
/// window saved it since it was read.
pub fn archive(path: &Path, environment: &EnvironmentId) -> Result<(), String> {
    change(path, environment, |kept| kept.archived = true)
}

/// Call `environment` in the catalog at `path` by `name`, keeping what it is,
/// refusing to when the catalog changed since the `seen` revision the name
/// was typed over.
pub fn rename(
    path: &Path,
    environment: &EnvironmentId,
    name: &str,
    seen: u64,
) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the environment a name".into());
    }
    let mut catalog = Catalog::load(path)?;
    catalog
        .environments
        .iter_mut()
        .find(|e| EnvironmentId::new(&e.id) == *environment)
        .ok_or("The environment is no longer listed")?
        .name = name.into();
    catalog.save(path, seen)
}

/// Change `environment` in the catalog at `path` as `edit` does, refusing to
/// when another window saved it since it was read.
fn change(
    path: &Path,
    environment: &EnvironmentId,
    edit: impl FnOnce(&mut Environment),
) -> Result<(), String> {
    let mut catalog = Catalog::load(path)?;
    let revision = catalog.revision;
    let kept = catalog
        .environments
        .iter_mut()
        .find(|e| EnvironmentId::new(&e.id) == *environment)
        .ok_or("The environment is no longer listed")?;
    edit(kept);
    catalog.save(path, revision)
}
