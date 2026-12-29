use super::{Draw, filter, summary::Count};
use crate::pictures::Portrait;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use tsumugi_core::{
    actions::Action,
    icons::Icon,
    msg::Msg,
    overlay::rename::Place,
    sidebar::{Identity, NodeKey, Panel},
    standing::Standing,
    state::ViewState,
    tree::nav::Item,
};
use tsumugi_window_shared::bot_picture;

pub const LINE: f32 = 28.;
pub const CARD: f32 = 50.;
const PROJECT: f32 = 36.;
const PAD: f32 = 8.;
const SLOT: f32 = 16.;
const INDENT: f32 = 14.;
const GUIDE: f32 = 15.;

#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Tree(Item),
    Agent(NodeKey),
}

impl Target {
    pub fn selected(&self, view: &ViewState) -> bool {
        match self {
            Self::Tree(i) => view.tree.selected.as_ref() == Some(i),
            Self::Agent(k) => view.sidebar.selected.as_ref() == Some(k),
        }
    }
    fn session(&self) -> Option<(&tsumugi_model::EnvironmentId, &str)> {
        match self {
            Self::Agent(NodeKey {
                environment,
                identity: Identity::Session(id),
            }) => Some((environment, id)),
            Self::Tree(i) => match i.own() {
                Item::Session(e, id) | Item::Waiting(e, id) => Some((e, id)),
                _ => None,
            },
            _ => None,
        }
    }
}

pub struct Row {
    pub target: Target,
    pub name: String,
    pub icon: Icon,
    pub meta: Option<String>,
    pub status: Option<Standing>,
    pub portrait: Option<Portrait>,
    pub unread: bool,
    pub since: Option<u64>,
    pub heading: bool,
    pub fold: bool,
    pub counts: Vec<Count>,
    depth: usize,
}
impl Row {
    pub fn new(target: Target, name: String, depth: usize) -> Self {
        Self {
            target,
            name,
            icon: Icon::Circle,
            meta: None,
            status: None,
            portrait: None,
            unread: false,
            since: None,
            heading: false,
            fold: false,
            counts: Vec::new(),
            depth: depth.min(12),
        }
    }
    pub fn height(&self) -> f32 {
        if self.meta.is_some() {
            CARD
        } else if self.heading {
            PROJECT
        } else {
            LINE
        }
    }
    fn click(&self, fold: bool, out: &mut Vec<Msg>) {
        match &self.target {
            Target::Tree(item) => {
                out.push(Msg::SidebarPanel(Panel::Tree));
                out.push(Msg::RowClicked(item.clone()));
            }
            Target::Agent(key) => {
                out.push(Msg::SidebarPanel(Panel::Agents));
                out.push(Msg::SidebarSelect(key.clone()));
                if self.heading || fold {
                    out.push(Msg::SidebarFold(key.clone()));
                } else if self.target.session().is_some() {
                    out.push(Msg::Perform {
                        action: Action::CursorGo,
                        key: None,
                        probe: Box::default(),
                    });
                }
            }
        }
    }

    pub fn show(&self, ui: &mut egui::Ui, rect: Rect, index: usize, draw: &mut Draw<'_>) {
        let view = &draw.state.view;
        let selected = self.target.selected(view);
        let response = ui.interact(rect, ui.make_persistent_id(index), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, selected, &self.name));
        let painter = ui.painter_at(rect);
        let theme = draw.theme;
        let colour = self
            .status
            .as_ref()
            .map_or(theme.quiet, |s| theme.tone(s.tone));
        let fill = if selected {
            ui.visuals().selection.bg_fill
        } else if response.hovered() {
            ui.visuals().widgets.hovered.bg_fill
        } else if self.meta.is_some() {
            colour.gamma_multiply(0.09)
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect.shrink2(vec2(0., 2.)), 5., fill);
        for depth in 0..self.depth {
            let x = rect.left() + GUIDE + depth as f32 * INDENT;
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                (1., theme.quiet.gamma_multiply(0.25)),
            );
        }
        let center = pos2(
            rect.left() + PAD + SLOT * 0.5 + self.depth as f32 * INDENT,
            rect.center().y,
        );
        let icon = Rect::from_center_size(center, vec2(SLOT, SLOT));
        if let Some(bot) = &self.portrait {
            draw.pictures.portrait(
                ui,
                draw.state,
                bot,
                Rect::from_center_size(center, egui::Vec2::splat(bot_picture::ROW as f32)),
            );
        } else {
            let mark = self
                .status
                .as_ref()
                .and_then(|s| s.icon)
                .filter(|_| !self.fold)
                .unwrap_or(self.icon);
            draw.pictures.icon(ui, mark, icon, colour);
        }
        let x = icon.right() + PAD;
        let mut right = rect.right() - PAD;
        let y = if self.meta.is_some() {
            rect.top() + 16.
        } else {
            center.y
        };
        let small = FontId::proportional(11.);
        if let Some(since) = self.since {
            let now = tsumugi_model::time::now_ms();
            let elapsed = tsumugi_model::work_elapsed(since, now);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(
                    60_000 - now.saturating_sub(since) % 60_000,
                ));
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    elapsed,
                    small.clone(),
                    theme.quiet,
                )
                .left()
                - 5.;
        }
        if let Some(status) = &self.status
            && self.meta.is_some()
        {
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    status.word,
                    small.clone(),
                    colour,
                )
                .left()
                - 5.;
        }
        for &(icon, n, tone) in self.counts.iter().rev() {
            if right < x + 55. {
                break;
            }
            let color = theme.tone(tone);
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    n.to_string(),
                    small.clone(),
                    color,
                )
                .left()
                - 3.;
            draw.pictures.icon(
                ui,
                icon,
                Rect::from_center_size(pos2(right - 6., y), vec2(12., 12.)),
                color,
            );
            right -= 17.;
        }
        let name_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(right.max(x), rect.bottom()));
        if let Some(edit) = view.overlays.rename.as_ref()
            && let Some((env, id)) = self.target.session()
            && edit.is_for(env, id, Place::Sidebar)
            && selected
        {
            filter::rename(ui, name_rect, edit, draw.out);
            return;
        }
        let text = painter.with_clip_rect(name_rect);
        let font = if self.unread {
            FontId::new(14., egui::FontFamily::Name("Bold".into()))
        } else {
            FontId::proportional(14.)
        };
        text.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            &self.name,
            font,
            ui.visuals().text_color(),
        );
        if let Some(meta) = &self.meta {
            painter
                .with_clip_rect(Rect::from_min_max(pos2(x, rect.top()), rect.max))
                .text(
                    pos2(x, rect.bottom() - 16.),
                    Align2::LEFT_CENTER,
                    meta,
                    small,
                    theme.quiet,
                );
        }
        if response.clicked() {
            self.click(
                self.fold && response.interact_pointer_pos().is_some_and(|p| p.x < x),
                draw.out,
            );
        }
        response.on_hover_text(&self.name);
    }
}
