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
    std::fs::read_to_string(root.join("history.jsonl"))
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
}
