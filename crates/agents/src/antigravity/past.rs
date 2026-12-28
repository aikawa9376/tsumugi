//! The conversations Antigravity CLI kept: metadata in
//! `cache/conversation_metadata.json` and a compact transcript per
//! conversation under `brain/<id>/.system_generated/logs/transcript.jsonl`.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;
use tsumugi_model::{Agent, Past, Preview, Speaker, Turn, title_of};

/// How far into a transcript its first prompt is looked for.
const HEAD: u64 = 256 * 1024;

/// The transcript file for conversation `id` kept under `root`.
pub(super) fn transcript_path(root: &Path, id: &str) -> PathBuf {
    root.join("brain")
        .join(id)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl")
}

pub(super) fn transcript_full_path(root: &Path, id: &str) -> PathBuf {
    transcript_path(root, id).with_file_name("transcript_full.jsonl")
}

/// The existing transcript file for conversation `id` under `root`.
pub(super) fn transcript(root: &Path, id: &str) -> Option<PathBuf> {
    let path = transcript_path(root, id);
    path.is_file().then_some(path)
}

pub(super) struct Request<'a> {
    pub text: &'a str,
    pub messages: Vec<&'a str>,
}

pub(super) fn request(content: &str) -> Request<'_> {
    const USER: &str = "<USER_REQUEST>";
    const SYSTEM: &str = "<SYSTEM_MESSAGE>";
    const META: &str = "<ADDITIONAL_METADATA>";
    let mut text = None;
    let mut messages = Vec::new();
    let mut rest = content;
    let mut plain = content;
    while let Some((i, tag)) = rest.match_indices('<').find_map(|(i, _)| {
        [USER, SYSTEM, META]
            .into_iter()
            .find(|tag| rest[i..].starts_with(*tag))
            .map(|tag| (i, tag))
    }) {
        let body = &rest[i + tag.len()..];
        if rest.len() == content.len() {
            plain = &rest[..i];
        }
        let closing = match tag {
            USER => "</USER_REQUEST>",
            SYSTEM => "</SYSTEM_MESSAGE>",
            _ => "</ADDITIONAL_METADATA>",
        };
        let part = body.split_once(closing);
        if tag == USER && text.is_none() {
            text = Some(part.map_or(body, |(value, _)| value));
        }
        let Some((value, tail)) = part else { break };
        if tag == SYSTEM {
            messages.push(value.trim());
        }
        rest = tail;
    }
    Request {
        text: text.unwrap_or(plain).trim(),
        messages,
    }
}

/// Decode a `file://` workspace URI from `conversation_metadata.json` into a path.
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri
        .strip_prefix("file://localhost")
        .or_else(|| uri.strip_prefix("file://"))?;
    let decoded = percent_decode(raw);
    if decoded.is_empty() {
        return None;
    }
    #[cfg(windows)]
    let decoded = match decoded.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => decoded[1..].to_string(),
        _ => decoded,
    };
    Some(PathBuf::from(decoded))
}

pub(super) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

struct Entry {
    id: String,
    workspaces: Vec<PathBuf>,
    title: String,
    preview: String,
    updated_ms: Option<u64>,
}

/// The latest conversation Antigravity began in each directory, from
/// `cache/last_conversations.json`: the only place that names where one ran
/// that was begun outside a Git repository, whose metadata has no workspace.
fn last_conversations(root: &Path) -> Vec<(PathBuf, String)> {
    let path = root.join("cache").join("last_conversations.json");
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    map.into_iter()
        .filter_map(|(dir, id)| Some((PathBuf::from(dir), id.as_str()?.to_string())))
        .filter(|(dir, id)| dir.is_absolute() && !id.is_empty())
        .collect()
}

