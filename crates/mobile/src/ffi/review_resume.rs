//! What the Review page calls to resume a guided review. Each method sends at
//! most one ask on the selected session's review route, checks that the route
//! is still the live one, and leaves every verdict to `review_resume`, which
//! the screen only draws. Only `review_move_to` and `review_confirm` write,
//! and each only on the user's own action.

use super::*;
use crate::manage::{Reached, reached_change, reached_read};
use crate::review::range_of;
use crate::review_resume::{
    self as resume, Begin, ReviewConfirmOutcome, ReviewHistoryOutcome, ReviewMoveOutcome,
    ReviewNavigation, ReviewResumeOutcome, ReviewSinceOutcome,
};
use link::manage::Sent;
use tsumugi_protocol::{MobileReviewRead, ReviewRange as WireRange, ReviewScope};

impl Phone {
    /// Send `ask` on the review route of `session`, and whether that route is
    /// still the one afterwards.
    fn send_review(
        &self,
        watch: &WorkWatch,
        generation: &str,
        session: &str,
        ask: Ask,
    ) -> (Sent, bool) {
        let Some(route) = watch.review_route(generation, session) else {
            return (
                Sent::Unsent("The selected session's review is unavailable".into()),
                false,
            );
        };
        let current = || {
            watch
                .review_route(generation, session)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        let sent = self.runtime.block_on(link::review::resume(
            &route.remote,
            &route.identity,
            ask,
            current,
        ));
        (sent, current())
    }

    fn read_review(
        &self,
        watch: &WorkWatch,
        generation: &str,
        session: &str,
        read: MobileReviewRead,
        range: WireRange,
    ) -> Reached {
        let ask = Ask::ReadMobileReview {
            session: session.to_owned(),
            read,
            range,
        };
        let (sent, current) = self.send_review(watch, generation, session, ask);
        reached_read(sent, current)
    }
}

#[uniffi::export]
impl Phone {
    /// Where the shared guided review was left. Reads only; asked when the
    /// review opens, after `review_overview`, never to move anything.
    /// `Unsupported` means the work host does not keep positions, and the
    /// review reads as before.
    #[uniffi::method(default(uncommitted_only = false))]
    pub fn review_resume(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        uncommitted_only: bool,
    ) -> ReviewResumeOutcome {
        let reached = self.read_review(
            &watch,
            &generation,
            &session,
            MobileReviewRead::Resume,
            range_of(uncommitted_only),
        );
        watch.manage(&generation, |m| m.review.finish_read(&session, reached))
    }

    /// The user went to `to` in the guide shown by the last `review_overview`:
    /// the one navigation that writes. A move is made from the position last
    /// read and one at a time; a navigation made while another is on its way
    /// is sent after it. `target` is the change the review shows.
    pub fn review_move_to(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        target: ReviewTarget,
        to: ReviewNavigation,
    ) -> ReviewMoveOutcome {
        let scope: ReviewScope = target.into();
        let begun = watch.manage(&generation, |m| m.review.begin_move(&session, &scope, &to));
        let mut ask = match begun {
            Begin::Send(ask) => ask,
            Begin::Done(outcome) => return outcome,
        };
        loop {
            let (sent, _) = self.send_review(&watch, &generation, &session, ask);
            let moved = watch.manage(&generation, |m| {
                m.review.finish_move(&session, &scope, reached_change(sent))
            });
            match moved.next {
                Some(next) => ask = next,
                None => return moved.outcome,
            }
        }
    }

    /// What changed since the review point the user confirmed. Reads only.
    #[uniffi::method(default(uncommitted_only = false))]
    pub fn review_since(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        uncommitted_only: bool,
    ) -> ReviewSinceOutcome {
        let reached = self.read_review(
            &watch,
            &generation,
            &session,
            MobileReviewRead::Since,
            range_of(uncommitted_only),
        );
        resume::finish_since(reached)
    }

    /// "Reviewed up to here": confirm the change as the list the user was
    /// shown described it, by that list's `token`. A change that moved since
    /// is refused and shown as it stands.
    pub fn review_confirm(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        target: ReviewTarget,
        token: String,
    ) -> ReviewConfirmOutcome {
        let ask = resume::confirm_ask(target.into(), token);
        let (sent, _) = self.send_review(&watch, &generation, &session, ask);
        resume::finish_confirm(reached_change(sent))
    }

    /// The comments of the change with the lines around them as they were and
    /// as they read now. Reads only, and moves, resolves and rebinds nothing.
    #[uniffi::method(default(uncommitted_only = false))]
    pub fn review_comment_history(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        uncommitted_only: bool,
    ) -> ReviewHistoryOutcome {
        let reached = self.read_review(
            &watch,
            &generation,
            &session,
            MobileReviewRead::Comments,
            range_of(uncommitted_only),
        );
        resume::finish_history(reached)
    }
}
