//! Naming what is attached in the words it is attached to.

use std::path::PathBuf;

/// `text` with each of `references` named on a line of its own below it,
/// for whoever reads it to open itself.
pub fn with_references(text: &str, references: &[PathBuf]) -> String {
    if references.is_empty() {
        return text.to_string();
    }
    let named: Vec<String> = references
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    let text = text.trim_end();
    match text.is_empty() {
        true => named.join("\n"),
        false => format!("{text}\n\n{}", named.join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_named_each_on_a_line_below_the_text() {
        let refs = [
            PathBuf::from("/docs/plan.md"),
            PathBuf::from("https://example.com/issue/1"),
        ];
        assert_eq!(
            with_references("fix it\n\n", &refs),
            "fix it\n\n/docs/plan.md\nhttps://example.com/issue/1"
        );
        assert_eq!(with_references("", &refs[..1]), "/docs/plan.md");
        assert_eq!(with_references("as it is\n", &[]), "as it is\n");
    }
}
