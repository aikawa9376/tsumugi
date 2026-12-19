//! The prompts Codex keeps to recall with its Up arrow, in `history.jsonl`:
//! one line a prompt, naming the conversation it was sent in but not the
//! directory, which the conversation's rollout record holds.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The prompts sent in `project`, oldest first, read from the
/// `history.jsonl` under `root`.
pub(super) fn read(root: &Path, project: &Path) -> Vec<String> {
    let Ok(text) = crate::recent::read(&root.join("history.jsonl"), crate::recent::WINDOW) else {
        return Vec::new();
    };
    let entries = entries(&text);
    let wanted: HashSet<&str> = entries.iter().map(|(id, _, _)| id.as_str()).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let directories = directories(root, &wanted);
    prompts(entries, &directories, project)
}

/// Each entry of the history as its conversation, time and text, blank
/// prompts and lines that are not entries left out.
fn entries(text: &str) -> Vec<(String, i64, String)> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|v| {
            let text = v["text"].as_str().filter(|t| !t.trim().is_empty())?;
            Some((
                v["session_id"].as_str()?.to_string(),
                v["ts"].as_i64().unwrap_or(0),
                text.to_string(),
            ))
        })
        .collect()
}

/// The texts of the entries whose conversation ran in `project`, oldest
/// first; entries of the same second keep the order they were written in.
fn prompts(
    mut entries: Vec<(String, i64, String)>,
    directories: &HashMap<String, PathBuf>,
    project: &Path,
) -> Vec<String> {
    entries.retain(|(id, _, _)| directories.get(id).is_some_and(|dir| dir == project));
    entries.sort_by_key(|(_, ts, _)| *ts);
    entries.into_iter().map(|(_, _, text)| text).collect()
}

/// The directory each of the conversations `wanted` ran in. A record's file
/// name ends in its conversation's id, so only the records of those
/// conversations are opened, and only up to their first line.
fn directories(root: &Path, wanted: &HashSet<&str>) -> HashMap<String, PathBuf> {
    let mut files = Vec::new();
    super::past::collect(&root.join("sessions"), 3, &mut files);
    files
        .into_iter()
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?;
            let id = wanted.iter().find(|id| stem.ends_with(**id))?;
            Some(((*id).to_string(), cwd(&path)?))
        })
        .collect()
}

/// The directory the record at `path` says its conversation started in.
fn cwd(path: &Path) -> Option<PathBuf> {
    let mut line = Vec::new();
    BufReader::new(File::open(path).ok()?.take(super::past::HEAD))
        .read_until(b'\n', &mut line)
        .ok()?;
    let meta: Value = serde_json::from_slice(&line).ok()?;
    (meta["type"] == "session_meta").then_some(())?;
    meta["payload"]["cwd"].as_str().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "019e7b5d-2367-7542-b666-3ea09561a617";
    const B: &str = "019e7baa-bf00-7ae1-b900-8c971f012d07";

    fn record(root: &Path, day: &str, id: &str, first_line: &str) {
        let dir = root.join("sessions/2026/05").join(day);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("rollout-2026-05-{day}T09-09-22-{id}.jsonl")),
            format!("{first_line}\n{}\n", json!({"type":"event_msg"})),
        )
        .unwrap();
    }

    fn meta(id: &str, cwd: &str) -> String {
        json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}}).to_string()
    }

    fn line(id: &str, ts: i64, text: &str) -> String {
        json!({"session_id": id, "ts": ts, "text": text}).to_string()
    }

    #[test]
    fn the_prompts_of_the_conversations_that_ran_in_the_project_are_recalled_oldest_first() {
        let root = tempfile::tempdir().unwrap();
        record(root.path(), "31", A, &meta(A, "/p"));
        record(root.path(), "30", B, &meta(B, "/q"));
        let history = [
            line(A, 30, "second"),
            line(B, 15, "elsewhere"),
            line(A, 10, "first"),
            line(A, 20, "  \n"),
            "not json".to_string(),
            line("019e0000-0000-0000-0000-000000000000", 40, "no record"),
            json!({"session_id": A, "ts": 50}).to_string(),
            line(A, 60, "third"),
        ]
        .join("\n");
        std::fs::write(root.path().join("history.jsonl"), history).unwrap();
        assert_eq!(
            read(root.path(), Path::new("/p")),
            ["first", "second", "third"]
        );
        assert_eq!(read(root.path(), Path::new("/q")), ["elsewhere"]);
        assert!(read(root.path(), Path::new("/r")).is_empty());
    }

    #[test]
    fn a_long_history_recalls_its_newest_prompts_whatever_character_the_cut_falls_in() {
        let root = tempfile::tempdir().unwrap();
        record(root.path(), "31", A, &meta(A, "/p"));
        let filler = line(A, 1, &"日本語の履歴".repeat(40));
        let count = crate::recent::WINDOW as usize / filler.len() + 2;
        let mut lines = vec![line(A, 1, "oldest")];
        lines.extend(std::iter::repeat_n(filler, count));
        lines.push(line(A, 2, "newest 最新"));
        std::fs::write(root.path().join("history.jsonl"), lines.join("\n")).unwrap();
        let got = read(root.path(), Path::new("/p"));
        // Only the lines whole within the window are read, all of them intact.
        assert!(got.len() < count + 1);
        assert!(
            got[..got.len() - 1]
                .iter()
                .all(|t| t == &"日本語の履歴".repeat(40))
        );
        assert!(!got.contains(&"oldest".to_string()));
        assert_eq!(got.last().unwrap(), "newest 最新");
    }

    #[test]
    fn entries_of_one_second_keep_the_order_they_were_written_in() {
        let directories = HashMap::from([(A.to_string(), PathBuf::from("/p"))]);
        let entries = entries(&[line(A, 5, "b"), line(A, 5, "a")].join("\n"));
        assert_eq!(prompts(entries, &directories, Path::new("/p")), ["b", "a"]);
    }

    #[test]
    fn a_missing_history_or_a_malformed_record_recalls_nothing() {
        let root = tempfile::tempdir().unwrap();
        assert!(read(root.path(), Path::new("/p")).is_empty());
        record(root.path(), "31", A, "{broken");
        std::fs::write(root.path().join("history.jsonl"), line(A, 1, "lost")).unwrap();
        assert!(read(root.path(), Path::new("/p")).is_empty());
        record(
            root.path(),
            "30",
            B,
            &json!({"type":"turn_context"}).to_string(),
        );
        std::fs::write(root.path().join("history.jsonl"), line(B, 1, "lost")).unwrap();
        assert!(read(root.path(), Path::new("/p")).is_empty());
    }
}
