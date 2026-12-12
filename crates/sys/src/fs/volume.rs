//! Local Windows volume identity and directory access.

use std::{
    ffi::OsString,
    fs::OpenOptions,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
};

use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED},
    Storage::FileSystem::{
        FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_TRAVERSE, GetVolumeInformationW,
        GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    },
    System::SystemServices::FILE_READ_ONLY_VOLUME,
};

pub struct Volume {
    pub root: PathBuf,
    pub id: String,
    pub read_only: bool,
}

/// The volume's current mount point and its identity on this Windows host.
pub fn containing(path: &Path) -> io::Result<Volume> {
    let supported = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => true,
            Prefix::Verbatim(name) => name
                .to_str()
                .is_some_and(|name| name.starts_with("Volume{")),
            _ => false,
        },
        _ => false,
    };
    if !supported || !path.is_absolute() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    // GetVolumePathNameW can ignore nonexistent trailing components.
    if !std::fs::metadata(path)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    wide.push(0);
    let mut root = vec![0; 32_768];
    // SAFETY: the path is NUL terminated and the buffer matches its supplied length.
    if unsafe { GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(volume_error());
    }
    let root_text = volume_path(&root)?;
    // Win32 GUID paths need at most 50 UTF-16 units, including the terminator.
    let mut guid = [0; 50];
    // SAFETY: root is a NUL-terminated volume mount point with a trailing backslash.
    if unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), guid.as_mut_ptr(), guid.len() as u32)
    } == 0
    {
        return Err(volume_error());
    }
    let guid_text = String::from_utf16(volume_path(&guid)?).map_err(io::Error::other)?;
    let mut serial = 0;
    let mut flags = 0;
    // SAFETY: guid is NUL terminated, both supplied outputs are valid, and the others are optional.
    if unsafe {
        GetVolumeInformationW(
            guid.as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    } == 0
    {
        return Err(volume_error());
    }
    Ok(Volume {
        root: OsString::from_wide(root_text).into(),
        id: format!("{}:{serial:08x}", guid_text.to_ascii_lowercase()),
        read_only: flags & FILE_READ_ONLY_VOLUME != 0,
    })
}

fn volume_path(buffer: &[u16]) -> io::Result<&[u16]> {
    let end = buffer.iter().position(|&unit| unit == 0);
    end.map(|end| &buffer[..end])
        .filter(|path| path.last() == Some(&u16::from(b'\\')))
        .ok_or_else(|| io::Error::other("Windows returned an invalid volume path"))
}

fn volume_error() -> io::Error {
    let error = io::Error::last_os_error();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED) => {
            io::Error::new(io::ErrorKind::Unsupported, error)
        }
        _ => error,
    }
}

/// Ask for directory access without creating or opening any of its entries.
pub fn check_directory(path: &Path, save: bool) -> io::Result<()> {
    let rights = if save {
        FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY
    } else {
        FILE_LIST_DIRECTORY
    };
    let directory = OpenOptions::new()
        .access_mode(rights | FILE_TRAVERSE | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    if !directory.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsidian_vault_windows_finds_the_same_volume_from_the_folder_and_its_root() {
        let dir = tempfile::tempdir().unwrap();
        let path = super::super::canonicalize(dir.path()).unwrap();
        let volume = containing(&path).unwrap();
        let again = containing(&volume.root).unwrap();
        assert_eq!(volume.root, again.root);
        assert_eq!(volume.id, again.id);
        assert!(!volume.read_only);
        check_directory(&path, false).unwrap();
        check_directory(&path, true).unwrap();
        assert!(path.read_dir().unwrap().next().is_none());
    }

    #[test]
    fn obsidian_vault_windows_declines_paths_outside_local_volumes() {
        for path in [r"C:Vault", r"\\server\share\Vault", r"\\.\C:\Vault"] {
            assert!(matches!(
                containing(Path::new(path)),
                Err(error) if error.kind() == io::ErrorKind::Unsupported
            ));
        }
    }
}
