//! What the work below a session comes to: the sessions it opened and the
//! tasks it queued, each with what is below it in turn, within fixed bounds.
//! Built from plain facts, so that it reads no store and runs no program.

use std::collections::{HashMap, HashSet};

use tsumugi_model::timeline::rollup::{Kind, Node, Rollup, Standing, Summary};
use tsumugi_model::timeline::{Entry, Status, Timeline};
use tsumugi_model::{LocalIssue, LocalIssueState, SessionCode, SessionId, State};

use crate::delegation::Session;

/// How many levels below the session shown the rollup goes.
pub const MAX_DEPTH: usize = 4;

/// How many finished children of one node are listed, the newest first.
pub const KEEP_FINISHED: usize = 8;

/// How a session that runs stands now, as the host lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub state: State,
    /// Whether its turn ended and it waits for the user's reply.
    pub awaiting_reply: bool,
    /// Its id as the host lists it, which a client opens.
    pub listed: String,
}

/// What the rollup is built from.
pub struct Facts<'a> {
    /// Every record, ended ones included.
    pub sessions: &'a [Session],
    /// Every issue, with its requester and leader.
    pub issues: &'a [LocalIssue],
    /// The sessions that run, by record.
    pub live: &'a HashMap<SessionId, Live>,
}

/// Check the same first level as the display without reading child journals.
pub fn has_work(root: SessionId, sessions: &[Session], issues: &[LocalIssue]) -> bool {
    let facts = Facts {
        sessions,
        issues,
        live: &HashMap::new(),
    };
    let mut builder = Builder {
        facts: &facts,
        timeline: &mut |_| Vec::new(),
        seen: HashSet::from([root.to_string()]),
        summary: Summary::default(),
    };
    !builder.candidates(root).is_empty()
}

/// What is below `root`; none when nothing is.
pub fn build(
    root: SessionId,
    facts: &Facts<'_>,
    timeline: &mut dyn FnMut(&SessionCode) -> Vec<Entry>,
) -> Option<Rollup> {
    let mut builder = Builder {
        facts,
        timeline,
        seen: HashSet::from([root.to_string()]),
        summary: Summary::default(),
    };
    let (nodes, cut) = builder.level(root, 1);
    (!nodes.is_empty() || cut > 0).then_some(Rollup {
        summary: builder.summary,
        nodes,
        cut,
    })
}

/// A session or task below another, before it is made a node.
struct Candidate<'a> {
    kind: Kind,
    issue: Option<&'a LocalIssue>,
    record: Option<&'a Session>,
}

impl Candidate<'_> {
    fn id(&self) -> String {
        match (self.issue, self.record) {
            (Some(issue), _) => issue.id.clone(),
            (None, Some(record)) => record.id.to_string(),
            (None, None) => String::new(),
        }
    }

    fn title(&self) -> String {
        match (self.issue, self.record) {
            (Some(issue), _) => issue.title.clone(),
            (None, Some(record)) => record.name.clone(),
            (None, None) => String::new(),
        }
    }
}

struct Builder<'a, 'b> {
    facts: &'b Facts<'a>,
    timeline: &'b mut dyn FnMut(&SessionCode) -> Vec<Entry>,
    /// What was reached already, by session record and by issue.
    seen: HashSet<String>,
    summary: Summary,
}

