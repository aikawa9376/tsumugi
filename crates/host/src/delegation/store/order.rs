//! What an issue is to be worked before or after: its priority, and the
//! issues it follows.

use std::collections::HashMap;

use rusqlite::params;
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
        let (number, id) = self.apply_local_issue_order(selector, priority, after)?;
        Ok((number, self.local_issue_named(&id)?.1))
    }

    /// Save the order for callers that only need to know whether it was written.
    pub(crate) fn apply_local_issue_order(
        &mut self,
        selector: &str,
        priority: Option<Priority>,
        after: Option<Vec<String>>,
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
        let transaction = self.connection.transaction()?;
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
        if let Some(after) = &after {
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
    /// must exist, and none may lead back to `issue`, since two issues each
    /// waiting for the other would never be worked.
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
        if let Some(issue) = issue {
            let edges = self.followed_by_all()?;
            let mut pending = ids.clone();
            let mut seen: Vec<&str> = Vec::new();
            while let Some(next) = pending.pop() {
                if next == issue {
                    return Err(Error::new(
                        Code::Invalid,
                        "An issue cannot follow one that already follows it",
                    ));
                }
                if let Some((id, _)) = edges.get_key_value(&next)
                    && !seen.contains(&id.as_str())
                {
                    seen.push(id);
                    pending.extend(edges[id].iter().cloned());
                }
            }
        }
        Ok(ids)
    }

    /// Every issue with the ids of the issues it follows, in the order they
    /// were chosen.
    pub(super) fn followed_by_all(&self) -> Result<HashMap<String, Vec<String>>> {
        let mut query = self
            .connection
            .prepare("SELECT issue, after FROM issue_after ORDER BY rowid")?;
        let mut all: HashMap<String, Vec<String>> = HashMap::new();
        for row in query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (issue, after) = row?;
            all.entry(issue).or_default().push(after);
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use tsumugi_model::{LocalIssueState as State, NewLocalIssue, Priority};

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
}
