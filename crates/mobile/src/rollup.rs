//! The work below a session, as the phone's timeline page draws it: a summary
//! and a card for each session and task, in the order they read down the page.

use tsumugi_model::timeline::rollup::{Kind, Node, Rollup, Standing, Summary};

use tsumugi_core::tone;

use crate::sessions::{CurrentStep, TimelineTask, steps};
use crate::tone::{MobileStatusTone, capitalized, rollup_word};

/// How a card stands. Its words are in [`RollupCard::word`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RollupStanding {
    Running,
    AwaitingUser,
    Blocked,
    Waiting,
    Done,
    Failed,
}

impl From<Standing> for RollupStanding {
    fn from(standing: Standing) -> Self {
        match standing {
            Standing::Running => Self::Running,
            Standing::AwaitingUser => Self::AwaitingUser,
            Standing::Blocked => Self::Blocked,
            Standing::Waiting => Self::Waiting,
            Standing::Done => Self::Done,
            Standing::Failed => Self::Failed,
        }
    }
}

/// How many nodes stand each way, over everything below the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct RollupSummary {
    pub running: u32,
    pub awaiting_user: u32,
    pub blocked: u32,
    pub waiting: u32,
    pub done: u32,
    pub failed: u32,
}

impl From<Summary> for RollupSummary {
    fn from(summary: Summary) -> Self {
        Self {
            running: summary.running,
            awaiting_user: summary.awaiting_user,
            blocked: summary.blocked,
            waiting: summary.waiting,
            done: summary.done,
            failed: summary.failed,
        }
    }
}

/// One session or task below the session shown. The cards come in the order
/// they read, each before the ones below it, and `depth` tells how far below.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RollupCard {
    /// Names it among all the cards: its parents' ids and its own.
    pub key: String,
    pub depth: u32,
    /// Whether it stands for a task queued rather than a session opened.
    pub task: bool,
    pub title: String,
    pub standing: RollupStanding,
    /// The standing in words, capitalized: `Not started`, `Awaiting you`.
    pub word: String,
    /// The tone of the standing, which colours its badge.
    pub tone: MobileStatusTone,
    /// How much is completed, from 0 to 100; none when it recorded nothing.
    pub percent: Option<f64>,
    pub code: Option<String>,
    /// The session as the host lists it, which a tap opens; none for a task
    /// not led yet and for a session that is no longer listed.
    pub session: Option<String>,
    pub started_ms: Option<u64>,
    /// When it ended; none while it goes on.
    pub ended_ms: Option<u64>,
    /// How many cards are below it, those left out as finished included.
    pub below: u32,
    /// How many finished ones were left out of those directly below it.
    pub cut: u32,
    /// What its agent recorded of its work, as the session's own timeline.
    pub steps: Vec<TimelineTask>,
    /// Whether it starts unfolded: it runs, is blocked or awaits the user.
    pub open: bool,
    pub expandable: bool,
    pub progress_label: Option<String>,
    pub current: Option<CurrentStep>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TimelineRollup {
    pub summary: RollupSummary,
    pub cards: Vec<RollupCard>,
    /// The share of the work completed, from 0 to 100; none while nothing is
    /// listed below the session.
    pub overall: Option<u32>,
    /// How many finished ones were left out of the cards of the top level.
    pub cut: u32,
    pub show_summary: bool,
}

/// The cards of `rollup`, with `behind` the listed sessions whose turn ended
/// and whose work goes on behind it: the host's rollup says only that they run.
pub(crate) fn rollup(rollup: &Rollup, behind: impl Fn(&str) -> bool) -> TimelineRollup {
    let mut cards = Vec::new();
    for node in &rollup.nodes {
        push(node, "", 0, &mut cards);
    }
    for card in &mut cards {
        if card.standing == RollupStanding::Running && card.session.as_deref().is_some_and(&behind)
        {
            card.word = capitalized(tone::IN_BACKGROUND);
        }
    }
    TimelineRollup {
        summary: rollup.summary.into(),
        show_summary: rollup.show_summary(),
        cards,
        overall: rollup.overall().map(u32::from),
        cut: rollup.cut,
    }
}

