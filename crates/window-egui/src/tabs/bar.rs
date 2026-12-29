use crate::{
    emoji, pane_router,
    pictures::Portrait,
    sidebar::{Draw, filter},
    theme,
};
use eframe::egui::{self, Align2, FontId, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use tsumugi_core::{
    actions::Action,
    content::{DropAt, Tab, TabKind, WindowId},
    icons::Icon,
    msg::Msg,
    overlay::{context_menu::Target as MenuTarget, rename::Place},
    standing::Tone,
    state::ViewState,
};
use tsumugi_window_shared::bot_picture;

const HEIGHT: f32 = 32.;
const WIDTH: f32 = 182.;

struct Entry {
    id: WindowId,
    name: String,
    icon: Icon,
    portrait: Option<Portrait>,
    tone: Option<Tone>,
}

fn entry(view: &ViewState, id: WindowId, tab: &Tab) -> Entry {
    let env = tab.environment();
    let work = view.hosts.work(env);
    let portrait = bot_picture::of_tab(work, tab).map(|b| Portrait::new(env, b));
    let icon = match tab.kind() {
        TabKind::Session => Icon::Message,
        TabKind::Terminal => Icon::Terminal2,
        TabKind::File => Icon::File,
        TabKind::Browser => Icon::World,
        TabKind::Other => Icon::LayoutDashboard,
    };
    Entry {
        id,
        name: pane_router::title(view, tab),
        icon,
        portrait,
        tone: pane_router::status(view, tab).map(|s| s.tone),
    }
}

#[derive(Default)]
pub(super) struct Bar {
    entries: Vec<Entry>,
    revision: Option<u64>,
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
        if self.revision != Some(draw.state.revision) {
            self.revision = Some(draw.state.revision);
            self.entries.clear();
            self.entries.extend(
                windows
                    .tabs()
                    .iter()
                    .map(|t| entry(view, t.focused().id, &t.focused().shows)),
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
                            for (i, entry) in self.entries.iter().enumerate() {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(WIDTH, HEIGHT), Sense::hover());
                                let selected = shown == Some(entry.id);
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
                                r.widget_info(|| {
                                    WidgetInfo::selected(Role::Tab, true, selected, &entry.name)
                                });
                                if r.secondary_clicked()
                                    && let Some(at) = r.interact_pointer_pos()
                                {
                                    let target = MenuTarget::Tab(tab.clone());
                                    crate::chrome::menu::open(at, target, draw.out);
                                }
                                if r.clicked() {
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
                                if selected {
                                    ui.painter().line_segment(
                                        [rect.left_bottom(), rect.right_bottom()],
                                        (2., draw.theme.accent),
                                    );
                                }
                                let y = rect.center().y;
                                let x = rect.left();
                                ui.painter().text(
                                    pos2(x + 11., y),
                                    Align2::CENTER_CENTER,
                                    (i + 1).to_string(),
                                    FontId::proportional(11.),
                                    draw.theme.quiet,
                                );
                                let slot = Rect::from_center_size(
                                    pos2(x + 32., y),
                                    egui::Vec2::splat(bot_picture::TAB as f32),
                                );
                                if let Some(portrait) = &entry.portrait {
                                    draw.pictures
                                        .portrait(ui, draw.state, portrait, draw.theme, slot);
                                } else {
                                    let ink = theme::kind(entry.icon)
                                        .map_or(draw.theme.quiet, |hue| draw.theme.var(hue));
                                    draw.pictures.icon(ui, entry.icon, slot, ink);
                                }
                                if let Some(tone) = entry.tone {
                                    ui.painter().circle_filled(
                                        pos2(x + 49., y),
                                        3.,
                                        draw.theme.tone(tone),
                                    );
                                }
                                let label = Rect::from_min_max(pos2(x + 57., rect.top()), body.max);
                                if let Some(edit) = &view.overlays.rename
                                    && let Tab::Session(env, id) =
                                        &windows.tabs()[i].focused().shows
                                    && edit.is_for(env, id, Place::Tab)
                                {
                                    filter::rename(ui, label, edit, draw.out);
                                } else {
                                    let (font, ink) = if selected {
                                        (theme::bold(13.), ui.visuals().text_color())
                                    } else {
                                        (FontId::proportional(13.), draw.theme.quiet)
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
                                    button.widget_info(|| {
                                        WidgetInfo::labeled(Role::Button, true, title)
                                    });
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
                                button.widget_info(|| {
                                    WidgetInfo::labeled(
                                        Role::Button,
                                        true,
                                        format!("Close {}", entry.name),
                                    )
                                });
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
                                r.on_hover_text(emoji::plain(&entry.name));
                            }
                        });
                    });
            });
    }
}
