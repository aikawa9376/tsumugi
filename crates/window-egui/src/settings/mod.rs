//! The settings (#542).
use crate::part::Part;

#[derive(Default)]
struct Stage;

impl Part for Stage {}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
