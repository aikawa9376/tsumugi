use base64::Engine;
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use tsumugi_protocol::Answer;

fn open(entry: &Path, relative: &Path) -> Option<std::fs::File> {
    tsumugi_sys::fs::open_under(entry.parent()?, relative)
}

pub(super) fn read(entry: &Path, relative: &Path, offset: u64) -> Option<Answer> {
    let mut file = open(entry, relative)?;
    let total = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.take(512 * 1024).read_to_end(&mut bytes).ok()?;
    Some(Answer::ViewerChunk {
        total,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn viewer_reads_descendants_but_never_parent_paths_or_escaping_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("page");
        std::fs::create_dir_all(root.join("img")).unwrap();
        std::fs::write(root.join("img/a"), "inside").unwrap();
        std::fs::write(dir.path().join("secret"), "outside").unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("link")).unwrap();
        let entry = root.join("index.htm");
        assert!(open(&entry, Path::new("img/a")).is_some());
        for rel in [
            "../secret",
            "/etc/passwd",
            "link/secret",
            "img",
            "img/../img/a",
        ] {
            assert!(open(&entry, Path::new(rel)).is_none(), "{rel}");
        }
    }
}
