//! Antigravity's record of the workspaces it was told to trust, in its
//! `settings.json`, which keeps its question about a folder from being asked.

use std::path::Path;

use serde_json::Value;

const KEY: &str = "trustedWorkspaces";

/// Add `dir` to the workspaces Antigravity trusts, under `home`.
pub fn trust(home: &Path, dir: &Path) -> std::io::Result<()> {
    let settings = super::root(home).join("settings.json");
    crate::trust::edit(&settings, "{}", |text| trusting(text, dir))
}

/// Antigravity's settings `json` with `dir` trusted; nothing when it is
/// already, or when the settings cannot be read as an object holding a list
/// of workspaces or none, which are left as they are.
pub(super) fn trusting(json: &str, dir: &Path) -> Option<String> {
    let mut value: Value = serde_json::from_str(json).ok()?;
    let workspaces = value
        .as_object_mut()?
        .entry(KEY)
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()?;
    let dir = dir.to_string_lossy();
    if workspaces.iter().any(|w| w.as_str() == Some(&dir)) {
        return None;
    }
    workspaces.push(Value::String(dir.into_owned()));
    let mut text = serde_json::to_string_pretty(&value).ok()?;
    text.push('\n');
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusting_a_folder_lists_it_and_keeps_the_rest_of_the_settings() {
        let dir = Path::new("/projects/p1/tasks/t1");
        let json = r#"{"allowNonWorkspaceAccess":true,"trustedWorkspaces":["/home/me/dotfiles"]}"#;
        let trusted: Value = serde_json::from_str(&trusting(json, dir).unwrap()).unwrap();
        assert_eq!(trusted["allowNonWorkspaceAccess"], true);
        assert_eq!(
            trusted["trustedWorkspaces"],
            serde_json::json!(["/home/me/dotfiles", "/projects/p1/tasks/t1"])
        );
        assert_eq!(trusting(&trusted.to_string(), dir), None);
        assert!(trusting("{}", dir).is_some());
    }

    #[test]
    fn settings_that_cannot_hold_a_workspace_are_left_as_they_are() {
        let dir = Path::new("/a");
        assert_eq!(trusting("not json", dir), None);
        assert_eq!(trusting("[]", dir), None);
        assert_eq!(trusting(r#"{"trustedWorkspaces":"/a"}"#, dir), None);
    }

    #[test]
    fn trusting_writes_the_settings_of_the_home_it_is_given() {
        let home = tempfile::tempdir().unwrap();
        let settings = home.path().join(".gemini/antigravity-cli/settings.json");
        trust(home.path(), Path::new("/a")).unwrap();
        trust(home.path(), Path::new("/a")).unwrap();
        trust(home.path(), Path::new("/b")).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(settings).unwrap()).unwrap();
        assert_eq!(
            written["trustedWorkspaces"],
            serde_json::json!(["/a", "/b"])
        );
    }
}
