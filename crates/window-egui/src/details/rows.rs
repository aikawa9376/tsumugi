//! How the panel draws its rows: an icon in the colour of what it is, a name,
//! and what is told of it at the right.
use crate::{pictures::Portrait, sidebar::Draw, theme};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Ui, pos2, vec2,
};
use tsumugi_core::{
    details::{self as d, Entry, Group},
    icons::Icon,
    msg::Msg,
};
use tsumugi_model::{
    repository::Change,
    timeline::{Status, rollup::Standing},
};

const LINE: f32 = 28.;
const KEY: f32 = 88.;

/// One row, from the left: its place in what holds it, a mark, a name, a chip
/// and what is told of it.
#[derive(Default)]
pub struct Line {
    pub depth: usize,
    pub icon: Option<(Icon, Color32)>,
    pub portrait: Option<Portrait>,
    /// What stands before the name in letters, as a file's status.
    pub letters: Vec<(char, Color32)>,
    pub name: String,
    pub strong: bool,
    pub quiet: bool,
    pub mono: bool,
    pub badge: Option<String>,
    pub tag: String,
    pub tag_ink: Option<Color32>,
    pub title: String,
    /// The share completed, from 0 to 100.
    pub share: Option<f32>,
}

impl Line {
    pub fn show(self, ui: &mut Ui, draw: &mut Draw<'_>, selected: bool) -> Response {
        let theme = draw.theme;
        let bar = if self.share.is_some() { 9. } else { 0. };
        let size = vec2(ui.available_width(), LINE + bar);
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, &self.name)
        });
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if selected || r.hovered() || r.has_focus() {
            let ground = if selected { "--select" } else { "--raised" };
            painter.rect_filled(rect, 6., theme.var(ground));
        }
        let y = rect.top() + LINE / 2.;
        let quiet = theme.var("--text-3");
        let small = FontId::proportional(11.);
        let mut x = rect.left() + 8. + 16. * self.depth as f32;
        let heading =
            matches!(self.icon, Some((Icon::ChevronRight | Icon::ChevronDown, _))) && self.quiet;
        let side = if heading { 12. } else { 13. };
        let mark = Rect::from_center_size(pos2(x + 6.5, y).round(), vec2(side, side));
        if let Some(portrait) = &self.portrait {
            draw.pictures
                .portrait(ui, draw.state, portrait, theme, mark.expand(1.));
            x += 21.;
        } else if let Some((icon, ink)) = self.icon {
            draw.pictures.icon(ui, icon, mark, ink);
            x += 21.;
        }
        for (letter, ink) in &self.letters {
            let at = pos2(x, y);
            painter.text(
                at,
                Align2::LEFT_CENTER,
                letter,
                FontId::monospace(12.),
                *ink,
            );
            x += 8.;
        }
        if !self.letters.is_empty() {
            x += 6.;
        }
        let mut right = rect.right() - 8.;
        if !self.tag.is_empty() {
            let room = (rect.width() * 0.40).max(24.);
            let ink = self.tag_ink.unwrap_or(quiet);
            let tag = theme::line(&painter, &self.tag, small.clone(), ink, room);
            right -= tag.size().x;
            painter.galley(pos2(right, y - tail(&tag)), tag, ink);
            right -= 8.;
        }
        if let Some(badge) = &self.badge {
            let room = rect.width() * 0.28;
            let chip = theme::line(&painter, badge, small, theme.var("--text-2"), room);
            let before = matches!(self.icon, Some((Icon::GitCommit, _)));
            let left = if before {
                x
            } else {
                right - chip.size().x - 12.
            };
            let at = Rect::from_min_size(pos2(left, y - 10.), vec2(chip.size().x + 12., 20.));
            let edge = theme.var("--line");
            painter.rect_stroke(at, 4., (1., edge), egui::StrokeKind::Inside);
            painter.galley(pos2(left + 6., y - tail(&chip)), chip, quiet);
            if before {
                x = at.right() + 8.;
            } else {
                right = left - 8.;
            }
        }
        let ink = match self.icon {
            _ if heading => theme.var("--text-2"),
            Some((Icon::Loader | Icon::AlertTriangle, ink)) if self.strong => ink,
            _ if self.quiet && !selected => quiet,
            _ => theme.var("--text"),
        };
        let font = match (self.strong, self.mono) {
            (true, _) => theme::bold(13.),
            (_, true) => FontId::monospace(12.),
            _ if heading => FontId::proportional(12.),
            _ => FontId::proportional(13.),
        };
        let left = pos2(x, y);
        let room = (right - x).max(0.);
        (draw.pictures.emoji).line(&painter, left, &self.name, font, ink, room);
        if let Some(share) = self.share {
            let track = Rect::from_min_max(
                pos2(x, rect.bottom() - 9.),
                pos2(rect.right() - 8., rect.bottom() - 5.),
            );
            meter(&painter, track, share, theme.var("--done"), theme);
        }
        if self.title.is_empty() {
            r
        } else {
            r.on_hover_text(self.title)
        }
    }
}

