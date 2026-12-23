//! What the input field calls to have dictated words corrected.

use super::*;
use crate::manage::{self, Reached, reached_change};
use crate::voice_input::{VoiceInputOutcome, finish};

#[uniffi::export]
impl Phone {
    /// Have the work machine correct `raw_text`, dictated to `session` a
    /// stretch of speech to a line after `existing_text`. Called off the main
    /// thread, which it may hold for most of a minute; nothing is sent to the
    /// session.
    pub fn refine_voice_input(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        raw_text: String,
        existing_text: String,
    ) -> VoiceInputOutcome {
        let Some(route) = watch.live_route(&generation) else {
            return finish(Reached::Failed(manage::DISCONNECTED.into()));
        };
        let current = || {
            watch
                .live_route(&generation)
                .is_some_and(|live| Arc::ptr_eq(&live, &route))
        };
        let ask = Ask::RefineVoiceInput {
            session,
            raw_text,
            existing_text,
        };
        let sent = self.runtime.block_on(link::voice_input::refine(
            &route.remote,
            &route.identity,
            ask,
            current,
        ));
        // The words are true whichever route is live by now.
        finish(reached_change(sent))
    }
}
