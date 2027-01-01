//! How soon the times the panel tells are told again.

use std::time::Duration;

use tsumugi_model::subagents::Standing;
use tsumugi_model::timeline::Status;

use super::{Below, Component, Entry, TaskDetail};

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

impl TaskDetail {
    pub fn counts_from(&self) -> Option<u64> {
        if self.status != Status::InProgress {
            return None;
        }
        self.history
            .iter()
            .find(|r| r.to == Status::InProgress && r.from != Some(Status::InProgress))
            .map(|r| r.at_ms)
    }
}

impl Component {
    /// Whether the component can show relative times beyond running rows.
    pub fn needs_clock(self) -> bool {
        matches!(
            self,
            Self::Session
                | Self::Timeline
                | Self::Subagents
                | Self::Messages
                | Self::Prompts
                | Self::TurnSnapshots
                | Self::History
                | Self::ProjectReports
                | Self::BotSchedules
                | Self::Schedules
                | Self::SessionLimit
                | Self::WeekLimit
                | Self::ModelLimits
                | Self::Github
                | Self::GithubConversation
                | Self::Environment
                | Self::Profiles
        )
    }
}

/// Running times need seconds for their first minute. Other relative times
/// need only minutes, and a panel with neither can sleep indefinitely.
pub fn told_again_after(
    since: impl IntoIterator<Item = u64>,
    now_ms: u64,
    needs_clock: bool,
) -> Option<Duration> {
    let mut timed = needs_clock;
    for at in since {
        if now_ms.saturating_sub(at) < 60_000 {
            return Some(SECONDS);
        }
        timed = true;
    }
    timed.then_some(MINUTES)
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
            assert_eq!(
                told_again_after(since.clone(), 100_001, true),
                Some(want),
                "{since:?}"
            );
        }
    }

    #[test]
    fn only_visible_times_need_a_clock() {
        assert_eq!(told_again_after([], 100_000, false), None);
        assert_eq!(told_again_after([1], 100_000, false), Some(MINUTES));
        assert_eq!(told_again_after([99_000], 100_000, false), Some(SECONDS));
        for component in [
            Component::Changes,
            Component::Log,
            Component::Processes,
            Component::Ports,
        ] {
            assert!(!component.needs_clock());
        }
        for component in [
            Component::Session,
            Component::Timeline,
            Component::Prompts,
            Component::Messages,
            Component::Subagents,
            Component::TurnSnapshots,
            Component::SessionLimit,
            Component::History,
        ] {
            assert!(component.needs_clock());
        }
    }

    #[test]
    fn an_open_task_counts_from_when_it_started_running() {
        use tsumugi_model::timeline::{Entry as Call, Op, Timeline};
        let timeline = Timeline::replay(&[Call {
            order: None,
            at_ms: 42,
            ops: vec![Op::Add {
                id: "a".into(),
                parent: None,
                title: "Work".into(),
                weight: None,
                status: Some(Status::InProgress),
                progress: None,
                description: None,
                note: None,
            }],
        }]);
        let mut detail = crate::details::task_detail(&timeline, "a").unwrap();
        assert_eq!(detail.counts_from(), Some(42));
        detail.status = Status::Completed;
        assert_eq!(detail.counts_from(), None);
    }
}
