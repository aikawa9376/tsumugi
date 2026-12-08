//! The entry Tsumugi once wrote for its MCP server into Antigravity's global
//! `~/.gemini/config/mcp_config.json`, which its plugin now replaces.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The name the entry goes by among Antigravity's servers.
const SERVER: &str = "tsumugi";

/// The `mcp_config.json` Antigravity reads in `home` for every project.
fn file(home: &Path) -> PathBuf {
    home.join(".gemini").join("config").join("mcp_config.json")
}

/// Whether `entry` is what an earlier Tsumugi wrote: its command, run as
/// `mcp`, and nothing the user added.
fn written_by_tsumugi(entry: &Value) -> bool {
    let Value::Object(entry) = entry else {
        return false;
    };
    entry.len() == 2
        && entry.get("command").is_some_and(Value::is_string)
        && entry.get("args") == Some(&Value::Array(vec![Value::from("mcp")]))
}

/// Take the `tsumugi` entry an earlier Tsumugi wrote out of Antigravity's
/// `mcp_config.json` under `home`, so that its plugin's server is not loaded
/// twice. Every other server and setting stays, and so does an entry under
/// that name the user wrote themselves. A file that is not a JSON object is
/// left alone, as rewriting it would lose what it holds; a link is written
/// through, as the user may keep the file elsewhere.
pub fn forget(home: &Path) -> std::io::Result<()> {
    let path = file(home);
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let bytes = match std::fs::read(&target) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let Ok(Value::Object(mut config)) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(());
    };
    let Some(Value::Object(servers)) = config.get_mut("mcpServers") else {
        return Ok(());
    };
    if !servers.get(SERVER).is_some_and(written_by_tsumugi) {
        return Ok(());
    }
    servers.remove(SERVER);
    let mut text = serde_json::to_string_pretty(&Value::Object(config)).expect("JSON");
    text.push('\n');
    tsumugi_sys::fs::replace(&target, text, 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn put(home: &Path, text: &str) -> PathBuf {
        let path = file(home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn read(home: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(file(home)).unwrap()).unwrap()
    }

    #[test]
    fn a_home_without_antigravity_s_file_is_left_without_one() {
        let home = tempfile::tempdir().unwrap();
        forget(home.path()).unwrap();
        assert!(!file(home.path()).exists());
    }

    #[test]
    fn only_the_entry_tsumugi_wrote_goes_and_every_other_server_and_setting_stays() {
        let home = tempfile::tempdir().unwrap();
        put(
            home.path(),
            r#"{"mcpServers": {"github": {"url": "https://example.test/mcp"},
                "tsumugi": {"command": "/old/tsumugi", "args": ["mcp"]}},
               "other": 1}"#,
        );
        forget(home.path()).unwrap();
        assert_eq!(
            read(home.path()),
            json!({"mcpServers": {"github": {"url": "https://example.test/mcp"}}, "other": 1})
        );
    }

    #[test]
    fn an_entry_under_the_name_that_the_user_wrote_themselves_stays() {
        let home = tempfile::tempdir().unwrap();
        for kept in [
            r#"{"mcpServers": {"tsumugi": {"command": "my-server", "args": ["serve"]}}}"#,
            r#"{"mcpServers": {"tsumugi": {"command": "/t", "args": ["mcp"], "env": {"A": "1"}}}}"#,
            r#"{"mcpServers": {"tsumugi": {"url": "https://example.test/mcp"}}}"#,
        ] {
            put(home.path(), kept);
            forget(home.path()).unwrap();
            assert_eq!(std::fs::read_to_string(file(home.path())).unwrap(), kept);
        }
    }

    #[test]
    fn a_file_that_names_no_entry_of_tsumugi_is_not_written() {
        let home = tempfile::tempdir().unwrap();
        let kept = r#"{"mcpServers":{"github":{"url":"https://example.test/mcp"}}}"#;
        put(home.path(), kept);
        forget(home.path()).unwrap();
        assert_eq!(std::fs::read_to_string(file(home.path())).unwrap(), kept);
    }

    #[test]
    fn a_file_that_is_not_a_json_object_is_left_as_it_is() {
        let home = tempfile::tempdir().unwrap();
        for kept in [
            "{ // a comment\n}",
            "[]",
            "",
            r#"{"mcpServers": []}"#,
            r#"{"mcpServers": {"tsumugi": {"command": "/t", "args": ["mcp"]}} // comment"#,
        ] {
            put(home.path(), kept);
            forget(home.path()).unwrap();
            assert_eq!(std::fs::read_to_string(file(home.path())).unwrap(), kept);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_written_through_the_link() {
        let home = tempfile::tempdir().unwrap();
        let dotfiles = home.path().join("dotfiles");
        let path = file(home.path());
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            dotfiles.join("mcp_config.json"),
            r#"{"mcpServers": {"tsumugi": {"command": "/t", "args": ["mcp"]}}}"#,
        )
        .unwrap();
        std::os::unix::fs::symlink(dotfiles.join("mcp_config.json"), &path).unwrap();
        forget(home.path()).unwrap();
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(read(home.path()), json!({"mcpServers": {}}));
    }
}
