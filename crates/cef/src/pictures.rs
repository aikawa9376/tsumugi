use crate::{Ask, Input};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;

pub fn bytes([w, h]: [i32; 2]) -> Option<i32> {
    if w <= 0 || h <= 0 {
        return None;
    }
    w.checked_mul(4)?
        .checked_mul(h)
        .filter(|n| *n <= 512 * 1024 * 1024)
}

const SEALS: i32 = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
pub fn allocate(len: i32) -> io::Result<File> {
    // SAFETY: memfd_create returns an owned descriptor on success.
    let fd = unsafe {
        libc::memfd_create(
            c"page".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let file = unsafe { File::from_raw_fd(fd) };
    file.set_len(len as u64)?;
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, SEALS) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

pub fn valid(file: &File, len: i32) -> bool {
    let seals = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
    seals >= 0 && seals & SEALS == SEALS && file.metadata().is_ok_and(|m| m.len() == len as u64)
}

#[repr(C)]
struct Control {
    header: libc::cmsghdr,
    data: [i32; 2],
}

pub fn send(
    mut stream: &UnixStream,
    file: &File,
    message: &impl serde::Serialize,
) -> io::Result<()> {
    stream.write_all(&serde_json::to_vec(message)?)?;
    // Attach the descriptor to the delimiter so it arrives by the time
    // Lines returns the message, even across short reads.
    let mut end = b'\n';
    let mut vec = libc::iovec {
        iov_base: std::ptr::from_mut(&mut end).cast(),
        iov_len: 1,
    };
    // SAFETY: aligned space for one header and a padded descriptor. Both
    // the control block and the byte live through sendmsg.
    unsafe {
        let mut control: Control = std::mem::zeroed();
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut vec;
        msg.msg_iovlen = 1;
        msg.msg_controllen = libc::CMSG_SPACE(4) as _;
        control.header.cmsg_len = libc::CMSG_LEN(4) as _;
        control.header.cmsg_level = libc::SOL_SOCKET;
        control.header.cmsg_type = libc::SCM_RIGHTS;
        control.data[0] = file.as_raw_fd();
        msg.msg_control = std::ptr::from_mut(&mut control).cast();
        if libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) != 1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn receive(
    stream: &UnixStream,
    bytes: &mut [u8],
    files: &mut VecDeque<File>,
) -> io::Result<usize> {
    let mut vec = libc::iovec {
        iov_base: bytes.as_mut_ptr().cast(),
        iov_len: bytes.len(),
    };
    // SAFETY: recvmsg fills at most the given storage. Take ownership of
    // every installed descriptor, including any in the alignment padding.
    unsafe {
        let mut control: Control = std::mem::zeroed();
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut vec;
        msg.msg_iovlen = 1;
        msg.msg_control = std::ptr::from_mut(&mut control).cast();
        msg.msg_controllen = libc::CMSG_SPACE(4) as _;
        let n = libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        if !libc::CMSG_FIRSTHDR(&msg).is_null()
            && control.header.cmsg_level == libc::SOL_SOCKET
            && control.header.cmsg_type == libc::SCM_RIGHTS
        {
            let count = (control.header.cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4;
            for &fd in &control.data[..count] {
                files.push_back(File::from_raw_fd(fd))
            }
        }
        if msg.msg_flags & libc::MSG_CTRUNC != 0 || files.len() > 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(n as usize)
    }
}

pub const LIMIT: usize = 32 * 1024 * 1024;

fn paste_size(lengths: [usize; 3]) -> Option<usize> {
    lengths
        .into_iter()
        .try_fold(0usize, usize::checked_add)
        .filter(|n| (1..=LIMIT).contains(n))
}

fn offered([plain, html, png]: [usize; 3]) -> [usize; 3] {
    if html > LIMIT.saturating_sub(plain) {
        [plain, 0, 0]
    } else if png > LIMIT.saturating_sub(plain).saturating_sub(html) {
        [plain, html, 0]
    } else {
        [plain, html, png]
    }
}

pub fn paste(
    page: crate::PageId,
    id: u64,
    text: &str,
    html: &str,
    png: &[u8],
) -> io::Result<(Ask, File)> {
    let lengths = offered([text.len(), html.len(), png.len()]);
    let len = paste_size(lengths).ok_or(io::ErrorKind::InvalidInput)?;
    let file = allocate(len as i32)?;
    let mut offset = 0;
    for bytes in [
        text.as_bytes(),
        &html.as_bytes()[..lengths[1]],
        &png[..lengths[2]],
    ] {
        file.write_all_at(bytes, offset)?;
        offset += bytes.len() as u64;
    }
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_WRITE) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        Ask::Input {
            page,
            event: Input::Paste {
                id,
                lengths,
                data: Vec::new(),
            },
        },
        file,
    ))
}

#[derive(Default)]
pub struct Requests {
    lines: crate::Lines,
    ready: VecDeque<Ask>,
    files: VecDeque<File>,
}

impl Requests {
    pub fn next(&mut self, stream: &UnixStream) -> io::Result<Ask> {
        while self.ready.is_empty() {
            let mut bytes = [0; 8192];
            let n = receive(stream, &mut bytes, &mut self.files)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.ready.extend(self.lines.push::<Ask>(&bytes[..n])?);
        }
        let mut ask = self.ready.pop_front().unwrap();
        if let Ask::Input {
            event: Input::Paste { lengths, data, .. },
            ..
        } = &mut ask
        {
            let len = paste_size(*lengths).ok_or(io::ErrorKind::InvalidData)?;
            let file = self.files.pop_front().ok_or(io::ErrorKind::InvalidData)?;
            if !valid(&file, len as i32)
                || unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) } & libc::F_SEAL_WRITE
                    == 0
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            data.resize(len, 0);
            file.read_exact_at(data, 0)?;
        }
        Ok(ask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_a_bounded_tightly_packed_layout() {
        assert_eq!(bytes([800, 600]), Some(1920000));
        for size in [[0, 1], [-1, -1], [i32::MAX, 2], [32768, 32768]] {
            assert_eq!(bytes(size), None);
        }
    }

    #[test]
    fn a_fragmented_message_delivers_the_same_memory() {
        let (out, input) = UnixStream::pair().unwrap();
        let file = allocate(4).unwrap();
        send(&out, &file, &crate::Tell::Closed { page: 1 }).unwrap();
        let mut files = VecDeque::new();
        let mut byte = [0];
        while receive(&input, &mut byte, &mut files).unwrap() == 1 && byte != *b"\n" {}
        let mut copy = files.pop_front().unwrap();
        assert!(valid(&copy, 4));
        assert!(!valid(&copy, 8));
        file.write_all_at(b"abcd", 0).unwrap();
        use std::io::Read;
        let mut data = [0; 4];
        copy.read_exact(&mut data).unwrap();
        assert_eq!(&data, b"abcd");
        assert!(copy.set_len(0).is_err());
    }

    #[test]
    fn paste_crosses_the_link_in_one_immutable_bounded_file() {
        let (out, input) = UnixStream::pair().unwrap();
        let (ask, file) = paste(2, 7, "abc", "<b>", b"png").unwrap();
        assert!(file.write_at(b"x", 0).is_err());
        send(&out, &file, &ask).unwrap();
        let mut reader = Requests::default();
        assert_eq!(
            reader.next(&input).unwrap(),
            Ask::Input {
                page: 2,
                event: Input::Paste {
                    id: 7,
                    lengths: [3, 3, 3],
                    data: b"abc<b>png".to_vec()
                }
            }
        );
        assert!(paste_size([LIMIT, 0, 0]).is_some());
        assert!(paste_size([LIMIT, 1, 0]).is_none());
        assert!(paste_size([usize::MAX, 1, 0]).is_none());
    }

    #[test]
    fn oversized_paste_drops_png_before_html() {
        assert_eq!(offered([1, 2, LIMIT - 3]), [1, 2, LIMIT - 3]);
        assert_eq!(offered([1, 2, LIMIT - 2]), [1, 2, 0]);
        assert_eq!(offered([1, LIMIT, 1]), [1, 0, 0]);
    }
}
