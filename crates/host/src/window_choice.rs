use crate::work::WindowId;

/// A legacy connection cannot distinguish a desktop from a phone.
pub(crate) fn choose(windows: impl Iterator<Item = (WindowId, Option<bool>)>) -> Option<WindowId> {
    windows
        .filter_map(|(id, carries)| match carries {
            Some(true) => Some((0, id)),
            None => Some((1, id)),
            Some(false) => None,
        })
        .min()
        .map(|(_, id)| id)
}

#[test]
fn the_oldest_desktop_carries_the_command_regardless_of_iteration_order() {
    let windows = [7, 3, 5].into_iter().map(|n| (WindowId(n), Some(true)));
    assert_eq!(choose(windows), Some(WindowId(3)));
}
