use crate::{pane_router::Pane, terminal::Viewer};

pub fn pane() -> Box<dyn Pane> {
    Box::<Viewer>::default()
}