impl<'a> Builder<'a, '_> {
    fn record(&self, id: SessionId) -> Option<&'a Session> {
        self.facts.sessions.iter().find(|s| s.id == id)
    }

    /// `id` and the records it replaced when its session was brought back,
    /// which the sessions below it were opened or queued by.
    fn lineage(&self, id: SessionId) -> Vec<SessionId> {
        let mut ids = vec![id];
        let mut at = 0;
        while at < ids.len() {
            let replaced: Vec<SessionId> = self
                .facts
                .sessions
                .iter()
                .filter(|s| s.brought_back_by == Some(ids[at]) && !ids.contains(&s.id))
                .map(|s| s.id)
                .collect();
            ids.extend(replaced);
            at += 1;
        }
        ids
    }

    /// The tasks `of` queued, then the sessions it opened, each once.
    fn candidates(&mut self, of: SessionId) -> Vec<Candidate<'a>> {
        let mine = self.lineage(of);
        let mut found = Vec::new();
        for issue in self.facts.issues {
            let Some(requester) = &issue.requester else {
                continue;
            };
            // A task done or closed is settled and leaves the rollup; one that
            // failed or was cancelled stays, as it may want the user.
            if issue.hidden
                || matches!(issue.state, LocalIssueState::Done | LocalIssueState::Closed)
                || !(mine.contains(&requester.session)
                    || requester.holder.is_some_and(|h| mine.contains(&h)))
                || !self.seen.insert(issue.id.clone())
            {
                continue;
            }
            // The leader stands for the task, so it is not met again as a
            // session; a leader met already leaves the task without one.
            let record = issue
                .record
                .and_then(|id| self.record(id))
                .filter(|record| self.seen.insert(record.id.to_string()));
            found.push(Candidate {
                kind: Kind::Task,
                issue: Some(issue),
                record,
            });
        }
        for record in self.facts.sessions {
            // A session that ended is settled and leaves the rollup, as a
            // task done or closed does.
            if record.parent.is_some_and(|p| mine.contains(&p))
                && !record.ended
                && record.brought_back_by.is_none()
                && self.seen.insert(record.id.to_string())
            {
                found.push(Candidate {
                    kind: Kind::Session,
                    issue: None,
                    record: Some(record),
                });
            }
        }
        found
    }

    /// The nodes at `depth` below `of`, and how many finished ones were left
    /// out.
    fn level(&mut self, of: SessionId, depth: usize) -> (Vec<Node>, u32) {
        if depth > MAX_DEPTH {
            return (Vec::new(), 0);
        }
        let mut open = Vec::new();
        let mut finished = Vec::new();
        for candidate in self.candidates(of) {
            let standing = self.standing(&candidate);
            self.summary.count(standing);
            match standing.is_finished() {
                true => finished.push((candidate, standing)),
                false => open.push((candidate, standing)),
            }
        }
        // The newest first; those that ended at one time keep the order they
        // were found in, which is the order they were made in.
        finished.sort_by_key(|(c, _)| std::cmp::Reverse(ended_key(c)));
        let cut = finished.len().saturating_sub(KEEP_FINISHED) as u32;
        finished.truncate(KEEP_FINISHED);
        let nodes = open
            .into_iter()
            .chain(finished)
            .map(|(candidate, standing)| self.node(candidate, standing, depth))
            .collect();
        (nodes, cut)
    }

    fn node(&mut self, candidate: Candidate<'a>, standing: Standing, depth: usize) -> Node {
        let record = candidate.record;
        let entries = record.map_or_else(Vec::new, |r| (self.timeline)(&r.code));
        let timeline = Timeline::replay(&entries);
        let progress = match standing {
            Standing::Done => Some(100),
            _ => timeline
                .overall()
                .map(|shares| (shares.completed * 100.0).round().clamp(0.0, 100.0) as u8),
        };
        let (children, cut) = match record {
            Some(record) => self.level(record.id, depth + 1),
            None => (Vec::new(), 0),
        };
        Node {
            kind: candidate.kind,
            id: candidate.id(),
            title: candidate.title(),
            standing,
            progress,
            session: record
                .and_then(|r| self.facts.live.get(&r.id))
                .map(|live| live.listed.clone()),
            record: record.map(|r| r.id),
            code: record.map(|r| r.code.clone()),
            started_ms: record.map(|r| r.started_ms),
            ended_ms: standing
                .is_finished()
                .then(|| ended_at(record, &entries))
                .flatten(),
            entries,
            children,
            cut,
        }
    }

    /// How a candidate stands, reading its journal only when its session
    /// still goes on.
    fn standing(&mut self, candidate: &Candidate<'a>) -> Standing {
        if let Some(issue) = candidate.issue {
            match issue.state {
                LocalIssueState::Open | LocalIssueState::Queued => return Standing::Waiting,
                LocalIssueState::Done => return Standing::Done,
                LocalIssueState::Failed | LocalIssueState::Cancelled | LocalIssueState::Closed => {
                    return Standing::Failed;
                }
                LocalIssueState::Starting | LocalIssueState::Running | LocalIssueState::Waiting => {
                }
            }
        }
        let Some(record) = candidate.record else {
            // Started and not led yet.
            return match candidate.issue.map(|i| i.state) {
                Some(LocalIssueState::Waiting) => Standing::AwaitingUser,
                Some(LocalIssueState::Running) => Standing::Running,
                _ => Standing::Waiting,
            };
        };
        if record.ended {
            return Standing::Done;
        }
        let facts = self.facts;
        let Some(live) = facts.live.get(&record.id) else {
            return Standing::Waiting;
        };
        // A task still running is not finished by its leader's turn ending:
        // a leader waiting on its workers stands done or idle between turns.
        let leads_running_task = candidate.issue.is_some();
        let timeline = &mut self.timeline;
        let mut timeline = || Timeline::replay(&timeline(&record.code));
        match &live.state {
            State::Waiting(_) => Standing::AwaitingUser,
            State::Failed => Standing::Failed,
            State::Done | State::Idle if live.awaiting_reply => Standing::AwaitingUser,
            State::Done | State::Idle => {
                let trees = timeline().trees();
                if trees.iter().any(|t| t.status == Status::Blocked) {
                    Standing::Blocked
                } else if leads_running_task {
                    Standing::Running
                } else if trees.iter().all(|t| t.status == Status::Completed) {
                    Standing::Done
                } else {
                    Standing::Waiting
                }
            }
            State::Starting | State::Working | State::Background | State::Awaiting => {
                match timeline()
                    .trees()
                    .iter()
                    .any(|t| t.status == Status::Blocked)
                {
                    true => Standing::Blocked,
                    false => Standing::Running,
                }
            }
        }
    }
}

/// When a finished candidate ended, as far as it is known, to order the
/// finished ones by.
fn ended_key(candidate: &Candidate<'_>) -> u64 {
    candidate
        .record
        .map(|r| r.exit.as_ref().map_or(r.started_ms, |e| e.at_ms))
        .unwrap_or(0)
}

/// When a session ended: its program leaving, else its agent's last record.
fn ended_at(record: Option<&Session>, entries: &[Entry]) -> Option<u64> {
    let exit = record.and_then(|r| r.exit.as_ref()).map(|e| e.at_ms);
    exit.or_else(|| entries.iter().map(|e| e.at_ms).max())
}

#[cfg(test)]
mod tests;
