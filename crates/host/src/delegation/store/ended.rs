//! What is kept of sessions that ended: the summary of one, and which of the
//! codes a conversation quotes are of one worth linking.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::params;
use tsumugi_model::SessionCode;
use tsumugi_model::SessionId;
use tsumugi_model::ended::{EndedIssue, WorkReport};
use tsumugi_model::timeline::Entry;

use super::{Code, Error, Result, Session, Store};

/// How long ago a session no work ties to the reader's may have started for
/// its code to be linked: codes read as ordinary words, so the more of them
/// are known, the more words turn into links.
const RECENT_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// An ended session as the store keeps it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kept {
    /// The newest record holding its code.
    pub record: Session,
    pub report: Option<WorkReport>,
    pub timeline: Vec<Entry>,
    pub issue: Option<EndedIssue>,
}

/// Whether `record` ran and is listed no more, neither running nor at rest.
fn is_over(record: &Session) -> bool {
    record.ended && record.rest.is_none() && record.brought_back_by.is_none()
}

impl Store {
    pub(crate) fn ended_session(&self, code: &SessionCode) -> Result<Kept> {
        let unknown = || Error::new(Code::NotFound, format!("no session has the code {code}"));
        let record = self.by_code(code)?.ok_or_else(unknown)?;
        if !is_over(&record) {
            return Err(Error::new(
                Code::Refused,
                format!("the session {code} has not ended"),
            ));
        }
        let records = self.session_records()?;
        // One brought back or resumed is another record under the same code.
        let lives: Vec<SessionId> = records
            .iter()
            .filter(|r| r.code == *code)
            .map(|r| r.id)
            .collect();
        Ok(Kept {
            report: self.work_report(&lives)?,
            timeline: self.timeline_of(code)?,
            issue: self.issue_worked(&records, &lives, &record)?,
            record,
        })
    }

    /// The last report any of `sessions` made of its work.
    fn work_report(&self, sessions: &[SessionId]) -> Result<Option<WorkReport>> {
        let mut query = self.connection.prepare_cached(
            "SELECT seq, sent_ms, body FROM messages WHERE sender = ?1 AND kind = 'worker' ORDER BY seq DESC",
        )?;
        let mut last: Option<(i64, WorkReport)> = None;
        for session in sessions {
            let mut rows = query.query(params![session.to_string()])?;
            while let Some(row) = rows.next()? {
                let (seq, at_ms, body): (i64, i64, String) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                let Some(report) = super::workers::read_report(&body, at_ms as u64) else {
                    continue;
                };
                if last.as_ref().is_none_or(|(newest, _)| seq > *newest) {
                    last = Some((seq, report));
                }
                break;
            }
        }
        Ok(last.map(|(_, report)| report))
    }

    /// The issue one of `lives` worked on, or else the one the nearest of the
    /// sessions that opened `record` did.
    fn issue_worked(
        &self,
        records: &[Session],
        lives: &[SessionId],
        record: &Session,
    ) -> Result<Option<EndedIssue>> {
        let issues = self.local_issue_records()?;
        let of = |id: &SessionId| {
            issues.iter().rev().find(|issue| {
                issue.record.as_ref() == Some(id)
                    || issue.attempts.iter().any(|a| a.record.as_ref() == Some(id))
            })
        };
        let parents: HashMap<SessionId, SessionId> = records
            .iter()
            .filter_map(|r| Some((r.id, r.parent?)))
            .collect();
        let mut opener = record.parent;
        let mut seen = HashSet::new();
        let mut found = lives.iter().rev().find_map(of);
        while let (None, Some(id)) = (found, opener) {
            if !seen.insert(id) {
                break;
            }
            found = of(&id);
            opener = parents.get(&id).copied();
        }
        Ok(found.map(|issue| EndedIssue {
            id: issue.id.clone(),
            number: issue.number,
            title: issue.title.clone(),
        }))
    }

