//! What an issue is to be worked before or after: its priority, and the
//! issues it follows.

use std::collections::HashMap;

use rusqlite::{Connection, TransactionBehavior, params};
use tsumugi_model::{LocalIssue, Priority};

use super::{Code, Error, Result, Store};

impl Store {
    /// Change the priority of the issue `selector` names, the issues it
    /// follows, or both; what is not given stays. `after` names issues by
    /// number or the start of an id, and an empty list frees the issue.
    pub fn set_local_issue_order(
        &mut self,
        selector: &str,
        priority: Option<Priority>,
        after: Option<Vec<String>>,
    ) -> Result<(u64, LocalIssue)> {
        self.set_checked_local_issue_order(selector, priority, after, None)
    }

    /// As `set_local_issue_order`, refusing to save when `expected_after`,
    /// the ids the caller saw the issue follow, differs from what it follows
    /// now.
    pub fn set_checked_local_issue_order(
        &mut self,
        selector: &str,
        priority: Option<Priority>,
        after: Option<Vec<String>>,
        expected_after: Option<Vec<String>>,
    ) -> Result<(u64, LocalIssue)> {
        let (number, id) =
            self.apply_checked_local_issue_order(selector, priority, after, expected_after)?;
        Ok((number, self.local_issue_named(&id)?.1))
    }

    /// Save the order for callers that only need to know whether it was written.
    pub(crate) fn apply_local_issue_order(
        &mut self,
        selector: &str,
        priority: Option<Priority>,
        after: Option<Vec<String>>,
    ) -> Result<(u64, String)> {
        self.apply_checked_local_issue_order(selector, priority, after, None)
    }

    /// Save the order. What the issue follows is compared with
    /// `expected_after` and checked for a way back to the issue in the same
    /// transaction that writes it, so a change made meanwhile is never
    /// overwritten and two edits cannot close a cycle between them.
    pub(crate) fn apply_checked_local_issue_order(
        &mut self,
        selector: &str,
        priority: Option<Priority>,
        after: Option<Vec<String>>,
        expected_after: Option<Vec<String>>,
    ) -> Result<(u64, String)> {
        let (number, issue) = self.local_issue_named(selector)?;
        if priority.is_none() && after.is_none() {
            return Err(Error::new(
                Code::Invalid,
                "Choose a priority or the issues it follows to change",
            ));
        }
        let after = after
            .map(|selectors| self.followed_ids(Some(&issue.id), &selectors))
            .transpose()?;
        let numbers: HashMap<String, u64> = match after {
            Some(_) => self
                .numbered_local_issues()?
                .into_iter()
                .map(|(number, issue)| (issue.id, number))
                .collect(),
            None => HashMap::new(),
        };
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists = match priority {
            Some(priority) => {
                transaction.execute(
                    "UPDATE local_issues SET priority = ?2 WHERE id = ?1",
                    params![issue.id, priority.rank()],
                )? == 1
            }
            None => transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM local_issues WHERE id = ?1)",
                [&issue.id],
                |row| row.get(0),
            )?,
        };
        if !exists {
            return Err(Error::new(
                Code::NotFound,
                format!("No local issue is named {selector}"),
            ));
        }
        if let Some(expected) = &expected_after {
            let now = followed_by(&transaction)?
                .remove(&issue.id)
                .unwrap_or_default();
            let same = |a: &[String], b: &[String]| {
                a.iter().all(|id| b.contains(id)) && b.iter().all(|id| a.contains(id))
            };
            if !same(expected, &now) {
                return Err(Error::new(
                    Code::Refused,
                    format!(
                        "Issue #{number}'s predecessors were changed elsewhere; reload and try again"
                    ),
                ));
            }
        }
        if let Some(after) = &after {
            refuse_a_way_back(&transaction, &issue.id, number, after, &numbers)?;
            transaction.execute("DELETE FROM issue_after WHERE issue = ?1", [&issue.id])?;
            for followed in after {
                transaction.execute(
                    "INSERT INTO issue_after (issue, after) VALUES (?1, ?2)",
                    params![issue.id, followed],
                )?;
            }
        }
        transaction.commit()?;
        Ok((number, issue.id))
    }

    /// The ids of the issues `selectors` name, for `issue` to follow: each
    /// must exist, and none may be `issue` itself. Whether one leads back to
    /// `issue` is checked where the order is written.
    pub(super) fn followed_ids(
        &self,
        issue: Option<&str>,
        selectors: &[String],
    ) -> Result<Vec<String>> {
        let mut ids: Vec<String> = Vec::new();
        for selector in selectors {
            let (number, followed) = self.local_issue_named(selector)?;
            if Some(followed.id.as_str()) == issue {
                return Err(Error::new(
                    Code::Invalid,
                    format!("Issue #{number} cannot follow itself"),
                ));
            }
            if !ids.contains(&followed.id) {
                ids.push(followed.id);
            }
        }
        Ok(ids)
    }

    /// Every issue with the ids of the issues it follows, in the order they
    /// were chosen.
    pub(super) fn followed_by_all(&self) -> Result<HashMap<String, Vec<String>>> {
        followed_by(&self.connection)
    }
}

