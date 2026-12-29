//! The other sheets: tasks, projects, bots, worktrees, resources, lessons
//! (#542).
use crate::part::Part;
// Its sheets arrive one by one.
#[allow(dead_code)]
pub(crate) mod parts;

#[derive(Default)]
struct Stage;

impl Part for Stage {}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