fn tail(galley: &egui::Galley) -> f32 {
    galley.size().y * 0.5
}

fn meter(painter: &egui::Painter, track: Rect, share: f32, ink: Color32, theme: &theme::Theme) {
    let round = CornerRadius::same(2);
    painter.rect_filled(track, round, theme.var("--select"));
    let width = track.width() * (share / 100.).clamp(0., 1.);
    let full = Rect::from_min_size(track.min, vec2(width, track.height()));
    painter.rect_filled(full, round, ink);
}

/// A value to read, its name in a column of its own.
pub fn fact(ui: &mut Ui, draw: &Draw<'_>, key: &str, value: &str) {
    fact_with_note(ui, draw, key, value, None);
}

/// A value to read with an optional hover tooltip and click-to-copy control.
pub fn fact_with_note(ui: &mut Ui, draw: &Draw<'_>, key: &str, value: &str, note: Option<&str>) {
    let theme = draw.theme;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(8.);
        let label = egui::RichText::new(key)
            .size(12.)
            .line_height(Some(crate::tokens::height::FACT))
            .color(theme.var("--text-3"));
        ui.allocate_ui(vec2(KEY, crate::tokens::height::FACT), |ui| {
            ui.set_width(KEY);
            ui.set_min_height(crate::tokens::height::FACT);
            ui.add(egui::Label::new(label).truncate());
        });
        ui.add_space(8.);
        let value_text = egui::RichText::new(value)
            .line_height(Some(crate::tokens::height::FACT))
            .size(13.)
            .color(theme.var("--text"));
        let r = ui.add(egui::Label::new(value_text).wrap().selectable(true));
        if let Some(note) = note {
            r.on_hover_text(note);
        }
    });
}

/// A fact whose value is drawn as a state badge, optionally with a note and
/// a "Dismiss" button (returning `true` if clicked).
pub fn fact_badge(
    ui: &mut Ui,
    draw: &Draw<'_>,
    key: &str,
    value: &str,
    tone: &str,
    note: Option<&str>,
    can_dismiss: bool,
) -> bool {
    let theme = draw.theme;
    let mut dismissed = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(8.);
        let label = egui::RichText::new(key)
            .size(12.)
            .line_height(Some(crate::tokens::height::FACT))
            .color(theme.var("--text-3"));
        ui.allocate_ui(vec2(KEY, crate::tokens::height::FACT), |ui| {
            ui.set_width(KEY);
            ui.set_min_height(crate::tokens::height::FACT);
            ui.add(egui::Label::new(label).truncate());
        });
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            super::panels::state_badge(ui, theme, value, tone);
            if can_dismiss {
                let r = crate::forms::parts::compact(ui, theme, "Dismiss", true)
                    .on_hover_text("Dismiss reply wait");
                crate::a11y::button(&r, "Dismiss reply wait");
                if r.clicked() {
                    dismissed = true;
                }
            }
            if let Some(note) = note {
                ui.label(
                    egui::RichText::new(note)
                        .size(12.)
                        .color(theme.var("--text-3")),
                );
            }
        });
    });
    dismissed
}

