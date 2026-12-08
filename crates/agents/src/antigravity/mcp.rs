//! Tsumugi's MCP server as Antigravity finds it: an entry in
//! `~/.gemini/config/mcp_config.json`, which `agy` reads for every run, as it
//! takes no server flag for one run alone.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// The name the entry goes by among Antigravity's servers.
pub const SERVER: &str = "tsumugi";

/// The `mcp_config.json` Antigravity reads in `home` for every project.
fn file(home: &Path) -> PathBuf {
    home.join(".gemini").join("config").join("mcp_config.json")
}

/// Put Tsumugi's server, run as `program mcp`, in Antigravity's
/// `mcp_config.json` under `home`, keeping every other server and setting
/// there. A file that is not a JSON object is left alone, as rewriting it
/// would lose what it holds; a link is written through, as the user may keep
/// the file elsewhere.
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
    fn a_home_without_antigravity_s_file_gets_one_naming_tsumugi_s_server() {
        let home = tempfile::tempdir().unwrap();
        register(home.path(), Path::new("/My Apps/tsumugi")).unwrap();
        assert_eq!(
            read(home.path()),
            json!({"mcpServers": {"tsumugi": {"command": "/My Apps/tsumugi", "args": ["mcp"]}}})
        );
    }

    #[test]
    fn an_empty_file_gets_tsumugi_s_server() {
        let home = tempfile::tempdir().unwrap();
        let path = file(home.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        register(home.path(), Path::new("/bin/tsumugi")).unwrap();
        assert_eq!(
            read(home.path())["mcpServers"]["tsumugi"],
            json!({"command": "/bin/tsumugi", "args": ["mcp"]})
        );
    }

    #[test]
    fn the_user_s_other_servers_and_settings_are_kept_and_an_old_entry_replaced() {
        let home = tempfile::tempdir().unwrap();
        let path = file(home.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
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
        let path = file(home.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for kept in ["{ // a comment\n}", "[]", r#"{"mcpServers": []}"#] {
            std::fs::write(&path, kept).unwrap();
            assert!(register(home.path(), Path::new("/bin/tsumugi")).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), kept);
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
        std::fs::write(dotfiles.join("mcp_config.json"), "{}").unwrap();
        std::os::unix::fs::symlink(dotfiles.join("mcp_config.json"), &path).unwrap();
        register(home.path(), Path::new("/bin/tsumugi")).unwrap();
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            read(home.path())["mcpServers"]["tsumugi"]["command"],
            "/bin/tsumugi"
        );
    }
}