fn followed_by(connection: &Connection) -> Result<HashMap<String, Vec<String>>> {
    let mut query = connection.prepare("SELECT issue, after FROM issue_after ORDER BY rowid")?;
    let mut all: HashMap<String, Vec<String>> = HashMap::new();
    for row in query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (issue, after) = row?;
        all.entry(issue).or_default().push(after);
    }
    Ok(all)
}

/// Refuse `issue` following `ids` when one of them already follows it, even
/// through others, since two issues each waiting for the other would never be
/// worked. The reason names the issues on the way.
fn refuse_a_way_back(
    connection: &Connection,
    issue: &str,
    number: u64,
    ids: &[String],
    numbers: &HashMap<String, u64>,
) -> Result<()> {
    let edges = followed_by(connection)?;
    let name = |id: &str| {
        numbers
            .get(id)
            .map_or_else(|| "an issue".into(), |n| format!("#{n}"))
    };
    for first in ids {
        // Each issue reached from `first`, with the one it was reached from.
        let mut reached: HashMap<&str, &str> = HashMap::new();
        let mut pending: Vec<&str> = vec![first.as_str()];
        while let Some(next) = pending.pop() {
            for further in edges.get(next).into_iter().flatten() {
                if further == issue {
                    let mut via = Vec::new();
                    let mut at = next;
                    while at != first.as_str() {
                        via.push(name(at));
                        at = reached[at];
                    }
                    via.reverse();
                    let via = if via.is_empty() {
                        String::new()
                    } else {
                        format!(" (via {})", via.join(", "))
                    };
                    return Err(Error::new(
                        Code::Invalid,
                        format!(
                            "Issue #{number} cannot follow {first}: {first} already follows #{number}{via}",
                            first = name(first),
                        ),
                    ));
                }
                if further != first && !reached.contains_key(further.as_str()) {
                    reached.insert(further, next);
                    pending.push(further);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tsumugi_model::{LocalIssue, LocalIssueState as State, NewLocalIssue, Priority};

    use super::super::*;

    fn new(dir: &str, title: &str, priority: Priority, after: &[&str]) -> NewLocalIssue {
        NewLocalIssue {
            id: SessionId::new().to_string(),
            dir: std::env::temp_dir().join(dir.trim_start_matches('/')),
            title: title.into(),
            body: "Please implement this request.".into(),
            project: None,
            priority,
            after: after.iter().map(|s| (*s).into()).collect(),
            bot: None,
        }
    }

    fn open() -> (tempfile::TempDir, Store) {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(&directory.path().join("state.sqlite3")).unwrap();
        (directory, store)
    }

    fn queue(store: &mut Store, new: NewLocalIssue) -> String {
        let id = new.id.clone();
        store.add_local_issue(new).unwrap();
        store.start_local_issue(&id).unwrap();
        id
    }

    #[test]
    fn an_issue_keeps_the_priority_and_the_issues_it_follows_it_was_saved_with() {
        let (_dir, mut store) = open();
        let plain = new("/p", "plain", Priority::Normal, &[]);
        store.add_local_issue(plain.clone()).unwrap();
        let low = new("/p", "low", Priority::Low, &["1"]);
        store.add_local_issue(low.clone()).unwrap();

        let all = store.local_issues().unwrap();
        assert_eq!(
            (all[0].priority, all[0].after.clone()),
            (Priority::Normal, vec![])
        );
        assert_eq!(
            (all[1].priority, all[1].after.clone()),
            (Priority::Low, vec![plain.id])
        );
    }

    #[test]
    fn an_issue_cannot_follow_one_that_is_missing_itself_or_a_follower() {
        let (_dir, mut store) = open();
        for title in ["a", "b", "c"] {
            store
                .add_local_issue(new("/p", title, Priority::Normal, &[]))
                .unwrap();
        }
        // Not a hex digit, so no random issue id starts with it.
        let missing = new("/p", "d", Priority::Normal, &["zz"]);
        assert_eq!(
            store.add_local_issue(missing).unwrap_err().code,
            Code::NotFound
        );
        let order = |store: &mut Store, issue: &str, after: &[&str]| {
            store.set_local_issue_order(
                issue,
                None,
                Some(after.iter().map(|s| (*s).into()).collect()),
            )
        };
        assert_eq!(
            order(&mut store, "1", &["1"]).unwrap_err().code,
            Code::Invalid
        );
        order(&mut store, "2", &["1"]).unwrap();
        order(&mut store, "3", &["2"]).unwrap();
        assert_eq!(
            order(&mut store, "1", &["3"]).unwrap_err().code,
            Code::Invalid
        );
        assert!(store.local_issue_named("1").unwrap().1.after.is_empty());
    }

    #[test]
    fn the_order_of_an_issue_is_changed_by_part_and_freed_by_an_empty_list() {
        let (_dir, mut store) = open();
        for title in ["a", "b"] {
            store
                .add_local_issue(new("/p", title, Priority::Normal, &[]))
                .unwrap();
        }
        let (number, after) = store
            .set_local_issue_order("2", None, Some(vec!["1".into()]))
            .unwrap();
        assert_eq!(
            (number, after.priority, after.after.len()),
            (2, Priority::Normal, 1)
        );
        let (_, high) = store
            .set_local_issue_order("2", Some(Priority::High), None)
            .unwrap();
        assert_eq!((high.priority, high.after.len()), (Priority::High, 1));
        let (_, freed) = store
            .set_local_issue_order("2", None, Some(Vec::new()))
            .unwrap();
        assert!(freed.after.is_empty());
        assert_eq!(
            store
                .set_local_issue_order("2", None, None)
                .unwrap_err()
                .code,
            Code::Invalid
        );
    }

    #[test]
    fn deleting_an_issue_frees_the_issues_that_followed_it() {
        let (_dir, mut store) = open();
        store
            .add_local_issue(new("/p", "first", Priority::Normal, &[]))
            .unwrap();
        store
            .add_local_issue(new("/p", "second", Priority::Normal, &["1"]))
            .unwrap();
        store
            .delete_local_issue(&store.local_issue_named("1").unwrap().1.id)
            .unwrap();
        assert!(store.local_issues().unwrap()[0].after.is_empty());
    }

    #[test]
    fn the_queue_takes_a_higher_priority_first_and_then_the_earlier_issue() {
        let (_dir, mut store) = open();
        let ids: Vec<_> = [
            ("low", Priority::Low),
            ("normal", Priority::Normal),
            ("high", Priority::High),
            ("normal too", Priority::Normal),
        ]
        .map(|(title, priority)| queue(&mut store, new("/p", title, priority, &[])))
        .into();
        let mut order = Vec::new();
        for _ in 0..4 {
            let claimed = store.claim_local_issues().unwrap();
            assert_eq!(claimed.len(), 1);
            order.push(claimed[0].title.clone());
            store.fail_local_issue(&claimed[0].id, "next").unwrap();
        }
        assert_eq!(order, ["high", "normal", "normal too", "low"]);
        drop(ids);
    }

    #[test]
    fn the_queue_holds_an_issue_until_the_issues_it_follows_are_done_or_closed() {
        let (_dir, mut store) = open();
        let first = queue(&mut store, new("/a", "first", Priority::Low, &[]));
        // A directory of its own, so only what it follows holds it back.
        let second = queue(&mut store, new("/b", "second", Priority::High, &["1"]));

        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(claimed.iter().map(|i| &i.id).collect::<Vec<_>>(), [&first]);
        store.fail_local_issue(&first, "agent unavailable").unwrap();
        assert!(store.claim_local_issues().unwrap().is_empty());

        store.close_local_issue(&first).unwrap();
        assert_eq!(
            store.local_issue_named(&first).unwrap().1.state,
            State::Closed
        );
        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(claimed.iter().map(|i| &i.id).collect::<Vec<_>>(), [&second]);
    }

    #[test]
    fn an_issue_held_back_does_not_hold_up_the_issues_behind_it_in_its_directory() {
        let (_dir, mut store) = open();
        let leader = queue(&mut store, new("/a", "leader", Priority::Normal, &[]));
        let held = queue(&mut store, new("/b", "held", Priority::High, &["1"]));
        let behind = queue(&mut store, new("/b", "behind", Priority::Low, &[]));

        let claimed = store.claim_local_issues().unwrap();
        let ids: Vec<_> = claimed.iter().map(|i| i.id.clone()).collect();
        assert_eq!(ids, [leader, behind]);
        assert_eq!(
            store.local_issue_named(&held).unwrap().1.state,
            State::Queued
        );
    }

    fn ids(store: &Store, issue: &str) -> Vec<String> {
        store.local_issue_named(issue).unwrap().1.after
    }

    fn follow(
        store: &mut Store,
        issue: &str,
        after: &[&str],
        expected: Option<&[&str]>,
    ) -> Result<(u64, LocalIssue)> {
        let list = |l: &[&str]| l.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        store.set_checked_local_issue_order(issue, None, Some(list(after)), expected.map(list))
    }

    #[test]
    fn predecessors_are_added_removed_in_part_and_cleared_all_at_once() {
        let (_dir, mut store) = open();
        for title in ["a", "b", "c", "d"] {
            store
                .add_local_issue(new("/p", title, Priority::Normal, &[]))
                .unwrap();
        }
        let id = |n: &str| store.local_issue_named(n).unwrap().1.id;
        let (a, b, c) = (id("1"), id("2"), id("3"));

        follow(&mut store, "4", &["1", "2", "3"], Some(&[])).unwrap();
        assert_eq!(ids(&store, "4"), [a.clone(), b.clone(), c.clone()]);
        follow(&mut store, "4", &["1", "3"], None).unwrap();
        assert_eq!(ids(&store, "4"), [a, c]);
        follow(&mut store, "4", &[], None).unwrap();
        assert!(ids(&store, "4").is_empty());
    }

    #[test]
    fn a_refused_change_of_predecessors_leaves_the_earlier_ones_and_the_priority() {
        let (_dir, mut store) = open();
        for title in ["a", "b", "c", "d"] {
            store
                .add_local_issue(new("/p", title, Priority::Normal, &[]))
                .unwrap();
        }
        follow(&mut store, "2", &["1"], None).unwrap();
        follow(&mut store, "3", &["2"], None).unwrap();
        follow(&mut store, "4", &["1"], None).unwrap();
        let before = ids(&store, "1");
        let kept = ids(&store, "4");

        // Indirect: 3 follows 2 follows 1.
        let error = store
            .set_checked_local_issue_order("1", Some(Priority::High), Some(vec!["3".into()]), None)
            .unwrap_err();
        assert_eq!(error.code, Code::Invalid);
        assert_eq!(
            error.message,
            "Issue #1 cannot follow #3: #3 already follows #1 (via #2)"
        );
        // Direct.
        let error = follow(&mut store, "1", &["2"], None).unwrap_err();
        assert_eq!(
            error.message,
            "Issue #1 cannot follow #2: #2 already follows #1"
        );
        // Self and missing are told apart from a cycle.
        let own = follow(&mut store, "4", &["4"], None).unwrap_err();
        assert_eq!(own.message, "Issue #4 cannot follow itself");
        let missing = follow(&mut store, "4", &["zz"], None).unwrap_err();
        assert_eq!(missing.code, Code::NotFound);
        // One good and one bad: none of it is saved.
        assert!(follow(&mut store, "4", &["2", "4"], None).is_err());

        let (_, one) = store.local_issue_named("1").unwrap();
        assert_eq!((one.after, one.priority), (before, Priority::Normal));
        assert_eq!(ids(&store, "4"), kept);
    }

    #[test]
    fn a_change_made_against_predecessors_changed_elsewhere_is_refused() {
        let (_dir, mut store) = open();
        for title in ["a", "b", "c"] {
            store
                .add_local_issue(new("/p", title, Priority::Normal, &[]))
                .unwrap();
        }
        let id = |store: &Store, n: &str| store.local_issue_named(n).unwrap().1.id;
        let (a, b) = (id(&store, "1"), id(&store, "2"));
        follow(&mut store, "3", &["1"], None).unwrap();

        // Somebody else added 2 after the list [1] was read.
        follow(&mut store, "3", &["1", "2"], None).unwrap();
        let error = follow(&mut store, "3", &[], Some(&[&a])).unwrap_err();
        assert_eq!(error.code, Code::Refused);
        assert_eq!(
            error.message,
            "Issue #3's predecessors were changed elsewhere; reload and try again"
        );
        let stale_priority = store
            .set_checked_local_issue_order(
                "3",
                Some(Priority::Low),
                Some(vec![]),
                Some(vec![a.clone()]),
            )
            .unwrap_err();
        assert_eq!(stale_priority.code, Code::Refused);
        let (_, kept) = store.local_issue_named("3").unwrap();
        assert_eq!((kept.after.len(), kept.priority), (2, Priority::Normal));

        // The same set in another order is the same list.
        follow(&mut store, "3", &["2"], Some(&[&b, &a])).unwrap();
        assert_eq!(ids(&store, "3"), [b]);
    }

    #[test]
    fn changing_predecessors_keeps_the_priority_and_the_request() {
        let (_dir, mut store) = open();
        store
            .add_local_issue(new("/p", "first", Priority::Normal, &[]))
            .unwrap();
        let mut second = new("/p", "second", Priority::High, &[]);
        second.body = "A request\nof two lines".into();
        store.add_local_issue(second).unwrap();

        follow(&mut store, "2", &["1"], Some(&[])).unwrap();
        let (_, saved) = store.local_issue_named("2").unwrap();
        assert_eq!(
            (saved.priority, saved.title.as_str(), saved.body.as_str()),
            (Priority::High, "second", "A request\nof two lines")
        );
    }

    #[test]
    fn changing_predecessors_starts_no_work_and_a_queued_issue_waits_by_them() {
        let (_dir, mut store) = open();
        let first = queue(&mut store, new("/a", "first", Priority::Normal, &[]));
        store
            .add_local_issue(new("/b", "second", Priority::Normal, &[]))
            .unwrap();
        let second = store.local_issue_named("2").unwrap().1.id;
        store.start_local_issue(&second).unwrap();

        follow(&mut store, "2", &["1"], None).unwrap();
        let all = store.local_issues().unwrap();
        let waiting = all[1].waiting_on(&all);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].id, first);
        assert_eq!(all[1].state, State::Queued);
        // Held back until the first is worked, though the queue is asked.
        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(claimed.iter().map(|i| &i.id).collect::<Vec<_>>(), [&first]);
        assert_eq!(store.local_issue_named("2").unwrap().1.state, State::Queued);

        // Freeing it only changes what it waits for: the edit itself starts
        // nothing, the queue may.
        follow(&mut store, "2", &[], None).unwrap();
        let all = store.local_issues().unwrap();
        assert!(all[1].waiting_on(&all).is_empty());
        assert_eq!(all[1].state, State::Queued);
        let claimed = store.claim_local_issues().unwrap();
        assert_eq!(claimed.iter().map(|i| &i.id).collect::<Vec<_>>(), [&second]);
    }
}
