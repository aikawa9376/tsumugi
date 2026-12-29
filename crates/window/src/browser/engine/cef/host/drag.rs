use super::*;

#[test]
fn only_local_files_in_an_external_drop_become_paths() {
    let drop = content(["file:///tmp/a%20b", "https://example.org/"], String::new());
    assert_eq!(drop.files, ["/tmp/a b"]);
    assert_eq!(drop.url, "https://example.org/");
}

use gtk::{TargetEntry, TargetFlags, gdk::DragAction};
use tsumugi_cef::{Content, Drag, Input};

#[derive(Default)]
pub(super) struct Source {
    data: RefCell<Option<Content>>,
    at: Cell<[i32; 2]>,
}

fn content<'a>(uris: impl IntoIterator<Item = &'a str>, text: String) -> Content {
    let mut data = Content {
        text,
        ..Default::default()
    };
    for uri in uris {
        if let Ok((file, None)) = gtk::glib::filename_from_uri(uri) {
            if let Ok(path) = file.into_os_string().into_string() {
                data.files.push(path)
            }
        } else if data.url.is_empty() && (uri.starts_with("https://") || uri.starts_with("http://"))
        {
            data.url = uri.into();
        }
    }
    data
}

fn targets(url: bool) -> Vec<TargetEntry> {
    let mut list = Vec::new();
    if url {
        list.push(TargetEntry::new("text/uri-list", TargetFlags::empty(), 1))
    }
    for name in ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain"] {
        list.push(TargetEntry::new(name, TargetFlags::empty(), 0))
    }
    list
}

pub(super) fn start(area: &gtk::DrawingArea, keys: &Keys, data: Content, at: [i32; 2]) {
    let list = gtk::TargetList::new(&targets(!data.url.is_empty()));
    keys.drag.at.set(at);
    keys.drag.data.replace(Some(data));
    if area
        .drag_begin_with_coordinates(&list, DragAction::COPY, 1, None, at[0], at[1])
        .is_none()
    {
        keys.drag.data.take();
        keys.input(Input::Drag(Drag::End(at, false)));
    }
}

pub(super) fn listen(area: &gtk::DrawingArea, keys: &Rc<Keys>) {
    let source = keys.clone();
    area.connect_drag_data_get(move |_, _, selection, info, _| {
        if let Some(data) = source.drag.data.borrow().as_ref() {
            if info == 1 {
                selection.set_uris(&[&data.url]);
            } else {
                selection.set_text(if data.text.is_empty() {
                    &data.url
                } else {
                    &data.text
                });
            }
        }
    });
    let source = keys.clone();
    area.connect_drag_end(move |_, context| {
        source.drag.data.take();
        source.input(Input::Drag(Drag::End(
            source.drag.at.get(),
            !context.selected_action().is_empty(),
        )));
    });
    area.drag_dest_set(gtk::DestDefaults::empty(), &targets(true), DragAction::COPY);
    let entered = Rc::new(Cell::new(false));
    let active = entered.clone();
    let target = keys.clone();
    area.connect_drag_motion(move |area, context, x, y, time| {
        if area.drag_dest_find_target(context, None).is_none() {
            return false;
        }
        context.drag_status(DragAction::COPY, time);
        if let Some(data) = target.drag.data.borrow().as_ref() {
            target.drag.at.set([x, y]);
            if !active.replace(true) {
                target.input(Input::Drag(Drag::Enter(data.clone(), [x, y])))
            }
            target.input(Input::Drag(Drag::Over([x, y])));
        }
        true
    });
    let active = entered.clone();
    let target = keys.clone();
    area.connect_drag_leave(move |_, _, _| {
        if active.replace(false) {
            target.input(Input::Drag(Drag::Leave))
        }
    });
    area.connect_drag_drop(move |area, context, _, _, time| {
        let Some(atom) = area.drag_dest_find_target(context, None) else {
            return false;
        };
        area.drag_get_data(context, &atom, time);
        true
    });
    let target = keys.clone();
    area.connect_drag_data_received(move |_, context, x, y, selection, _, time| {
        let data = target.drag.data.borrow().clone().unwrap_or_else(|| {
            content(
                selection.uris().iter().map(|s| s.as_str()),
                selection.text().map(|s| s.to_string()).unwrap_or_default(),
            )
        });
        let ok = data != Content::default();
        if ok {
            if !entered.replace(false) {
                target.input(Input::Drag(Drag::Enter(data, [x, y])))
            }
            target.input(Input::Drag(Drag::Over([x, y])));
            target.input(Input::Drag(Drag::Drop([x, y])));
        }
        context.drag_finish(ok, false, time);
    });
}
