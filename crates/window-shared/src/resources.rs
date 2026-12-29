//! What the resource sheet of either window asks of the work host.
use std::path::Path;
use tsumugi_protocol::Ask;

/// Keeps a path or an address, makes a memo, or describes anew the resource
/// of the id `editing`. A label or note left blank is none.
pub fn resource_ask(
    editing: Option<&str>,
    memo: bool,
    dir: &Path,
    target: &str,
    label: &str,
    note: &str,
) -> Ask {
    let said = |text: &str| Some(text.to_owned()).filter(|t| !t.trim().is_empty());
    let dir = dir.to_owned();
    match editing {
        Some(id) => Ask::DescribeResource {
            id: id.to_owned(),
            label: said(label),
            note: said(note),
        },
        None if memo => Ask::KeepMemo {
            dir,
            title: label.to_owned(),
            note: said(note),
        },
        None => Ask::KeepResource {
            dir,
            target: target.to_owned(),
            label: said(label),
            note: said(note),
        },
    }
}
