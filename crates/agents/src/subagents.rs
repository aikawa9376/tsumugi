#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recent_activity_counts_and_steps_keep_their_latest_text() {
        assert!(!recent(None));
        assert!(!recent(Some(0)));
        let mut steps: Vec<_> = (0..25).map(|i| Step::Said(i.to_string())).collect();
        trim(&mut steps);
        assert_eq!(steps.len(), 20);
        assert_eq!(steps[0], Step::Said("5".into()));
        assert_eq!(clip(&"字".repeat(2000)), format!("{}…", "字".repeat(1365)));
    }
}
