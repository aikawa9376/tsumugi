//! The menu behind the window's name: every action that is not only a key,
//! grouped as the menu bar of a Mac has them, each with its keys.
use crate::theme::ScrollExt;
use crate::{sidebar::Draw, theme};
use eframe::egui::{self, Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use tsumugi_core::{
    actions::{ACTIONS, Action},
    keymap::Context,
    msg::Msg,
};

const WIDTH: f32 = 270.;
const LINE: f32 = 28.;

use Action as A;

const OWN: &[Action] = &[
    A::SettingsOpen,
    A::ProjectNew,
    A::MachineAdd,
    A::DaemonRestart,
];

/// The menus and their entries; an empty list stands for the rest.
const GROUPS: &[(&str, &[&[Action]])] = &[
    (
        "Session",
        &[
            &[
                A::SessionNew,
                A::SessionScratch,
                A::SessionProfileNext,
                A::SessionProfilePrev,
                A::SessionPick,
                A::WorktreeBranch,
                A::WorkspaceAdd,
                A::LocalIssues,
                A::SavedCommands,
                A::ResourceAdd,
                A::MemoAdd,
                A::SessionResume,
                A::SessionBringBack,
                A::NoticesOpen,
                A::CatchUpOpen,
            ],
            &[A::PromptSend, A::PromptImages, A::AttachMenu],
            &[
                A::ShellOpen,
                A::ShellVsplit,
                A::ShellSplit,
                A::NeovimOpen,
                A::BrowserOpen,
                A::TerminalStop,
                A::TabClose,
                A::WindowOpen,
                A::WindowClose,
            ],
            &[A::SessionRename, A::SessionStop],
        ],
    ),
    (
        "View",
        &[
            &[A::TreeToggle, A::DetailsToggle],
            &[A::Filter, A::WorktreesToggle, A::Refresh],
            &[A::ZoomIn, A::ZoomOut, A::ZoomReset],
        ],
    ),
    (
        "Go",
        &[
            &[A::TabNext, A::TabPrev, A::TabLast],
            &[
                A::SessionNext,
                A::SessionPrev,
                A::WorkspaceNext,
                A::WorkspacePrev,
                A::PlaceNext,
                A::PlacePrev,
                A::PlaceLast,
                A::WaitingNext,
                A::WaitingPrev,
            ],
            &[
                A::WindowLeft,
                A::WindowDown,
                A::WindowUp,
                A::WindowRight,
                A::WindowNext,
                A::WindowPrev,
                A::WindowTop,
                A::WindowBottom,
                A::WindowBack,
                A::PromptFocus,
            ],
        ],
    ),
    (
        "Layout",
        &[
            &[
                A::WindowVsplit,
                A::WindowSplit,
                A::WindowNew,
                A::WindowQuit,
                A::WindowOnly,
            ],
            &[
                A::WindowMoveLeft,
                A::WindowMoveDown,
                A::WindowMoveUp,
                A::WindowMoveRight,
                A::WindowExchange,
                A::WindowRotate,
                A::WindowToTab,
            ],
            &[
                A::WindowEqualize,
                A::WindowZoomToggle,
                A::WindowWider,
                A::WindowNarrower,
                A::WindowTaller,
                A::WindowShorter,
                A::WindowMaximizeWidth,
                A::WindowMaximizeHeight,
            ],
        ],
    ),
];

/// What the menus leave out, so that a new action is never lost.
fn others() -> impl Iterator<Item = &'static Action> {
    let listed = |action: &Action| {
        OWN.contains(action)
            || *action == A::KeysHelp
            || GROUPS
                .iter()
                .flat_map(|(_, parts)| parts.iter().copied().flatten())
                .any(|a| a == action)
    };
    let shown = ACTIONS.iter().filter(|spec| spec.bar.is_some());
    shown.map(|spec| &spec.action).filter(move |a| !listed(a))
}

