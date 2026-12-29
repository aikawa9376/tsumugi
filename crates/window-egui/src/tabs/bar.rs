use crate::{
    emoji, pane_router,
    pictures::Portrait,
    sidebar::{Draw, filter},
    theme,
};
use eframe::egui::{self, Align2, FontId, Rect, Sense, pos2, vec2};
use std::collections::HashSet;
use tsumugi_core::{
    actions::Action,
    content::{BrowserId, DropAt, Tab, TabKind, WindowId},
    icons::Icon,
    msg::Msg,
    overlay::{context_menu::Target as MenuTarget, rename::Place},
    standing::Tone,
    state::ViewState,
};
use tsumugi_window_shared::browser::retention;

const HEIGHT: f32 = 26.;
const WIDTH: f32 = 208.;

struct Entry {
    id: WindowId,
    name: String,
    code: Option<String>,
    icon: Icon,
    portrait: Option<Portrait>,
    tone: Option<Tone>,
    freed: bool,
}

fn entry(view: &ViewState, id: WindowId, tab: &Tab, freed: &HashSet<BrowserId>) -> Entry {
    let portrait = Portrait::of_tab(view, tab);
    let icon = match tab.kind() {
        TabKind::Session => Icon::Message,
        TabKind::Terminal => Icon::Terminal2,
        TabKind::File => Icon::File,
        TabKind::Browser => Icon::World,
        TabKind::Other => Icon::LayoutDashboard,
    };
    let is_freed = matches!(tab, Tab::Browser { id, .. } if freed.contains(id));
    Entry {
        id,
        code: match tab {
            Tab::Session(env, id) => view
                .hosts
                .session(env, id)
                .and_then(|(_, s)| s.code.as_ref())
                .map(ToString::to_string),
            _ => None,
        },
        name: pane_router::title(view, tab),
        icon,
        portrait,
        tone: pane_router::status(view, tab).map(|s| s.tone),
        freed: is_freed,
    }
}

#[derive(Default)]
pub(super) struct Bar {
    entries: Vec<Entry>,
    revision: Option<u64>,
    freed: HashSet<BrowserId>,
    shown: Option<WindowId>,
}

