//! The latest part of a file of lines that only grows, such as the prompt
//! history an agent keeps, read without taking the whole file into memory.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// How much of the end of a history is read: room for the newest prompts of
/// a long one, pasted text and all.
pub(crate) const WINDOW: u64 = 512 * 1024;

/// The lines of the file at `path` that lie within its last `limit` bytes, or
/// all of it when it is no longer. A line the window cuts is left out whole,
/// so what is returned starts at a line and at a character.
pub(crate) fn read(path: &Path, limit: u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len <= limit {
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    // One byte before the window says whether the window starts at a line:
    // whatever precedes the first newline read is the end of a cut line.
    file.seek(SeekFrom::Start(len - limit - 1))?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    // A newline is ASCII, so what follows one never starts inside a character.
    let from = bytes
        .iter()
        .position(|b| *b == b'\n')
        .map_or(bytes.len(), |at| at + 1);
    Ok(String::from_utf8_lossy(&bytes[from..]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(content: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        std::fs::write(&path, content).unwrap();
        (dir, path)
    }

    #[test]
    fn a_file_within_the_limit_is_read_whole() {
        let (_dir, path) = kept("one\ntwo\nthree".as_bytes());
        assert_eq!(read(&path, 13).unwrap(), "one\ntwo\nthree");
        assert_eq!(read(&path, 1000).unwrap(), "one\ntwo\nthree");
    }

    #[test]
    fn an_empty_or_missing_file_is_read_without_a_panic() {
        let (dir, path) = kept(b"");
        assert_eq!(read(&path, 8).unwrap(), "");
        assert!(read(&dir.path().join("none"), 8).is_err());
    }

    #[test]
    fn a_file_over_the_limit_keeps_the_lines_that_lie_whole_within_it() {
        let (_dir, path) = kept("aaaa\nbbbb\ncccc\n".as_bytes());
        assert_eq!(read(&path, 9).unwrap(), "cccc\n");
        assert_eq!(read(&path, 5).unwrap(), "cccc\n");
        assert_eq!(read(&path, 4).unwrap(), "");
    }

    #[test]
    fn a_window_that_starts_at_a_line_keeps_that_line() {
        let (_dir, path) = kept("aaaa\nbbbb\ncccc\n".as_bytes());
        assert_eq!(read(&path, 10).unwrap(), "bbbb\ncccc\n");
        let (_dir, path) = kept("aaaa\nbbbb\ncccc".as_bytes());
        assert_eq!(read(&path, 9).unwrap(), "bbbb\ncccc");
    }

    #[test]
    fn a_cut_inside_a_multi_byte_character_leaves_no_broken_text() {
        let text = "日本語の履歴\n二行目の履歴\n三行目の履歴";
        let (_dir, path) = kept(text.as_bytes());
        for limit in 1..text.len() as u64 {
            let got = read(&path, limit).unwrap();
            assert!(!got.contains('\u{fffd}'), "limit {limit}: {got:?}");
            assert!(text.ends_with(&got), "limit {limit}: {got:?}");
        }
        assert_eq!(read(&path, 30).unwrap(), "三行目の履歴");
    }
}
