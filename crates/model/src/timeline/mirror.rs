//! The plan an agent keeps in a tool of its own, mirrored as one tree of the
//! timeline: what each agent's plan tool says, and the changes that bring the
//! tree to it. The tree and every task in it have ids under [`PREFIX`], which
//! the agent's own `timeline_tasks` calls cannot use.

use serde_json::Value;

use super::{Entry, Op, Status, Task, Timeline};

/// What the id of every task of the mirror begins with.
pub const PREFIX: &str = "mirror:";

/// The top of the mirror's tree.
pub const TOP: &str = "mirror:plan";

/// The entry that says a session was started from another profile than the
/// one asked for. It is no plan of the agent's.
pub const MOVED: &str = "mirror:moved";

/// What the top of the mirror's tree is called.
const TOP_TITLE: &str = "Plan";

/// Whether `id` is one the mirror keeps for itself.
pub fn reserved(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// Whether `entries` hold a call the agent made with `timeline_tasks`: one
/// that names a task of its own, which the mirror never does.
pub fn explicit<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> bool {
    entries
        .into_iter()
        .any(|entry| entry.ops.iter().any(|op| !reserved(op.id())))
}

/// Whether `timeline` holds a plan, written on purpose or followed from the
/// agent's own tool.
pub fn planned(timeline: &Timeline) -> bool {
    timeline.tasks().iter().any(|task| task.id != MOVED)
}

/// One item of an agent's plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    /// How it stands; none when the agent cancelled or deleted it.
    pub status: Option<Status>,
}

/// What one call of an agent's plan tool says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The whole list, which replaces what was.
    List(Vec<Item>),
    /// One item made. `key` is how the agent names it afterwards, when the
    /// call says.
    Made { key: Option<String>, item: Item },
    /// One item changed or, when `gone`, cancelled or deleted.
    Changed {
        key: String,
        title: Option<String>,
        status: Option<Status>,
        gone: bool,
    },
}

/// What the call of the plan tool `tool` with `input`, which returned
/// `output` if that is known, says; none for a tool that is not one, or a
/// call that says nothing of the plan.
pub fn read(tool: &str, input: &Value, output: Option<&Value>) -> Option<Change> {
    match tool.to_ascii_lowercase().as_str() {
        "todowrite" | "todo_write" => list(input.get("todos")),
        "update_plan" => list(input.get("plan")),
        "update_steps" => list(input.get("steps")),
        "taskcreate" => {
            let title = text(input, &["subject", "content", "title"])?;
            Some(Change::Made {
                key: output.and_then(made_key),
                item: Item {
                    title,
                    status: Some(Status::Pending),
                },
            })
        }
        "taskupdate" => {
            let key = key_of(input.get("taskId").or_else(|| input.get("task_id"))?)?;
            let word = input.get("status").and_then(Value::as_str);
            Some(Change::Changed {
                key,
                title: text(input, &["subject", "content", "title"]),
                status: word.and_then(status),
                gone: word.is_some_and(|w| status(w).is_none()),
            })
        }
        _ => None,
    }
}

/// The items of a plan written whole, as an array or as the JSON text of one,
/// which Antigravity gives its arguments as.
fn list(value: Option<&Value>) -> Option<Change> {
    let parsed;
    let items = match value? {
        Value::Array(items) => items,
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).ok()?;
            parsed.as_array()?
        }
        _ => return None,
    };
    Some(Change::List(
        items
            .iter()
            .filter_map(|item| {
                Some(Item {
                    title: text(item, &["content", "step", "title", "text", "subject"])?,
                    status: match item.get("status").and_then(Value::as_str) {
                        Some(word) => status(word),
                        None => Some(Status::Pending),
                    },
                })
            })
            .collect(),
    ))
}

