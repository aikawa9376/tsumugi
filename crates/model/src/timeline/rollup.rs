//! What the work below a session comes to, as its timeline shows it: the
//! sessions it opened and the tasks it queued, each with what is below it in
//! turn. The work host builds it; the window and the phone only draw it.

use serde::{Deserialize, Serialize};

use super::Entry;
use crate::{SessionCode, SessionId};

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A task queued from a session: its issue, and its leader's session once
    /// it has one.
    Task,
    /// A session opened by the one above it.
    Session,
}

/// How a node stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Its session works, or waits for a message.
    Running,
    /// Its session waits for an answer, or ended its turn waiting for the
    /// user's reply.
    AwaitingUser,
    /// Its agent marked a task of its own blocked.
    Blocked,
    /// A task not started yet, or one its session has not worked on.
    Waiting,
    Done,
    Failed,
}

impl Standing {
    pub const ALL: [Standing; 6] = [
        Standing::Running,
        Standing::AwaitingUser,
        Standing::Blocked,
        Standing::Waiting,
        Standing::Done,
        Standing::Failed,
    ];

    /// Whether it has ended, one way or the other.
    pub fn is_finished(self) -> bool {
        matches!(self, Standing::Done | Standing::Failed)
    }

    /// Whether it calls for a look: it runs, is blocked or awaits the user.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Standing::Running | Standing::AwaitingUser | Standing::Blocked
        )
    }

    /// How it is read out.
    pub fn word(self) -> &'static str {
        match self {
            Standing::Running => "running",
            Standing::AwaitingUser => "awaiting you",
            Standing::Blocked => "blocked",
            Standing::Waiting => "not started",
            Standing::Done => "done",
            Standing::Failed => "failed",
        }
    }
}

/// One session or task below the session shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub kind: Kind,
    /// What names it among its siblings: the task's issue, the session's
    /// record.
    pub id: String,
    /// The issue's title for a task, the session's name for a session.
    pub title: String,
    pub standing: Standing,
    /// How much of what its agent recorded is completed, from 0 to 100; none
    /// when it recorded nothing and has not ended, so that a client draws no
    /// bar for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    /// The session as the host lists it, while one runs, which a client opens
    /// as it opens any session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The session's record, whether it lives or has ended; none for a task
    /// not led yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<SessionId>,
    /// The code its record keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<SessionCode>,
    /// When it began, in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    /// When it ended; none while it goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// What its session's agent recorded of its work.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<Entry>,
    /// What is below it: the unfinished ones first, then the finished ones
    /// that were kept, the newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    /// How many finished children were left out of `children`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cut: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// How many nodes stand each way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    #[serde(default)]
    pub running: u32,
    #[serde(default)]
    pub awaiting_user: u32,
    #[serde(default)]
    pub blocked: u32,
    #[serde(default)]
    pub waiting: u32,
    #[serde(default)]
    pub done: u32,
    #[serde(default)]
    pub failed: u32,
}

impl Summary {
    pub fn of(&self, standing: Standing) -> u32 {
        match standing {
            Standing::Running => self.running,
            Standing::AwaitingUser => self.awaiting_user,
            Standing::Blocked => self.blocked,
            Standing::Waiting => self.waiting,
            Standing::Done => self.done,
            Standing::Failed => self.failed,
        }
    }

    pub fn count(&mut self, standing: Standing) {
        match standing {
            Standing::Running => self.running += 1,
            Standing::AwaitingUser => self.awaiting_user += 1,
            Standing::Blocked => self.blocked += 1,
            Standing::Waiting => self.waiting += 1,
            Standing::Done => self.done += 1,
            Standing::Failed => self.failed += 1,
        }
    }

    pub fn total(&self) -> u32 {
        Standing::ALL.iter().map(|s| self.of(*s)).sum()
    }
}

/// Everything below the session shown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rollup {
    /// Over every node within the depth the host builds to, the ones left out
    /// of `nodes` included.
    pub summary: Summary,
    /// The sessions it opened and the tasks it queued, as `Node::children`
    /// lists them.
    pub nodes: Vec<Node>,
    /// How many finished ones were left out of `nodes`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cut: u32,
}

