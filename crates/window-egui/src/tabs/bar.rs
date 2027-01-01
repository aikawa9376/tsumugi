use crate::tokens::{height, space};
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
    overlay::{
        context_menu::Target as MenuTarget,
        rename::{Place, Target as RenameTarget},
    },
    standing::Tone,
    state::ViewState,
};
use tsumugi_window_shared::browser::retention;

const HEIGHT: f32 = height::TAB_BAR;
const GROUP_GAP: f32 = 18.;

/// Conversations and tools stand apart in the strip.
fn gap(left: bool, right: bool) -> f32 {
    if left == right { space::XS } else { GROUP_GAP }
}
fn reveal_offset(offset: f32, width: f32, left: f32, right: f32) -> f32 {
    offset.max(right - width).min(left).max(0.)
}

fn arrow(
    ui: &mut egui::Ui,
    draw: &mut Draw<'_>,
    rect: Rect,
    icon: Icon,
    title: &str,
    enabled: bool,
) -> bool {
    let response = ui.interact(rect, ui.make_persistent_id(title), Sense::click());
    crate::a11y::button(&response, title);
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, 4., draw.theme.var("--line-strong"));
    }
    draw.pictures.icon(
        ui,
        icon,
        rect.shrink(4.),
        draw.theme
            .var(if enabled { "--text-2" } else { "--text-4" }),
    );
    enabled && response.on_hover_text(title).clicked()
}

fn insert_after(from: usize, target: usize) -> bool {
    from < target
}

struct Entry {
    id: WindowId,
    name: String,
    code: Option<String>,
    icon: Icon,
    portrait: Option<Portrait>,
    mark: Option<(Tone, Icon)>,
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
        mark: pane_router::status(view, tab).and_then(|s| s.icon.map(|icon| (s.tone, icon))),
        freed: is_freed,
    }
}

