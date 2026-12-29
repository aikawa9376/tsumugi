//! Where the embedded Neovims keep their configuration.
use std::path::{Path, PathBuf};

/// The folder the Neovim `name` reads its configuration from:
/// `<name>/nvim` beside `settings`.
pub fn folder(settings: &Path, name: &str) -> PathBuf {
    settings
        .parent()
        .unwrap_or(Path::new(""))
        .join(name)
        .join("nvim")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_neovim_s_configuration_is_a_folder_of_its_own_beside_the_settings() {
        let settings = Path::new("/c/tsumugi/settings.toml");
        assert_eq!(
            folder(settings, "prompt"),
            Path::new("/c/tsumugi/prompt/nvim")
        );
        assert_eq!(
            folder(settings, "console"),
            Path::new("/c/tsumugi/console/nvim")
        );
    }
}