impl Node {
    /// This node and every one below it, each before its children.
    pub fn flatten<'a>(&'a self, into: &mut Vec<&'a Node>) {
        into.push(self);
        for child in &self.children {
            child.flatten(into);
        }
    }
}

impl Rollup {
    /// The share of the work completed, from 0 to 100: the average over the
    /// nodes of the session shown and the finished ones left out of them. A
    /// done node counts whole, any other its own share, or nothing when it
    /// has none; a node left out counts whole. None while there is no node.
    pub fn overall(&self) -> Option<u8> {
        let count = self.nodes.len() as u64 + u64::from(self.cut);
        if count == 0 {
            return None;
        }
        let share = |node: &Node| match node.standing {
            Standing::Done => 100,
            _ => u64::from(node.progress.unwrap_or(0).min(100)),
        };
        let sum: u64 = self.nodes.iter().map(share).sum::<u64>() + u64::from(self.cut) * 100;
        Some(((sum + count / 2) / count) as u8)
    }

    /// Every node it lists, each before its children.
    pub fn flatten(&self) -> Vec<&Node> {
        let mut all = Vec::new();
        for node in &self.nodes {
            node.flatten(&mut all);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rollup_written_without_its_optional_parts_reads() {
        let text =
            r#"{"summary":{},"nodes":[{"kind":"task","id":"i","title":"t","standing":"waiting"}]}"#;
        let rollup: Rollup = serde_json::from_str(text).unwrap();
        assert_eq!(rollup.nodes[0].standing, Standing::Waiting);
        assert!(rollup.nodes[0].children.is_empty());
        assert_eq!(rollup.cut, 0);
        assert_eq!(rollup.summary.total(), 0);
    }

    #[test]
    fn what_is_left_empty_is_not_written() {
        let node = Node {
            kind: Kind::Session,
            id: "s".into(),
            title: "t".into(),
            standing: Standing::Running,
            progress: None,
            session: None,
            record: None,
            code: None,
            started_ms: None,
            ended_ms: None,
            entries: Vec::new(),
            children: Vec::new(),
            cut: 0,
        };
        assert_eq!(
            serde_json::to_string(&node).unwrap(),
            r#"{"kind":"session","id":"s","title":"t","standing":"running"}"#
        );
    }

    #[test]
    fn the_summary_counts_each_standing_apart() {
        let mut summary = Summary::default();
        for standing in [Standing::Done, Standing::Done, Standing::AwaitingUser] {
            summary.count(standing);
        }
        assert_eq!(
            (summary.done, summary.awaiting_user, summary.total()),
            (2, 1, 3)
        );
    }

    #[test]
    fn the_overall_share_averages_the_top_nodes_and_the_finished_ones_left_out() {
        let node = |standing, progress| Node {
            kind: Kind::Session,
            id: "n".into(),
            title: "n".into(),
            standing,
            progress,
            session: None,
            record: None,
            code: None,
            started_ms: None,
            ended_ms: None,
            entries: Vec::new(),
            children: Vec::new(),
            cut: 0,
        };
        let rollup = |nodes, cut| Rollup {
            nodes,
            cut,
            ..Rollup::default()
        };
        assert_eq!(rollup(Vec::new(), 0).overall(), None);
        // A done node is whole whatever it recorded, a failed or unfinished
        // one has its own share, or none.
        assert_eq!(
            rollup(
                vec![
                    node(Standing::Done, Some(10)),
                    node(Standing::Running, Some(50)),
                    node(Standing::Failed, Some(30)),
                    node(Standing::Waiting, None),
                ],
                0
            )
            .overall(),
            Some(45)
        );
        // The finished ones left out count whole, and alone make a share.
        assert_eq!(
            rollup(vec![node(Standing::Running, Some(50))], 3).overall(),
            Some(88)
        );
        assert_eq!(rollup(Vec::new(), 2).overall(), Some(100));
        assert_eq!(
            rollup(vec![node(Standing::Waiting, None)], 0).overall(),
            Some(0)
        );
    }
}
