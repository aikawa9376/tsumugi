//! Where CEF and the program built against it are.

use std::path::{Path, PathBuf};

/// The program's file name.
pub const PROGRAM: &str = "tsumugi-cef";

/// A CEF distribution with the program beside it. The two are kept in one
/// folder because the program runs only with the CEF it was linked to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    pub directory: PathBuf,
}

impl Runtime {
    pub fn program(&self) -> PathBuf {
        self.directory.join(PROGRAM)
    }

    fn at(directory: &Path) -> Option<Self> {
        let whole = [PROGRAM, "libcef.so", "icudtl.dat", "resources.pak"]
            .iter()
            .all(|file| directory.join(file).is_file());
        whole.then(|| Self {
            directory: directory.to_path_buf(),
        })
    }
}

/// The runtime in `given`, what `CEF_PATH` names, or else in the folder `cef`
/// under `data`, the user's data folder. The folder is a distribution itself
/// or holds them by version, as `cef-dll-sys` lays them out; the newest one
/// that is whole is taken.
pub fn find(given: Option<&Path>, data: &Path) -> Option<Runtime> {
    let kept = data.join("cef");
    let root = given.unwrap_or(&kept);
    Runtime::at(root).or_else(|| {
        let mut versions: Vec<(Vec<u64>, PathBuf)> = entries(root)
            .into_iter()
            .filter_map(|path| Some((version(path.file_name()?.to_str()?)?, path)))
            .collect();
        versions.sort();
        versions
            .iter()
            .rev()
            .flat_map(|(_, path)| entries(path))
            .find_map(|path| Runtime::at(&path))
    })
}

fn entries(directory: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect()
}

fn version(name: &str) -> Option<Vec<u64>> {
    name.split('.').map(|part| part.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distribution(directory: &Path, program: bool) {
        std::fs::create_dir_all(directory).unwrap();
        for file in ["libcef.so", "icudtl.dat", "resources.pak"] {
            std::fs::write(directory.join(file), "").unwrap();
        }
        if program {
            std::fs::write(directory.join(PROGRAM), "").unwrap();
        }
    }

    #[test]
    fn a_computer_without_cef_has_no_runtime() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(find(None, data.path()), None);
        assert_eq!(find(Some(Path::new("/nowhere")), data.path()), None);
    }

    #[test]
    fn cef_without_the_program_built_against_it_is_no_runtime() {
        let data = tempfile::tempdir().unwrap();
        distribution(&data.path().join("cef"), false);
        assert_eq!(find(None, data.path()), None);
    }

    #[test]
    fn the_folder_is_a_distribution_or_holds_them_by_version() {
        let data = tempfile::tempdir().unwrap();
        let cef = data.path().join("cef");
        let old = cef.join("99.0.1/cef_linux_x86_64");
        let new = cef.join("158.0.7/cef_linux_x86_64");
        let half = cef.join("160.0.0/cef_linux_x86_64");
        distribution(&old, true);
        distribution(&new, true);
        distribution(&half, false);
        assert_eq!(find(None, data.path()), Some(Runtime { directory: new }));
        distribution(&cef, true);
        assert_eq!(find(None, data.path()), Some(Runtime { directory: cef }));
    }

    #[test]
    fn the_folder_cef_path_names_is_the_only_one_looked_in() {
        let data = tempfile::tempdir().unwrap();
        distribution(&data.path().join("cef"), true);
        let given = data.path().join("given");
        assert_eq!(find(Some(&given), data.path()), None);
        distribution(&given, true);
        assert_eq!(
            find(Some(&given), data.path()),
            Some(Runtime { directory: given })
        );
    }
}
