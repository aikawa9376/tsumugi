//! Codex's record of the projects it was told to trust, in the `config.toml`
//! of its state directory, which keeps its question about a folder from being
//! asked.

use std::path::Path;

use crate::AgentContext;

/// Mark `dir` trusted in the configuration of the Codex `context` starts.
pub fn trust(context: &AgentContext, home: &Path, dir: &Path) -> std::io::Result<()> {
    let config = super::root(context, home).join("config.toml");
    crate::trust::edit(&config, "", |text| trusting(text, dir))
}

/// Codex's configuration `text` with `dir` trusted, written after what is
/// there so that nothing else in it, comments included, changes; nothing when
/// the configuration already says something of `dir`, trusted or not, or
/// cannot take the entry.
pub(super) fn trusting(text: &str, dir: &Path) -> Option<String> {
    let dir = dir.to_str()?;
    let before: toml::Table = text.parse().ok()?;
    let projects = before.get("projects");
    if projects.is_some_and(|p| p.get(dir).is_some()) {
        return None;
    }
    let key = toml::Value::String(dir.to_owned());
    let mut next = text.to_owned();
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    if !next.is_empty() {
        next.push('\n');
    }
    next.push_str(&format!("[projects.{key}]\ntrust_level = \"trusted\"\n"));
    let after: toml::Table = next.parse().ok()?;
    let level = after.get("projects")?.get(dir)?.get("trust_level")?;
    (level.as_str() == Some("trusted")).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusting_a_folder_appends_it_and_keeps_the_configuration_byte_for_byte() {
        let dir = Path::new("/projects/p1/tasks/t1");
        let text = "# mine\nmodel = \"gpt\"\n\n[projects.\"/api\"]\ntrust_level = \"trusted\"\n";
        let trusted = trusting(text, dir).unwrap();
        assert!(trusted.starts_with(text));
        let parsed: toml::Table = trusted.parse().unwrap();
        assert_eq!(
            parsed["projects"]["/projects/p1/tasks/t1"]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(trusting(&trusted, dir), None);
        assert!(trusting("", dir).unwrap().starts_with("[projects."));
        assert!(
            trusting("model = \"x\"", dir)
                .unwrap()
                .starts_with("model = \"x\"\n\n")
        );
    }

    #[test]
    fn a_decision_already_made_about_the_folder_is_kept() {
        let text = "[projects.\"/a\"]\ntrust_level = \"untrusted\"\n";
        assert_eq!(trusting(text, Path::new("/a")), None);
    }

    #[test]
    fn a_configuration_that_cannot_take_the_entry_is_left_as_it_is() {
        let dir = Path::new("/a");
        assert_eq!(trusting("not = toml = at all", dir), None);
        assert_eq!(
            trusting("projects = { \"/b\" = { trust_level = \"trusted\" } }", dir),
            None
        );
        assert_eq!(trusting("projects = 3", dir), None);
    }

    #[test]
    fn a_path_that_needs_quoting_is_written_as_the_one_key() {
        let dir = Path::new("/a \"b\"/c\\d");
        let trusted = trusting("", dir).unwrap();
        let parsed: toml::Table = trusted.parse().unwrap();
        assert!(parsed["projects"].get(dir.to_str().unwrap()).is_some());
    }

    #[test]
    fn trusting_writes_the_configuration_of_the_state_directory_the_context_names() {
        let state = tempfile::tempdir().unwrap();
        let mut context = AgentContext::builtin(tsumugi_model::Agent::Codex);
        context.home = Some(state.path().to_path_buf());
        trust(&context, Path::new("/unused"), Path::new("/a")).unwrap();
        trust(&context, Path::new("/unused"), Path::new("/a")).unwrap();
        let text = std::fs::read_to_string(state.path().join("config.toml")).unwrap();
        assert_eq!(text.matches("[projects.").count(), 1);
    }
}