/// How much of something is used: its name and value over a bar, and what is
/// told of it below. `high` has the value in the bar's colour too.
pub fn gauge(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    icon: Option<Icon>,
    (label, value, note): (&str, &str, &str),
    used: f32,
    (ink, high): (Color32, bool),
) -> Response {
    const METER: f32 = 27.;
    let theme = draw.theme;
    let size = vec2(ui.available_width(), crate::tokens::height::GAUGE);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let y = rect.top() + 8.;
    let mut x = rect.left();
    if let Some(icon) = icon {
        let mark = Rect::from_center_size(pos2(x + 6., y).round(), vec2(14., 14.));
        draw.pictures.icon(ui, icon, mark, ink);
        x += 20.;
    }
    let painter = ui.painter();
    let font = FontId::proportional(12.);
    let end = pos2(rect.right(), y);
    let text = if high { ink } else { theme.var("--text") };
    let shown = painter.text(end, Align2::RIGHT_CENTER, value, font.clone(), text);
    let name = theme::line(
        painter,
        label,
        font,
        theme.var("--text-2"),
        (shown.left() - x - 6.).max(0.),
    );
    painter.galley(pos2(x, y - tail(&name)), name, text);
    let track = Rect::from_min_max(
        pos2(rect.left(), rect.top() + METER - 6.),
        pos2(rect.right(), rect.top() + METER - 1.),
    );
    meter(painter, track, used, ink, theme);
    if !note.is_empty() {
        let (font, ink) = (FontId::proportional(11.), theme.var("--text-3"));
        let line = theme::line(painter, note, font, ink, rect.width());
        let y = rect.bottom() - 5. - line.size().y;
        painter.galley(pos2(rect.left(), y), line, ink);
    }
    r.on_hover_text(note)
}

/// The colour a class of the panel names, as `state-glyph run`.
pub(super) fn tone_color(theme: &theme::Theme, tone: &str) -> Option<Color32> {
    let name = match tone.rsplit(' ').next()? {
        "run" | "working" => "--run",
        "wait" | "waiting" => "--wait",
        "done" => "--done",
        "fail" | "error" => "--fail",
        "coord" => "--coord",
        "idle" => "--text-3",
        "dropped" => "--dropped",
        _ => return None,
    };
    Some(theme.var(name))
}

fn toned(draw: &Draw<'_>, tone: &str) -> Option<Color32> {
    tone_color(draw.theme, tone)
}

/// The colour of the icons in a section whose rows are all of one kind.
fn hue(group: Group) -> Option<Icon> {
    match group {
        Group::ProjectSessions | Group::Sessions => Some(Icon::Message),
        Group::ProjectTasks => Some(Icon::Bug),
        Group::ProjectRepositories => Some(Icon::Folder),
        _ => None,
    }
}

pub fn file(draw: &Draw<'_>, change: &Change) -> Line {
    let ink = |staged: bool| {
        draw.theme.var(match (change.is_conflicted(), staged) {
            (true, _) => "--fail",
            (_, true) => "--done",
            _ => "--wait",
        })
    };
    let letters = change.status.chars().take(2).enumerate();
    let letters = letters.map(|(at, c)| (c, ink(at == 0 && change.status.len() > 1)));
    Line {
        letters: letters.collect(),
        name: change.shown(),
        mono: true,
        title: change.path.clone(),
        ..Line::default()
    }
}

fn status(status: Status) -> (Icon, &'static str) {
    match status {
        Status::Pending => (Icon::Circle, "--text-3"),
        Status::InProgress => (Icon::Loader, "--run"),
        Status::Completed => (Icon::Check, "--done"),
        Status::Blocked => (Icon::AlertTriangle, "--fail"),
    }
}

fn standing(standing: Standing) -> (Icon, &'static str) {
    match standing {
        Standing::Running => (Icon::Loader, "--run"),
        Standing::Done => (Icon::Check, "--done"),
        Standing::Failed => (Icon::AlertTriangle, "--fail"),
        Standing::AwaitingUser | Standing::Blocked => (Icon::AlertTriangle, "--wait"),
        Standing::Waiting => (Icon::Circle, "--text-3"),
    }
}

