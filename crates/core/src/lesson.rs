//! The sheet a lesson candidate is reworded in and settled from. The window
//! keeps what is typed; the core keeps which candidate is shown and drops one
//! once it is settled.

use tsumugi_model::{EnvironmentId, Lesson};

use crate::actions::Action;
use crate::effect::Effect;
use crate::state::ViewState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonSheet {
    pub environment: EnvironmentId,
    pub lesson: Lesson,
}

pub(crate) fn open(state: &mut ViewState, environment: EnvironmentId, lesson: Lesson) {
    state.overlays.menu = None;
    state.overlays.lesson = Some(LessonSheet {
        environment,
        lesson,
    });
}

/// The candidate `id` of `environment` was approved or dismissed, here or
/// elsewhere: it leaves Catch Up, what is kept of it and its sheet.
pub(crate) fn settled(state: &mut ViewState, environment: &EnvironmentId, id: u64) -> Vec<Effect> {
    crate::catch_up::drop_lesson(state, environment, id);
    if state
        .overlays
        .lesson
        .as_ref()
        .is_some_and(|sheet| sheet.environment == *environment && sheet.lesson.id == id)
    {
        state.overlays.lesson = None;
    }
    Vec::new()
}

/// A key while the sheet is open: its fields and buttons take the rest.
pub(crate) fn act(state: &mut ViewState, action: Option<Action>) -> Vec<Effect> {
    if action == Some(Action::OverlayClose) {
        state.overlays.lesson = None;
    }
    Vec::new()
}
