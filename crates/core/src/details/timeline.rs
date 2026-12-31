//! The timeline sheet's rows and the task opened from them.

use std::collections::HashSet;

use tsumugi_model::SessionCode;
use tsumugi_model::timeline::rollup::{Kind, Node, Rollup, Standing, Summary};
use tsumugi_model::timeline::{
    Revision, Shares, Status, Task, Timeline,
    display::{Card, RECENT},
};

use super::{Entry, Group, lasted};

/// How a piece of work splits by status, in hundredths of a percent, so
/// that rows compare exactly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bar {
    pub completed: u16,
    pub in_progress: u16,
    pub blocked: u16,
    pub pending: u16,
}

impl Bar {
    pub fn of(shares: &Shares) -> Bar {
        let part = |share: f64| (share.clamp(0.0, 1.0) * 10_000.0).round() as u16;
        Bar {
            completed: part(shares.completed),
            in_progress: part(shares.in_progress),
            blocked: part(shares.blocked),
            pending: part(shares.pending),
        }
    }

    /// The completed share, as a percentage with two decimals.
    pub fn percent(&self) -> String {
        format!("{}.{:02}%", self.completed / 100, self.completed % 100)
    }

    /// Each status's part, in the order the bar draws them, as a percentage.
    pub fn parts(&self) -> [(Status, f64); 4] {
        let pc = |n: u16| f64::from(n) / 100.0;
        [
            (Status::Completed, pc(self.completed)),
            (Status::InProgress, pc(self.in_progress)),
            (Status::Blocked, pc(self.blocked)),
            (Status::Pending, pc(self.pending)),
        ]
    }
}

/// What a status is called beside a tree or a task.
pub fn status_label(status: Status) -> &'static str {
    status.word()
}

/// The tone a status is drawn in, as a session's state is.
pub fn status_tone(status: Status) -> &'static str {
    crate::tone::task_status(status).class()
}

/// The tone a node's standing is drawn in, as a session's state is.
pub fn standing_tone(standing: Standing) -> &'static str {
    crate::tone::rollup(standing).class()
}

/// A tree's card, heading its tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeCard {
    /// What tells its row apart from the tasks'.
    pub key: String,
    pub id: String,
    pub title: String,
    pub status: Status,
    pub bar: Bar,
    pub label: String,
    pub current: Option<String>,
    pub expandable: bool,
    pub open: bool,
    pub leaves_done: usize,
    pub leaves: usize,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    /// Whether its tasks are left out.
    pub folded: bool,
}

impl TreeCard {
    fn of(card: &Card, toggled: &HashSet<String>) -> TreeCard {
        let tree = &card.tree;
        let folded = card.open() == toggled.contains(&tree.id);
        TreeCard {
            label: card.progress.label(),
            current: card
                .progress
                .current
                .as_ref()
                .map(|step| step.title.clone()),
            expandable: !card.steps.is_empty(),
            open: card.open(),
            key: tree_key(&tree.id),
            id: tree.id.clone(),
            title: tree.title.clone(),
            status: tree.status,
            bar: Bar::of(&tree.shares),
            leaves_done: tree.leaves_done,
            leaves: tree.leaves,
            started_ms: tree.started_ms,
            ended_ms: tree.ended_ms,
            folded,
        }
    }

    /// Its leaf tasks completed and how long it has taken, at `now_ms`.
    pub fn tag(&self, now_ms: u64) -> String {
        let took = self
            .ended_ms
            .unwrap_or(now_ms)
            .saturating_sub(self.started_ms);
        lasted(took)
    }
}

/// A task as its tree lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskLine {
    pub id: String,
    pub title: String,
    pub status: Status,
    /// How deep it is below its tree's top: 0 for a step of the top.
    pub depth: usize,
    pub bar: Bar,
}

fn tree_key(id: &str) -> String {
    // No task id starts with a NUL, so no task takes a tree's place.
    format!("\0tree:{id}")
}

pub const COMPLETED: &str = "\0completed";