fn text(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// How an agent's word for a status reads; none for a cancelled or deleted
/// item.
fn status(word: &str) -> Option<Status> {
    match word.to_ascii_lowercase().as_str() {
        "completed" | "complete" | "done" => Some(Status::Completed),
        "in_progress" | "in-progress" | "active" | "doing" => Some(Status::InProgress),
        "blocked" => Some(Status::Blocked),
        "cancelled" | "canceled" | "deleted" => None,
        _ => Some(Status::Pending),
    }
}

fn key_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.trim().to_owned()).filter(|t| !t.is_empty()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// The key a task made is named by in what the tool returned: the id of the
/// task it holds, or the number after `#` in the sentence it says.
fn made_key(output: &Value) -> Option<String> {
    if let Some(key) = output
        .get("task")
        .and_then(|task| task.get("id"))
        .or_else(|| output.get("id"))
        .and_then(key_of)
    {
        return Some(key);
    }
    let said = match output {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    };
    let digits: String = said
        .split_once('#')?
        .1
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!digits.is_empty()).then_some(digits)
}

/// The changes that bring `timeline`'s mirror to what `change` says; none
/// when it already does.
pub fn entry(timeline: &Timeline, change: &Change, at_ms: u64) -> Entry {
    let top = || Op::Add {
        id: TOP.into(),
        parent: None,
        title: TOP_TITLE.into(),
        weight: None,
        status: None,
        progress: None,
        description: None,
        note: None,
    };
    let add = |id: String, item: &Item| Op::Add {
        id,
        parent: Some(TOP.into()),
        title: item.title.clone(),
        weight: None,
        status: item.status,
        progress: None,
        description: None,
        note: None,
    };
    let has_top = timeline.task(TOP).is_some();
    let steps: Vec<&Task> = timeline.children(Some(TOP)).collect();
    let mut entry = Entry {
        at_ms,
        ops: Vec::new(),
        order: None,
    };
    let ops = &mut entry.ops;
    match change {
        Change::List(items) => {
            let items: Vec<&Item> = items.iter().filter(|i| i.status.is_some()).collect();
            if items.is_empty() {
                if has_top {
                    ops.push(Op::Remove { id: TOP.into() });
                }
                return entry;
            }
            let mut next = next_number(timeline);
            let mut order = Vec::with_capacity(items.len());
            let mut taken = vec![false; steps.len()];
            let (mut updates, mut adds) = (Vec::new(), Vec::new());
            for item in items {
                let same = steps
                    .iter()
                    .enumerate()
                    .find(|(at, step)| !taken[*at] && step.title == item.title);
                match same {
                    Some((at, step)) => {
                        taken[at] = true;
                        order.push(step.id.clone());
                        if Some(step.status) != item.status {
                            updates.push(Op::Update {
                                id: step.id.clone(),
                                status: item.status,
                                progress: None,
                                title: None,
                                weight: None,
                                description: None,
                                note: None,
                            });
                        }
                    }
                    None => {
                        let id = format!("{PREFIX}{next}");
                        order.push(id.clone());
                        adds.push(add(id, item));
                        next += 1;
                    }
                }
            }
            if !has_top {
                ops.push(top());
            }
            let natural = steps
                .iter()
                .zip(&taken)
                .filter(|(_, kept)| **kept)
                .map(|(step, _)| step.id.as_str())
                .chain(adds.iter().map(Op::id));
            if !natural.eq(order.iter().map(String::as_str)) {
                entry.order = Some(order);
            }
            for (step, taken) in steps.iter().zip(taken) {
                if !taken {
                    ops.push(Op::Remove {
                        id: step.id.clone(),
                    });
                }
            }
            ops.extend(updates);
            ops.extend(adds);
        }
        Change::Made { key, item } => {
            if item.status.is_none() {
                return entry;
            }
            let id = match key {
                Some(key) => format!("{PREFIX}t{key}"),
                None => {
                    let made = timeline
                        .tasks()
                        .iter()
                        .filter_map(|t| t.id.strip_prefix("mirror:t")?.parse::<u64>().ok())
                        .max()
                        .unwrap_or(0);
                    format!("{PREFIX}t{}", made + 1)
                }
            };
            match timeline.task(&id) {
                Some(step) => {
                    ops.extend(changed(step, Some(&item.title), item.status));
                }
                None => {
                    if !has_top {
                        ops.push(top());
                    }
                    ops.push(add(id, item));
                }
            }
        }
        Change::Changed {
            key,
            title,
            status,
            gone,
        } => {
            let Some(step) = timeline.task(&format!("{PREFIX}t{key}")) else {
                return entry;
            };
            if *gone {
                ops.push(Op::Remove {
                    id: if steps.len() == 1 {
                        TOP.into()
                    } else {
                        step.id.clone()
                    },
                });
            } else {
                ops.extend(changed(step, title.as_deref(), *status));
            }
        }
    }
    entry
}

