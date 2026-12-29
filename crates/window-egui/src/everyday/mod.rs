//! The everyday actions beside the content: notifications, zoom, the floating
//! terminal, attachments (#564).
use crate::part::Part;

#[derive(Default)]
struct Stage;

impl Part for Stage {}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}
