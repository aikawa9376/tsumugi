//! Tsumugi's MCP server as Cursor finds it: an entry in the `mcp.json` of the
//! user's home, which Cursor reads for every run, as it takes no server for
//! one run alone.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// The name the entry goes by among Cursor's servers.
pub const SERVER: &str = "tsumugi";

/// The arguments that let a run use the servers its `mcp.json` names without
/// asking first.
pub fn args() -> Vec<String> {
    vec!["--approve-mcps".into()]
}

/// The `mcp.json` Cursor reads in `home` for every project.
fn file(home: &Path) -> PathBuf {
    home.join(".cursor").join("mcp.json")
}

/// Put Tsumugi's server, run as `program mcp`, in the `mcp.json` of `home`,
/// keeping every other server and setting there. A file that is not a JSON
/// object is left alone, as rewriting it would lose what it holds; a link is
/// written through, as the user may keep the file elsewhere.
pub fn register(home: &Path, program: &Path) -> std::io::Result<()> {
    let path = file(home);
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let mut config = match std::fs::read(&target) {
        Ok(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => Map::new(),
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(config)) => config,
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} is not a JSON object", path.display()),
                ));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(error) => return Err(error),
    };
    let entry = json!({"command": program, "args": ["mcp"]});
    let servers = config
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("mcpServers in {} is not a JSON object", path.display()),
        ));
    };
    if servers.get(SERVER) == Some(&entry) {
        return Ok(());
    }
    servers.insert(SERVER.into(), entry);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = serde_json::to_string_pretty(&config).expect("JSON");
    text.push('\n');
    tsumugi_sys::fs::replace(&target, text, 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(home: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(file(home)).unwrap()).unwrap()
    }

    #[test]
    fn a_home_without_cursor_s_file_gets_one_naming_tsumugi_s_server() {
        let home = tempfile::tempdir().unwrap();
        register(home.path(), Path::new("/My Apps/tsumugi")).unwrap();
        assert_eq!(
            read(home.path()),
            json!({"mcpServers": {"tsumugi": {"command": "/My Apps/tsumugi", "args": ["mcp"]}}})
        );
    }

    #[test]
    fn the_user_s_other_servers_and_settings_are_kept_and_an_old_entry_replaced() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".cursor")).unwrap();
        std::fs::write(
            file(home.path()),
            r#"{"mcpServers": {"github": {"url": "https://example.test/mcp"},
                "tsumugi": {"command": "/old/tsumugi", "args": ["mcp"]}},
               "other": 1}"#,
        )
        .unwrap();
        register(home.path(), Path::new("/new/tsumugi")).unwrap();
        assert_eq!(
            read(home.path()),
            json!({
                "mcpServers": {
                    "github": {"url": "https://example.test/mcp"},
                    "tsumugi": {"command": "/new/tsumugi", "args": ["mcp"]},
                },
                "other": 1,
            })
        );
    }

    #[test]
    fn a_file_that_already_names_the_server_is_not_written_again() {
        let home = tempfile::tempdir().unwrap();
        register(home.path(), Path::new("/bin/tsumugi")).unwrap();
        let kept = r#"{"mcpServers":{"tsumugi":{"args":["mcp"],"command":"/bin/tsumugi"}}}"#;
        std::fs::write(file(home.path()), kept).unwrap();
        register(home.path(), Path::new("/bin/tsumugi")).unwrap();
        assert_eq!(std::fs::read_to_string(file(home.path())).unwrap(), kept);
    }

    #[test]
    fn a_file_that_is_not_a_json_object_is_left_as_it_is() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".cursor")).unwrap();
        for kept in ["{ // a comment\n}", "[]", r#"{"mcpServers": []}"#] {
            std::fs::write(file(home.path()), kept).unwrap();
            assert!(register(home.path(), Path::new("/bin/tsumugi")).is_err());
            assert_eq!(std::fs::read_to_string(file(home.path())).unwrap(), kept);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_written_through_the_link() {
        let home = tempfile::tempdir().unwrap();
        let dotfiles = home.path().join("dotfiles");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::create_dir_all(home.path().join(".cursor")).unwrap();
        std::fs::write(dotfiles.join("mcp.json"), "{}").unwrap();
        std::os::unix::fs::symlink(dotfiles.join("mcp.json"), file(home.path())).unwrap();
        register(home.path(), Path::new("/bin/tsumugi")).unwrap();
        assert!(
            std::fs::symlink_metadata(file(home.path()))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            read(home.path())["mcpServers"]["tsumugi"]["command"],
            "/bin/tsumugi"
        );
    }

    #[test]
    fn a_run_uses_the_servers_without_asking() {
        assert_eq!(args(), ["--approve-mcps"]);
    }
}
