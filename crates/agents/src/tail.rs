//! A file of JSON lines read as it grows, as the agents write their
//! transcripts: each read takes in only what was written since the last.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

/// The metadata of a transcript, including its identity when available.
pub(crate) fn file_stamp(path: &Path) -> Option<u64> {
    let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let mut stamp = DefaultHasher::new();
    metadata.len().hash(&mut stamp);
    metadata.modified().ok()?.hash(&mut stamp);
    #[cfg(unix)]
    {
        use tsumugi_sys::fs::MetadataExt;
        metadata.ino().hash(&mut stamp);
    }
    Some(stamp.finish())
}

/// Small appends should never trigger a process-wide trim.
const LARGE_BATCH: usize = 4 << 20;

/// Keep only the source bytes between records. A parsed JSON tree can be
/// many times larger than the line that produced it.
#[derive(Debug, Default)]
pub(crate) struct Records {
    bytes: Vec<u8>,
    offset: usize,
}

impl Iterator for Records {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        loop {
            let rest = &self.bytes[self.offset..];
            let end = rest.iter().position(|&b| b == b'\n')?;
            self.offset += end + 1;
            if let Ok(value) = serde_json::from_str(&String::from_utf8_lossy(&rest[..end])) {
                return Some(value);
            }
        }
    }
}

impl Drop for Records {
    fn drop(&mut self) {
        if self.bytes.capacity() >= LARGE_BATCH {
            drop(std::mem::take(&mut self.bytes));
            tsumugi_sys::process::return_free_memory();
        }
    }
}

#[cfg(test)]
impl PartialEq for Records {
    fn eq(&self, other: &Self) -> bool {
        let decoded = |records: &Self| Records {
            bytes: records.bytes.clone(),
            offset: records.offset,
        };
        decoded(self).eq(decoded(other))
    }
}

/// How far a file has been read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tail {
    read_to: u64,
    /// The file read, by its inode, to tell one put in its place.
    inode: Option<u64>,
    modified: Option<std::time::SystemTime>,
    /// The start of a line not written to its end yet.
    rest: Vec<u8>,
}

/// What one read found.
#[derive(Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) enum Tailed {
    /// The file could not be opened; the tail starts over.
    Missing,
    /// The file opened but could not be looked at; the tail is as it was.
    Unreadable,
    /// What was written since the last read: whether the file shrank or was
    /// replaced, and so was read from its start; whether a line was ended;
    /// and the ended lines that are JSON.
    Lines {
        restarted: bool,
        ended: bool,
        values: Records,
    },
}

impl Tail {
    /// Whether a file has been opened since the tail last started over.
    pub(crate) fn opened(&self) -> bool {
        self.inode.is_some()
    }

    /// Read on in the file at `path`.
    pub(crate) fn read(&mut self, path: &Path) -> Tailed {
        let Ok(mut file) = std::fs::File::open(path) else {
            *self = Tail::default();
            return Tailed::Missing;
        };
        let (Ok(meta), Ok(id)) = (file.metadata(), tsumugi_sys::fs::file_id(&file)) else {
            return Tailed::Unreadable;
        };
        let modified = meta.modified().ok();
        let same_size = meta.len() == self.read_to;
        let replaced = self.inode.is_some_and(|ino| ino != id);
        if !replaced && self.inode.is_some() && same_size && self.modified == modified {
            return Tailed::Lines {
                restarted: false,
                ended: false,
                values: Records::default(),
            };
        }
        let rewritten = self.inode.is_some() && same_size && self.modified != modified;
        let restarted = meta.len() < self.read_to || replaced || rewritten;
        if restarted {
            *self = Tail::default();
        }
        self.inode = Some(id);
        self.modified = modified;
        let unended = Tailed::Lines {
            restarted,
            ended: false,
            values: Records::default(),
        };
        let mut bytes = Vec::new();
        if file
            .seek(SeekFrom::Start(self.read_to))
            .and_then(|_| file.take(meta.len() - self.read_to).read_to_end(&mut bytes))
            .is_err()
        {
            return unended;
        }
        self.read_to += bytes.len() as u64;
        // Only the unended line is kept, in room of its own: draining would
        // keep room for the whole transcript for as long as it is followed.
        let mut done = std::mem::take(&mut self.rest);
        if done.is_empty() {
            done = bytes;
        } else {
            done.extend(bytes);
        }
        let end = done.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.rest = done[end..].to_vec();
        if end == 0 {
            return unended;
        }
        done.truncate(end);
        Tailed::Lines {
            restarted,
            ended: true,
            values: Records {
                bytes: done,
                offset: 0,
            },
        }
    }
}

impl Tail {
    /// Read on in the file at `path`, as [`Tail::read`] does; with no file
    /// to read, the tail starts over.
    pub(crate) fn read_at(&mut self, path: Option<&Path>) -> Tailed {
        match path {
            Some(path) => self.read(path),
            None => {
                *self = Tail::default();
                Tailed::Missing
            }
        }
    }
}

/// What reads a transcript as it grows.
pub(crate) trait Follow {
    /// Forget what was read: the file went, or began anew.
    fn restart(&mut self);
    /// Take in one line of it.
    fn take(&mut self, value: &Value);
}

