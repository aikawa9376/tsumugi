//! Selection and display limits shared by the transcript readers.

use std::time::{SystemTime, UNIX_EPOCH};
pub(crate) use tsumugi_model::subagents::*;

/// The most subagents that ended kept: the latest to end.
pub const KEPT_ENDED: usize = 5;

/// The most steps of a subagent kept: the latest.
pub const STEPS: usize = 20;

/// The most of a step's text kept.
pub(crate) const STEP_TEXT: usize = 4096;

#[derive(Debug, Clone)]
pub(crate) struct Held {
    pub agent: Agent,
    /// The order it last ended in, among the others.
    pub ended: u64,
}

pub(crate) fn latest(held: &[Held]) -> Vec<Agent> {
    let running = held
        .iter()
        .rev()
        .filter(|h| h.agent.standing == Standing::Running);
    let mut ended: Vec<&Held> = held
        .iter()
        .filter(|h| h.agent.standing != Standing::Running)
        .collect();
    ended.sort_by_key(|h| std::cmp::Reverse(h.ended));
    running
        .chain(ended.into_iter().take(KEPT_ENDED))
        .map(|h| h.agent.clone())
        .collect()
}

pub(crate) fn trim(steps: &mut Vec<Step>) {
    steps.drain(..steps.len().saturating_sub(STEPS));
}

pub(crate) fn written(path: &std::path::Path) -> Option<u64> {
    let time = path.metadata().ok()?.modified().ok()?;
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

pub(crate) fn recent(at: Option<u64>) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    at.is_some_and(|at| now.abs_diff(at) < 30 * 60 * 1000)
}

/// The first [`STEP_TEXT`] bytes of `text`, cut at a character.
pub(crate) fn clip(text: &str) -> String {
    if text.len() <= STEP_TEXT {
        return text.to_string();
    }
    let mut end = STEP_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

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