pub fn timeline_entries(
    timeline: &Timeline,
    toggled: &HashSet<String>,
    shown: usize,
    all: bool,
) -> Vec<Entry> {
    let cards = timeline.cards();
    let mut entries = Vec::new();
    let hidden = cards.active.len().saturating_sub(shown);
    for card in cards.active.into_iter().take(shown) {
        append_card(&mut entries, card, toggled);
    }
    if hidden > 0 {
        entries.push(Entry::More {
            group: Group::Timeline,
            hidden,
        });
    }
    let count = cards.completed.len();
    if count > 0 {
        let open = toggled.contains(COMPLETED);
        entries.push(Entry::Completed { count, open });
        if open {
            let limit = if all { count } else { RECENT };
            for card in cards.completed.into_iter().take(limit) {
                append_card(&mut entries, card, toggled);
            }
            if count > limit && hidden == 0 {
                entries.push(Entry::More {
                    group: Group::Timeline,
                    hidden: count - limit,
                });
            }
        }
    }
    entries
}

fn append_card(entries: &mut Vec<Entry>, card: Card, toggled: &HashSet<String>) {
    let head = TreeCard::of(&card, toggled);
    let folded = head.folded;
    entries.push(Entry::Tree(head));
    if !folded {
        entries.extend(
            card.steps
                .into_iter()
                .map(|row| Entry::Task(line(&row.task, row.status, row.depth, &row.shares))),
        );
    }
}

fn line(task: &Task, status: Status, depth: usize, shares: &Shares) -> TaskLine {
    TaskLine {
        id: task.id.clone(),
        title: task.title.clone(),
        status,
        depth,
        bar: Bar::of(shares),
    }
}

/// What the work below the session shown lists above its own trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Below {
    /// The counts of every node below, and how far the work has come.
    Summary(SummaryBar),
    /// A session or a task below, as a card.
    Node(NodeCard),
    /// A task a node's agent recorded, listed under the node.
    Step(StepLine),
    /// The finished nodes left out, said by a count.
    Cut(CutLine),
}

impl Below {
    /// What tells its row apart from the others.
    pub fn key(&self) -> &str {
        match self {
            Below::Summary(_) => SUMMARY_KEY,
            Below::Node(card) => &card.key,
            Below::Step(step) => &step.key,
            Below::Cut(cut) => &cut.key,
        }
    }
}

// No task id, address or session name starts with a NUL, so no row takes
// these rows' places.
const SUMMARY_KEY: &str = "\0rollup";

/// The summary bar of the rollup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryBar {
    /// The nodes standing each way, those that are none left out.
    pub counts: Vec<(Standing, u32)>,
    /// The share of the work completed, from 0 to 100.
    pub progress: Option<u8>,
}

impl SummaryBar {
    fn of(rollup: &Rollup) -> SummaryBar {
        SummaryBar {
            counts: counts(&rollup.summary),
            progress: rollup.overall(),
        }
    }

    /// The counts in a line, as the heading of the group tells them.
    pub fn line(&self) -> String {
        self.counts
            .iter()
            .map(|(standing, n)| format!("{n} {}", standing.word()))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

fn counts(summary: &Summary) -> Vec<(Standing, u32)> {
    Standing::ALL
        .into_iter()
        .map(|standing| (standing, summary.of(standing)))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// A session or a task below the session shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeCard {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub standing: Standing,
    /// Its standing as it is read out.
    pub word: &'static str,
    pub label: String,
    pub current: Option<String>,
    pub open: bool,
    /// The share completed, from 0 to 100, when it has one to show.
    pub progress: Option<u8>,
    /// The session it stands for, as the host lists it, which opens it.
    pub session: Option<String>,
    /// The code its session's record keeps.
    pub code: Option<String>,
    pub started_ms: Option<u64>,
    pub ended_ms: Option<u64>,
    /// How many nodes are below it, those left out of the list included.
    pub below: usize,
    /// How deep it is: 0 for a node of the session shown.
    pub depth: usize,
    /// Whether it has anything to unfold: nodes below, or tasks recorded.
    pub expandable: bool,
    /// Whether what it holds is left out.
    pub folded: bool,
}

impl NodeCard {
    /// Whether it stands out from the rest: it runs, is blocked or awaits the
    /// user.
    pub fn marked(&self) -> bool {
        self.standing.is_active()
    }

    /// The code of its session, once that is listed no more.
    pub fn ended(&self) -> Option<SessionCode> {
        match self.session {
            Some(_) => None,
            None => self.code.as_ref()?.parse().ok(),
        }
    }

    /// How long it has taken until it ended, or until `now_ms`.
    pub fn took(&self, now_ms: u64) -> Option<String> {
        let started = self.started_ms?;
        Some(lasted(
            self.ended_ms.unwrap_or(now_ms).saturating_sub(started),
        ))
    }
}

/// A task a node's agent recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepLine {
    pub key: String,
    /// The node it is listed under.
    pub owner: String,
    pub line: TaskLine,
}

/// The finished nodes left out of a list, said by a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutLine {
    pub key: String,
    /// The node whose children were cut; none for the session shown.
    pub owner: Option<String>,
    pub depth: usize,
    pub count: u32,
}

