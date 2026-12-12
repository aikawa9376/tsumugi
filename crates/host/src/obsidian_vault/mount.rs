//! Backing mount and effective access checks without opening any note files.

use super::{Intent, Mount, Path, Probe, Status};

pub(super) struct Native;

impl Probe for Native {
    fn mount(&self, path: &Path) -> Result<Mount, Status> {
        mounted(path)
    }

    fn access(&self, path: &Path, intent: Intent) -> Result<(), Status> {
        access(path, intent)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::{ffi::CString, io, mem::MaybeUninit, os::unix::ffi::OsStrExt};

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn c_path(path: &Path) -> Result<CString, Status> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| Status::Missing)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn statvfs(path: &CString) -> Result<libc::statvfs, Status> {
    let mut buf = MaybeUninit::uninit();
    // SAFETY: the path is NUL terminated, and success initializes the buffer.
    unsafe {
        if libc::statvfs(path.as_ptr(), buf.as_mut_ptr()) == 0 {
            Ok(buf.assume_init())
        } else {
            Err(super::status_of(io::Error::last_os_error()))
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn access(path: &Path, intent: Intent) -> Result<(), Status> {
    let path = c_path(path)?;
    let mode = match intent {
        Intent::Read => libc::R_OK | libc::X_OK,
        Intent::Save => {
            if statvfs(&path)?.f_flag & libc::ST_RDONLY != 0 {
                return Err(Status::ReadOnly);
            }
            libc::W_OK | libc::X_OK
        }
    };
    // SAFETY: the path is NUL terminated and the flags select effective credentials.
    if unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), mode, libc::AT_EACCESS) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match (intent, error.kind()) {
        (Intent::Save, io::ErrorKind::PermissionDenied) => Err(Status::WriteDenied),
        (Intent::Save, io::ErrorKind::ReadOnlyFilesystem) => Err(Status::ReadOnly),
        _ => Err(super::status_of(error)),
    }
}

#[cfg(target_os = "linux")]
fn mounted(path: &Path) -> Result<Mount, Status> {
    let path = c_path(path)?;
    let active = mount_id(&path)?;
    let table = std::fs::read("/proc/self/mountinfo").map_err(|_| Status::Unavailable)?;
    let mut mount = linux_mount(&table, active).ok_or(Status::Unmounted)?;
    // statx's mount ID selects the live row and can change on remount.
    mount.id = Some(statvfs(&path)?.f_fsid.to_string());
    if mount_id(&path)? != active {
        return Err(Status::Unmounted);
    }
    Ok(mount)
}

#[cfg(target_os = "linux")]
fn mount_id(path: &CString) -> Result<u64, Status> {
    let mut buf = MaybeUninit::<libc::statx>::uninit();
    // SAFETY: the path is NUL terminated, and success initializes the buffer.
    let status = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::AT_NO_AUTOMOUNT | libc::AT_STATX_DONT_SYNC,
            libc::STATX_MNT_ID,
            buf.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(super::status_of(io::Error::last_os_error()));
    }
    // SAFETY: statx filled the buffer. stx_mask says whether it reported the ID.
    let info = unsafe { buf.assume_init() };
    if info.stx_mask & libc::STATX_MNT_ID == 0 {
        return Err(Status::Unsupported);
    }
    Ok(info.stx_mnt_id)
}

#[cfg(target_os = "linux")]
fn linux_mount(table: &[u8], id: u64) -> Option<Mount> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let id = id.to_string();
    let line = table
        .split(|&b| b == b'\n')
        .find(|line| line.split(|&b| b == b' ').next() == Some(id.as_bytes()))?;
    let mut fields = line.split(|&b| b == b' ');
    let root = unescape(fields.nth(3)?);
    let point = OsString::from_vec(unescape(fields.next()?)).into();
    fields.find(|&part| part == b"-")?;
    Some(Mount {
        point,
        root,
        kind: fields.next()?.to_vec(),
        source: unescape(fields.next()?),
        id: None,
    })
}

#[cfg(target_os = "linux")]
fn unescape(field: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, tail)) = rest.split_first() {
        let escaped = match tail.get(..3) {
            Some(b"040") => Some(b' '),
            Some(b"011") => Some(b'\t'),
            Some(b"012") => Some(b'\n'),
            Some(b"134") => Some(b'\\'),
            _ => None,
        };
        if first == b'\\'
            && let Some(value) = escaped
        {
            output.push(value);
            rest = &tail[3..];
        } else {
            output.push(first);
            rest = tail;
        }
    }
    output
}