    /// Those of `codes` that are of an ended session the reader of the
    /// conversation of `reader` may follow: one it worked with, or a recent
    /// one.
    pub(crate) fn ended_codes(
        &self,
        reader: Option<SessionId>,
        codes: &BTreeSet<SessionCode>,
        now_ms: u64,
    ) -> Result<BTreeSet<SessionCode>> {
        if codes.is_empty() {
            return Ok(BTreeSet::new());
        }
        let records = self.session_records()?;
        // Later records of a code take the place of earlier ones.
        let ended: HashMap<&SessionCode, &Session> = records
            .iter()
            .filter(|r| codes.contains(&r.code))
            .map(|r| (&r.code, r))
            .collect();
        let mut kept = BTreeSet::new();
        let mut related = None;
        for (code, record) in ended {
            if !is_over(record) {
                continue;
            }
            let recent = now_ms.saturating_sub(record.started_ms) <= RECENT_MS;
            if recent
                || match &related {
                    Some(related) => HashSet::contains(related, code),
                    None => related
                        .insert(self.worked_with(reader, &records)?)
                        .contains(code),
                }
            {
                kept.insert(code.clone());
            }
        }
        Ok(kept)
    }

    /// The codes of the sessions above `reader`, which opened it or queued
    /// the task it leads, and of those below it.
    fn worked_with(
        &self,
        reader: Option<SessionId>,
        records: &[Session],
    ) -> Result<HashSet<SessionCode>> {
        let codes: HashMap<SessionId, &SessionCode> =
            records.iter().map(|r| (r.id, &r.code)).collect();
        let Some(reader) = reader.and_then(|id| codes.get(&id).copied()) else {
            return Ok(HashSet::new());
        };
        let issues = self.local_issue_records()?;
        let mut links: Vec<(SessionId, SessionId)> = records
            .iter()
            .filter_map(|r| Some((r.parent?, r.id)))
            .collect();
        for kept in self.requesters()? {
            if let Some(issue) = issues.iter().find(|i| i.id == kept.issue) {
                let leaders = issue.record.into_iter();
                links.extend(
                    leaders
                        .chain(issue.attempts.iter().filter_map(|a| a.record))
                        .map(|leader| (kept.asker.session, leader)),
                );
            }
        }
        let (mut above, mut below) = (HashMap::new(), HashMap::new());
        for (from, to) in links {
            if let (Some(from), Some(to)) = (codes.get(&from), codes.get(&to)) {
                below.entry(*from).or_insert_with(Vec::new).push(*to);
                above.entry(*to).or_insert_with(Vec::new).push(*from);
            }
        }
        let mut found = HashSet::new();
        for links in [above, below] {
            let mut next = vec![reader];
            let mut seen = HashSet::new();
            while let Some(code) = next.pop() {
                if seen.insert(code) {
                    next.extend(links.get(code).into_iter().flatten());
                }
            }
            found.extend(seen.into_iter().cloned());
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{new, store};
    use super::*;
    use crate::delegation::store::NewSession;
    use crate::delegation::store::requesters::Asker;
    use crate::delegation::store::requesters::tests::queue;
    use tsumugi_model::Exit;

    const DAY: u64 = 24 * 60 * 60 * 1000;

    fn open(store: &mut Store, parent: Option<SessionId>, name: &str) -> SessionId {
        store.register(new(parent, name)).unwrap().0
    }

    fn queued(dir: &tempfile::TempDir, store: &mut Store, by: Option<&Asker>) -> String {
        store
            .connection
            .execute(
                "INSERT INTO projects (id, name) VALUES ('p1', 'Project')",
                [],
            )
            .unwrap();
        queue(dir, store, by)
    }

    fn code(store: &Store, id: SessionId) -> SessionCode {
        store.known(id).unwrap().code
    }

    #[test]
    fn the_summary_holds_the_report_the_timeline_the_exit_and_the_issue() {
        let (dir, mut store) = store();
        let leader = open(&mut store, None, "Leader");
        let worker = open(&mut store, Some(leader), "Worker");
        let issue = queued(&dir, &mut store, None);
        store.begin_local_issue(&issue).unwrap();
        store.attach_local_issue(&issue, leader).unwrap();
        store.supervise(worker).unwrap();
        store
            .report_done(
                worker,
                "succeeded",
                "Did it.\n\nAll of it",
                &["a.rs".into()],
            )
            .unwrap();
        let of = code(&store, worker);
        let entry = Entry {
            order: None,
            at_ms: 7,
            ops: Vec::new(),
        };
        store.record_timeline(&of, &entry).unwrap();
        let exit = Exit {
            at_ms: 9,
            tail: "boom".into(),
        };
        store.exit(worker, Some(exit.clone())).unwrap();
        assert_eq!(
            store.ended_session(&of).unwrap_err().code,
            Code::Refused,
            "one that exited is listed still"
        );
        store.let_go(worker).unwrap();

        let kept = store.ended_session(&of).unwrap();

        let report = kept.report.unwrap();
        assert!(report.succeeded);
        assert_eq!(report.summary, "Did it.\n\nAll of it");
        assert_eq!(report.files, ["a.rs"]);
        assert_eq!(kept.timeline, [entry]);
        assert_eq!(kept.record.exit, Some(exit));
        assert_eq!(kept.issue.unwrap().id, issue);
    }

    #[test]
    fn a_code_no_session_had_and_that_of_one_that_runs_are_refused() {
        let (_dir, mut store) = store();
        let running = open(&mut store, None, "running");

        let refused = store.ended_session(&code(&store, running)).unwrap_err();
        assert_eq!(refused.code, Code::Refused);
        let unknown = store.draw_code(SessionCode::random).unwrap();
        assert_eq!(
            store.ended_session(&unknown).unwrap_err().code,
            Code::NotFound
        );
    }

    #[test]
    fn ended_codes_are_of_related_or_recent_sessions_that_ended() {
        let (_dir, mut store) = store();
        let now = 100 * DAY;
        let leader = open(&mut store, None, "leader");
        let reader = open(&mut store, Some(leader), "reader");
        let below = open(&mut store, Some(reader), "below");
        let beside = open(&mut store, Some(leader), "beside");
        let running = open(&mut store, None, "running");
        let recent = store
            .register(NewSession {
                started_ms: now - 30 * DAY,
                ..new(None, "recent")
            })
            .unwrap()
            .0;
        let old = open(&mut store, None, "old");
        for id in [leader, below, beside, recent, old] {
            store.end(id).unwrap();
        }
        let of = |id| code(&store, id);
        let all = [leader, below, beside, running, recent, old, reader].map(of);
        let quoted = BTreeSet::from(all);

        assert_eq!(
            store.ended_codes(Some(reader), &quoted, now).unwrap(),
            BTreeSet::from([leader, below, recent].map(of))
        );
        assert_eq!(
            store.ended_codes(None, &quoted, now).unwrap(),
            BTreeSet::from([of(recent)])
        );
        assert!(
            store
                .ended_codes(Some(reader), &BTreeSet::new(), now)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_task_s_requester_and_leader_worked_together() {
        let (dir, mut store) = store();
        let asker = open(&mut store, None, "asker");
        let leader = open(&mut store, None, "leader");
        let by = Asker {
            session: asker,
            bot: None,
        };
        let issue = queued(&dir, &mut store, Some(&by));
        store.begin_local_issue(&issue).unwrap();
        store.attach_local_issue(&issue, leader).unwrap();
        let of = BTreeSet::from([code(&store, leader)]);
        store.end(leader).unwrap();

        assert_eq!(store.ended_codes(Some(asker), &of, 100 * DAY).unwrap(), of);
    }
}
