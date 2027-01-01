use super::{
    Draw, filter,
    summary::{self, Count},
};
use crate::tokens::{
    height::{CARD, ENV_HEADING, LINE},
    space,
};
use crate::{chrome, emoji, machines::ui as machine_ui, pictures::Portrait, theme};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, pos2, vec2};
use std::time::{Duration, Instant};
use tsumugi_core::{
    actions::Action,
    icons::Icon,
    msg::Msg,
    overlay::{
        context_menu::Target as MenuTarget,
        naming::Kind as NamingKind,
        rename::{Place, Target as RenameTarget},
    },
    sidebar::{Identity, NodeKey, Panel},
    standing::{Standing, Tone},
    state::ViewState,
    tree::nav::Item,
};
use tsumugi_window_shared::{
    bot_picture,
    bulk_issues::{RowSelection, Selection, TreeRows, tree_controls},
    connection::{Mark as ConnMark, Standing as ConnStanding},
};

const HOLD: Duration = Duration::from_millis(500);

pub enum Hold {
    Wait(Duration),
    Fired,
}

#[derive(Default)]
pub struct IssuePress {
    active: Option<(Item, Pos2, Instant, bool)>,
    consumed: Option<Item>,
}

impl IssuePress {
    pub fn hold(&mut self, item: &Item, pos: Pos2, now: Instant) -> Option<Hold> {
        match &mut self.active {
            Some((held, origin, started, fired)) if held == item => {
                if *fired {
                    return None;
                }
                if origin.distance(pos) > 5. {
                    self.active = None;
                    return None;
                }
                let elapsed = now.saturating_duration_since(*started);
                if elapsed >= HOLD {
                    *fired = true;
                    self.consumed = Some(item.clone());
                    Some(Hold::Fired)
                } else {
                    Some(Hold::Wait(HOLD - elapsed))
                }
            }
            _ => {
                self.active = Some((item.clone(), pos, now, false));
                self.consumed = None;
                Some(Hold::Wait(HOLD))
            }
        }
    }

    pub fn cancel(&mut self, item: &Item) {
        if self.active.as_ref().is_some_and(|(held, ..)| held == item) {
            self.active = None;
        }
    }

    pub fn consume(&mut self, item: &Item) -> bool {
        if self.consumed.as_ref() == Some(item) {
            self.consumed = None;
            true
        } else {
            false
        }
    }
}

pub struct TreeBulk<'a> {
    pub rows: &'a TreeRows,
    pub selection: &'a mut Selection,
    pub press: &'a mut IssuePress,
}

const PROJECT: f32 = 36.;
const PAD: f32 = 8.;
const SLOT: f32 = 16.;
const INDENT: f32 = 14.;
const GUIDE: f32 = 15.;

#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Tree(Item),
    Agent(NodeKey),
    Environment(tsumugi_model::EnvironmentId),
    Naming,
}