#[cfg(target_os = "macos")]
fn mounted(path: &Path) -> Result<Mount, Status> {
    use std::{
        ffi::{CStr, OsStr},
        os::unix::ffi::OsStrExt,
    };

    let path = c_path(path)?;
    let mut buf = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path is NUL terminated, and success initializes the buffer.
    if unsafe { libc::statfs(path.as_ptr(), buf.as_mut_ptr()) } != 0 {
        return Err(super::status_of(io::Error::last_os_error()));
    }
    // SAFETY: statfs filled the buffer. Its name fields contain C strings.
    let info = unsafe { buf.assume_init() };
    let (point, kind, source) = unsafe {
        (
            CStr::from_ptr(info.f_mntonname.as_ptr()),
            CStr::from_ptr(info.f_fstypename.as_ptr()),
            CStr::from_ptr(info.f_mntfromname.as_ptr()),
        )
    };
    let id = volume_id(point);
    Ok(Mount {
        point: Path::new(OsStr::from_bytes(point.to_bytes())).to_owned(),
        root: Vec::new(),
        kind: kind.to_bytes().to_vec(),
        // The UUID identifies a local volume across changes to its BSD disk name.
        source: if id.is_some() {
            Vec::new()
        } else {
            source.to_bytes().to_vec()
        },
        id,
    })
}

#[cfg(target_os = "macos")]
fn volume_id(point: &std::ffi::CStr) -> Option<String> {
    #[repr(C)]
    struct Volume {
        size: u32,
        uuid: [u8; 16],
    }
    let mut requested: libc::attrlist = unsafe { std::mem::zeroed() };
    requested.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    requested.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
    let mut volume = Volume {
        size: 0,
        uuid: [0; 16],
    };
    // SAFETY: the path, attribute list and output buffer have the layout getattrlist expects.
    let result = unsafe {
        libc::getattrlist(
            point.as_ptr(),
            std::ptr::from_mut(&mut requested).cast(),
            std::ptr::from_mut(&mut volume).cast(),
            std::mem::size_of::<Volume>(),
            0,
        )
    };
    (result == 0 && volume.size as usize == std::mem::size_of::<Volume>() && volume.uuid != [0; 16])
        .then(|| u128::from_be_bytes(volume.uuid).to_string())
}

#[cfg(windows)]
fn mounted(path: &Path) -> Result<Mount, Status> {
    let volume = tsumugi_sys::fs::volume::containing(path).map_err(windows_mount_status)?;
    Ok(Mount {
        point: volume.root,
        source: Vec::new(),
        root: Vec::new(),
        kind: Vec::new(),
        id: Some(volume.id),
    })
}

#[cfg(windows)]
fn windows_mount_status(error: std::io::Error) -> Status {
    if error.kind() == std::io::ErrorKind::Unsupported {
        Status::Unsupported
    } else {
        super::status_of(error)
    }
}

#[cfg(windows)]
fn access(path: &Path, intent: Intent) -> Result<(), Status> {
    use std::io::ErrorKind;
    use tsumugi_sys::fs::volume;

    let save = matches!(intent, Intent::Save);
    if save
        && volume::containing(path)
            .map_err(windows_mount_status)?
            .read_only
    {
        return Err(Status::ReadOnly);
    }
    volume::check_directory(path, save).map_err(|error| match (intent, error.kind()) {
        (Intent::Save, ErrorKind::ReadOnlyFilesystem) => Status::ReadOnly,
        (Intent::Save, ErrorKind::PermissionDenied) => Status::WriteDenied,
        _ => super::status_of(error),
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn mounted(_: &Path) -> Result<Mount, Status> {
    Err(Status::Unsupported)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn access(_: &Path, _: Intent) -> Result<(), Status> {
    Err(Status::Unsupported)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn obsidian_vault_mountinfo_keeps_the_active_mount_and_bind_root() {
    let table = br"20 1 8:1 / / rw - ext4 /dev/a rw
30 20 8:2 / /media/My\040Drive rw - ext4 /dev/b rw
31 30 8:1 /vault\134archive /media/My\040Drive/nested ro shared:101 - ext4 /dev/a rw
32 30 0:30 / /media/My\040Drive/nested rw - tmpfs tmpfs rw
";
    let first = linux_mount(table, 31).unwrap();
    let overlaid = linux_mount(table, 32).unwrap();
    assert_eq!(first.point, Path::new("/media/My Drive/nested"));
    assert_eq!(first.point, overlaid.point);
    assert_eq!(first.root, b"/vault\\archive");
    assert_eq!(first.source, b"/dev/a");
    assert_eq!(overlaid.kind, b"tmpfs");
    assert!(linux_mount(table, 33).is_none());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn obsidian_vault_mountinfo_identity_survives_a_new_kernel_mount_id() {
    let table = br"31 30 8:1 /vault /mnt/vault rw - ext4 /dev/a rw
58 40 8:1 /vault /mnt/vault rw - ext4 /dev/a rw
";
    assert_eq!(
        linux_mount(table, 31).unwrap(),
        linux_mount(table, 58).unwrap()
    );
}