impl Bar {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        draw: &mut Draw<'_>,
        moving: &mut bool,
        over: &mut Option<DropAt>,
    ) {
        let view = &draw.state.view;
        let windows = &view.content.windows;
        let freed = retention::freed();
        if self.revision != Some(draw.state.revision) || self.freed != freed {
            self.revision = Some(draw.state.revision);
            self.freed = freed;
            self.entries.clear();
            self.entries.extend(
                windows
                    .tabs()
                    .iter()
                    .map(|t| entry(view, t.focused().id, &t.focused().shows, &self.freed)),
            );
        }
        let shown = windows.focused_window();
        let reveal = self.shown != shown;
        self.shown = shown;
        egui::Panel::top("tabs")
            .exact_size(HEIGHT + 6.)
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("tab-strip")
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        ui.horizontal(|ui| {
                            let mut indicator = None;
                            for (i, entry) in self.entries.iter().enumerate() {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(WIDTH, HEIGHT), Sense::hover());
                                let selected = shown == Some(entry.id);
                                if selected {
                                    indicator = Some((i, rect));
                                }
                                if selected && reveal {
                                    ui.scroll_to_rect(rect, None);
                                }
                                if !rect.intersects(ui.clip_rect()) {
                                    continue;
                                }
                                let close = Rect::from_min_max(
                                    pos2(rect.right() - 24., rect.top()),
                                    rect.max,
                                );
                                let tab = &windows.tabs()[i].focused().shows;
                                let turn = matches!(tab, Tab::Session(..))
                                    .then(|| close.translate(vec2(-24., 0.)));
                                let end = turn.unwrap_or(close).left();
                                let body = Rect::from_min_max(rect.min, pos2(end, rect.bottom()));
                                let r = ui.interact(
                                    body,
                                    ui.make_persistent_id(("tab", entry.id)),
                                    Sense::click_and_drag(),
                                );
                                let a11y_name = if entry.freed {
                                    format!("{} (Freed)", entry.name)
                                } else {
                                    entry.name.clone()
                                };
                                crate::a11y::tab(&r, selected, &a11y_name);
                                if r.secondary_clicked()
                                    && let Some(at) = r.interact_pointer_pos()
                                {
                                    let target = MenuTarget::Tab(tab.clone());
                                    crate::chrome::menu::open(at, target, draw.out);
                                }
                                if r.double_clicked()
                                    && let Tab::Session(env, id) = tab
                                {
                                    draw.out.push(Msg::RenameStart {
                                        environment: env.clone(),
                                        id: id.clone(),
                                        place: Place::Tab,
                                    });
                                } else if r.clicked() {
                                    draw.out.push(Msg::TabShow(i));
                                }
                                if r.drag_started()
                                    && let Some(start) = ui.input(|i| i.pointer.press_origin())
                                {
                                    *moving = true;
                                    draw.out.push(Msg::WindowMoveStart {
                                        window: entry.id,
                                        tab: Some(i),
                                        x: start.x.into(),
                                        y: start.y.into(),
                                    });
                                }
                                let target =
                                    ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
                                        rect.contains(p) && ui.clip_rect().contains(p)
                                    });
                                if target {
                                    *over = Some(DropAt::Tab(i));
                                }
                                if selected || r.hovered() || (*moving && target) {
                                    ui.painter().rect_filled(
                                        rect,
                                        5.,
                                        if selected {
                                            draw.theme.var("--select")
                                        } else {
                                            draw.theme.var("--raised")
                                        },
                                    );
                                }
                                let y = rect.center().y;
                                let x = rect.left();
                                ui.painter().text(
                                    pos2(x + 11., y),
                                    Align2::CENTER_CENTER,
                                    (i + 1).to_string(),
                                    FontId::proportional(11.),
                                    draw.theme.var("--text-3"),
                                );
                                let slot = Rect::from_center_size(
                                    pos2(x + 32., y),
                                    egui::Vec2::splat(
                                        tsumugi_window_shared::bot_picture::TAB as f32,
                                    ),
                                );
                                if let Some(portrait) = &entry.portrait {
                                    draw.pictures
                                        .portrait(ui, draw.state, portrait, draw.theme, slot);
                                } else {
                                    let ink = if entry.freed {
                                        draw.theme.var("--text-3")
                                    } else {
                                        theme::kind(entry.icon)
                                            .map_or(draw.theme.quiet, |hue| draw.theme.var(hue))
                                    };
                                    draw.pictures.icon(ui, entry.icon, slot, ink);
                                }
                                if let Some(tone) = entry.tone {
                                    let center = pos2(x + 49., y);
                                    let ink = crate::working_mark::ink(
                                        ui,
                                        Rect::from_center_size(center, vec2(6., 6.)),
                                        draw.theme.tone(tone),
                                        tone == Tone::Working,
                                    );
                                    ui.painter().circle_filled(center, 3., ink);
                                }
                                let mut label =
                                    Rect::from_min_max(pos2(x + 57., rect.top()), body.max);
                                if let Some(code) = &entry.code {
                                    let right = ui
                                        .painter()
                                        .text(
                                            label.left_center(),
                                            Align2::LEFT_CENTER,
                                            code,
                                            FontId::monospace(11.),
                                            draw.theme.var("--text-3"),
                                        )
                                        .right();
                                    label.min.x = right + 7.;
                                }
                                if view.prompt.drafted.contains(tab)
                                    || draw.state.editors.has_draft(tab)
                                {
                                    label.max.x -= 16.;
                                    draw.pictures.icon(
                                        ui,
                                        Icon::Pencil,
                                        Rect::from_center_size(
                                            body.right_center() - vec2(7., 0.),
                                            vec2(12., 12.),
                                        ),
                                        draw.theme.accent,
                                    );
                                }
                                if entry.freed {
                                    let ink = draw.theme.var("--text-3");
                                    let tag = ui.painter().layout_no_wrap(
                                        "Freed".into(),
                                        FontId::proportional(11.),
                                        ink,
                                    );
                                    let left = (label.max.x - tag.size().x - 4.).max(label.min.x);
                                    if left > label.min.x + 16. {
                                        ui.painter().galley(
                                            pos2(left, y - tag.size().y * 0.5),
                                            tag,
                                            ink,
                                        );
                                        label.max.x = left - 6.;
                                    }
                                }
                                if let Some(edit) = &view.overlays.rename
                                    && let Tab::Session(env, id) =
                                        &windows.tabs()[i].focused().shows
                                    && edit.is_for(env, id, Place::Tab)
                                {
                                    filter::rename(ui, label, edit, draw.out);
                                } else {
                                    let (font, ink) = if selected && !entry.freed {
                                        (theme::bold(13.), ui.visuals().text_color())
                                    } else {
                                        (FontId::proportional(13.), draw.theme.var("--text-3"))
                                    };
                                    draw.pictures.emoji.line(
                                        ui.painter(),
                                        label.left_center(),
                                        &entry.name,
                                        font,
                                        ink,
                                        label.width(),
                                    );
                                }
                                if let Some(turn) = turn {
                                    let shown = view.content.conversation(tab);
                                    let (icon, title) = if shown {
                                        (Icon::Terminal2, "Show console")
                                    } else {
                                        (Icon::Message, "Read conversation")
                                    };
                                    let button = ui.interact(
                                        turn,
                                        ui.make_persistent_id(("conversation", entry.id)),
                                        Sense::click(),
                                    );
                                    crate::a11y::button(&button, title);
                                    draw.pictures.icon(
                                        ui,
                                        icon,
                                        Rect::from_center_size(turn.center(), vec2(14., 14.)),
                                        if button.hovered() {
                                            draw.theme.accent
                                        } else {
                                            draw.theme.quiet
                                        },
                                    );
                                    if button.clicked() {
                                        draw.out.push(Msg::TabShow(i));
                                        draw.out.push(Msg::SessionConversation {
                                            tab: tab.clone(),
                                            shown: !shown,
                                        });
                                    }
                                    button.on_hover_text(title);
                                }
                                let button = ui.interact(
                                    close,
                                    ui.make_persistent_id(("close", entry.id)),
                                    Sense::click(),
                                );
                                crate::a11y::button_for(&button, "Close", &entry.name);
                                draw.pictures.icon(
                                    ui,
                                    Icon::X,
                                    Rect::from_center_size(close.center(), vec2(14., 14.)),
                                    if button.hovered() {
                                        draw.theme.accent
                                    } else {
                                        draw.theme.quiet
                                    },
                                );
                                if button.clicked() || r.middle_clicked() {
                                    draw.out.push(Msg::TabShow(i));
                                    draw.out.push(Msg::Window(Action::TabClose));
                                }
                                button.on_hover_text("Close tab");
                                let tip = if entry.freed {
                                    format!(
                                        "{} · Freed (loads again when shown)",
                                        emoji::plain(&entry.name)
                                    )
                                } else {
                                    emoji::plain(&entry.name)
                                };
                                r.on_hover_text(tip);
                            }
                            if let Some((i, rect)) = indicator {
                                let slot = ui.ctx().animate_value_with_time(
                                    ui.make_persistent_id("tab-line"),
                                    i as f32,
                                    0.16,
                                );
                                let line =
                                    rect.translate(vec2((slot - i as f32) * (WIDTH + 2.), 0.));
                                ui.painter().line_segment(
                                    [line.left_bottom(), line.right_bottom()],
                                    (2., draw.theme.accent),
                                );
                            }
                        });
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tsumugi_model::EnvironmentId;

    #[test]
    fn browser_tab_entry_tracks_freed_pages() {
        let view = ViewState::default();
        let id = BrowserId::new();
        let tab = Tab::Browser {
            environment: EnvironmentId::new("local"),
            worktree: PathBuf::from("/repo"),
            id,
        };
        assert!(!entry(&view, WindowId::default(), &tab, &HashSet::new()).freed);
        let mut freed = HashSet::new();
        freed.insert(id);
        assert!(entry(&view, WindowId::default(), &tab, &freed).freed);
    }
}
