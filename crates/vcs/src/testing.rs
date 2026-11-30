//! What the tests of this crate start from.

use std::path::Path;

/// A directory whose ancestors do not make it appear to belong to Git.
pub(crate) fn outside_repository() -> tempfile::TempDir {
    let mut candidates = vec![std::env::temp_dir()];
    if cfg!(unix) {
        candidates.extend(["/var/tmp".into(), "/dev/shm".into()]);
    }
    candidates.extend(std::env::var_os("HOME").map(std::path::PathBuf::from));
    candidates.extend(std::env::var_os("USERPROFILE").map(std::path::PathBuf::from));
    outside_repository_in(candidates).expect("no writable temporary directory outside Git")
}

fn outside_repository_in(
    candidates: impl IntoIterator<Item = impl AsRef<Path>>,
) -> std::io::Result<tempfile::TempDir> {
    for parent in candidates {
        if let Ok(dir) = tempfile::tempdir_in(parent)
            && crate::Backend::of(dir.path()).is_none()
        {
            return Ok(dir);
        }
    }
    Err(std::io::Error::other(
        "no writable temporary directory outside Git",
    ))
}

#[test]
fn temporary_directories_inside_a_repository_are_passed_over() {
    let root = outside_repository();
    let inside = root.path().join("inside");
    std::fs::create_dir_all(inside.join(".git")).unwrap();
    let outside = root.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let chosen = outside_repository_in([inside.as_path(), outside.as_path()]).unwrap();
    assert_eq!(chosen.path().parent(), Some(outside.as_path()));
    assert_eq!(crate::Backend::of(chosen.path()), None);
}

/// Write the shell script `text` to `path` and make it executable. It is
/// written from a child of its own: a program written by this process cannot
/// be run while a child another test forked still holds the file open for
/// writing, which Linux refuses as busy; the child that writes it has ended
/// before anyone runs it.
#[cfg(unix)]
pub(crate) fn program(path: &Path, text: &str) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let mut writing = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writing
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert!(writing.wait().unwrap().success());
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