/// A card or file outside the link sections and revision log.
fn card(draw: &Draw<'_>, entry: &Entry, now: u64) -> Option<Line> {
    let ink = |name: &str| draw.theme.var(name);
    let quiet = ink("--text-3");
    let task = |line: &d::TaskLine, depth: usize| {
        let (icon, tone) = status(line.status);
        Line {
            depth,
            icon: Some((icon, ink(tone))),
            name: line.title.clone(),
            quiet: matches!(line.status, Status::Pending | Status::Completed),
            strong: matches!(line.status, Status::InProgress | Status::Blocked),
            ..Line::default()
        }
    };
    let chevron = |folded: bool| match folded {
        true => (Icon::ChevronRight, quiet),
        false => (Icon::ChevronDown, quiet),
    };
    Some(match entry {
        Entry::Changed(change) => file(draw, change),
        Entry::Compared(compared) => file(draw, &compared.change),
        Entry::Branch(b) => Line {
            quiet: true,
            name: match &b.base {
                Some(base) => format!("{} → {base}", b.head),
                None => b.head.clone(),
            },
            tag: format!("↑{} ↓{}  +{} −{}", b.ahead, b.behind, b.added, b.removed),
            title: b.note.clone().unwrap_or_default(),
            ..Line::default()
        },
        Entry::Operation(o) => Line {
            icon: Some((Icon::AlertTriangle, ink("--fail"))),
            name: format!("{} in progress", o.operation.name()),
            tag: match o.conflicts {
                0 => String::new(),
                n => format!("{n} in conflict"),
            },
            ..Line::default()
        },
        Entry::Completed { count, open } => Line {
            icon: Some(chevron(!open)),
            name: format!("Completed ({count})"),
            quiet: true,
            ..Line::default()
        },
        Entry::Tree(tree) => {
            let done = tree.leaves_done as f32 * 100. / tree.leaves.max(1) as f32;
            Line {
                icon: Some(chevron(tree.folded)),
                name: tree.title.clone(),
                strong: true,
                tag: format!("{}  {}", tree.label, tree.tag(now)),
                tag_ink: Some(ink(status(tree.status).1)),
                title: tree.current.clone().unwrap_or_default(),
                share: (tree.leaves > 0).then_some(done),
                ..Line::default()
            }
        }
        Entry::Task(line) => task(line, line.depth + 1),
        Entry::Below(d::Below::Step(step)) => task(&step.line, step.line.depth + 1),
        Entry::Below(d::Below::Node(node)) => {
            let (icon, tone) = standing(node.standing);
            Line {
                depth: node.depth,
                icon: Some((icon, ink(tone))),
                name: node.title.clone(),
                badge: node.code.clone(),
                tag: node.word.into(),
                tag_ink: Some(ink(tone)),
                title: node.current.clone().unwrap_or_default(),
                share: node.progress.map(f32::from),
                ..Line::default()
            }
        }
        Entry::Below(d::Below::Cut(cut)) => Line {
            depth: cut.depth,
            icon: Some((Icon::Dots, quiet)),
            name: cut.text(),
            quiet: true,
            ..Line::default()
        },
        Entry::Below(d::Below::Summary(sum)) => Line {
            name: "Progress".into(),
            tag: sum.progress.map(|p| format!("{p}%")).unwrap_or_default(),
            share: Some(sum.progress.map_or(0., f32::from)),
            ..Line::default()
        },
        Entry::TurnSnapshots => Line {
            icon: Some((Icon::Clock, quiet)),
            name: "Turn snapshots".into(),
            ..Line::default()
        },
        _ => return None,
    })
}

