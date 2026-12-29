use crate::pane_router::Pane;

pub fn pane() -> Box<dyn Pane> {
    Box::<crate::review::Pane>::default()
}
