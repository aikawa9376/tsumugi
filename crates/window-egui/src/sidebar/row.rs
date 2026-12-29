use super::{Draw, filter, summary::Count};
use crate::{emoji, pictures::Portrait, theme};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use tsumugi_core::{
    actions::Action,
    icons::Icon,
    msg::Msg,
    overlay::rename::Place,
    sidebar::{Identity, NodeKey, Panel},
    standing::{Standing, Tone},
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
    /// How many rows a heading has.
    pub total: Option<u64>,
    pub agent: Option<tsumugi_model::Agent>,
    pub hue: Option<&'static str>,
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
            total: None,
            agent: None,
            hue: None,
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
            theme.var("--select")
        } else if response.hovered() {
            theme.var("--track")
        } else if self
            .status
            .as_ref()
            .is_some_and(|s| s.tone == Tone::Attention)
        {
            theme.var("--wait-tint")
        } else if self.meta.is_some() {
            theme.var("--surface-faint")
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect.shrink2(vec2(0., 2.)), 5., fill);
        for depth in 0..self.depth {
            let x = rect.left() + GUIDE + depth as f32 * INDENT;
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                (1., theme.var("--divider")),
            );
        }
        let name_y = if self.meta.is_some() {
            rect.top() + 16.
        } else {
            rect.center().y
        };
        let center = pos2(
            rect.left() + PAD + SLOT * 0.5 + self.depth as f32 * INDENT,
            name_y,
        );
        let icon = Rect::from_center_size(center, vec2(SLOT, SLOT));
        let mut x = icon.right() + PAD;
        // Work that runs is a dot, as is what stands idle before a picture.
        let running = self
            .status
            .as_ref()
            .is_some_and(|s| s.tone == Tone::Working);
        let mark = self
            .status
            .as_ref()
            .filter(|s| !self.fold && s.tone != Tone::Idle)
            .and_then(|s| s.icon);
        if !self.fold && (running || self.portrait.is_some() && mark.is_none()) {
            let (size, colour) = if running {
                (3.5, theme.tone(Tone::Working))
            } else {
                (3., theme.var("--text-3"))
            };
            painter.circle_filled(center, size, colour);
        } else {
            let ink = match (mark, self.hue.or_else(|| theme::kind(self.icon))) {
                (None, Some(hue)) => theme.var(hue),
                _ => colour,
            };
            draw.pictures.icon(ui, mark.unwrap_or(self.icon), icon, ink);
        }
        if let Some(bot) = &self.portrait {
            let size = bot_picture::ROW as f32;
            draw.pictures.portrait(
                ui,
                draw.state,
                bot,
                theme,
                Rect::from_min_size(pos2(x, name_y - size * 0.5), egui::Vec2::splat(size)),
            );
            x += size + PAD;
        }
        let mut right = rect.right() - PAD;
        let y = name_y;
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
        if let Some(total) = self.total {
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    total.to_string(),
                    small.clone(),
                    theme.quiet,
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
            if tone == Tone::Working {
                painter.circle_filled(pos2(right - 6., y), 3.5, color);
            } else {
                draw.pictures.icon(
                    ui,
                    icon,
                    Rect::from_center_size(pos2(right - 6., y), vec2(12., 12.)),
                    color,
                );
            }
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
        let font = if self.unread || self.meta.is_some() {
            theme::bold(14.)
        } else {
            FontId::proportional(14.)
        };
        let ink = ui.visuals().text_color();
        let emoji = &mut draw.pictures.emoji;
        emoji.line(
            &painter,
            pos2(x, y),
            &self.name,
            font,
            ink,
            name_rect.width(),
        );
        if let Some(meta) = &self.meta {
            let left = icon.right() + PAD;
            let ink = theme.var("--text-3");
            let left = match self.agent {
                Some(agent) => {
                    let mark = Rect::from_center_size(
                        pos2(left + 6., rect.bottom() - 16.),
                        vec2(12., 12.),
                    );
                    draw.pictures.agent(ui, agent, mark, ink);
                    left + 18.
                }
                None => left,
            };
            let meta = theme::line(&painter, meta, small, ink, rect.right() - PAD - left);
            painter.galley(
                pos2(left, rect.bottom() - 16. - meta.size().y * 0.5),
                meta,
                ink,
            );
        }
        if response.clicked() {
            self.click(
                self.fold && response.interact_pointer_pos().is_some_and(|p| p.x < x),
                draw.out,
            );
        }
        response.on_hover_text(emoji::plain(&self.name));
    }
}