impl Target {
    pub fn selected(&self, view: &ViewState) -> bool {
        match self {
            Self::Tree(i) => view.tree.selected.as_ref() == Some(i),
            Self::Agent(k) => view.sidebar.selected.as_ref() == Some(k),
            Self::Environment(_) | Self::Naming => false,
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
    fn rename_target(&self) -> Option<(&tsumugi_model::EnvironmentId, RenameTarget)> {
        if let Self::Tree(item) = self
            && let Item::Terminal(env, id) = item.own()
        {
            return Some((env, RenameTarget::Terminal(*id)));
        }
        self.session()
            .map(|(env, id)| (env, RenameTarget::Session(id.to_owned())))
    }

    fn renames_here(&self, view: &ViewState, selected: bool) -> bool {
        selected
            || match self {
                Self::Tree(item) => {
                    !matches!(item, Item::Gathered(_))
                        && view.tree.selected.as_ref().map(Item::own) != Some(item.own())
                }
                Self::Agent(_) => true,
                Self::Environment(_) | Self::Naming => false,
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
    pub group: bool,
    pub empty: bool,
    pub shown: bool,
    pub drafted: bool,
    pub chips: String,
    pub heading: bool,
    pub dim: bool,
    pub fold: bool,
    pub counts: Vec<Count>,
    /// How many rows a heading has.
    pub total: Option<u64>,
    /// What it says at its right, quietly: a branch, a session's code.
    pub tail: String,
    /// An issue's number, before its title.
    pub tag: Option<String>,
    /// How an issue stands, in place of the row's icon.
    pub mark: Option<(Icon, Tone)>,
    pub agent: Option<tsumugi_model::Agent>,
    pub hue: Option<&'static str>,
    /// Name and connection standing of a remote machine on its workspace row.
    pub remote: Option<(String, ConnStanding)>,
    /// Connection standing of an environment heading row in the Agents panel.
    pub env_standing: Option<ConnStanding>,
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
            group: false,
            empty: false,
            shown: false,
            drafted: false,
            chips: String::new(),
            heading: false,
            dim: false,
            fold: false,
            counts: Vec::new(),
            total: None,
            tail: String::new(),
            tag: None,
            mark: None,
            agent: None,
            hue: None,
            remote: None,
            env_standing: None,
            depth: depth.min(12),
        }
    }
    pub fn environment_heading(
        environment: tsumugi_model::EnvironmentId,
        name: String,
        standing: ConnStanding,
    ) -> Self {
        Self {
            env_standing: Some(standing),
            ..Self::new(Target::Environment(environment), name, 0)
        }
    }
    pub fn naming(kind: NamingKind, depth: usize) -> Self {
        let icon = match kind {
            NamingKind::Directory => Icon::Folder,
            NamingKind::File => Icon::File,
        };
        Self {
            icon,
            ..Self::new(Target::Naming, String::new(), depth)
        }
    }
    /// Where work is started by the row's `+`.
    fn starts(&self) -> Option<&Item> {
        match &self.target {
            Target::Tree(item @ (Item::Project(..) | Item::Workspace(..) | Item::Worktree(..))) => {
                Some(item)
            }
            Target::Tree(item)
                if matches!(item.own(), Item::Workspace(..) | Item::Worktree(..)) =>
            {
                Some(item)
            }
            _ => None,
        }
    }
    fn menu(&self) -> Option<MenuTarget> {
        match &self.target {
            Target::Tree(item) => Some(MenuTarget::Row(item.clone())),
            Target::Agent(_) => {
                let (env, id) = self.target.session()?;
                Some(MenuTarget::Agent(env.clone(), id.to_owned()))
            }
            Target::Environment(_) | Target::Naming => None,
        }
    }
    pub fn agent_heading(&self) -> bool {
        self.env_standing.is_some() || self.heading && matches!(self.target, Target::Agent(_))
    }
    pub fn height(&self) -> f32 {
        if self.agent_heading() {
            ENV_HEADING
        } else if self.meta.is_some() {
            CARD
        } else if self.group {
            LINE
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
            Target::Environment(_) | Target::Naming => {}
        }
    }

    pub fn show(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        id: egui::Id,
        draw: &mut Draw<'_>,
        mut bulk: Option<&mut TreeBulk<'_>>,
    ) {
        if let Some(standing) = self.env_standing {
            let painter = ui.painter_at(rect);
            let y = rect.center().y;
            let mut x = rect.left() + PAD;
            let mut right = rect.right() - PAD;
            if standing.mark != ConnMark::Connected {
                machine_ui::paint_dot(&painter, pos2(x + 4., y), draw.theme, standing.mark);
                x += 12.;
            }
            if standing.mark == ConnMark::Stopped {
                machine_ui::paint_tag(
                    &painter,
                    &mut right,
                    y,
                    "Last reported",
                    draw.theme.var("--text-3"),
                );
            }
            if let Some(note) = standing.note {
                machine_ui::paint_pill(ui, &painter, &mut right, y, draw, note);
            }
            let font = FontId::proportional(11.);
            let ink = draw.theme.var("--text-3");
            let label = theme::line(&painter, &self.name, font, ink, (right - x).max(1.));
            painter.galley(pos2(x, y - label.size().y * 0.5), label, ink);
            return;
        }
        if matches!(self.target, Target::Naming) {
            let Some(naming) = draw.state.view.overlays.naming.as_ref() else {
                return;
            };
            let painter = ui.painter_at(rect);
            let theme = draw.theme;
            for depth in 0..self.depth {
                let gx = rect.left() + GUIDE + depth as f32 * INDENT;
                painter.line_segment(
                    [pos2(gx, rect.top()), pos2(gx, rect.bottom())],
                    (1., theme.var("--divider")),
                );
            }
            let center = pos2(
                rect.left() + PAD + SLOT * 0.5 + self.depth as f32 * INDENT,
                rect.center().y,
            );
            let icon = Rect::from_center_size(center, vec2(SLOT, SLOT));
            let ink = theme::kind(self.icon).map_or(theme.quiet, |hue| theme.var(hue));
            draw.pictures.icon(ui, self.icon, icon, ink);
            let field_rect = Rect::from_min_max(
                pos2(icon.right() + PAD, rect.top() + 2.),
                pos2(
                    (rect.right() - PAD).max(icon.right() + PAD + 40.),
                    rect.bottom() - 2.,
                ),
            );
            filter::naming(ui, field_rect, naming, draw.out);
            return;
        }
        let view = &draw.state.view;
        let selected = self.target.selected(view);
        let response = ui.interact(rect, id, Sense::click());
        crate::a11y::tree_row(
            &response,
            selected,
            &self.name,
            self.status
                .as_ref()
                .map(|s| s.word)
                .or_else(|| (self.tail == "Freed").then_some("Freed")),
        );
        if selected {
            crate::everyday::selected(ui, rect);
        }
        let painter = ui.painter_at(rect);
        let theme = draw.theme;
        let quiet = theme.var(if self.empty { "--text-4" } else { "--text-3" });
        let colour = self.status.as_ref().map_or(quiet, |s| theme.tone(s.tone));
        let keys = view.content.focus == tsumugi_core::content::Area::Sidebar;
        crate::a11y::expanded(&response, || match &self.target {
            Target::Tree(item) => item.fold_key().map(|_| view.tree.is_open(item)),
            Target::Agent(_) if self.fold => Some(matches!(self.icon, Icon::ChevronDown)),
            _ => None,
        });
        if selected && keys {
            crate::a11y::logical_focus(&response);
        }
        let fill = if selected {
            theme.var(if keys { "--select" } else { "--raised" })
        } else if self.shown {
            theme.var("--accent-tint-soft")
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
        let start = if self.depth == 0 {
            rect.left()
        } else {
            rect.left() + GUIDE + (self.depth - 1) as f32 * INDENT + space::XS
        };
        let ground = rect.with_min_x(start.min(rect.right())).shrink2(vec2(
            0.,
            if self.meta.is_some() {
                space::MD
            } else {
                space::XS
            } * 0.5,
        ));
        if selected {
            let y = rect.top() + if self.meta.is_some() { 18. } else { 15. };
            draw.state.focus_row(
                ui,
                tsumugi_core::content::Area::Sidebar,
                pos2(ground.left() + 17., y),
            );
            let item = match &self.target {
                Target::Tree(item) => egui::Id::unique(item),
                Target::Agent(key) => match &key.identity {
                    Identity::Session(id) => egui::Id::unique((&key.environment, "session", id)),
                    Identity::Parent(id) => egui::Id::unique((&key.environment, "parent", id)),
                    Identity::Project(id) => egui::Id::unique((&key.environment, "project", id)),
                },
                _ => id,
            };
            crate::motion::Selection::row(ui, item, ground, fill, 0, None);
        } else {
            painter.rect_filled(ground, 0., fill);
        }
        for depth in 0..self.depth {
            let x = rect.left() + GUIDE + depth as f32 * INDENT;
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                (1., theme.var("--divider")),
            );
        }
        let name_y = if self.meta.is_some() {
            rect.top() + space::XL + space::XS
        } else {
            rect.center().y
        };
        let center = pos2(
            rect.left() + PAD + SLOT * 0.5 + self.depth as f32 * INDENT,
            name_y,
        );
        let icon = Rect::from_center_size(center, vec2(SLOT, SLOT));
        let mut x = icon.right() + PAD;
        let running = self
            .status
            .as_ref()
            .is_some_and(|s| s.tone == Tone::Working);
        let mark = self
            .status
            .as_ref()
            .filter(|s| !self.fold && s.tone != Tone::Idle)
            .and_then(|s| s.icon);
        let bulk_item = match (&self.target, bulk.as_deref()) {
            (Target::Tree(item), Some(bulk)) => bulk
                .rows
                .items
                .get(item)
                .map(|(group, issue)| (item, group.clone(), issue.clone())),
            _ => None,
        };
        let selecting = match (&bulk_item, bulk.as_deref()) {
            (Some((_, group, _)), Some(bulk)) => tree_controls(bulk.selection, group),
            _ => false,
        };
        let mut checkbox_clicked = false;
        if selecting
            && let (Some((item, group, issue)), Some(bulk)) = (&bulk_item, bulk.as_deref_mut())
        {
            let checked = bulk.selection.contains(group, &issue.id);
            let box_rect = Rect::from_center_size(center, vec2(14., 14.));
            let checkbox = ui.interact(
                box_rect.expand(3.),
                response.id.with("select"),
                Sense::click(),
            );
            checkbox.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::CheckBox,
                    true,
                    checked,
                    format!("Select issue {}", issue.label()),
                )
            });
            painter.rect_stroke(
                box_rect,
                3.,
                (1., theme.var("--line-strong")),
                egui::StrokeKind::Inside,
            );
            if checked {
                painter.rect_filled(box_rect.shrink(3.), 2., theme.accent);
            }
            if checkbox.clicked() {
                draw.out.push(Msg::SidebarPanel(Panel::Tree));
                draw.out.push(Msg::TreeCursor((*item).clone()));
                bulk.selection.toggle(group, &issue.id);
                checkbox_clicked = true;
            }
        } else if let Some((icon_, tone)) = self.mark {
            let ink = crate::working_mark::ink(
                ui,
                icon,
                theme.tone(tone),
                tone == Tone::Working && icon_ == Icon::Loader,
            );
            match icon_ {
                Icon::Circle => _ = painter.circle_filled(center, 3., theme.var("--text-3")),

                mark => draw.pictures.icon(ui, mark, icon, ink),
            }
        } else if !self.fold && running {
            super::working_dot(ui, center, theme.tone(Tone::Working));
        } else if !self.fold && (self.portrait.is_some() || self.status.is_some()) && mark.is_none()
        {
            painter.circle_filled(center, 3., theme.var("--text-3"));
        } else {
            let ink = if self.dim {
                theme.var("--text-3")
            } else {
                match (mark, self.hue.or_else(|| theme::kind(self.icon))) {
                    (None, Some(hue)) => theme.var(hue),
                    _ => colour,
                }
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
        if let Some(item) = self.starts() {
            let plus = Rect::from_center_size(pos2(right - 6., y), vec2(22., 22.));
            let button = ui.interact(plus, response.id.with("start"), Sense::click());
            crate::a11y::button(&button, "Start work here");
            let ink = if button.hovered() {
                theme.accent
            } else {
                theme.var("--text-3")
            };
            draw.pictures.icon(ui, Icon::Plus, plus.shrink(4.), ink);
            if button.clicked() {
                let target = MenuTarget::Start(item.clone());
                chrome::menu::open(plus.left_bottom(), target, draw.out);
            }
            button.on_hover_text("Start work here");
            right -= 22.;
        }
        if let Some((machine, standing)) = &self.remote {
            let badge_right = right;
            if let Some(note) = standing.note {
                machine_ui::paint_pill(ui, &painter, &mut right, y, draw, note);
            }
            let icon_rect = Rect::from_center_size(pos2(right - 6., y), vec2(12., 12.));
            draw.pictures
                .icon(ui, Icon::Server, icon_rect, theme.var("--text-3"));
            right = icon_rect.left() - 4.;
            if standing.mark != ConnMark::Connected {
                machine_ui::paint_dot(&painter, pos2(right - 3.5, y), theme, standing.mark);
                right -= 11.;
            }
            let badge =
                Rect::from_min_max(pos2(right, rect.top()), pos2(badge_right, rect.bottom()));
            ui.interact(badge, response.id.with("remote"), Sense::hover())
                .on_hover_text(format!(
                    "On {machine}, another machine: {}",
                    standing.words()
                ));
        }
        if !self.tail.is_empty() {
            let ink = theme.var("--text-3");
            let room = (right - x) * 0.5;
            let tail = theme::line(&painter, &self.tail, small.clone(), ink, room);
            right -= tail.size().x;
            painter.galley(pos2(right, y - tail.size().y * 0.5), tail, ink);
            right -= 6.;
        }
        let wide = rect.width() > 200.;
        if let Some(status) = &self.status
            && wide
            && self.meta.is_some()
            // Under "Waiting on you" the second line says what it waits for.
            && !matches!(self.target, Target::Tree(Item::Waiting(..)))
        {
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    status.word,
                    theme::bold(11.),
                    colour,
                )
                .left()
                - 8.;
        }
        // How long it works gives way to the name.
        let beside =
            if self.drafted { 20. } else { 0. } + if self.chips.is_empty() { 0. } else { 20. };
        let roomy = right - x - beside > 100.;
        if wide
            && roomy
            && let Some(since) = self.since
        {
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
                - 8.;
        }
        if !self.chips.is_empty() {
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    &self.chips,
                    FontId::proportional(10.),
                    if self.shown { theme.accent } else { quiet },
                )
                .left()
                - 8.;
        }
        if self.drafted {
            draw.pictures.icon(
                ui,
                Icon::Pencil,
                Rect::from_center_size(pos2(right - 6., y), vec2(12., 12.)),
                theme.accent,
            );
            right -= 20.;
        }
        if let Some(total) = self.total {
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    total.to_string(),
                    FontId::proportional(12.),
                    quiet,
                )
                .left()
                - 5.;
        }
        // An agents' group has the room to say what its numbers count.
        let said = self.heading && matches!(self.target, Target::Agent(_)) && rect.width() > 255.;
        for &(icon, n, tone) in self.counts.iter().rev() {
            if right < x + 55. {
                break;
            }
            let color = theme.tone(tone);
            right = painter
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    match summary::word(tone).filter(|_| said) {
                        Some(word) => format!("{n} {word}"),
                        None => n.to_string(),
                    },
                    FontId::proportional(if said { 11. } else { 10. }),
                    color,
                )
                .left()
                - 3.;
            let mark = Rect::from_center_size(pos2(right - 6., y), vec2(12., 12.));
            if tone == Tone::Working && n > 0 {
                super::working_dot(ui, mark.center(), color);
            } else {
                draw.pictures.icon(ui, icon, mark, color);
            }
            right -= if said { 20. } else { 14. };
        }
        let name_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(right.max(x), rect.bottom()));
        if let Some(edit) = view.overlays.rename.as_ref()
            && let Some((env, id)) = self.target.rename_target()
            && edit.is_for(env, &id, Place::Sidebar)
            && self.target.renames_here(view, selected)
        {
            let field =
                Rect::from_center_size(pos2(name_rect.center().x, y), vec2(name_rect.width(), 22.));
            filter::rename(ui, field, edit, draw.out);
            return;
        }
        let font = if self.group {
            FontId::proportional(12.)
        } else if self.unread
            || self.shown
            || self.meta.is_some()
            || (self.heading && matches!(self.target, Target::Agent(_)))
        {
            theme::bold(13.)
        } else if matches!(&self.target, Target::Tree(i) if matches!(i.own(),Item::Worktree(..))) {
            FontId::monospace(12.)
        } else {
            FontId::proportional(13.)
        };
        let ink = if self.group {
            quiet
        } else if self.dim || self.heading {
            theme.var("--text-2")
        } else {
            theme.var("--text")
        };
        if let Some(tag) = &self.tag {
            let at = pos2(x, y);
            let font = FontId::proportional(13.);
            let quiet = theme.var("--text-3");
            x = painter
                .text(at, Align2::LEFT_CENTER, tag, font, quiet)
                .right()
                + PAD;
        }
        let emoji = &mut draw.pictures.emoji;
        emoji.line(
            &painter,
            pos2(x, y),
            &self.name,
            font,
            ink,
            (right - x).max(1.),
        );
        if let Some(meta) = &self.meta {
            let left = icon.right() + PAD;
            let ink = theme.var("--text-3");
            let left = match self.agent {
                Some(agent) => {
                    let mark = Rect::from_center_size(
                        pos2(left + 6., rect.bottom() - space::XL),
                        vec2(12., 12.),
                    );
                    draw.pictures.agent(ui, agent, mark, ink);
                    left + 18.
                }
                None => left,
            };
            let meta = theme::line(&painter, meta, small, ink, rect.right() - PAD - left);
            painter.galley(
                pos2(left, rect.bottom() - space::XL - meta.size().y * 0.5),
                meta,
                ink,
            );
        }
        if let (Some((item, group, issue)), Some(bulk)) = (&bulk_item, bulk.as_deref_mut()) {
            let (primary_down, pos) =
                ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
            if !checkbox_clicked && response.is_pointer_button_down_on() && primary_down {
                if let Some(pos) = pos {
                    match bulk.press.hold(item, pos, Instant::now()) {
                        Some(Hold::Wait(wait)) => ui.ctx().request_repaint_after(wait),
                        Some(Hold::Fired) => {
                            draw.out.push(Msg::TreeCursor((*item).clone()));
                            RowSelection::Select.apply(bulk.selection, group, &issue.id);
                        }
                        None => {}
                    }
                }
            } else if !primary_down {
                bulk.press.cancel(item);
            }
        }
        if response.secondary_clicked()
            && let Some(at) = response.interact_pointer_pos()
            && let Some(target) = self.menu()
        {
            chrome::menu::open_for(draw.state, at, target, draw.out);
        }
        if !checkbox_clicked
            && response.double_clicked()
            && let Some((env, id)) = self.target.rename_target()
        {
            let panel = match &self.target {
                Target::Agent(_) => Panel::Agents,
                _ => Panel::Tree,
            };
            draw.out.push(Msg::SidebarPanel(panel));
            draw.out.push(Msg::RenameStart {
                environment: env.clone(),
                id,
                place: Place::Sidebar,
            });
            return;
        }
        if !checkbox_clicked && response.clicked() {
            if let (Some((item, group, issue)), Some(bulk)) = (&bulk_item, bulk.as_deref_mut()) {
                if bulk.press.consume(item) {
                    return;
                }
                let mods = ui.input(|i| i.modifiers);
                if let Some(action) = RowSelection::click(mods.ctrl, mods.mac_cmd) {
                    draw.out.push(Msg::TreeCursor((*item).clone()));
                    action.apply(bulk.selection, group, &issue.id);
                    return;
                }
            }
            self.click(
                self.fold && response.interact_pointer_pos().is_some_and(|p| p.x < x),
                draw.out,
            );
        } else if let (Some((item, ..)), Some(bulk)) = (&bulk_item, bulk)
            && !ui.input(|i| i.pointer.primary_down())
        {
            bulk.press.consume(item);
        }
        let tip = if self.dim && self.tail == "Freed" {
            format!(
                "{} · Freed (loads again when shown)",
                emoji::plain(&self.name)
            )
        } else {
            emoji::plain(&self.name)
        };
        let tip = match &self.target {
            Target::Tree(item) => format!("{tip}\n{}", row_tip(item)),
            _ => tip,
        };
        response.on_hover_text(tip);
    }
}

