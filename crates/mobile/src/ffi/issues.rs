use super::*;

#[uniffi::export]
impl Phone {
    /// Save an issue for a project or a directory the board lists, through
    /// the view the user acted on. Called off the main thread.
    pub fn create_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        issue: NewIssue,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_issue(&generation, &issue) else {
            return IssueOutcome::NotSaved {
                why: "the group or connection changed before saving".into(),
            };
        };
        let request = {
            let state = watch.state.lock().unwrap();
            let Some(live) = state.live.as_ref() else {
                return IssueOutcome::NotSaved {
                    why: "the connection was lost before saving".into(),
                };
            };
            match issue.request(&live.board) {
                Ok(request) => request,
                Err(why) => return IssueOutcome::NotSaved { why },
            }
        };
        let mut outcome = self.runtime.block_on(link::create_issue(
            &route.remote,
            &route.identity,
            request,
            &issue.images,
            &issue.files,
            || {
                watch
                    .route_for_issue(&generation, &issue)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Change the words of an issue the board lists as open, through the view
    /// the user acted on. Called off the main thread.
    pub fn edit_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        change: IssueChange,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_edit(&generation, &change.id) else {
            return IssueOutcome::NotSaved {
                why: "the issue or connection changed before saving".into(),
            };
        };
        let title = {
            let state = watch.state.lock().unwrap();
            let Some(live) = state.live.as_ref() else {
                return IssueOutcome::NotSaved {
                    why: "the connection was lost before saving".into(),
                };
            };
            match change.request(&live.board) {
                Ok(title) => title,
                Err(why) => return IssueOutcome::NotSaved { why },
            }
        };
        let mut outcome = self.runtime.block_on(link::edit_issue(
            &route.remote,
            &route.identity,
            &change.id,
            title,
            change.body.clone(),
            &change.images,
            &change.files,
            || {
                watch
                    .route_for_edit(&generation, &change.id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Take an issue the board lists off the lists, through the view the user
    /// acted on. Called off the main thread.
    pub fn hide_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_hide(&generation, &id) else {
            return IssueOutcome::NotSaved {
                why: "the issue is at work, or it or the connection changed".into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::hide_issue(
            &route.remote,
            &route.identity,
            &id,
            true,
            || {
                watch
                    .route_for_hide(&generation, &id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Give an issue the board lists a priority, in any state, through the
    /// view the user acted on. What it follows is left as it is. Called off the
    /// main thread.
    pub fn order_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        priority: crate::issues::IssuePriority,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_order(&generation, &id) else {
            return IssueOutcome::NotSaved {
                why: "the issue is no longer listed, or the connection changed".into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::order_issue(
            &route.remote,
            &route.identity,
            &id,
            priority,
            || {
                watch
                    .route_for_order(&generation, &id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Replace the issues a listed issue follows with `after`, ids, checked
    /// against `expected_after`, the ids the person was looking at, through the
    /// view the user acted on. Both come from a [`crate::issues::PredecessorDraft`].
    /// The work host refuses it, saving nothing, when the list was changed
    /// elsewhere meanwhile, or would make a cycle. Called off the main thread.
    pub fn set_predecessors(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        after: Vec<String>,
        expected_after: Vec<String>,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_order(&generation, &id) else {
            return IssueOutcome::NotSaved {
                why: "the issue is no longer listed, or the connection changed".into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::set_predecessors(
            &route.remote,
            &route.identity,
            &id,
            after,
            expected_after,
            || {
                watch
                    .route_for_order(&generation, &id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }

    /// Move an issue the board lists to the state chosen in its State menu,
    /// through the view the user acted on. Called off the main thread.
    pub fn move_issue(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        id: String,
        to: crate::issues::IssueMove,
    ) -> IssueOutcome {
        let Some(route) = watch.route_for_move(&generation, &id, to) else {
            return IssueOutcome::NotSaved {
                why: "the issue is at work or in another state now, or the connection changed"
                    .into(),
            };
        };
        let mut outcome = self.runtime.block_on(link::move_issue(
            &route.remote,
            &route.identity,
            &id,
            to,
            || {
                watch
                    .route_for_move(&generation, &id, to)
                    .is_some_and(|live| Arc::ptr_eq(&live, &route))
            },
        ));
        mark_bridge(&mut outcome, &route);
        outcome.into()
    }
}