impl CutLine {
    pub fn text(&self) -> String {
        format!("{} more finished", self.count)
    }
}

/// The rollup as rows: its summary bar, then the nodes each followed by what
/// it holds unless it is folded; `toggled` holds the nodes, by key, that the
/// user folded or unfolded against how they start.
pub fn below_entries(rollup: &Rollup, toggled: &HashSet<String>) -> Vec<Entry> {
    let mut out = Vec::new();
    if rollup.show_summary() {
        out.push(Entry::Below(Below::Summary(SummaryBar::of(rollup))));
    }
    list(&rollup.nodes, rollup.cut, "", None, 0, toggled, &mut out);
    out
}

/// Says of each running node whose session `behind` names that its work goes
/// on in the background. The host's rollup knows only that it runs.
pub fn say_behind(entries: &mut [Entry], behind: impl Fn(&str) -> bool) {
    for entry in entries {
        if let Entry::Below(Below::Node(card)) = entry
            && card.standing == Standing::Running
            && card.session.as_deref().is_some_and(&behind)
        {
            card.word = crate::tone::IN_BACKGROUND;
        }
    }
}

fn list(
    nodes: &[Node],
    cut: u32,
    parent: &str,
    owner: Option<&str>,
    depth: usize,
    toggled: &HashSet<String>,
    out: &mut Vec<Entry>,
) {
    for node in nodes {
        let key = format!("\0node:{parent}/{:?}:{}", node.kind, node.id);
        let display = node.display();
        let expandable = display.expandable;
        let folded = expandable && display.open == toggled.contains(&key);
        out.push(Entry::Below(Below::Node(NodeCard {
            key: key.clone(),
            kind: node.kind,
            title: node.title.clone(),
            standing: node.standing,
            word: node.standing.word(),
            label: display.progress.label(),
            current: display.progress.current.map(|step| step.title),
            open: display.open,
            progress: node.progress,
            session: node.session.clone(),
            code: node.code.as_ref().map(ToString::to_string),
            started_ms: node.started_ms,
            ended_ms: node.ended_ms,
            below: below(node),
            depth,
            expandable,
            folded,
        })));
        if folded {
            continue;
        }
        for row in display.steps {
            let mut line = line(&row.task, row.status, row.depth, &row.shares);
            line.depth += depth + 1;
            out.push(Entry::Below(Below::Step(StepLine {
                key: format!("{key}\0step:{}", line.id),
                owner: key.clone(),
                line,
            })));
        }
        list(
            &node.children,
            node.cut,
            &key,
            Some(&key),
            depth + 1,
            toggled,
            out,
        );
    }
    if cut > 0 {
        out.push(Entry::Below(Below::Cut(CutLine {
            key: format!("\0cut:{parent}"),
            owner: owner.map(str::to_owned),
            depth,
            count: cut,
        })));
    }
}

/// How many nodes are below `node`, those left out of the list included.
fn below(node: &Node) -> usize {
    node.children.iter().map(|c| 1 + below(c)).sum::<usize>() + node.cut as usize
}

pub fn step_detail(nodes: &[Node], parent: &str, key: &str) -> Option<TaskDetail> {
    for node in nodes {
        let owner = format!("\0node:{parent}/{:?}:{}", node.kind, node.id);
        if let Some(id) = key.strip_prefix(&format!("{owner}\0step:")) {
            return task_detail(&Timeline::replay(&node.entries), id);
        }
        if let Some(detail) = step_detail(&node.children, &owner, key) {
            return Some(detail);
        }
    }
    None
}

