//! Settling a session's timeline as it reports how its work ended, so that a
//! finished session does not show work in progress.
use tsumugi_model::SessionCode;
use tsumugi_model::timeline::{Entry, Op, Status, Task, Timeline};

use crate::delegation::Result;
use crate::delegation::store::Store;

/// The changes that bring `timeline` in line with a report of `outcome` and
/// `summary`. Each tree with something unfinished gets the summary as the
/// note of its top task. A success completes every task not completed; a
/// failure blocks the tasks in progress with the summary as their reason and
/// leaves those not started, which were never tried. A tree that is
/// completed, or that a failure left nothing to block in, is left as it is.
fn settle_ops(timeline: &Timeline, outcome: &str, summary: &str) -> Vec<Op> {
    let succeeded = outcome == "succeeded";
    let mut ops = Vec::new();
    for top in timeline.children(None) {
        if timeline.status_of(&top.id) == Some(Status::Completed) {
            continue;
        }
        let mut leaves = Vec::new();
        leaves_of(timeline, top, &mut leaves);
        let mut settled: Vec<Op> = leaves
            .into_iter()
            .filter_map(|leaf| {
                let status = timeline.status_of(&leaf.id)?;
                let (to, note) = if succeeded {
                    (Status::Completed, None)
                } else {
                    (Status::Blocked, Some(summary.to_owned()))
                };
                let unfinished = if succeeded {
                    status != Status::Completed
                } else {
                    status == Status::InProgress
                };
                unfinished.then(|| update(&leaf.id, Some(to), note))
            })
            .collect();
        if settled.is_empty() {
            continue;
        }
        // The top task is a leaf of its own tree when it has no steps.
        match settled
            .iter_mut()
            .find(|op| matches!(op, Op::Update { id, .. } if *id == top.id))
        {
            Some(Op::Update { note, .. }) => *note = Some(summary.to_owned()),
            _ => settled.push(update(&top.id, None, Some(summary.to_owned()))),
        }
        ops.extend(settled);
    }
    ops
}

fn update(id: &str, status: Option<Status>, note: Option<String>) -> Op {
    Op::Update {
        id: id.to_owned(),
        status,
        progress: None,
        title: None,
        weight: None,
        description: None,
        note,
    }
}

/// The tasks without steps in the tree of `task`, itself when it has none.
fn leaves_of<'a>(timeline: &'a Timeline, task: &'a Task, into: &mut Vec<&'a Task>) {
    let mut steps = timeline.children(Some(&task.id)).peekable();
    if steps.peek().is_none() {
        into.push(task);
        return;
    }
    for step in steps {
        leaves_of(timeline, step, into);
    }
}

