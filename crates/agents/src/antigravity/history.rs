//! The prompts Antigravity CLI keeps to recall with its Up arrow, in
//! `~/.gemini/antigravity-cli/history.jsonl`.

use std::path::Path;

/// The prompts sent in `project`, oldest first, skipping slash commands and
/// blank entries.
pub fn parse(text: &str, project: &Path) -> Vec<String> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|v| v.get("type").and_then(|t| t.as_str()) != Some("slash_command"))
        .filter(|v| v.get("workspace").and_then(|w| w.as_str()) == project.to_str())
        .filter_map(|v| {
            let display = v.get("display")?.as_str()?;
            (!display.trim().is_empty()).then(|| display.to_string())
        })
        .collect()
}

/// The prompts sent in `project`, oldest first, read from `root/history.jsonl`.
pub fn read(root: &Path, project: &Path) -> Vec<String> {
    crate::recent::read(&root.join("history.jsonl"), crate::recent::WINDOW)
        .map(|text| parse(&text, project))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_non_slash_prompts_for_the_project_are_recalled_oldest_first() {
        let text = [
            serde_json::json!({"display": "first", "workspace": "/p", "timestamp": 1}).to_string(),
            serde_json::json!({"display": "/models", "type": "slash_command", "workspace": "/p", "timestamp": 2}).to_string(),
            serde_json::json!({"display": "elsewhere", "workspace": "/q", "timestamp": 3}).to_string(),
            serde_json::json!({"display": "  ", "workspace": "/p", "timestamp": 4}).to_string(),
            "not json".to_string(),
            serde_json::json!({"display": "second", "workspace": "/p", "timestamp": 5}).to_string(),
        ]
        .join("\n");
        assert_eq!(parse(&text, Path::new("/p")), ["first", "second"]);
    }

    fn prompt(display: &str, workspace: &str) -> String {
        serde_json::json!({"display": display, "workspace": workspace, "timestamp": 1}).to_string()
    }

    #[test]
    fn a_short_history_is_recalled_whole() {
        let root = tempfile::tempdir().unwrap();
        let text = [prompt("first", "/p"), prompt("日本語", "/p")].join("\n");
        std::fs::write(root.path().join("history.jsonl"), text).unwrap();
        assert_eq!(read(root.path(), Path::new("/p")), ["first", "日本語"]);
    }

    #[test]
    fn a_long_history_recalls_its_newest_prompts_whatever_character_the_cut_falls_in() {
        let root = tempfile::tempdir().unwrap();
        let filler = prompt(&"日本語の履歴".repeat(40), "/q");
        let count = crate::recent::WINDOW as usize / filler.len() + 2;
        let mut lines = vec![prompt("oldest", "/p")];
        lines.extend(std::iter::repeat_n(filler, count));
        lines.push(prompt("newest 最新", "/p"));
        std::fs::write(root.path().join("history.jsonl"), lines.join("\n")).unwrap();
        assert_eq!(read(root.path(), Path::new("/p")), ["newest 最新"]);
    }

    #[test]
    fn an_empty_or_missing_history_recalls_nothing() {
        let root = tempfile::tempdir().unwrap();
        assert!(read(root.path(), Path::new("/p")).is_empty());
        std::fs::write(root.path().join("history.jsonl"), "").unwrap();
        assert!(read(root.path(), Path::new("/p")).is_empty());
    }
}
