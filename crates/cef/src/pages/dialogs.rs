use super::*;

#[test]
fn page_cursors_have_gtk_names() {
    assert_eq!(cursor(CursorType::HAND), "pointer");
    assert_eq!(cursor(CursorType::IBEAM), "text");
    assert_eq!(cursor(CursorType::POINTER), "default");
}

#[test]
fn page_zoom_is_only_taken_with_control() {
    assert!(zoom(187, 0).is_none());
    assert_eq!(zoom(187, 6), Some(ZoomCommand::IN));
    assert_eq!(zoom(48, 4), Some(ZoomCommand::RESET));
}

use tsumugi_cef::{Reply, Surface};
pub(super) fn cursor(kind: CursorType) -> &'static str {
    match kind {
        CursorType::HAND => "pointer",
        CursorType::IBEAM => "text",
        CursorType::CROSS => "crosshair",
        CursorType::WAIT => "wait",
        CursorType::PROGRESS => "progress",
        CursorType::HELP => "help",
        CursorType::GRAB => "grab",
        CursorType::GRABBING => "grabbing",
        CursorType::MOVE => "move",
        CursorType::COPY => "copy",
        CursorType::NONE => "none",
        CursorType::NOTALLOWED | CursorType::NODROP => "not-allowed",
        CursorType::NORTHRESIZE
        | CursorType::SOUTHRESIZE
        | CursorType::NORTHSOUTHRESIZE
        | CursorType::ROWRESIZE => "ns-resize",
        CursorType::WESTRESIZE
        | CursorType::EASTRESIZE
        | CursorType::EASTWESTRESIZE
        | CursorType::COLUMNRESIZE => "ew-resize",
        CursorType::NORTHEASTRESIZE
        | CursorType::SOUTHWESTRESIZE
        | CursorType::NORTHEASTSOUTHWESTRESIZE => "nesw-resize",
        CursorType::NORTHWESTRESIZE
        | CursorType::SOUTHEASTRESIZE
        | CursorType::NORTHWESTSOUTHEASTRESIZE => "nwse-resize",
        CursorType::ZOOMIN => "zoom-in",
        CursorType::ZOOMOUT => "zoom-out",
        CursorType::VERTICALTEXT => "vertical-text",
        _ => "default",
    }
}

pub(super) fn zoom(code: i32, modifiers: u32) -> Option<ZoomCommand> {
    if modifiers & (4 | 8 | 128) != 4 {
        return None;
    }
    match code {
        187 | 107 => Some(ZoomCommand::IN),
        189 | 109 => Some(ZoomCommand::OUT),
        48 | 96 => Some(ZoomCommand::RESET),
        _ => None,
    }
}

pub(super) enum Pending {
    Script(JsdialogCallback),
    Files(FileDialogCallback),
    Menu(RunContextMenuCallback),
}

impl Own {
    fn dialog(&self, pending: Pending, event: impl FnOnce(u64) -> Surface) -> i32 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if self.with(|p| p.dialogs.insert(id, pending)).is_none() {
            return 0;
        }
        self.surface(event(id));
        1
    }

    pub(super) fn reply(&self, id: u64, reply: Reply) {
        let Some(pending) = self.with(|p| p.dialogs.remove(&id)).flatten() else {
            return;
        };
        match (pending, reply) {
            (Pending::Script(cb), Reply::Text(Some(text))) => {
                cb.cont(1, Some(&CefString::from(text.as_str())))
            }
            (Pending::Script(cb), _) => cb.cont(0, None),
            (Pending::Files(cb), Reply::Files(paths)) if !paths.is_empty() => {
                let mut list = CefStringList::new();
                for path in paths {
                    list.append(&path);
                }
                cb.cont(Some(&mut list))
            }
            (Pending::Files(cb), _) => cb.cancel(),
            (Pending::Menu(cb), Reply::Command(Some(command))) => {
                cb.cont(command, EventFlags::default())
            }
            (Pending::Menu(cb), _) => cb.cancel(),
        }
    }
}

fn string(value: Option<&CefString>) -> String {
    value.map(CefString::to_string).unwrap_or_default()
}

wrap_jsdialog_handler! {
    pub(super) struct Script {
        own: Own,
    }
    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin: Option<&CefString>,
            kind: JsdialogType,
            message: Option<&CefString>,
            default: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress: Option<&mut i32>,
        ) -> i32 {
            let Some(cb) = callback else { return 0 };
            self.own
                .dialog(Pending::Script(cb.clone()), |id| Surface::Script {
                    id,
                    origin: string(origin),
                    message: string(message),
                    alert: kind == JsdialogType::ALERT,
                    prompt: (kind == JsdialogType::PROMPT).then(|| string(default)),
                })
        }
        fn on_before_unload_dialog(
            &self,
            browser: Option<&mut Browser>,
            message: Option<&CefString>,
            _reload: i32,
            callback: Option<&mut JsdialogCallback>,
        ) -> i32 {
            let Some(cb) = callback else { return 0 };
            let origin = browser.and_then(|b| b.main_frame())
                .map(|frame| CefString::from(&frame.url()).to_string())
                .unwrap_or_default();
            self.own.dialog(Pending::Script(cb.clone()), |id| Surface::Script {
                id, origin, message: string(message), alert: false, prompt: None,
            })
        }

        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            self.own
                .with(|p| p.dialogs.retain(|_, v| !matches!(v, Pending::Script(_))));
        }
    }
}

wrap_dialog_handler! {
    pub(super) struct Files {
        own: Own,
    }
    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            mode: FileDialogMode,
            title: Option<&CefString>,
            default: Option<&CefString>,
            filters: Option<&mut CefStringList>,
            _extensions: Option<&mut CefStringList>,
            _descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> i32 {
            let Some(cb) = callback else { return 0 };
            self.own
                .dialog(Pending::Files(cb.clone()), |id| Surface::Files {
                    id,
                    title: string(title),
                    default: string(default),
                    folder: mode == FileDialogMode::OPEN_FOLDER,
                    save: mode == FileDialogMode::SAVE,
                    multiple: mode == FileDialogMode::OPEN_MULTIPLE,
                    filters: filters.map_or_else(Vec::new, |filters| {
                        // IntoIterator consumes a mutable list. Borrow CEF's list
                        // only for the duration of this callback.
                        let raw: *mut sys::_cef_string_list_t = filters.into();
                        CefStringList::from(raw).into_iter().collect()
                    }),
                })
        }
    }
}

wrap_context_menu_handler! {
    pub(super) struct Menu {
        own: Own,
    }
    impl ContextMenuHandler {
        fn run_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> i32 {
            let (Some(params), Some(model), Some(cb)) = (params, model, callback) else {
                return 0;
            };
            let items = (0..model.count())
                .filter(|&i| model.is_visible_at(i) != 0)
                .map(|i| {
                    (
                        model.command_id_at(i),
                        CefString::from(&model.label_at(i)).to_string(),
                        model.is_enabled_at(i) != 0,
                    )
                })
                .collect();
            self.own
                .dialog(Pending::Menu(cb.clone()), |id| Surface::Menu {
                    id,
                    at: [params.xcoord(), params.ycoord()],
                    items,
                })
        }
    }
}