/// The node of `entries` by `key`.
pub fn node_by_key<'a>(entries: &'a [Entry], key: &str) -> Option<&'a NodeCard> {
    entries.iter().find_map(|e| match e {
        Entry::Below(Below::Node(card)) if card.key == key => Some(card),
        _ => None,
    })
}

/// The tree `at` lists a task of, or is the card of.
pub fn tree_at(entries: &[Entry], at: usize) -> Option<&TreeCard> {
    entries.get(..=at)?.iter().rev().find_map(|e| match e {
        Entry::Tree(card) => Some(card),
        _ => None,
    })
}

/// The task opened, with what tells of it.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskDetail {
    pub task: Task,
    /// The title of the tree it is in.
    pub tree: String,
    pub status: Status,
    pub bar: Bar,
    pub leaves_done: usize,
    pub leaves: usize,
    /// The changes made to it, the newest first.
    pub history: Vec<Revision>,
}

/// The task `id` of `timeline`, while there is one.
pub fn task_detail(timeline: &Timeline, id: &str) -> Option<TaskDetail> {
    let task = timeline.task(id)?.clone();
    let mut top = &task;
    while let Some(parent) = top.parent.as_deref().and_then(|p| timeline.task(p)) {
        top = parent;
    }
    let leaves = leaves(timeline, id);
    Some(TaskDetail {
        tree: top.title.clone(),
        status: timeline.status_of(id)?,
        bar: Bar::of(&timeline.shares_of(id)),
        leaves_done: leaves
            .iter()
            .filter(|t| timeline.status_of(&t.id) == Some(Status::Completed))
            .count(),
        leaves: leaves.len(),
        history: timeline.history(id).cloned().collect(),
        task,
    })
}

fn leaves<'a>(timeline: &'a Timeline, id: &str) -> Vec<&'a Task> {
    let steps: Vec<&Task> = timeline.children(Some(id)).collect();
    if steps.is_empty() {
        return timeline.task(id).into_iter().collect();
    }
    steps
        .into_iter()
        .flat_map(|t| leaves(timeline, &t.id))
        .collect()
}

#[cfg(test)]
mod tests {
    use tsumugi_model::timeline::{Entry as Call, Op};

    use super::*;

    fn add(id: &str, parent: Option<&str>, status: Status) -> Op {
        Op::Add {
            id: id.into(),
            parent: parent.map(Into::into),
            title: id.to_uppercase(),
            weight: None,
            status: Some(status),
            progress: None,
            description: None,
            note: None,
        }
    }

    fn timeline(ops: Vec<Op>) -> Timeline {
        Timeline::replay(&[Call {
            order: None,
            at_ms: 1_000,
            ops,
        }])
    }

