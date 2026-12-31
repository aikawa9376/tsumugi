//! Cards shared by the window and the phone, before local fold choices.

use super::{
    Row, Status, Timeline, Tree,
    rollup::{Node, Rollup},
};

pub const RECENT: usize = 8;

impl Status {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Pending => "○",
            Self::InProgress => "◐",
            Self::Completed => "●",
            Self::Blocked => "✕",
        }
    }
}

pub struct Cards {
    pub active: Vec<Card>,
    pub completed: Vec<Card>,
}

pub struct Card {
    pub tree: Tree,
    pub steps: Vec<Row>,
    pub progress: Progress,
}

impl Card {
    pub fn open(&self) -> bool {
        self.tree.status != Status::Completed
    }
}

pub struct CurrentStep {
    pub status: Status,
    pub title: String,
    pub percent: u8,
}

pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub percent: u8,
    pub current: Option<CurrentStep>,
}

impl Progress {
    pub fn label(&self) -> String {
        if self.total == 0 {
            return format!("{}%", self.percent);
        }
        format!("{}/{} · {}%", self.done, self.total, self.percent)
    }
}

fn current(steps: &[Row]) -> Option<CurrentStep> {
    steps
        .iter()
        .enumerate()
        .filter(|(i, row)| {
            matches!(row.status, Status::Blocked | Status::InProgress)
                && steps.get(i + 1).is_none_or(|next| next.depth <= row.depth)
        })
        .max_by_key(|(_, row)| (row.status == Status::Blocked, row.depth))
        .map(|(_, row)| CurrentStep {
            status: row.status,
            title: row.task.title.clone(),
            percent: (row.shares.completed * 100.).round() as u8,
        })
}

impl Timeline {
    pub fn cards(&self) -> Cards {
        let (active, mut completed): (Vec<_>, Vec<_>) = self
            .trees()
            .into_iter()
            .rev()
            .map(|tree| {
                let steps = self.rows(&tree.id);
                let progress = Progress {
                    done: tree.leaves_done,
                    total: tree.leaves,
                    percent: (tree.shares.completed * 100.).round() as u8,
                    current: if tree.status == Status::Completed {
                        None
                    } else {
                        current(&steps)
                    },
                };
                Card {
                    tree,
                    steps,
                    progress,
                }
            })
            .partition(Card::open);
        completed.sort_by_key(|c| std::cmp::Reverse(c.tree.ended_ms));
        Cards { active, completed }
    }
}

pub struct NodeDisplay {
    pub timeline: Timeline,
    pub steps: Vec<Row>,
    pub progress: Progress,
    pub expandable: bool,
    pub open: bool,
}

impl Node {
    pub fn display(&self) -> NodeDisplay {
        let timeline = Timeline::replay(&self.entries);
        let cards = timeline.cards();
        // The host's percentage includes finished trees too.
        let mut progress = Progress {
            done: 0,
            total: 0,
            percent: self.progress.unwrap_or_default().min(100),
            current: None,
        };
        for card in cards.active.iter().chain(&cards.completed) {
            progress.done += card.progress.done;
            progress.total += card.progress.total;
        }
        let steps: Vec<_> = cards.active.into_iter().flat_map(|c| c.steps).collect();
        progress.current = current(&steps);
        NodeDisplay {
            timeline,
            expandable: !self.children.is_empty() || self.cut > 0 || !steps.is_empty(),
            steps,
            progress,
            open: self.standing.is_active(),
        }
    }
}

impl Rollup {
    pub fn show_summary(&self) -> bool {
        self.summary.total() > 1
    }
}