impl Tailed {
    /// Hand what this read found to `reader`: start it over when the file
    /// went or began anew, then give it each line written since.
    pub(crate) fn feed(self, reader: &mut impl Follow) {
        match self {
            Tailed::Missing => reader.restart(),
            Tailed::Unreadable => {}
            Tailed::Lines {
                restarted, values, ..
            } => {
                if restarted {
                    reader.restart();
                }
                for value in values {
                    reader.take(&value);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::append;

    use serde_json::json;

    fn lines(restarted: bool, ended: bool, values: &[Value]) -> Tailed {
        Tailed::Lines {
            restarted,
            ended,
            values: Records {
                bytes: values
                    .iter()
                    .flat_map(|v| format!("{v}\n").into_bytes())
                    .collect(),
                offset: 0,
            },
        }
    }

    #[derive(Default)]
    struct Reader {
        taken: Vec<Value>,
        restarts: usize,
    }

    impl Follow for Reader {
        fn restart(&mut self) {
            self.restarts += 1;
            self.taken.clear();
        }
        fn take(&mut self, value: &Value) {
            self.taken.push(value.clone());
        }
    }

    #[test]
    fn a_batch_decodes_one_record_at_a_time_even_after_invalid_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        std::fs::write(&path, b"bad\n1\r\n\"\xff\"\n2\n3").unwrap();
        let Tailed::Lines { mut values, .. } = Tail::default().read(&path) else {
            panic!()
        };
        assert_eq!(values.next(), Some(json!(1)));
        assert_eq!(values.next(), Some(json!("�")));
        assert_eq!(values.next(), Some(json!(2)));
        assert_eq!(values.next(), None);
    }

    #[test]
    fn a_long_transcript_leaves_room_only_for_its_unended_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jsonl");
        std::fs::write(&path, format!("{}{{\"a\"", "{}\n".repeat(10_000))).unwrap();
        let mut tail = Tail::default();
        let Tailed::Lines { values, .. } = tail.read(&path) else {
            panic!()
        };
        assert_eq!(values.count(), 10_000);
        assert_eq!(tail.rest, b"{\"a\"");
        assert!(tail.rest.capacity() < 64);
        append(&path, ":1}\n");
        assert_eq!(tail.read(&path), lines(false, true, &[json!({"a": 1})]));
        assert!(tail.rest.is_empty());
    }

    #[test]
    fn a_reader_takes_each_new_line_and_starts_over_when_the_file_goes_or_begins_anew() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let (mut tail, mut reader) = (Tail::default(), Reader::default());
        append(&path, "{\"a\":1}\n");
        tail.read(&path).feed(&mut reader);
        append(&path, "{\"b\":2}\n");
        tail.read(&path).feed(&mut reader);
        assert_eq!(reader.taken, [json!({"a": 1}), json!({"b": 2})]);
        assert_eq!(reader.restarts, 0);

        std::fs::write(&path, "{\"c\":3}\n").unwrap();
        tail.read(&path).feed(&mut reader);
        assert_eq!(reader.taken, [json!({"c": 3})]);
        assert_eq!(reader.restarts, 1);

        tail.read_at(None).feed(&mut reader);
        assert!(reader.taken.is_empty());
        assert!(!tail.opened());
    }

    #[test]
    fn a_file_is_read_on_from_where_it_was_left_a_partial_line_awaiting_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        append(&path, "{\"a\":1}\n{\"b\"");
        let mut tail = Tail::default();
        assert_eq!(tail.read(&path), lines(false, true, &[json!({"a": 1})]));
        assert_eq!(tail.read(&path), lines(false, false, &[]));
        append(&path, ":2}\n");
        assert_eq!(tail.read(&path), lines(false, true, &[json!({"b": 2})]));
    }

    #[test]
    fn an_in_place_rewrite_of_the_same_size_is_read_again_after_its_mtime_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let write = |line, secs| {
            std::fs::write(&path, line).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
                .unwrap();
        };
        let mut tail = Tail::default();
        write("{\"a\":1}\n", 1);
        assert_eq!(tail.read(&path), lines(false, true, &[json!({"a": 1})]));
        assert_eq!(tail.read(&path), lines(false, false, &[]));
        write("{\"a\":2}\n", 2);
        assert_eq!(tail.read(&path), lines(true, true, &[json!({"a": 2})]));
    }

    #[test]
    fn an_ended_line_that_is_not_json_is_passed_over_but_counts_as_ended() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        append(&path, "not json\n\n");
        assert_eq!(Tail::default().read(&path), lines(false, true, &[]));
    }

    #[test]
    fn a_file_that_shrank_or_was_replaced_is_read_again_from_its_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        append(&path, "{\"a\":1}\n{\"b\":2}\n");
        let mut tail = Tail::default();
        tail.read(&path);
        std::fs::write(&path, "{\"c\":3}\n").unwrap();
        assert_eq!(tail.read(&path), lines(true, true, &[json!({"c": 3})]));
        let other = dir.path().join("other.jsonl");
        append(&other, "{\"c\":3}\n{\"d\":4}\n");
        std::fs::rename(&other, &path).unwrap();
        assert_eq!(
            tail.read(&path),
            lines(true, true, &[json!({"c": 3}), json!({"d": 4})])
        );
    }

    #[test]
    fn a_missing_file_starts_the_tail_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let mut tail = Tail::default();
        assert_eq!(tail.read(&path), Tailed::Missing);
        assert!(!tail.opened());
        append(&path, "{\"a\":1}\n");
        tail.read(&path);
        assert!(tail.opened());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(tail.read(&path), Tailed::Missing);
        assert!(!tail.opened());
        append(&path, "{\"a\":1}\n");
        assert_eq!(tail.read(&path), lines(false, true, &[json!({"a": 1})]));
    }
}