/// The conversations in `cache/conversation_metadata.json`, each placed in
/// the workspaces it names, or else in the directory
/// `cache/last_conversations.json` says it was last begun in; one that file
/// names and the metadata has not caught up with yet is listed too, with
/// what its transcript says.
fn metadata(root: &Path) -> Vec<Entry> {
    let path = root.join("cache").join("conversation_metadata.json");
    let mut entries = Vec::new();
    let doc = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    for (key, item) in doc
        .as_ref()
        .and_then(|doc| doc["conversations"].as_object())
        .into_iter()
        .flatten()
    {
        let summary = &item["summary"];
        if item["is_internal"].as_bool() == Some(true)
            || summary["Internal"].as_bool() == Some(true)
        {
            continue;
        }
        let id = summary["ID"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(key)
            .to_string();
        let workspaces: Vec<PathBuf> = summary["WorkspaceURIs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().and_then(uri_to_path))
            .collect();
        let updated_ms = summary["UpdatedAt"]
            .as_str()
            .and_then(crate::time::epoch_ms)
            .or_else(|| {
                item["last_modified_time"]
                    .as_str()
                    .and_then(crate::time::epoch_ms)
            });
        entries.push(Entry {
            id,
            workspaces,
            title: request(summary["Title"].as_str().unwrap_or_default())
                .text
                .to_string(),
            preview: request(summary["Preview"].as_str().unwrap_or_default())
                .text
                .to_string(),
            updated_ms,
        });
    }
    for (dir, id) in last_conversations(root) {
        match entries.iter_mut().find(|entry| entry.id == id) {
            Some(entry) if entry.workspaces.is_empty() => entry.workspaces.push(dir),
            Some(_) => {}
            None if transcript(root, &id).is_some() => entries.push(Entry {
                id,
                workspaces: vec![dir],
                title: String::new(),
                preview: String::new(),
                updated_ms: None,
            }),
            None => {}
        }
    }
    entries.retain(|entry| !entry.workspaces.is_empty());
    entries
}

/// The conversations Antigravity kept under `root` that ran in `dir`, or in
/// any directory when none is given.
pub(super) fn read(root: &Path, dir: Option<&Path>) -> Vec<Past> {
    metadata(root)
        .into_iter()
        .filter_map(|entry| conversation(root, entry, dir))
        .collect()
}

fn conversation(root: &Path, entry: Entry, dir: Option<&Path>) -> Option<Past> {
    let cwd = match dir {
        Some(dir) => entry
            .workspaces
            .iter()
            .find(|w| w.as_path() == dir)?
            .clone(),
        None => entry.workspaces.first()?.clone(),
    };
    let log = transcript(root, &entry.id);
    let at_ms = entry.updated_ms.or_else(|| {
        let path = log.as_ref()?;
        std::fs::metadata(path)
            .ok()?
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis() as u64)
    })?;
    let label = if !entry.title.is_empty() {
        entry.title
    } else if !entry.preview.is_empty() {
        entry.preview
    } else {
        first_prompt(log.as_deref()?)?
    };
    Some(Past {
        agent: Agent::Antigravity,
        id: entry.id,
        cwd,
        title: title_of(&label),
        at_ms,
        log,
        ..Default::default()
    })
}

fn first_prompt(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    BufReader::new(file.take(HEAD))
        .split(b'\n')
        .map_while(Result::ok)
        .find_map(|line| match turn(&serde_json::from_slice(&line).ok()?)? {
            Turn {
                speaker: Speaker::User,
                text,
            } => Some(text),
            _ => None,
        })
}

/// When the conversation at `path` began: the timestamp of its first record,
/// else the file's creation or modification time.
fn started_ms(path: &Path) -> Option<u64> {
    if let Ok(file) = File::open(path) {
        for line in BufReader::new(file.take(HEAD))
            .split(b'\n')
            .map_while(Result::ok)
            .take(8)
        {
            if let Ok(record) = serde_json::from_slice::<Value>(&line)
                && let Some(ms) = record["created_at"]
                    .as_str()
                    .and_then(crate::time::epoch_ms)
            {
                return Some(ms);
            }
        }
    }
    std::fs::metadata(path)
        .and_then(|m| m.created().or_else(|_| m.modified()))
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
}

/// The conversation begun in `cwd` at or after `since_ms` that none of
/// `taken` holds, when exactly one was: with two, which is a session's
/// cannot be told.
pub(super) fn begun(root: &Path, cwd: &Path, since_ms: u64, taken: &[String]) -> Option<String> {
    let mut found: Option<String> = None;
    for entry in metadata(root) {
        if taken.contains(&entry.id) || !entry.workspaces.iter().any(|w| w.as_path() == cwd) {
            continue;
        }
        let path = transcript_path(root, &entry.id);
        let began = started_ms(&path).or(entry.updated_ms);
        if began.is_none_or(|began| began + 5_000 < since_ms) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(entry.id);
    }
    found
}

/// The turn `record` says, when it says one.
pub(super) fn turn(record: &Value) -> Option<Turn> {
    let content = record["content"].as_str()?;
    let (speaker, text) = match record["type"].as_str()? {
        "USER_INPUT" => (Speaker::User, request(content).text.to_string()),
        "PLANNER_RESPONSE" => (Speaker::Agent, content.trim().to_string()),
        _ => return None,
    };
    (!text.is_empty()).then_some(Turn { speaker, text })
}

/// What the conversation kept in the transcript at `path` says.
pub(super) fn preview(path: &Path) -> Option<Preview> {
    crate::preview::read(path, turn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write_meta(root: &Path, conversations: Value) {
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join("conversation_metadata.json"),
            json!({"conversations": conversations}).to_string(),
        )
        .unwrap();
    }

    fn write_transcript(root: &Path, id: &str, lines: &[Value]) -> PathBuf {
        let path = transcript_path(root, id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = lines.iter().map(|v| format!("{v}\n")).collect();
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_conversation_is_listed_with_its_decoded_workspace_and_title() {
        let root = tempfile::tempdir().unwrap();
        let log = write_transcript(
            root.path(),
            "c1",
            &[json!({
                "type": "USER_INPUT",
                "created_at": "2026-12-08T02:50:44Z",
                "content": "<USER_REQUEST>\nfix login\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nnow\n</ADDITIONAL_METADATA>"
            })],
        );
        write_meta(
            root.path(),
            json!({
                "c1": {
                    "summary": {
                        "ID": "c1",
                        "Title": "Fix login",
                        "Preview": "fix login",
                        "UpdatedAt": "2026-12-08T02:51:00Z",
                        "WorkspaceURIs": ["file:///my%20repo/app"],
                        "Internal": false
                    },
                    "is_internal": false
                },
                "internal": {
                    "summary": {
                        "ID": "internal",
                        "Title": "Hidden",
                        "UpdatedAt": "2026-12-08T02:51:00Z",
                        "WorkspaceURIs": ["file:///my%20repo/app"],
                        "Internal": true
                    },
                    "is_internal": true
                }
            }),
        );
        let got = read(root.path(), Some(Path::new("/my repo/app")));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].agent, Agent::Antigravity);
        assert_eq!(got[0].id, "c1");
        assert_eq!(got[0].cwd, PathBuf::from("/my repo/app"));
        assert_eq!(got[0].title, "Fix login");
        assert_eq!(got[0].log, Some(log));
        assert!(got[0].at_ms > 0);
        assert!(read(root.path(), Some(Path::new("/other"))).is_empty());
    }

    #[test]
    fn the_first_prompt_skips_notifications_and_preserves_literal_tags() {
        let root = tempfile::tempdir().unwrap();
        let literal = "show <SYSTEM_MESSAGE>[schedule]\nmine</SYSTEM_MESSAGE>";
        let path = write_transcript(
            root.path(),
            "c1",
            &[
                json!({"type":"USER_INPUT","content":"<SYSTEM_MESSAGE>notice</SYSTEM_MESSAGE>"}),
                json!({"type":"USER_INPUT","content":format!("<USER_REQUEST>{literal}</USER_REQUEST><SYSTEM_MESSAGE>notice</SYSTEM_MESSAGE>")}),
            ],
        );
        assert_eq!(first_prompt(&path).as_deref(), Some(literal));
        for end in ["", "</USER_REQUEST>"] {
            let content = format!("<USER_REQUEST>{literal}{end}");
            let input = request(&content);
            assert_eq!(input.text, literal);
            assert!(input.messages.is_empty());
        }
        assert_eq!(request(" plain ").text, "plain");
    }

    #[test]
    fn an_untitled_conversation_uses_its_preview_or_first_prompt() {
        let root = tempfile::tempdir().unwrap();
        write_transcript(
            root.path(),
            "c2",
            &[json!({
                "type": "USER_INPUT",
                "created_at": "2026-12-08T02:50:44Z",
                "content": "<USER_REQUEST>\nfirst prompt\n</USER_REQUEST>"
            })],
        );
        write_meta(
            root.path(),
            json!({
                "c1": {
                    "summary": {
                        "ID": "c1",
                        "Title": "",
                        "Preview": "<USER_REQUEST>from preview</USER_REQUEST>",
                        "UpdatedAt": "2026-12-08T02:51:00Z",
                        "WorkspaceURIs": ["file:///r"]
                    }
                },
                "c2": {
                    "summary": {
                        "ID": "c2",
                        "Title": "<SYSTEM_MESSAGE>notice</SYSTEM_MESSAGE>",
                        "Preview": "<SYSTEM_MESSAGE>notice</SYSTEM_MESSAGE>",
                        "UpdatedAt": "2026-12-08T02:52:00Z",
                        "WorkspaceURIs": ["file:///r"]
                    }
                }
            }),
        );
        let mut got = read(root.path(), None);
        got.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(got[0].title, "from preview");
        assert_eq!(got[1].title, "first prompt");
    }

    #[test]
    fn the_one_conversation_begun_in_cwd_since_start_is_discovered() {
        let root = tempfile::tempdir().unwrap();
        let t1 = crate::time::epoch_ms("2026-12-08T02:50:44Z").unwrap();
        write_transcript(
            root.path(),
            "a",
            &[json!({"type": "USER_INPUT", "created_at": "2026-12-08T02:50:44Z", "content": "hi"})],
        );
        write_transcript(
            root.path(),
            "elsewhere",
            &[json!({"type": "USER_INPUT", "created_at": "2026-12-08T02:50:44Z", "content": "hi"})],
        );
        write_meta(
            root.path(),
            json!({
                "a": {"summary": {"ID": "a", "WorkspaceURIs": ["file:///r"], "UpdatedAt": "2026-12-08T02:50:44Z"}},
                "elsewhere": {"summary": {"ID": "elsewhere", "WorkspaceURIs": ["file:///other"], "UpdatedAt": "2026-12-08T02:50:44Z"}}
            }),
        );
        let r = Path::new("/r");
        assert_eq!(begun(root.path(), r, t1 - 1_000, &[]), Some("a".into()));
        assert_eq!(begun(root.path(), r, t1 + 10_000, &[]), None, "older");
        assert_eq!(begun(root.path(), r, t1, &["a".into()]), None, "taken");

        write_transcript(
            root.path(),
            "b",
            &[json!({"type": "USER_INPUT", "created_at": "2026-12-08T02:50:45Z", "content": "hi"})],
        );
        write_meta(
            root.path(),
            json!({
                "a": {"summary": {"ID": "a", "WorkspaceURIs": ["file:///r"], "UpdatedAt": "2026-12-08T02:50:44Z"}},
                "b": {"summary": {"ID": "b", "WorkspaceURIs": ["file:///r"], "UpdatedAt": "2026-12-08T02:50:45Z"}}
            }),
        );
        assert_eq!(begun(root.path(), r, t1, &[]), None, "ambiguous");
        assert_eq!(begun(root.path(), r, t1, &["a".into()]), Some("b".into()));
    }

    fn write_last(root: &Path, last: Value) {
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("last_conversations.json"), last.to_string()).unwrap();
    }

    #[test]
    fn a_conversation_begun_outside_a_git_repository_is_kept_for_the_directory_agy_last_kept_it_for()
     {
        let root = tempfile::tempdir().unwrap();
        let t1 = crate::time::epoch_ms("2026-12-08T02:50:44Z").unwrap();
        write_transcript(
            root.path(),
            "task",
            &[
                json!({"type": "USER_INPUT", "created_at": "2026-12-08T02:50:44Z", "content": "<USER_REQUEST>\nlead\n</USER_REQUEST>"}),
            ],
        );
        write_meta(
            root.path(),
            json!({
                "task": {"summary": {"ID": "task", "Title": "Lead", "WorkspaceURIs": null, "UpdatedAt": "2026-12-08T02:51:00Z"}},
                "old": {"summary": {"ID": "old", "Title": "Old", "WorkspaceURIs": null, "UpdatedAt": "2026-12-07T02:51:00Z"}}
            }),
        );
        write_last(root.path(), json!({"/tasks/97db": "task"}));
        let listed = read(root.path(), Some(Path::new("/tasks/97db")));
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].id.as_str(), listed[0].title.as_str()),
            ("task", "Lead")
        );
        assert!(read(root.path(), Some(Path::new("/elsewhere"))).is_empty());
        assert_eq!(read(root.path(), None).len(), 1, "one with a place");
        let dir = Path::new("/tasks/97db");
        assert_eq!(
            begun(root.path(), dir, t1 - 1_000, &[]),
            Some("task".into())
        );
        assert_eq!(begun(root.path(), dir, t1 + 60_000, &[]), None, "older");
        assert_eq!(begun(root.path(), dir, t1, &["task".into()]), None, "taken");
        assert_eq!(
            begun(root.path(), Path::new("/elsewhere"), t1 - 1_000, &[]),
            None
        );
    }

    #[test]
    fn a_conversation_metadata_has_not_caught_up_with_is_found_by_the_directory_it_names() {
        let root = tempfile::tempdir().unwrap();
        let t1 = crate::time::epoch_ms("2026-12-08T02:50:44Z").unwrap();
        write_transcript(
            root.path(),
            "new",
            &[
                json!({"type": "USER_INPUT", "created_at": "2026-12-08T02:50:44Z", "content": "<USER_REQUEST>\nhello\n</USER_REQUEST>"}),
            ],
        );
        write_meta(root.path(), json!({}));
        write_last(root.path(), json!({"/r": "new", "/gone": "no-transcript"}));
        let dir = Path::new("/r");
        assert_eq!(begun(root.path(), dir, t1 - 1_000, &[]), Some("new".into()));
        assert_eq!(
            begun(root.path(), Path::new("/gone"), 0, &[]),
            None,
            "a conversation with nothing kept is not one"
        );
        let listed = read(root.path(), Some(dir));
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].id.as_str(), listed[0].title.as_str()),
            ("new", "hello")
        );
    }

    #[test]
    fn a_directory_s_conversations_with_and_without_a_workspace_are_told_apart() {
        let root = tempfile::tempdir().unwrap();
        let t1 = crate::time::epoch_ms("2026-12-08T02:50:44Z").unwrap();
        for id in ["a", "b"] {
            write_transcript(
                root.path(),
                id,
                &[
                    json!({"type": "USER_INPUT", "created_at": "2026-12-08T02:50:44Z", "content": "hi"}),
                ],
            );
        }
        write_meta(
            root.path(),
            json!({
                "a": {"summary": {"ID": "a", "WorkspaceURIs": ["file:///r"], "UpdatedAt": "2026-12-08T02:50:44Z"}},
                "b": {"summary": {"ID": "b", "WorkspaceURIs": null, "UpdatedAt": "2026-12-08T02:50:44Z"}}
            }),
        );
        write_last(root.path(), json!({"/r": "b"}));
        assert_eq!(
            begun(root.path(), Path::new("/r"), t1, &[]),
            None,
            "two begun in it"
        );
        assert_eq!(
            begun(root.path(), Path::new("/r"), t1, &["a".into()]),
            Some("b".into())
        );
    }

    #[test]
    fn preview_unwraps_user_requests_and_skips_tool_output_records() {
        let root = tempfile::tempdir().unwrap();
        let path = write_transcript(
            root.path(),
            "c1",
            &[
                json!({"type": "USER_INPUT", "content": "<USER_REQUEST>\nhello\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nx\n</ADDITIONAL_METADATA>"}),
                json!({"type": "GENERIC", "content": "tool stdout"}),
                json!({"type": "PLANNER_RESPONSE", "content": "hi there"}),
            ],
        );
        let got = preview(&path).unwrap();
        assert_eq!(got.first, "hello");
        assert_eq!(got.recent.len(), 2);
        assert_eq!(got.recent[1].text, "hi there");
    }
}
