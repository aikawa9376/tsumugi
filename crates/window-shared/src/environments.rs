//! The environment a window is opened in.
use tsumugi_connect::environments::Catalog;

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