/// The rows of a part of the panel. `at` is where its first is in the list.
pub fn part(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    part: &d::Part,
    selected: Option<usize>,
    follow: bool,
    now: u64,
) {
    let view = &draw.state.view;
    let shown = &view.details.shown;
    let from = shown.worktree.clone().unwrap_or_default();
    let work = shown.joined(&draw.state.hosts, &draw.state.readings);
    let session = d::shown_session(&view.details, work.as_deref()).cloned();
    let mut lines: Vec<(usize, Line)> = Vec::new();
    let mut facts: Vec<(usize, (String, String))> = Vec::new();
    for (at, entry) in part.rows.iter().enumerate() {
        if let Some(line) = card(draw, entry, now) {
            lines.push((at, line));
        }
        if let Entry::Heading {
            group,
            count,
            folded,
        } = entry
        {
            let icon = if *folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            };
            let name = match group {
                Group::Branch => format!("{} · {count} changed", group.title()),
                Group::Changed => part
                    .said
                    .clone()
                    .unwrap_or_else(|| format!("{count} changed")),
                Group::Profiles => {
                    let agents = if *count == 1 { "agent" } else { "agents" };
                    format!("{} · {count} {agents}", group.title())
                }
                _ => part
                    .said
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| group.title().into()),
            };
            lines.push((
                at,
                Line {
                    icon: Some((icon, draw.theme.var("--text-3"))),
                    quiet: true,
                    tag: if *folded && name == group.title() {
                        count.to_string()
                    } else {
                        String::new()
                    },
                    name,
                    ..Line::default()
                },
            ));
        }
    }
    for section in d::link_sections(&part.rows, &from, &view.picker.home, now) {
        let ink = hue(section.group).and_then(theme::kind);
        for row in section.rows {
            if section.group == Group::About {
                facts.push((row.at, (row.label, row.tag)));
                continue;
            }
            let portrait = match part.rows.get(row.at) {
                Some(Entry::Overview(of)) if of.group == Group::ProjectBots => of
                    .target
                    .as_ref()
                    .and_then(|tab| Portrait::of_tab(view, tab)),
                _ => None,
            };
            let tone = toned(draw, row.tone);
            let color = tone.unwrap_or_else(|| draw.theme.var(ink.unwrap_or("--text-2")));
            lines.push((
                row.at,
                Line {
                    icon: Some((row.icon, color)),
                    portrait,
                    name: row.label,
                    badge: row.badge,
                    tag: row.tag,
                    title: row.target,
                    ..Line::default()
                },
            ));
        }
        if let Some((at, hidden)) = section.more {
            lines.push((
                at,
                Line {
                    icon: Some((Icon::Dots, draw.theme.var("--text-3"))),
                    name: "Show all".into(),
                    quiet: true,
                    tag: format!("{hidden} more"),
                    ..Line::default()
                },
            ));
        }
    }
    lines.sort_by_key(|(at, _)| *at);
    let mut lines = lines.into_iter().peekable();
    let mut facts = facts.into_iter().peekable();
    ui.spacing_mut().item_spacing.y = 2.;
    loop {
        match (lines.peek(), facts.peek()) {
            (line, Some((at, _))) if line.is_none_or(|(l, _)| l > at) => {
                if let Some((_, (label, value))) = facts.next() {
                    fact(ui, draw, &label, &value);
                }
            }
            (Some(_), _) => {
                if let Some((local, line)) = lines.next() {
                    let entry = part.rows.get(local);
                    let task_id = match entry {
                        Some(Entry::Overview(row)) if row.target.is_none() => row.task.clone(),
                        _ => None,
                    };
                    let at = part.at + local;
                    let on = selected == Some(at);
                    let r = line.show(ui, draw, on);
                    if follow && on {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        if let Some(id) = task_id {
                            draw.out
                                .push(Msg::LocalIssueShow(shown.environment.clone(), id));
                        } else {
                            draw.out.extend([
                                Msg::Focus(tsumugi_core::content::Area::Details),
                                Msg::DetailsClick(at),
                            ]);
                        }
                    }
                    if let Some(Entry::Operation(op)) = entry {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(24.);
                            for (label, key) in
                                [("Continue", d::Key::Resume), ("Abort", d::Key::Abort)]
                            {
                                let br = crate::forms::parts::compact(ui, draw.theme, label, true);
                                crate::a11y::button(&br, label);
                                if br.clicked() {
                                    draw.out.push(Msg::DetailsKey(key));
                                }
                            }
                            if op.conflicts > 0 {
                                let br = crate::forms::parts::compact(
                                    ui,
                                    draw.theme,
                                    "Resolve with agent",
                                    true,
                                );
                                crate::a11y::button(&br, "Resolve conflicts with agent");
                                if br.clicked() {
                                    draw.out.push(Msg::DetailsKey(d::Key::Resolve));
                                }
                            }
                        });
                    }
                    let kill_target = match entry {
                        Some(Entry::Process(p)) if !p.zombie => {
                            session.as_ref().map(|s| (s.clone(), p.clone()))
                        }
                        Some(Entry::Port(p)) if !p.process.zombie => {
                            session.as_ref().map(|s| (s.clone(), p.process.clone()))
                        }
                        Some(Entry::Listener(p, owner)) if !p.process.zombie => {
                            Some((owner.session(), p.process.clone()))
                        }
                        _ => None,
                    };
                    if let Some((owner_session, process)) = kill_target
                        && r.secondary_clicked()
                        && let Some(ask) = tsumugi_core::overlay::confirm::Ask::kill_process(
                            &shown.environment,
                            Some(&owner_session),
                            Some(&Entry::Process(process)),
                        )
                    {
                        draw.out.push(Msg::Confirm(Box::new(ask)));
                    }
                }
            }
            _ => break,
        }
    }
    if part.placed.component == d::Component::Log {
        let commits = part
            .rows
            .iter()
            .enumerate()
            .filter_map(|(local, entry)| match entry {
                Entry::Commit(commit) => Some((part.at + local, commit)),
                _ => None,
            });
        super::log::show(ui, draw, commits, selected, follow);
    }
}

/// Draws the row at `at` of the panel's list, and opens it at a press.
pub fn click(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    at: usize,
    line: Line,
    selected: Option<usize>,
    follow: bool,
) {
    let on = selected == Some(at);
    let r = line.show(ui, draw, on);
    if follow && on {
        r.scroll_to_me(None);
    }
    if r.clicked() {
        draw.out.extend([
            Msg::Focus(tsumugi_core::content::Area::Details),
            Msg::DetailsClick(at),
        ]);
    }
}
