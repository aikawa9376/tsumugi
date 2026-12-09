use std::collections::BTreeSet;

use crate::{Session, State, Tree, Wait};

/// A session that needs the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxItem {
    pub workspace: String,
    pub session: Session,
    /// What it waits on: a dialog's request; none for a turn that ended
    /// waiting for the user's reply.
    pub wait: Option<Wait>,
}

impl InboxItem {
    /// What it waits for, in words.
    pub fn words(&self) -> String {
        match &self.wait {
            Some(wait) => wait.to_string(),
            None => "waiting for your reply".into(),
        }
    }
}

/// Every session that needs the user, across all workspaces, in the order the
/// tree holds them: those waiting on a dialog, and those whose turn ended
/// waiting for the user's reply, as `replies` judge, none of a worker's, which
/// is reported to the session that opened it and none of one that rests.
pub fn inbox(tree: &Tree, replies: Option<&BTreeSet<String>>) -> Vec<InboxItem> {
    tree.sessions()
        .filter(|(_, s)| s.rest.is_none())
        .filter_map(|(workspace, s)| {
            let wait = match &s.state {
                State::Waiting(wait) => Some(wait.clone()),
                State::Done if replies.is_none_or(|r| r.contains(&s.id)) && !s.is_worker() => None,
                _ => return None,
            };
            Some(InboxItem {
                workspace: workspace.to_string(),
                session: s.clone(),
                wait,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionId;
    use crate::testing::{session, tree};

    #[test]
    fn lists_only_waiting_sessions_with_their_workspace() {
        let tree = tree()
            .session(session("busy").cwd("/api").working())
            .session(session("asks").cwd("/api").waiting(Wait::Permission))
            .session(session("other").cwd("/notes").waiting(Wait::Input))
            .build();
        let items = inbox(&tree, None);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].session.name, "asks");
        assert_eq!(items[0].workspace, "api");
        assert_eq!(items[0].wait, Some(Wait::Permission));
        assert_eq!(items[1].workspace, "notes");
    }

    #[test]
    fn lists_a_turn_that_ended_waiting_for_a_reply_and_not_one_that_reported() {
        let tree = tree()
            .session(session("asks").cwd("/api").state(State::Done))
            .session(session("reports").cwd("/api").state(State::Done))
            .build();
        let replies: BTreeSet<String> = ["asks".to_owned()].into();
        let items = inbox(&tree, Some(&replies));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].session.name, "asks");
        assert_eq!(items[0].wait, None);
        assert_eq!(items[0].words(), "waiting for your reply");
        // A host that does not judge leaves every turn that ended waiting.
        assert_eq!(inbox(&tree, None).len(), 2);
    }

    #[test]
    fn leaves_out_a_worker_s_turn_that_ended_and_a_session_that_rests() {
        let opener = SessionId::new();
        let tree = tree()
            .session(session("lead").cwd("/api").delegation(opener))
            .session(
                session("worker")
                    .cwd("/api")
                    .parent(opener)
                    .state(State::Done),
            )
            .session(
                session("asleep")
                    .cwd("/api")
                    .state(State::Done)
                    .rest(crate::Rest::Hibernated),
            )
            .session(
                session("gone")
                    .cwd("/api")
                    .waiting(Wait::Input)
                    .rest(crate::Rest::Exited),
            )
            .build();
        assert!(inbox(&tree, None).is_empty());
        // A worker's dialog still waits on the user.
        let tree = self::tree()
            .session(session("lead").cwd("/api").delegation(opener))
            .session(
                session("worker")
                    .cwd("/api")
                    .parent(opener)
                    .waiting(Wait::Input),
            )
            .build();
        assert_eq!(inbox(&tree, None).len(), 1);
    }
}