/// Adds the card of `node`, then those below it; returns how many it added.
fn push(node: &Node, parent: &str, depth: u32, cards: &mut Vec<RollupCard>) -> u32 {
    let kind = match node.kind {
        Kind::Task => "task",
        Kind::Session => "session",
    };
    let key = format!("{parent}/{kind}:{}", node.id);
    let at = cards.len();
    let display = node.display();
    cards.push(RollupCard {
        key: key.clone(),
        depth,
        task: node.kind == Kind::Task,
        title: node.title.clone(),
        standing: node.standing.into(),
        word: rollup_word(node.standing),
        tone: tone::rollup(node.standing).into(),
        percent: node.progress.map(|share| f64::from(share.min(100))),
        code: node.code.as_ref().map(|code| code.as_str().to_owned()),
        session: node.session.clone(),
        started_ms: node.started_ms,
        ended_ms: node.ended_ms,
        below: 0,
        cut: node.cut,
        steps: steps(&display.timeline, &display.steps),
        open: display.open,
        expandable: display.expandable,
        progress_label: node.progress.map(|_| display.progress.label()),
        current: display.progress.current.map(Into::into),
    });
    let mut below = node.cut;
    for child in &node.children {
        below += 1 + push(child, &key, depth + 1, cards);
    }
    cards[at].below = below;
    below
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::SessionCode;
    use tsumugi_model::timeline::{Entry, Op};

    fn node(id: &str, standing: Standing) -> Node {
        Node {
            kind: Kind::Session,
            id: id.into(),
            title: format!("title {id}"),
            standing,
            progress: None,
            session: None,
            record: None,
            code: None,
            started_ms: None,
            ended_ms: None,
            entries: Vec::new(),
            children: Vec::new(),
            cut: 0,
        }
    }

    fn rolled(nodes: Vec<Node>) -> Rollup {
        let mut summary = Summary::default();
        for node in &nodes {
            let mut all = Vec::new();
            node.flatten(&mut all);
            for node in all {
                summary.count(node.standing);
            }
        }
        Rollup {
            summary,
            nodes,
            cut: 0,
        }
    }

    #[test]
    fn a_card_is_made_for_each_node_each_before_the_ones_below_it() {
        let mut leader = node("leader", Standing::Running);
        let mut worker = node("worker", Standing::Done);
        worker.children.push(node("grand", Standing::Failed));
        leader.children.push(worker);
        leader.children.push(node("other", Standing::Waiting));
        let read = rollup(&rolled(vec![leader, node("last", Standing::Done)]), |_| {
            false
        });
        let order: Vec<_> = read
            .cards
            .iter()
            .map(|c| (c.title.as_str(), c.depth))
            .collect();
        assert_eq!(
            order,
            [
                ("title leader", 0),
                ("title worker", 1),
                ("title grand", 2),
                ("title other", 1),
                ("title last", 0),
            ]
        );
        let below: Vec<_> = read.cards.iter().map(|c| c.below).collect();
        assert_eq!(below, [3, 1, 0, 0, 0]);
        assert_eq!(read.summary.done, 2);
        assert_eq!(read.summary.failed, 1);
    }

    #[test]
    fn the_overall_share_is_the_hosts_and_none_without_a_node() {
        let mut half = node("half", Standing::Running);
        half.progress = Some(50);
        let read = rollup(&rolled(vec![half, node("done", Standing::Done)]), |_| false);
        assert_eq!(read.overall, Some(75));
        let mut left_out = rolled(vec![node("w", Standing::Waiting)]);
        left_out.cut = 1;
        assert_eq!(rollup(&left_out, |_| false).overall, Some(50));
        assert_eq!(rollup(&rolled(Vec::new()), |_| false).overall, None);
    }

    #[test]
    fn a_card_counts_the_finished_nodes_left_out_below_it() {
        let mut leader = node("leader", Standing::Running);
        leader.children.push(node("kept", Standing::Done));
        leader.cut = 5;
        let mut rollup_ = rolled(vec![leader]);
        rollup_.cut = 2;
        let read = rollup(&rollup_, |_| false);
        assert_eq!((read.cards[0].below, read.cards[0].cut), (6, 5));
        assert_eq!(read.cut, 2);
    }

    #[test]
    fn a_running_blocked_or_awaiting_card_starts_unfolded_and_the_rest_folded() {
        let read = rollup(
            &rolled(Standing::ALL.iter().map(|s| node(s.word(), *s)).collect()),
            |_| false,
        );
        let open: Vec<_> = read
            .cards
            .iter()
            .map(|c| (c.word.as_str(), c.open))
            .collect();
        assert_eq!(
            open,
            [
                ("Running", true),
                ("Awaiting you", true),
                ("Blocked", true),
                ("Not started", false),
                ("Done", false),
                ("Failed", false),
            ]
        );
    }

    #[test]
    fn a_standing_is_told_in_words_and_by_its_kind() {
        let read = rollup(
            &rolled(Standing::ALL.iter().map(|s| node(s.word(), *s)).collect()),
            |_| false,
        );
        assert_eq!(read.cards[1].standing, RollupStanding::AwaitingUser);
        assert_eq!(read.cards[1].word, "Awaiting you");
        assert_eq!(read.cards[5].standing, RollupStanding::Failed);
    }

    #[test]
    fn a_card_is_toned_as_the_desktop_tones_its_node_and_not_started_rests() {
        let read = rollup(
            &rolled(Standing::ALL.iter().map(|s| node(s.word(), *s)).collect()),
            |_| false,
        );
        let tones: Vec<_> = read.cards.iter().map(|c| c.tone).collect();
        assert_eq!(
            tones,
            [
                MobileStatusTone::Working,
                MobileStatusTone::Attention,
                MobileStatusTone::Error,
                MobileStatusTone::Idle,
                MobileStatusTone::Done,
                MobileStatusTone::Error,
            ]
        );
    }

    #[test]
    fn a_card_opens_the_session_it_stands_for_and_a_waiting_task_opens_nothing() {
        let mut running = node("a", Standing::Running);
        running.session = Some("listed".into());
        running.code = Some(SessionCode::random());
        let mut task = node("issue", Standing::Waiting);
        task.kind = Kind::Task;
        let read = rollup(&rolled(vec![running, task]), |_| false);
        assert_eq!(read.cards[0].session.as_deref(), Some("listed"));
        assert!(read.cards[0].code.is_some() && !read.cards[0].task);
        assert_eq!(read.cards[1].session, None);
        assert!(read.cards[1].task);
    }

    #[test]
    fn a_single_worker_lists_only_steps_from_active_trees() {
        let mut worker = node("worker", Standing::Blocked);
        worker.progress = Some(50);
        worker.entries = serde_json::from_value(serde_json::json!([{"at_ms":1,"ops":[
          {"op":"add","id":"past","title":"Past"},
          {"op":"add","id":"old","title":"Old","parent":"past","status":"completed"},
          {"op":"add","id":"now","title":"Now"},
          {"op":"add","id":"check","title":"Check","parent":"now","status":"blocked"}
        ]}]))
        .unwrap();
        let read = rollup(&rolled(vec![worker]), |_| false);
        assert!(!read.show_summary);
        let card = &read.cards[0];
        assert!(card.expandable);
        assert_eq!(card.steps.len(), 1);
        assert_eq!(card.steps[0].id, "check");
        let step = card.current.as_ref().unwrap();
        assert_eq!(
            (step.status.as_str(), step.title.as_str()),
            ("blocked", "Check")
        );
        assert_eq!(card.progress_label.as_deref(), Some("1/2 · 50%"));
    }

    #[test]
    fn a_card_keeps_its_share_and_time_without_repeating_a_lone_top_task() {
        let mut worker = node("w", Standing::Running);
        worker.progress = Some(130);
        worker.started_ms = Some(1_000);
        worker.entries = vec![Entry {
            order: None,
            at_ms: 5,
            ops: vec![Op::Add {
                id: "plan".into(),
                parent: None,
                title: "plan".into(),
                weight: None,
                status: None,
                progress: Some(40.0),
                description: None,
                note: None,
            }],
        }];
        let read = rollup(
            &rolled(vec![worker, node("none", Standing::Waiting)]),
            |_| false,
        );
        let card = &read.cards[0];
        assert_eq!(card.percent, Some(100.0));
        assert_eq!((card.started_ms, card.ended_ms), (Some(1_000), None));
        assert!(card.steps.is_empty());
        assert!(!card.expandable);
        assert!(read.show_summary);
        assert_eq!(read.cards[1].percent, None);
        assert!(read.cards[1].steps.is_empty());
    }

    #[test]
    fn the_same_id_below_different_parents_makes_different_keys() {
        let mut one = node("one", Standing::Running);
        one.children.push(node("same", Standing::Done));
        let mut two = node("two", Standing::Running);
        two.children.push(node("same", Standing::Done));
        let read = rollup(&rolled(vec![one, two]), |_| false);
        let mut keys: Vec<_> = read.cards.iter().map(|c| c.key.clone()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 4);
    }
}
