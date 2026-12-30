use eframe::egui::{
    self, Key, TextEdit,
    text::{CCursor, CCursorRange},
};
use tsumugi_core::{
    msg::Msg,
    overlay::{
        naming::{Kind, Naming},
        rename::Rename,
    },
    sidebar::Panel,
};

pub fn find() -> egui::Id {
    egui::Id::unique("sidebar-find")
}
pub fn rename_id() -> egui::Id {
    egui::Id::unique("session-name")
}
pub fn naming_id() -> egui::Id {
    egui::Id::unique("tree-naming")
}

fn field_width(room: f32) -> f32 {
    (room - 52.).max(24.)
}

pub fn show(ui: &mut egui::Ui, draw: &mut super::Draw<'_>) {
    let view = &draw.state.view;
    let out = &mut *draw.out;
    let tree = view.sidebar.panel == Panel::Tree;
    let (on, mut text) = if tree {
        (view.tree.filtering, view.tree.filter.clone())
    } else {
        (view.sidebar.filtering, view.sidebar.filter.clone())
    };
    let set = |text| {
        if tree {
            Msg::TreeFilter(text)
        } else {
            Msg::SidebarFilter(text)
        }
    };
    let focus = |on| {
        if tree {
            Msg::TreeFiltering(on)
        } else {
            Msg::SidebarFiltering(on)
        }
    };
    let width = field_width(ui.available_width());
    let response = ui.add(
        TextEdit::singleline(&mut text)
            .id(find())
            .hint_text(
                egui::RichText::new("Find")
                    .font(egui::FontId::proportional(12.))
                    .color(draw.theme.var("--text-3")),
            )
            .font(egui::FontId::monospace(13.))
            .frame(
                egui::Frame::NONE
                    .inner_margin(egui::Margin {
                        left: 28,
                        right: 9,
                        top: 5,
                        bottom: 4,
                    })
                    .fill(draw.theme.var("--raised"))
                    .corner_radius(6.)
                    .stroke((
                        1.,
                        if on {
                            draw.theme.var("--line-strong")
                        } else {
                            egui::Color32::TRANSPARENT
                        },
                    )),
            )
            .desired_width(width),
    );
    draw.pictures.icon(
        ui,
        tsumugi_core::icons::Icon::Filter,
        egui::Rect::from_center_size(
            response.rect.left_center() + egui::vec2(15., 0.),
            egui::vec2(13., 13.),
        ),
        draw.theme.var("--text-3"),
    );
    crate::a11y::field(&response, "Filter sidebar");
    if response.gained_focus() && !on {
        out.push(Msg::SidebarPanel(view.sidebar.panel));
        out.push(focus(true));
    }
    if response.changed() {
        out.push(set(text));
    }
    if on {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            response.surrender_focus();
            out.push(set(String::new()));
            out.push(focus(false));
        } else if response.lost_focus() || ui.input(|i| i.key_pressed(Key::Enter)) {
            response.surrender_focus();
            out.push(focus(false));
        } else if !response.has_focus() {
            response.request_focus();
        }
    }
}

pub fn rename(ui: &mut egui::Ui, rect: egui::Rect, edit: &Rename, out: &mut Vec<Msg>) {
    let mut text = edit.text.clone();
    let r = crate::theme::in_row(ui, |ui| {
        ui.place(
            rect,
            TextEdit::singleline(&mut text)
                .id(rename_id())
                .desired_width(rect.width()),
        )
    });
    crate::a11y::field(&r, "Rename session");
    let environment = edit.environment.clone();
    let id = edit.id.clone();
    let place = edit.place;
    if r.changed() {
        out.push(Msg::RenameText {
            environment: environment.clone(),
            id: id.clone(),
            place,
            text,
        });
    }
    if r.has_focus() || r.lost_focus() {
        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if cancel || enter || r.lost_focus() {
            r.surrender_focus();
            out.push(Msg::RenameEnd {
                environment,
                id,
                place,
                commit: enter && !cancel,
            });
        }
    } else {
        let mut state = TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
        let all = CCursorRange::two(CCursor::new(0), CCursor::new(edit.text.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), r.id);
        r.request_focus();
    }
}

pub fn naming(ui: &mut egui::Ui, rect: egui::Rect, naming: &Naming, out: &mut Vec<Msg>) {
    let label = match naming.kind {
        Kind::Directory => "New directory name",
        Kind::File => "New file name",
    };
    let mut text = naming.text.clone();
    let r = crate::theme::in_row(ui, |ui| {
        ui.place(
            rect,
            TextEdit::singleline(&mut text)
                .id(naming_id())
                .hint_text("a name, or a/path")
                .desired_width(rect.width()),
        )
    });
    crate::a11y::field(&r, label);
    if r.changed() {
        out.push(Msg::NamingText(text));
    }
    if r.has_focus() || r.lost_focus() {
        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if cancel || enter || r.lost_focus() {
            r.surrender_focus();
            out.push(Msg::NamingEnd {
                commit: enter && !cancel,
            });
        }
    } else {
        r.request_focus();
    }
}

#[test]
fn find_keeps_room_for_both_actions() {
    assert_eq!(field_width(260.), 208.);
    assert_eq!(field_width(50.), 24.);
}
