use super::*;
use gtk::{ButtonsType, DialogFlags, ResponseType, gdk};
use tsumugi_cef::{Input, Reply, Surface};

pub(super) fn show(area: &gtk::DrawingArea, keys: &Rc<Keys>, event: Surface) {
    let Some((link, page)) = keys.page.borrow().clone() else {
        return;
    };
    let respond = move |id, reply| {
        if let Some(link) = link.upgrade() {
            link.ask(&Ask::Input {
                page,
                event: Input::Reply { id, reply },
            });
        }
    };
    let parent = area
        .toplevel()
        .and_then(|w| w.downcast::<gtk::Window>().ok());
    match event {
        Surface::Script {
            id,
            origin,
            message,
            alert,
            prompt,
        } => {
            let dialog = gtk::MessageDialog::new(
                parent.as_ref(),
                DialogFlags::MODAL | DialogFlags::DESTROY_WITH_PARENT,
                gtk::MessageType::Question,
                if alert {
                    ButtonsType::Ok
                } else {
                    ButtonsType::OkCancel
                },
                &message,
            );
            dialog.set_title(&origin);
            let field = prompt.map(|text| {
                let field = gtk::Entry::new();
                field.set_text(&text);
                field.set_activates_default(true);
                dialog.content_area().add(&field);
                field
            });
            dialog.set_default_response(ResponseType::Ok);
            dialog.connect_response(move |dialog, response| {
                respond(
                    id,
                    Reply::Text((response == ResponseType::Ok).then(|| {
                        field
                            .as_ref()
                            .map(|f| f.text().to_string())
                            .unwrap_or_default()
                    })),
                );
                // SAFETY: this is the last use of our private dialog.
                unsafe { dialog.destroy() }
            });
            dialog.show_all();
        }
        Surface::Files {
            id,
            title,
            default,
            folder,
            save,
            multiple,
            filters,
        } => {
            use gtk::FileChooserAction;
            let action = if save {
                FileChooserAction::Save
            } else if folder {
                FileChooserAction::SelectFolder
            } else {
                FileChooserAction::Open
            };
            let dialog = gtk::FileChooserDialog::with_buttons(
                Some(&title),
                parent.as_ref(),
                action,
                &[
                    ("Cancel", ResponseType::Cancel),
                    (if save { "Save" } else { "Open" }, ResponseType::Accept),
                ],
            );
            dialog.set_modal(true);
            dialog.set_destroy_with_parent(true);
            dialog.set_select_multiple(multiple);
            if !filters.is_empty() && !folder {
                let accepted = gtk::FileFilter::new();
                accepted.set_name(Some(&filters.join(", ")));
                for filter in filters {
                    if let Some(glob) = pattern(&filter) {
                        accepted.add_pattern(&glob)
                    } else {
                        accepted.add_mime_type(&filter)
                    }
                }
                dialog.add_filter(accepted);
                let all = gtk::FileFilter::new();
                all.set_name(Some("All files"));
                all.add_pattern("*");
                dialog.add_filter(all);
            }
            if save {
                dialog.set_do_overwrite_confirmation(true);
                if let Some(name) = std::path::Path::new(&default).file_name() {
                    dialog.set_current_name(&name.to_string_lossy())
                }
            }
            dialog.connect_response(move |dialog, response| {
                let files = if response == ResponseType::Accept {
                    dialog
                        .filenames()
                        .into_iter()
                        .filter_map(|path| path.into_os_string().into_string().ok())
                        .collect()
                } else {
                    Vec::new()
                };
                respond(id, Reply::Files(files));
                // SAFETY: this is the last use of our private dialog.
                unsafe { dialog.destroy() }
            });
            dialog.show();
        }
        Surface::Menu {
            id,
            at: [x, y],
            items,
        } => {
            let Some(window) = area.window().filter(|_| !items.is_empty()) else {
                return respond(id, Reply::Command(None));
            };
            let trigger = keys.menu_trigger.take();
            let menu = gtk::Menu::new();
            menu.set_attach_widget(Some(area));
            let choice = Rc::new(Cell::new(None));
            for (command, text, enabled) in items {
                if text.is_empty() {
                    menu.append(&gtk::SeparatorMenuItem::new());
                    continue;
                }
                let item = gtk::MenuItem::with_label(&text.replace('&', ""));
                item.set_sensitive(enabled);
                let chosen = choice.clone();
                item.connect_activate(move |_| chosen.set(Some(command)));
                menu.append(&item);
            }
            let keys = keys.clone();
            menu.connect_selection_done(move |menu| {
                match choice.get() {
                    Some(112 | 113) => keys.copy_selection(),
                    Some(114 | 115) => {
                        choice.set(None);
                        keys.paste();
                    }
                    _ => {}
                }
                respond(id, Reply::Command(choice.get()));
                menu.detach();
            });
            menu.show_all();
            menu.popup_at_rect(
                &window,
                &gdk::Rectangle::new(x, y, 1, 1),
                gdk::Gravity::SouthWest,
                gdk::Gravity::NorthWest,
                trigger.as_ref(),
            );
        }
        _ => unreachable!(),
    }
}

#[test]
fn file_filters_distinguish_mime_types_from_extensions() {
    assert_eq!(pattern(".pdf"), Some("*.pdf".into()));
    assert_eq!(pattern("image/*"), None);
    assert_eq!(pattern("*.txt"), Some("*.txt".into()));
}

fn pattern(filter: &str) -> Option<String> {
    if filter.starts_with('.') {
        Some(format!("*{filter}"))
    } else if filter.contains('/') {
        None
    } else {
        Some(filter.into())
    }
}