fn row_tip(item: &Item) -> &'static str {
    use tsumugi_core::tree::nav;
    use tsumugi_model::github::Listing;
    match item {
        Item::Workspace(_, _) => {
            "A workspace: a git repository or a directory sessions run in. Enter folds it; n starts a session there"
        }
        Item::Worktree(_, _) => {
            "A worktree: a checkout of the repository, on a branch of its own. A click folds or unfolds it; Enter or l unfolds it while folded, else opens its session; n starts a session in it, $ a shell"
        }
        Item::Session(_, _) | Item::Waiting(_, _) => "A session. Enter opens it",
        Item::Terminal(_, _) => {
            "A terminal tsumugi runs. Enter shows it; closing its tab leaves it running"
        }
        Item::Browser(..) => "A page of the browser. Enter shows it; closing its tab ends the page",
        Item::Across(..) => {
            "What runs in every worktree of the repository, of one kind. Enter folds it"
        }
        Item::Gathered(own) | Item::InTask(_, own) | Item::InProject(_, own) => row_tip(own),
        Item::Project(..) => {
            "A project: the repositories of one product, its material and the sessions working across them. Enter folds it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Tasks) => {
            "The tasks of the project, each led by a session of its own. Enter folds it; n starts a task"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Bots) => {
            "The project's bots, each an agent kept with a soul and a memory of its own. Enter folds it"
        }
        Item::Bot(..) => {
            "A bot of the project; its row stands for its Home Chat, which Enter opens. Several Home Chats are listed under it; its sheet changes it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Repositories) => {
            "The repositories of the project and what runs in each. Enter folds it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Resources) => {
            "The material kept for the whole project, which its sessions are told. Enter folds it"
        }
        Item::ProjectPart(_, _, nav::ProjectPart::Issues) => {
            "The project's tasks saved and not started. Enter folds it; n saves one"
        }
        Item::Resource(..) => "Material kept for the project. Enter opens it",
        Item::Task(..) => {
            "A task of the project and what its work runs. Enter folds it; g s starts one not started"
        }
        Item::Heading(..) => "What runs in the worktree, of one kind. Enter folds it",
        Item::File { dir: true, .. } => {
            "A directory of the worktree. l goes into it, h folds it or the one it is in, Enter folds or unfolds it"
        }
        Item::File { .. } => "A file of the worktree",
        Item::GitHub(_, _, Listing::Issues) => {
            "Local issues and issues open on GitHub. Enter folds it"
        }
        Item::GitHub(..) => {
            "What is open on GitHub of the repository, as gh sees it there. Enter folds it"
        }
        Item::GitHubItem(_, _, Listing::Pulls, _) => {
            "A pull request open on GitHub. Enter shows it with its comments, g x opens it in the browser; n starts a session in a worktree at its head"
        }
        Item::GitHubItem(..) => {
            "An issue open on GitHub. Enter shows it with its comments, g x opens it in the browser; n starts a session on it"
        }
        Item::LocalIssue(..) => "A local issue. Enter shows its description; ▸ starts work on it",
        Item::GitHubFailed(..) => "Why gh could not say what is open on GitHub",
        Item::Pending(..) => {
            "A worktree being made. It goes once a session's draft opens in it; one that failed stays until x puts it away"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::EnvironmentId;

    #[test]
    fn gathered_session_has_the_session_tip() {
        let own = Item::Session(EnvironmentId::new("local"), "s1".into());
        assert_eq!(
            row_tip(&Item::Gathered(Box::new(own))),
            "A session. Enter opens it"
        );
    }

    #[test]
    fn renames_here_picks_only_one_row_when_session_is_gathered() {
        let env = EnvironmentId::new("local");
        let own = Item::Session(env, "s1".into());
        let gathered = Item::Gathered(Box::new(own.clone()));
        let mut view = ViewState::default();
        view.tree.selected = Some(gathered.clone());
        assert!(Target::Tree(gathered.clone()).renames_here(&view, true));
        assert!(!Target::Tree(own.clone()).renames_here(&view, false));

        view.tree.selected = None;
        assert!(!Target::Tree(gathered).renames_here(&view, false));
        assert!(Target::Tree(own).renames_here(&view, false));
    }

    #[test]
    fn issue_press_fires_after_hold_and_cancels_on_motion() {
        let item = Item::Task(EnvironmentId::new("local"), "t1".into());
        let start = Instant::now();
        let mut press = IssuePress::default();
        assert!(matches!(
            press.hold(&item, pos2(10., 10.), start),
            Some(Hold::Wait(_))
        ));
        assert!(
            press
                .hold(&item, pos2(20., 10.), start + Duration::from_millis(100))
                .is_none()
        );
        assert!(!press.consume(&item));

        assert!(matches!(
            press.hold(&item, pos2(10., 10.), start),
            Some(Hold::Wait(_))
        ));
        assert!(matches!(
            press.hold(&item, pos2(12., 12.), start + HOLD),
            Some(Hold::Fired)
        ));
        assert!(
            press
                .hold(
                    &item,
                    pos2(12., 12.),
                    start + HOLD + Duration::from_millis(50)
                )
                .is_none()
        );
        assert!(press.consume(&item));
        assert!(!press.consume(&item));
    }

    #[test]
    fn sidebar_line_and_card_heights() {
        let mut row = Row::new(Target::Naming, String::new(), 0);
        assert_eq!(row.height(), 30.);
        row.meta = Some("作業中".into());
        assert_eq!(row.height(), 58.);
    }
}
