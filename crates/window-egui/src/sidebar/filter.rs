use eframe::egui::{self, Key, TextEdit};
use tsumugi_core::{msg::Msg, overlay::rename::Rename, sidebar::Panel, state::ViewState};

pub fn find() -> egui::Id {
    egui::Id::unique("sidebar-find")
}
pub fn rename_id() -> egui::Id {
    egui::Id::unique("session-name")
}

fn field_width(room: f32) -> f32 {
    (room - 72.).max(24.)
}

pub fn show(ui: &mut egui::Ui, view: &ViewState, out: &mut Vec<Msg>) {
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
            .hint_text("Find")
            .desired_width(width),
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
    let r = ui.place(
        rect,
        TextEdit::singleline(&mut text)
            .id(rename_id())
            .desired_width(rect.width()),
    );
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
    let cancel = ui.input(|i| i.key_pressed(Key::Escape));
    if cancel || r.lost_focus() || ui.input(|i| i.key_pressed(Key::Enter)) {
        r.surrender_focus();
        out.push(Msg::RenameEnd {
            environment,
            id,
            place,
            commit: !cancel,
        });
    } else if !r.has_focus() {
        r.request_focus();
    }
}

#[test]
fn find_keeps_room_for_both_actions() {
    assert_eq!(field_width(260.), 188.);
    assert_eq!(field_width(50.), 24.);
}