#[derive(Default)]
pub(super) struct Bar {
    entries: Vec<Entry>,
    revision: Option<u64>,
    freed: HashSet<BrowserId>,
    shown: Option<WindowId>,
    offset: f32,
    viewport: f32,
    pending: Option<f32>,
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
        let added = windows.tabs().len() > self.entries.len();
        let freed = retention::freed();
        if self.revision != Some(draw.state.revision) || self.freed != freed {
            self.revision = Some(draw.state.revision);
            self.freed = freed;
            self.entries.clear();
            self.entries.extend(windows.tabs().iter().map(|t| {
                let mut item = entry(view, t.focused().id, &t.focused().shows, &self.freed);
                if let Some(title) = t.shown_title() {
                    item.name = title.to_owned();
                }
                item
            }));
        }
        let shown = windows.focused_window();
        let reveal = added || self.shown != shown;
        self.shown = shown;
        egui::Panel::top("tabs")
            .show_separator_line(false)
            .exact_size(height::TAB_BAR)
            .frame(
                egui::Frame::NONE
                    .fill(draw.theme.var("--panel"))
                    .inner_margin(egui::Margin::symmetric(space::BASE as i8, 0)),
            )
            .show(ui, |ui| {
                let area = ui.available_rect_before_wrap();
                super::baseline(ui, area.expand2(vec2(space::BASE, 0.)), draw.theme);
                let unread = |i: usize| view.content.terminal_signals.marked(&windows.tabs()[i]);
                let widths: Vec<_> = self
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let session = matches!(windows.tabs()[i].focused().shows, Tab::Session(..));
                        let name = ui.painter().layout_no_wrap(
                            emoji::gapped(&e.name).0.into_owned(),
                            theme::bold(13.),
                            draw.theme.quiet,
                        );
                        let tab = &windows.tabs()[i].focused().shows;
                        let draft =
                            view.prompt.drafted.contains(tab) || draw.state.editors.has_draft(tab);
                        let extras = if draft { 16. } else { 0. }
                            + if session { 29. } else { 0. }
                            + if e.code.is_some() { 32. } else { 0. }
                            + if e.mark.is_some() { 18. } else { 0. }
                            + if windows.tabs()[i].windows().len() > 1 {
                                space::XXL
                            } else {
                                0.
                            }
                            + if unread(i) { space::XXL } else { 0. }
                            + if windows.tabs()[i].zoomed() {
                                space::XXL
                            } else {
                                0.
                            }
                            + if e.freed { 40. } else { 0. };
                        (name.size().x.ceil() + 82. + extras).min((area.width() - 44.).max(80.))
                    })
                    .collect();
                let session =
                    |i: usize| matches!(windows.tabs()[i].focused().shows, Tab::Session(..));
                let gaps: Vec<_> = (0..widths.len())
                    .map(|i| {
                        if i == 0 {
                            0.
                        } else {
                            gap(session(i - 1), session(i))
                        }
                    })
                    .collect();
                let total = widths.iter().sum::<f32>() + gaps.iter().sum::<f32>();
                let overflow = total > area.width();
                let strip = if overflow {
                    area.shrink2(vec2(22., 0.))
                } else {
                    area
                };
                let mut scroll = egui::ScrollArea::horizontal()
                    .id_salt("tab-strip")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if (reveal || self.viewport != strip.width())
                    && let Some(i) = self.entries.iter().position(|e| Some(e.id) == shown)
                {
                    let left = widths[..i].iter().sum::<f32>() + gaps[..=i].iter().sum::<f32>();
                    self.pending = Some(reveal_offset(
                        self.offset,
                        strip.width(),
                        left,
                        left + widths[i],
                    ));
                }
                self.viewport = strip.width();
                if let Some(offset) = self.pending.take() {
                    scroll = scroll.horizontal_scroll_offset(offset);
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(strip));
                child.set_clip_rect(strip.expand2(vec2(0., 2.)).intersect(ui.clip_rect()));
                let output = scroll.show(&mut child, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    ui.horizontal(|ui| {
                        let mut strip_line = crate::motion::Selection::new(
                            ui,
                            "main-tabs",
                            ui.scope_id(),
                            draw.state.view.config.settings.smooth_selection,
                        );
                        let mut indicator = None;
                        for (i, entry) in self.entries.iter().enumerate() {
                            if gaps[i] == GROUP_GAP {
                                let x = ui.available_rect_before_wrap().left() + GROUP_GAP * 0.5;
                                ui.painter().vline(
                                    x,
                                    (area.top() + space::BASE)..=(area.bottom() - space::BASE),
                                    (1., draw.theme.var("--divider")),
                                );
                            }
                            ui.add_space(gaps[i]);
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(widths[i], HEIGHT), Sense::hover());
                            let selected = shown == Some(entry.id);
                            if selected {
                                indicator = Some(rect);
                            }

                            if !rect.intersects(ui.clip_rect()) {
                                continue;
                            }
                            let close = Rect::from_center_size(
                                rect.right_center() - vec2(16., 0.),
                                vec2(22., 22.),
                            );
                            let tab = &windows.tabs()[i].focused().shows;
                            let turn = matches!(tab, Tab::Session(..))
                                .then(|| close.translate(vec2(-29., 0.)));
                            let end = turn.unwrap_or(close).left();
                            let body = Rect::from_min_max(rect.min, pos2(end, rect.bottom()));
                            let r = ui.interact(
                                body,
                                ui.make_persistent_id(("tab", entry.id)),
                                Sense::click_and_drag(),
                            );
                            let unread = unread(i);
                            let mut a11y_name = if entry.freed {
                                format!("{} (Freed)", entry.name)
                            } else {
                                entry.name.clone()
                            };
                            if unread {
                                a11y_name.push_str(" (Terminal alert)");
                            }
                            crate::a11y::tab(&r, selected, &a11y_name);
                            if r.secondary_clicked()
                                && let Some(at) = r.interact_pointer_pos()
                            {
                                let target = MenuTarget::Tab(tab.clone());
                                crate::chrome::menu::open(at, target, draw.out);
                            }
                            if r.double_clicked()
                                && let Some(id) = RenameTarget::strip(&windows.tabs()[i])
                            {
                                draw.out.push(Msg::RenameStart {
                                    environment: tab.environment().clone(),
                                    id,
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
                            let target = ui
                                .input(|i| i.pointer.interact_pos())
                                .is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p));
                            if target {
                                *over = Some(DropAt::Tab(i));
                            }
                            if r.hovered() || (*moving && target) {
                                ui.painter()
                                    .rect_filled(rect, 0., draw.theme.var("--track"));
                            }
                            let y = rect.center().y;
                            let x = rect.left();
                            ui.painter().text(
                                pos2(x + 14., y),
                                Align2::CENTER_CENTER,
                                (i + 1).to_string(),
                                FontId::monospace(10.),
                                draw.theme.var("--text-3").gamma_multiply(0.7),
                            );
                            let slot = Rect::from_center_size(
                                pos2(x + 32., y),
                                egui::Vec2::splat(tsumugi_window_shared::bot_picture::TAB as f32),
                            );
                            if let Some(portrait) = &entry.portrait {
                                draw.pictures
                                    .portrait(ui, draw.state, portrait, draw.theme, slot);
                            } else {
                                let ink = if entry.freed || (!selected && !session(i)) {
                                    draw.theme.var("--text-3")
                                } else {
                                    theme::kind(entry.icon)
                                        .map_or(draw.theme.quiet, |hue| draw.theme.var(hue))
                                };
                                draw.pictures.icon(ui, entry.icon, slot, ink);
                            }
                            if let Some((tone, icon)) = entry.mark {
                                let center = pos2(x + 54., y);
                                if tone == Tone::Working {
                                    crate::sidebar::working_dot(ui, center, draw.theme.tone(tone));
                                } else {
                                    draw.pictures.icon(
                                        ui,
                                        icon,
                                        Rect::from_center_size(center, vec2(13., 13.)),
                                        draw.theme.tone(tone),
                                    );
                                }
                            }
                            let start = x + if entry.mark.is_some() { 67. } else { 48. };
                            let mut label = Rect::from_min_max(
                                pos2(start, rect.top()),
                                body.max - vec2(7., 0.),
                            );
                            if view.prompt.drafted.contains(tab)
                                || draw.state.editors.has_draft(tab)
                            {
                                label.max.x -= 16.;
                                draw.pictures.icon(
                                    ui,
                                    Icon::Pencil,
                                    Rect::from_center_size(
                                        body.right_center() - vec2(14., 0.),
                                        vec2(12., 12.),
                                    ),
                                    draw.theme.accent,
                                );
                            }
                            if unread && label.width() >= space::XL {
                                draw.pictures.icon(
                                    ui,
                                    Icon::Bell,
                                    Rect::from_center_size(
                                        label.right_center() - vec2(space::BASE, 0.),
                                        vec2(space::XL, space::XL),
                                    ),
                                    draw.theme.tone(Tone::Attention),
                                );
                                label.max.x -= space::XXL;
                            }
                            let zoomed = windows.tabs()[i].zoomed();
                            if zoomed && label.width() >= space::XL {
                                draw.pictures.icon(
                                    ui,
                                    Icon::Maximize,
                                    Rect::from_center_size(
                                        label.right_center() - vec2(space::BASE, 0.),
                                        vec2(space::XL, space::XL),
                                    ),
                                    draw.theme.var("--text-2"),
                                );
                                label.max.x -= space::XXL;
                            }
                            let count = windows.tabs()[i].windows().len();
                            if count > 1 && label.width() > space::XXL {
                                label.max.x = ui
                                    .painter()
                                    .text(
                                        label.right_center(),
                                        Align2::RIGHT_CENTER,
                                        count.to_string(),
                                        FontId::monospace(space::LG),
                                        draw.theme.var("--text-3"),
                                    )
                                    .left()
                                    - space::MD;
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
                            if let Some(code) = &entry.code
                                && label.width() > 40.
                            {
                                label.max.x = ui
                                    .painter()
                                    .text(
                                        label.right_center(),
                                        Align2::RIGHT_CENTER,
                                        code,
                                        FontId::monospace(10.),
                                        draw.theme.var("--text-3"),
                                    )
                                    .left()
                                    - 7.;
                            }
                            label.max.x = label.max.x.max(label.min.x);
                            if let Some(edit) = &view.overlays.rename
                                && let Some(id) = RenameTarget::strip(&windows.tabs()[i])
                                && edit.is_for(tab.environment(), &id, Place::Tab)
                            {
                                filter::rename(ui, label, edit, draw.out);
                            } else {
                                let (font, ink) = if selected && !entry.freed {
                                    (theme::bold(13.), draw.theme.var("--text"))
                                } else {
                                    (
                                        if entry.icon == Icon::Terminal2 {
                                            FontId::monospace(12.)
                                        } else {
                                            FontId::proportional(13.)
                                        },
                                        draw.theme.var("--text-3"),
                                    )
                                };
                                draw.pictures.emoji.line(
                                    ui.painter(),
                                    label.left_center(),
                                    &entry.name,
                                    font,
                                    ink,
                                    label.width().max(0.),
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
                                if button.hovered() {
                                    ui.painter().rect_filled(
                                        turn,
                                        4.,
                                        draw.theme.var("--line-strong"),
                                    );
                                }
                                draw.pictures.icon(
                                    ui,
                                    icon,
                                    Rect::from_center_size(turn.center(), vec2(14., 14.)),
                                    if button.hovered() {
                                        draw.theme.var("--text")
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
                            if button.hovered() {
                                ui.painter().rect_filled(
                                    close,
                                    4.,
                                    draw.theme.var("--line-strong"),
                                );
                            }
                            draw.pictures.icon(
                                ui,
                                Icon::X,
                                Rect::from_center_size(close.center(), vec2(14., 14.)),
                                if button.hovered() {
                                    draw.theme.var("--text")
                                } else {
                                    draw.theme.quiet
                                },
                            );
                            if button.clicked() || r.middle_clicked() {
                                draw.out.push(Msg::TabShow(i));
                                draw.out.push(Msg::Window(Action::TabClose));
                            }
                            button.on_hover_text("Close tab");
                            if *moving && target {
                                if let Some(from) = view.content.moving.as_ref().and_then(|m| m.tab)
                                {
                                    let x = if insert_after(from, i) {
                                        rect.right()
                                    } else {
                                        rect.left()
                                    };
                                    ui.painter().vline(
                                        x,
                                        rect.y_range(),
                                        (space::XS, draw.theme.accent),
                                    );
                                } else {
                                    // A window goes into this tab, not between two.
                                    ui.painter().rect_stroke(
                                        rect,
                                        0.,
                                        (space::XS, draw.theme.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                            }
                            let tip = if entry.freed {
                                format!(
                                    "{} · Freed (loads again when shown)",
                                    emoji::plain(&entry.name)
                                )
                            } else {
                                emoji::plain(&entry.name)
                            };
                            let mut windows_label = if zoomed {
                                format!("{count} windows · Pane zoomed")
                            } else if count == 1 {
                                "1 window".to_owned()
                            } else {
                                format!("{count} windows")
                            };
                            if unread {
                                windows_label.push_str(" · Terminal alert");
                            }
                            let code = entry.code.as_ref().map_or(String::new(), |code| {
                                format!("\nThe code it keeps: {code}")
                            });
                            r.on_hover_text(format!("{tip} · {windows_label}{code}"));
                        }
                        if let Some(rect) = indicator {
                            strip_line.underline(
                                ui,
                                egui::Id::unique(shown),
                                rect,
                                draw.theme.var("--text"),
                                *moving,
                            );
                        }
                    });
                });
                self.offset = output.state.clamped_offset().x;
                if overflow {
                    let left =
                        Rect::from_center_size(area.left_center() + vec2(11., 0.), vec2(22., 22.));
                    let right =
                        Rect::from_center_size(area.right_center() - vec2(11., 0.), vec2(22., 22.));
                    let max = (total - strip.width()).max(0.);
                    if arrow(
                        ui,
                        draw,
                        left,
                        Icon::ChevronLeft,
                        "Scroll tabs left",
                        self.offset > 0.,
                    ) {
                        self.pending = Some((self.offset - strip.width()).max(0.));
                    }
                    if arrow(
                        ui,
                        draw,
                        right,
                        Icon::ChevronRight,
                        "Scroll tabs right",
                        self.offset < max,
                    ) {
                        self.pending = Some((self.offset + strip.width()).min(max));
                    }
                    if self.pending.is_some() {
                        ui.ctx().request_repaint();
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tsumugi_model::EnvironmentId;

    #[test]
    fn insertion_edge_follows_tab_order() {
        assert!(insert_after(1, 2));
        assert!(!insert_after(2, 1));
    }

    #[test]
    fn tabs_fill_the_strip_to_its_underline() {
        assert_eq!(HEIGHT, 34.);
    }

    #[test]
    fn tab_spacing_changes_only_at_a_session_boundary() {
        assert_eq!(gap(true, true), 2.);
        assert_eq!(gap(false, false), 2.);
        assert_eq!(gap(false, true), 18.);
        assert_eq!(gap(true, false), 18.);
    }
    #[test]
    fn reveal_keeps_both_edges_inside_the_strip() {
        assert_eq!(reveal_offset(0., 400., 300., 500.), 100.);
        assert_eq!(reveal_offset(100., 400., 50., 200.), 50.);
        assert_eq!(reveal_offset(100., 400., 150., 350.), 100.);
    }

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