pub fn show(ui: &mut Ui, draw: &mut Draw<'_>) {
    let theme = draw.theme;
    let label =
        ui.painter()
            .layout_no_wrap("Tsumugi".into(), theme::bold(12.), theme.var("--text-2"));
    let (rect, r) = ui.allocate_exact_size(vec2(label.size().x + 30., 32.), Sense::click());
    crate::a11y::button(&r, "Tsumugi");
    let menu = egui::Popup::menu(&r);
    let hot = r.hovered() || menu.is_open();
    if hot {
        ui.painter().rect_filled(rect, 6, theme.var("--select"));
    }
    if r.has_focus() {
        ui.painter().rect_stroke(
            rect,
            6,
            (1., theme.var("--focus-border")),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().galley_with_override_text_color(
        rect.left_center() - vec2(0., label.size().y / 2.),
        label,
        theme.var(if hot { "--text" } else { "--text-2" }),
    );
    draw.pictures.icon(
        ui,
        tsumugi_core::icons::Icon::ChevronDown,
        Rect::from_center_size(rect.right_center() - vec2(14., 0.), vec2(12., 12.)),
        theme.var("--text-3"),
    );
    menu.frame(super::sheets::frame(theme).inner_margin(4.))
        .show(|ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = 0.;
            list(ui, draw, OWN.iter());
            rule(ui, draw);
            ui.spacing_mut().button_padding = vec2(8., 6.);
            for (title, parts) in GROUPS {
                let title = egui::RichText::new(*title).size(13.);
                ui.menu_button(title, |ui| {
                    ui.set_width(WIDTH);
                    ui.spacing_mut().item_spacing.y = 0.;
                    let room = ui.ctx().content_rect().height() - 90.;
                    egui::ScrollArea::vertical()
                        .max_height(room)
                        .content_margin(egui::Margin {
                            right: 12,
                            ..Default::default()
                        })
                        .show_scroll(ui, draw.theme, |ui| {
                            for (at, part) in parts.iter().enumerate() {
                                if at > 0 {
                                    rule(ui, draw)
                                }
                                list(ui, draw, part.iter());
                            }
                        });
                });
            }
            rule(ui, draw);
            list(ui, draw, others());
            list(ui, draw, [A::KeysHelp].iter());
        });
}

fn rule(ui: &mut Ui, draw: &Draw<'_>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.), Sense::hover());
    let line = (1., draw.theme.var("--line-strong"));
    ui.painter()
        .hline(rect.x_range(), rect.center().y.round(), line);
}

fn list<'a>(ui: &mut Ui, draw: &mut Draw<'_>, actions: impl Iterator<Item = &'a Action>) {
    for action in actions {
        let spec = ACTIONS.iter().find(|spec| spec.action == *action);
        let Some(label) = spec.and_then(|spec| spec.bar) else {
            continue;
        };
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, label));
        let (theme, painter) = (draw.theme, ui.painter().clone());
        if r.hovered() {
            painter.rect_filled(rect, 5., theme.var("--select"));
        }
        if let Some(icon) = action.icon() {
            let center = pos2(rect.left() + 14., rect.center().y);
            let mark = Rect::from_center_size(center, vec2(14., 14.));
            let ink = theme::kind(icon).unwrap_or("--text-3");
            draw.pictures.icon(ui, icon, mark, theme.var(ink));
        }
        let mut right = rect.right() - 8.;
        let keymap = &draw.state.view.chrome.keymap;
        let contexts = [Context::Global, Context::Tree];
        if let Some(keys) = keymap.keys_in(&contexts, action) {
            let at = pos2(right, rect.center().y);
            let font = FontId::monospace(11.);
            let ink = theme.var("--text-3");
            right = painter
                .text(at, Align2::RIGHT_CENTER, keys, font, ink)
                .left()
                - 12.;
        }
        let left = rect.left() + 30.;
        let ink = theme.var("--text");
        let font = FontId::proportional(13.);
        let name = theme::line(&painter, label, font, ink, right - left);
        painter.galley(pos2(left, rect.center().y - name.size().y / 2.), name, ink);
        if r.clicked() {
            draw.out.push(Msg::Perform {
                action: action.clone(),
                key: None,
                probe: Box::default(),
            });
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_of_the_bar_is_in_one_menu() {
        let grouped = GROUPS.iter().flat_map(|(_, p)| p.iter().copied().flatten());
        let grouped: Vec<_> = OWN.iter().chain(grouped).collect();
        for (at, action) in grouped.iter().enumerate() {
            assert!(!grouped[..at].contains(action), "{action:?} is there twice");
        }
        let left: Vec<_> = others().collect();
        assert!(left.is_empty(), "in no menu: {left:?}");
    }
}
