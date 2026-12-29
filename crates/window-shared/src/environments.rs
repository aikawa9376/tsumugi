//! The environment a window is opened in.
use tsumugi_connect::environments::Catalog;
use tsumugi_model::paths;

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