/// Journal what a report of `outcome` and `summary` changes of the timeline
/// of the session with `code`: nothing when nothing is unfinished.
pub(super) fn settle(
    store: &mut Store,
    code: &SessionCode,
    outcome: &str,
    summary: &str,
) -> Result<()> {
    let timeline = Timeline::replay(&store.timeline_of(code)?);
    let ops = settle_ops(&timeline, outcome, summary.trim());
    if ops.is_empty() {
        return Ok(());
    }
    store.record_timeline(
        code,
        &Entry {
            order: None,
            at_ms: crate::delegation::now_ms(),
            ops,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(id: &str, parent: Option<&str>, status: Status) -> Op {
        Op::Add {
            id: id.into(),
            parent: parent.map(Into::into),
            title: id.into(),
            weight: None,
            status: Some(status),
            progress: None,
            description: None,
            note: Some(format!("{id} before")),
        }
    }

    fn timeline(ops: Vec<Op>) -> Timeline {
        Timeline::replay(&[Entry {
            order: None,
            at_ms: 1,
            ops,
        }])
    }

    fn settled(mut timeline: Timeline, outcome: &str) -> Timeline {
        let ops = settle_ops(&timeline, outcome, "Summary");
        timeline.apply(&Entry {
            order: None,
            at_ms: 2,
            ops,
        });
        timeline
    }

    fn status(timeline: &Timeline, id: &str) -> Status {
        timeline.status_of(id).unwrap()
    }

    fn note<'a>(timeline: &'a Timeline, id: &str) -> Option<&'a str> {
        timeline.task(id).unwrap().note.as_deref()
    }

    fn tree() -> Timeline {
        timeline(vec![
            add("top", None, Status::Pending),
            add("done", Some("top"), Status::Completed),
            add("doing", Some("top"), Status::InProgress),
            add("later", Some("top"), Status::Pending),
            add("stuck", Some("top"), Status::Blocked),
        ])
    }

    #[test]
    fn a_success_completes_every_task_not_completed_and_notes_the_top_task() {
        let after = settled(tree(), "succeeded");

        for id in ["top", "done", "doing", "later", "stuck"] {
            assert_eq!(status(&after, id), Status::Completed, "{id}");
        }
        assert_eq!(note(&after, "top"), Some("Summary"));
        assert_eq!(note(&after, "doing"), Some("doing before"));
    }

    #[test]
    fn a_failure_blocks_the_tasks_in_progress_with_the_summary_and_leaves_those_not_started() {
        let after = settled(tree(), "failed");

        assert_eq!(status(&after, "doing"), Status::Blocked);
        assert_eq!(note(&after, "doing"), Some("Summary"));
        assert_eq!(status(&after, "later"), Status::Pending);
        assert_eq!(status(&after, "done"), Status::Completed);
        assert_eq!(status(&after, "stuck"), Status::Blocked);
        assert_eq!(note(&after, "stuck"), Some("stuck before"));
        assert_eq!(note(&after, "top"), Some("Summary"));
    }

    #[test]
    fn a_failure_leaves_a_tree_with_nothing_in_progress_as_it_is() {
        let before = timeline(vec![
            add("top", None, Status::Pending),
            add("done", Some("top"), Status::Completed),
            add("later", Some("top"), Status::Pending),
        ]);

        assert!(settle_ops(&before, "failed", "Summary").is_empty());
    }

    #[test]
    fn a_timeline_with_nothing_unfinished_is_left_as_it_is() {
        let before = timeline(vec![
            add("top", None, Status::Pending),
            add("done", Some("top"), Status::Completed),
            add("alone", None, Status::Completed),
        ]);

        assert!(settle_ops(&before, "succeeded", "Summary").is_empty());
        assert!(settle_ops(&Timeline::default(), "succeeded", "Summary").is_empty());
    }

    #[test]
    fn a_tree_whose_top_task_is_completed_counts_as_completed() {
        let before = timeline(vec![
            add("top", None, Status::Completed),
            add("doing", Some("top"), Status::InProgress),
        ]);

        assert!(settle_ops(&before, "succeeded", "Summary").is_empty());
    }

    #[test]
    fn each_tree_is_settled_apart_and_a_task_without_steps_is_its_own_top() {
        let before = timeline(vec![
            add("one", None, Status::InProgress),
            add("two", None, Status::Completed),
            add("three", None, Status::Pending),
            add("step", Some("three"), Status::Pending),
        ]);

        let after = settled(before.clone(), "succeeded");
        assert_eq!(status(&after, "one"), Status::Completed);
        assert_eq!(note(&after, "one"), Some("Summary"));
        assert_eq!(note(&after, "two"), Some("two before"), "already completed");
        assert_eq!(status(&after, "three"), Status::Completed);
        assert_eq!(note(&after, "three"), Some("Summary"));

        let after = settled(before, "failed");
        assert_eq!(status(&after, "one"), Status::Blocked);
        assert_eq!(note(&after, "one"), Some("Summary"));
        assert_eq!(status(&after, "three"), Status::Pending);
        assert_eq!(note(&after, "three"), Some("three before"), "nothing tried");
    }

    #[test]
    fn a_task_whose_progress_shows_it_started_is_in_progress_to_a_failure() {
        let ops = vec![
            add("top", None, Status::Pending),
            Op::Add {
                id: "part".into(),
                parent: Some("top".into()),
                title: "part".into(),
                weight: None,
                status: None,
                progress: Some(40.0),
                description: None,
                note: None,
            },
        ];
        let after = settled(timeline(ops), "failed");

        assert_eq!(status(&after, "part"), Status::Blocked);
    }
}