    fn keys(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Completed { count, .. } => format!("completed {count}"),
                Entry::Tree(card) => format!("tree {}", card.id),
                Entry::Task(line) => format!("{}{}", "  ".repeat(line.depth), line.id),
                Entry::More { hidden, .. } => format!("more {hidden}"),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn node(id: &str, standing: Standing, children: Vec<Node>) -> Node {
        Node {
            kind: Kind::Session,
            id: id.into(),
            title: id.to_uppercase(),
            standing,
            progress: None,
            session: Some(format!("listed-{id}")),
            record: None,
            code: None,
            started_ms: Some(1_000),
            ended_ms: None,
            entries: Vec::new(),
            children,
            cut: 0,
        }
    }

    fn rollup(nodes: Vec<Node>) -> Rollup {
        let mut summary = Summary::default();
        for node in nodes.iter().flat_map(|n| {
            let mut all = Vec::new();
            n.flatten(&mut all);
            all
        }) {
            summary.count(node.standing);
        }
        Rollup {
            summary,
            nodes,
            cut: 0,
        }
    }

    fn below_keys(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Below(Below::Summary(_)) => "summary".to_owned(),
                Entry::Below(Below::Node(card)) => format!(
                    "{}{}{}",
                    "  ".repeat(card.depth),
                    card.title,
                    if card.folded { " +" } else { "" }
                ),
                Entry::Below(Below::Step(step)) => {
                    format!("{}step {}", "  ".repeat(step.line.depth), step.line.id)
                }
                Entry::Below(Below::Cut(cut)) => {
                    format!("{}{}", "  ".repeat(cut.depth), cut.text())
                }
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn card_of(entries: &[Entry], title: &str) -> NodeCard {
        entries
            .iter()
            .find_map(|e| match e {
                Entry::Below(Below::Node(card)) if card.title == title => Some(card.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn a_running_node_whose_session_is_in_the_background_says_so() {
        let listed = |id: &str, standing| Node {
            session: Some(id.into()),
            ..node(id, standing, Vec::new())
        };
        let mut entries = below_entries(
            &rollup(vec![
                listed("a", Standing::Running),
                listed("b", Standing::Running),
                listed("c", Standing::Blocked),
            ]),
            &HashSet::new(),
        );
        say_behind(&mut entries, |id| id != "b");
        let words = ["A", "B", "C"].map(|title| card_of(&entries, title).word);
        assert_eq!(words, ["in background", "running", "blocked"]);
    }

    #[test]
    fn a_running_blocked_or_awaiting_node_starts_unfolded_and_the_rest_folded() {
        let kid = |id: &str| vec![node(id, Standing::Done, Vec::new())];
        let r = rollup(
            Standing::ALL
                .iter()
                .map(|s| node(s.word(), *s, kid(&format!("{}-kid", s.word()))))
                .collect(),
        );
        let entries = below_entries(&r, &HashSet::new());
        for standing in Standing::ALL {
            let card = card_of(&entries, &standing.word().to_uppercase());
            assert_eq!(card.folded, !standing.is_active(), "{standing:?}");
            assert_eq!(card.marked(), standing.is_active(), "{standing:?}");
        }
        assert_eq!(
            below_keys(&entries),
            [
                "summary",
                "RUNNING",
                "  RUNNING-KID",
                "AWAITING YOU",
                "  AWAITING YOU-KID",
                "BLOCKED",
                "  BLOCKED-KID",
                "NOT STARTED +",
                "DONE +",
                "FAILED +",
            ]
        );
    }

    #[test]
    fn a_node_the_user_folded_or_unfolded_goes_against_how_it_starts() {
        let r = rollup(vec![
            node(
                "run",
                Standing::Running,
                vec![node("kid", Standing::Running, Vec::new())],
            ),
            node(
                "done",
                Standing::Done,
                vec![node("old", Standing::Done, Vec::new())],
            ),
        ]);
        let shown = below_entries(&r, &HashSet::new());
        let run = card_of(&shown, "RUN");
        let done = card_of(&shown, "DONE");
        let toggled = HashSet::from([run.key.clone(), done.key.clone()]);
        assert_eq!(
            below_keys(&below_entries(&r, &toggled)),
            ["summary", "RUN +", "DONE", "  OLD"]
        );
    }

    #[test]
    fn a_node_without_anything_below_or_recorded_has_nothing_to_unfold() {
        let r = rollup(vec![node("done", Standing::Done, Vec::new())]);
        let card = card_of(&below_entries(&r, &HashSet::new()), "DONE");
        assert!(!card.expandable);
        assert!(!card.folded);
        assert_eq!(card.below, 0);
    }

    #[test]
    fn the_summary_leaves_out_what_is_zero_and_tells_the_overall_share() {
        let mut a = node("a", Standing::Running, Vec::new());
        a.progress = Some(50);
        let b = node("b", Standing::Done, Vec::new());
        let c = node("c", Standing::Waiting, Vec::new());
        let r = rollup(vec![a, b, c]);
        let Entry::Below(Below::Summary(bar)) = &below_entries(&r, &HashSet::new())[0] else {
            panic!("no summary");
        };
        assert_eq!(
            bar.counts,
            [
                (Standing::Running, 1),
                (Standing::Waiting, 1),
                (Standing::Done, 1)
            ]
        );
        assert_eq!(bar.progress, Some(50));
        assert_eq!(bar.line(), "1 running · 1 not started · 1 done");
    }

    #[test]
    fn a_single_node_needs_no_summary() {
        let r = rollup(vec![node("a", Standing::Waiting, Vec::new())]);
        assert_eq!(below_keys(&below_entries(&r, &HashSet::new())), ["A"]);
    }

    #[test]
    fn the_finished_children_left_out_are_said_by_a_row_under_their_node() {
        let mut parent = node(
            "p",
            Standing::Running,
            vec![node("live", Standing::Running, Vec::new())],
        );
        parent.cut = 3;
        let mut r = rollup(vec![parent]);
        r.cut = 2;
        r.summary.done = 5;
        let entries = below_entries(&r, &HashSet::new());
        assert_eq!(
            below_keys(&entries),
            [
                "summary",
                "P",
                "  LIVE",
                "  3 more finished",
                "2 more finished"
            ]
        );
        assert_eq!(card_of(&entries, "P").below, 4);
    }

    #[test]
    fn what_a_node_s_agent_recorded_is_listed_as_its_tasks_before_the_nodes_below() {
        let mut parent = node(
            "p",
            Standing::Running,
            vec![node("kid", Standing::Running, Vec::new())],
        );
        parent.entries = vec![Call {
            order: None,
            at_ms: 1_000,
            ops: vec![
                add("goal", None, Status::Pending),
                add("a", Some("goal"), Status::Completed),
                add("a1", Some("a"), Status::Pending),
            ],
        }];
        let entries = below_entries(&rollup(vec![parent]), &HashSet::new());
        assert_eq!(
            below_keys(&entries),
            ["summary", "P", "  step a", "    step a1", "  KID"]
        );
        let kind = |e: &Entry| match e {
            Entry::Below(Below::Step(step)) => Some(step.owner.clone()),
            _ => None,
        };
        let owner = card_of(&entries, "P").key;
        assert_eq!(kind(&entries[2]), Some(owner));
    }

    #[test]
    fn a_card_tells_how_long_it_took_until_it_ended_or_until_now() {
        let mut card = card_of(
            &below_entries(
                &rollup(vec![node("a", Standing::Running, Vec::new())]),
                &HashSet::new(),
            ),
            "A",
        );
        assert_eq!(card.took(1_000 + 25 * 60_000).as_deref(), Some("25 min"));
        card.ended_ms = Some(1_000 + 5_000);
        assert_eq!(card.took(1_000 + 25 * 60_000).as_deref(), Some("5 s"));
        card.started_ms = None;
        assert_eq!(card.took(0), None);
    }

    #[test]
    fn what_calls_for_a_look_is_not_drawn_in_the_tone_of_what_rests() {
        let tone = |s| standing_tone(s);
        assert_eq!(tone(Standing::Running), "run");
        assert_eq!(tone(Standing::AwaitingUser), "wait");
        assert_eq!(tone(Standing::Blocked), "fail");
        assert_eq!(tone(Standing::Done), "done");
        assert_eq!(tone(Standing::Waiting), "idle");
    }

    #[test]
    fn a_session_and_a_task_of_one_id_have_rows_of_their_own() {
        let mut task = node("same", Standing::Waiting, Vec::new());
        task.kind = Kind::Task;
        let r = rollup(vec![node("same", Standing::Running, Vec::new()), task]);
        let entries = below_entries(&r, &HashSet::new());
        let keys: HashSet<&str> = entries
            .iter()
            .map(|e| match e {
                Entry::Below(b) => b.key(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(keys.len(), 3);
    }

    #[test]
    fn a_share_reads_as_a_percentage_with_two_decimals() {
        let bar = Bar::of(&Shares {
            completed: 0.425,
            pending: 0.575,
            ..Default::default()
        });
        assert_eq!(bar.percent(), "42.50%");
        assert_eq!(Bar::default().percent(), "0.00%");
        assert_eq!(
            Bar::of(&Shares {
                completed: 1.0,
                ..Default::default()
            })
            .percent(),
            "100.00%"
        );
    }

    #[test]
    fn timeline_status_labels_match_the_agent_tool_words() {
        for status in Status::ALL {
            assert_eq!(status_label(status), status.word());
        }
    }

    #[test]
    fn the_trees_come_newest_first_and_a_completed_one_is_folded() {
        let t = timeline(vec![
            add("old", None, Status::Pending),
            add("old-a", Some("old"), Status::InProgress),
            add("done", None, Status::Pending),
            add("done-a", Some("done"), Status::Completed),
            add("new", None, Status::Pending),
            add("new-a", Some("new"), Status::Pending),
            add("new-a1", Some("new-a"), Status::Pending),
        ]);
        assert_eq!(
            keys(&timeline_entries(&t, &HashSet::new(), usize::MAX, false)),
            [
                "tree new",
                "new-a",
                "  new-a1",
                "tree old",
                "old-a",
                "completed 1",
            ]
        );
    }

    #[test]
    fn a_tree_the_user_toggled_is_folded_or_unfolded_against_its_default() {
        let t = timeline(vec![
            add("open", None, Status::Pending),
            add("open-a", Some("open"), Status::Pending),
            add("done", None, Status::Pending),
            add("done-a", Some("done"), Status::Completed),
        ]);
        let toggled = HashSet::from(["open".to_owned(), "done".to_owned(), COMPLETED.into()]);
        assert_eq!(
            keys(&timeline_entries(&t, &toggled, usize::MAX, false)),
            ["tree open", "completed 1", "tree done", "done-a"]
        );
    }

    #[test]
    fn past_the_trees_shown_a_row_shows_the_rest() {
        let t = timeline(vec![
            add("a", None, Status::Pending),
            add("b", None, Status::Pending),
            add("c", None, Status::Pending),
        ]);
        assert_eq!(
            keys(&timeline_entries(&t, &HashSet::new(), 2, false)),
            ["tree c", "tree b", "more 1"]
        );
        assert_eq!(
            keys(&timeline_entries(&t, &HashSet::new(), 3, false)),
            ["tree c", "tree b", "tree a"]
        );
    }

    #[test]
    fn a_tree_s_card_tells_its_leaf_tasks_and_how_long_it_took() {
        let t = timeline(vec![
            add("goal", None, Status::Pending),
            add("a", Some("goal"), Status::Completed),
            add("b", Some("goal"), Status::Pending),
        ]);
        let Some(Entry::Tree(card)) = timeline_entries(&t, &HashSet::new(), 1, false)
            .into_iter()
            .next()
        else {
            panic!("no card");
        };
        assert_eq!(card.label, "1/2 · 50%");
        assert_eq!(card.tag(1_000 + 25 * 60_000), "25 min");
    }

    #[test]
    fn a_task_opened_tells_its_tree_its_share_and_its_history_newest_first() {
        let mut t = timeline(vec![
            add("goal", None, Status::Pending),
            add("a", Some("goal"), Status::Pending),
            add("a1", Some("a"), Status::Completed),
            add("a2", Some("a"), Status::Pending),
        ]);
        t.apply(&Call {
            order: None,
            at_ms: 2_000,
            ops: vec![Op::Update {
                id: "a".into(),
                status: Some(Status::InProgress),
                progress: None,
                title: None,
                weight: None,
                description: None,
                note: Some("halfway".into()),
            }],
        });
        let d = task_detail(&t, "a").unwrap();
        assert_eq!(d.tree, "GOAL");
        assert_eq!(d.bar.percent(), "50.00%");
        assert_eq!((d.leaves_done, d.leaves), (1, 2));
        assert_eq!(
            d.history.iter().map(|r| r.at_ms).collect::<Vec<_>>(),
            [2_000, 1_000]
        );
        assert_eq!(task_detail(&t, "ghost"), None);
    }

    #[test]
    fn a_leaf_percentage_reaches_tree_rows_task_detail_and_history() {
        let ops: Vec<Op> = serde_json::from_value(serde_json::json!([
            {"op":"add", "id":"goal", "title":"GOAL"},
            {"op":"add", "id":"leaf", "parent":"goal", "title":"LEAF", "status":"in_progress", "progress":37}
        ])).unwrap();
        let t = timeline(ops);
        let entries = timeline_entries(&t, &HashSet::new(), usize::MAX, false);
        let Entry::Tree(card) = &entries[0] else {
            panic!("no tree card")
        };
        assert_eq!(card.bar.percent(), "37.00%");
        let Entry::Task(row) = &entries[1] else {
            panic!("no task row")
        };
        assert_eq!(row.bar.percent(), "37.00%");
        assert_eq!(row.bar.parts()[1], (Status::InProgress, 63.0));
        let detail = task_detail(&t, "leaf").unwrap();
        assert_eq!(detail.bar.percent(), "37.00%");
        assert_eq!(detail.history[0].after, 0.37);
    }
}
