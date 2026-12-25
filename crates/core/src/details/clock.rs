//! How soon the times the panel tells are told again.

use std::time::Duration;

use tsumugi_model::subagents::Standing;

use super::{Below, Entry};

/// While a time is told in seconds.
const SECONDS: Duration = Duration::from_secs(2);
/// While every time is told in minutes or longer.
const MINUTES: Duration = Duration::from_secs(30);

impl Entry {
    /// When the time it counts up began; none for a row that tells no
    /// running time, or one that has ended.
    pub fn counts_from(&self) -> Option<u64> {
        let (started, ended) = match self {
            Entry::Agent(a) if a.standing == Standing::Running => (a.started_ms, a.ended_ms),
            Entry::Tree(tree) => (Some(tree.started_ms), tree.ended_ms),
            Entry::Below(Below::Node(node)) => (node.started_ms, node.ended_ms),
            _ => return None,
        };
        started.filter(|_| ended.is_none())
    }
}

/// How long the times counted from `since` may stand before they are told
/// again, at `now_ms`: a time is told in seconds for its first minute.
pub fn told_again_after(since: impl IntoIterator<Item = u64>, now_ms: u64) -> Duration {
    if since
        .into_iter()
        .any(|at| now_ms.saturating_sub(at) < 60_000)
    {
        SECONDS
    } else {
        MINUTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_told_again_soon_only_while_one_is_told_in_seconds() {
        for (since, want) in [
            (vec![], MINUTES),
            (vec![1_000], MINUTES),
            (vec![40_001], MINUTES),
            (vec![40_002], SECONDS),
            (vec![1_000, 99_000], SECONDS),
            // Another machine's clock may run ahead.
            (vec![200_000], SECONDS),
        ] {
            assert_eq!(told_again_after(since.clone(), 100_001), want, "{since:?}");
        }
    }
}