/// The change that sets `step`'s title and status, when either differs.
fn changed(step: &Task, title: Option<&str>, status: Option<Status>) -> Option<Op> {
    let title = title.filter(|title| *title != step.title);
    let status = status.filter(|status| *status != step.status);
    (title.is_some() || status.is_some()).then(|| Op::Update {
        id: step.id.clone(),
        status,
        progress: None,
        title: title.map(str::to_owned),
        weight: None,
        description: None,
        note: None,
    })
}

/// The number the next item of a list written whole is named by.
fn next_number(timeline: &Timeline) -> u64 {
    timeline
        .tasks()
        .iter()
        .filter_map(|t| t.id.strip_prefix(PREFIX)?.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(title: &str, status: Status) -> Item {
        Item {
            title: title.into(),
            status: Some(status),
        }
    }

    fn gone(title: &str) -> Item {
        Item {
            title: title.into(),
            status: None,
        }
    }

    #[test]
    fn being_moved_to_another_profile_is_no_plan() {
        let mut timeline = Timeline::default();
        let entry = |id: &str| Entry {
            order: None,
            at_ms: 1,
            ops: vec![Op::Add {
                id: id.into(),
                parent: None,
                title: "t".into(),
                weight: Some(0.0),
                status: Some(Status::Completed),
                progress: None,
                description: None,
                note: None,
            }],
        };
        assert!(timeline.apply(&entry(MOVED)).is_empty());
        assert!(!explicit([&entry(MOVED)]));
        assert!(!planned(&timeline));
        timeline.apply(&entry("own"));
        assert!(planned(&timeline));
    }

    /// The mirror after each change in turn, each as a call at a later time.
    fn mirrored(changes: &[Change]) -> Timeline {
        let mut timeline = Timeline::default();
        for (at, change) in changes.iter().enumerate() {
            timeline.apply(&entry(&timeline, change, at as u64 + 1));
        }
        timeline
    }

    fn steps(timeline: &Timeline) -> Vec<(String, Status)> {
        timeline
            .children(Some(TOP))
            .map(|t| (t.title.clone(), t.status))
            .collect()
    }

    #[test]
    fn a_list_written_whole_becomes_one_tree_of_the_items_titles_and_statuses() {
        let timeline = mirrored(&[Change::List(vec![
            item("read", Status::Completed),
            item("write", Status::InProgress),
            item("test", Status::Pending),
        ])]);
        assert_eq!(timeline.children(None).count(), 1);
        assert_eq!(
            steps(&timeline),
            [
                ("read".to_string(), Status::Completed),
                ("write".to_string(), Status::InProgress),
                ("test".to_string(), Status::Pending),
            ]
        );
    }

    #[test]
    fn moving_completed_steps_preserves_their_history_and_the_tree_clock() {
        let list =
            |a, b| Change::List(vec![item(a, Status::Completed), item(b, Status::Completed)]);
        let mut t = mirrored(&[list("a", "b")]);
        let before = t.trees();
        let a = t.children(Some(TOP)).next().unwrap().id.clone();
        let history: Vec<_> = t.history(&a).cloned().collect();
        let change = list("b", "a");
        let moved = entry(&t, &change, 9);
        assert!(moved.ops.is_empty());
        assert!(moved.order.is_some());
        t.apply(&moved);
        assert_eq!(t.rows(TOP)[0].task.title, "b");
        assert_eq!(t.history(&a).cloned().collect::<Vec<_>>(), history);
        assert_eq!(t.trees(), before);
        assert_eq!(entry(&t, &change, 10).order, None);
    }

    #[test]
    fn moving_steps_applies_after_removals_additions_and_status_changes() {
        let first = Change::List(vec![
            item("a", Status::Pending),
            item("b", Status::Pending),
            item("c", Status::Pending),
        ]);
        let next = Change::List(vec![
            item("c", Status::Completed),
            item("d", Status::Pending),
            item("a", Status::Pending),
        ]);
        let t = mirrored(&[first, next]);
        assert_eq!(
            steps(&t),
            [
                ("c".to_string(), Status::Completed),
                ("d".to_string(), Status::Pending),
                ("a".to_string(), Status::Pending),
            ]
        );
        let natural = Change::List(vec![
            item("d", Status::Pending),
            item("a", Status::Pending),
            item("e", Status::Pending),
        ]);
        assert_eq!(entry(&t, &natural, 3).order, None);
    }

    #[test]
    fn the_same_list_written_again_adds_nothing_and_an_item_still_in_it_keeps_its_history() {
        let first = Change::List(vec![
            item("a", Status::InProgress),
            item("b", Status::Pending),
        ]);
        let timeline = mirrored(std::slice::from_ref(&first));
        assert_eq!(entry(&timeline, &first, 2).ops, []);
        let second = Change::List(vec![
            item("a", Status::Completed),
            item("b", Status::Pending),
        ]);
        let timeline = mirrored(&[first, second]);
        let a = timeline.children(Some(TOP)).next().unwrap();
        // Added, then completed: the item is the same task throughout.
        assert_eq!(timeline.history(&a.id).count(), 2);
    }

    #[test]
    fn an_item_taken_out_or_cancelled_leaves_the_tree_and_one_added_joins_it() {
        let timeline = mirrored(&[
            Change::List(vec![
                item("a", Status::Completed),
                item("b", Status::Pending),
                item("c", Status::Pending),
            ]),
            Change::List(vec![
                item("a", Status::Completed),
                gone("b"),
                item("c", Status::Pending),
                item("d", Status::Pending),
            ]),
        ]);
        let titles: Vec<_> = steps(&timeline).into_iter().map(|(t, _)| t).collect();
        assert_eq!(titles, ["a", "c", "d"]);
        let ids: Vec<_> = timeline.children(Some(TOP)).map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["mirror:1", "mirror:3", "mirror:4"]);
    }

    #[test]
    fn an_empty_list_leaves_no_tree() {
        let timeline = mirrored(&[
            Change::List(vec![item("a", Status::Pending)]),
            Change::List(vec![]),
        ]);
        assert!(timeline.tasks().is_empty());
        assert_eq!(entry(&timeline, &Change::List(vec![]), 2).ops, []);
    }

    #[test]
    fn an_item_made_changed_or_deleted_by_itself_changes_only_its_task() {
        let made = |key: &str, title: &str| Change::Made {
            key: Some(key.into()),
            item: item(title, Status::Pending),
        };
        let timeline = mirrored(&[made("1", "a"), made("2", "b")]);
        assert_eq!(steps(&timeline).len(), 2);
        let change = Change::Changed {
            key: "2".into(),
            title: Some("b!".into()),
            status: Some(Status::Completed),
            gone: false,
        };
        let timeline = {
            let mut t = timeline;
            let update = entry(&t, &change, 9);
            assert_eq!(update.ops.len(), 1);
            t.apply(&update);
            t
        };
        assert_eq!(
            steps(&timeline),
            [
                ("a".to_string(), Status::Pending),
                ("b!".to_string(), Status::Completed)
            ]
        );
        let delete = |key: &str| Change::Changed {
            key: key.into(),
            title: None,
            status: None,
            gone: true,
        };
        let mut timeline = timeline;
        timeline.apply(&entry(&timeline, &delete("1"), 10));
        assert_eq!(steps(&timeline).len(), 1);
        // The last one gone takes the tree with it, and a task not known is let be.
        assert_eq!(entry(&timeline, &delete("7"), 11).ops, []);
        timeline.apply(&entry(&timeline, &delete("2"), 11));
        assert!(timeline.tasks().is_empty());
    }

    #[test]
    fn a_task_made_without_a_key_takes_the_next_number() {
        let made = |title: &str| Change::Made {
            key: None,
            item: item(title, Status::Pending),
        };
        let timeline = mirrored(&[made("a"), made("b")]);
        let ids: Vec<_> = timeline.children(Some(TOP)).map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["mirror:t1", "mirror:t2"]);
    }

    #[test]
    fn each_agent_s_own_plan_tool_is_read_into_items() {
        let want = Change::List(vec![
            item("a", Status::Completed),
            item("b", Status::InProgress),
            item("c", Status::Pending),
        ]);
        // Claude Code's todo tool and OpenCode's, which takes the same.
        let todos = json!({"todos": [
            {"content": "a", "status": "completed", "activeForm": "A"},
            {"content": "b", "status": "in_progress"},
            {"content": "c", "status": "pending"},
        ]});
        assert_eq!(read("TodoWrite", &todos, None), Some(want.clone()));
        assert_eq!(read("todowrite", &todos, None), Some(want.clone()));
        // Codex's plan.
        let plan = json!({"plan": [
            {"step": "a", "status": "completed"},
            {"step": "b", "status": "in_progress"},
            {"step": "c", "status": "pending"},
        ]});
        assert_eq!(read("update_plan", &plan, None), Some(want.clone()));
        // Antigravity's steps, which its arguments hold as JSON text.
        let steps = json!({"steps":
            r#"[{"status":"done","title":"a"},{"status":"in_progress","title":"b"},{"status":"pending","title":"c"}]"#
        });
        assert_eq!(read("update_steps", &steps, None), Some(want));
        // A cancelled or deleted item is one that is gone.
        let cancelled = json!({"todos": [{"content": "x", "status": "cancelled"}]});
        assert_eq!(
            read("todowrite", &cancelled, None),
            Some(Change::List(vec![gone("x")]))
        );
        assert_eq!(read("Bash", &json!({"command": "ls"}), None), None);
        assert_eq!(
            read("todowrite", &json!({"todos": "not a list"}), None),
            None
        );
    }

    #[test]
    fn claude_code_s_task_tools_are_read_into_an_item_made_and_changed() {
        let made = json!({"subject": "Write it", "description": "…"});
        let key = |output: Value| match read("TaskCreate", &made, Some(&output)) {
            Some(Change::Made { key, item }) => {
                assert_eq!(item, super::tests::item("Write it", Status::Pending));
                key
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            key(json!("Task #3 created successfully: Write it")),
            Some("3".into())
        );
        assert_eq!(
            key(json!({"task": {"id": "4", "subject": "Write it"}})),
            Some("4".into())
        );
        assert_eq!(
            key(json!([{"type": "text", "text": "Task #5 created successfully"}])),
            Some("5".into())
        );
        assert_eq!(key(json!("created")), None);
        assert_eq!(
            read(
                "TaskUpdate",
                &json!({"taskId": "3", "status": "in_progress"}),
                None
            ),
            Some(Change::Changed {
                key: "3".into(),
                title: None,
                status: Some(Status::InProgress),
                gone: false
            })
        );
        assert_eq!(
            read(
                "TaskUpdate",
                &json!({"taskId": 3, "status": "deleted"}),
                None
            ),
            Some(Change::Changed {
                key: "3".into(),
                title: None,
                status: None,
                gone: true
            })
        );
    }

    #[test]
    fn only_a_call_naming_a_task_of_the_agent_s_own_is_explicit() {
        let mirror = Entry {
            order: None,
            at_ms: 1,
            ops: vec![Op::Remove { id: TOP.into() }],
        };
        assert!(!explicit(std::slice::from_ref(&mirror)));
        let own = Entry {
            order: None,
            at_ms: 2,
            ops: vec![Op::Remove { id: "goal".into() }],
        };
        assert!(explicit(&[mirror, own]));
        assert!(reserved("mirror:7") && !reserved("goal"));
    }
}
