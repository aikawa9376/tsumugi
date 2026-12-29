use crate::pane_router::Pane;

pub fn pane() -> Box<dyn Pane> {
    Box::<crate::conversation::Pane>::default()
}
