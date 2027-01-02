//! The agent board: a column for each lane, a card for each session or task.
//! A card is quiet: a bar at its side and its glyph say how it stands.
use super::{open, search};
use crate::theme::ScrollExt;
use crate::{review::Actions, sidebar::Draw, theme, theme::Theme};
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Response, Role, ScrollArea, Sense, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use tsumugi_core::{
    actions::Action,
    board::{self, Card, Lane},
    content::{Area, Tab, WindowId},
    msg::Msg,
    viewers::ViewerAction as V,
};

const NARROW: f32 = 240.;
const GAP: f32 = 12.;
const PAD: f32 = 12.;

/// A choice of the board's bar, lit while it is on.
fn chip(ui: &mut Ui, theme: &Theme, on: bool, label: &str, count: Option<usize>) -> Response {
    let font = FontId::proportional(12.);
    let ink = theme.var(if on { "--accent" } else { "--text-2" });
    let name = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let count = count.map(|n| {
        let quiet = theme.var("--text-3");
        ui.painter()
            .layout_no_wrap(n.to_string(), FontId::proportional(11.), quiet)
    });
    let beside = count.as_ref().map_or(0., |c| c.size().x + 4.);
    let size = vec2(name.size().x + beside + 16., 24.);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label));
    let ground = match (on, r.hovered()) {
        (true, _) => "--accent-tint",
        (_, true) => "--select",
        _ => "--raised",
    };
    ui.painter().rect_filled(rect, 10., theme.var(ground));
    let y = rect.center().y - name.size().y / 2.;
    let end = rect.left() + 8. + name.size().x;
    ui.painter().galley(pos2(rect.left() + 8., y), name, ink);
    if let Some(count) = count {
        ui.painter().galley(
            pos2(end + 4., rect.center().y - count.size().y / 2.),
            count,
            theme.quiet,
        );
    }
    r
}

pub(super) fn show(ui: &mut Ui, id: WindowId, tab: &Tab, changed: bool, draw: &mut Draw<'_>) {
    let state = draw.state;
    let b = &state.view.board;
    let completions = &state.view.tree.completions;
    let lanes = b.lanes_with(&state.hosts, Some(&state.readings), completions);
    egui::Frame::new()
        .inner_margin(egui::Margin {
            bottom: 16,
            ..egui::Margin::symmetric(16, 8)
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 8.);
            bar(ui, id, tab, lanes.iter().map(|l| l.cards.len()).sum(), draw);
            ui.horizontal_wrapped(|ui| {
                for lane in b.columns() {
                    if chip(ui, draw.theme, b.states.contains(&lane), lane.label(), None).clicked()
                    {
                        draw.out.push(Msg::BoardLane(lane))
                    }
                }
                let (gap, _) = ui.allocate_exact_size(vec2(9., 16.), Sense::hover());
                ui.painter().vline(
                    gap.center().x,
                    gap.y_range(),
                    (1., draw.theme.var("--line-strong")),
                );
                for p in b.projects(&state.hosts, completions) {
                    let on = b.projects.contains(&p.name);
                    if chip(ui, draw.theme, on, &p.name, Some(p.count)).clicked() {
                        draw.out.push(Msg::BoardProject(p.name))
                    }
                }
                let narrowed =
                    !b.states.is_empty() || !b.projects.is_empty() || !b.query.is_empty();
                if narrowed && chip(ui, draw.theme, false, "Clear all", None).clicked() {
                    draw.out.push(Msg::Window(Action::BoardClear))
                }
            });
            ui.add_space(4.);
            let count = lanes.len().max(1) as f32;
            let room = ui.available_size();
            let width = ((room.x - GAP * (count - 1.)) / count).max(NARROW).floor();
            ScrollArea::horizontal()
                .auto_shrink([false, false])
                .show_scroll(ui, draw.theme, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for lane in lanes {
                            let size = vec2(width, room.y);
                            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                            column(ui, id, rect, lane.lane, &lane.cards, changed, draw);
                        }
                    });
                });
        });
}

fn bar(ui: &mut Ui, id: WindowId, tab: &Tab, total: usize, draw: &mut Draw<'_>) {
    let b = &draw.state.view.board;
    ui.horizontal(|ui| {
        for (tasks, label) in [(false, "Sessions"), (true, "Tasks")] {
            if chip(ui, draw.theme, tasks == b.tasks, label, None).clicked() {
                draw.out.push(Msg::BoardTasks(tasks))
            }
        }
        let total = egui::RichText::new(format!("{total} total")).size(12.);
        ui.label(total.color(draw.theme.quiet));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !b.tasks {
                for (on, label, tip, action) in [
                    (
                        b.group,
                        "Group by opener",
                        "Fold the sessions a session opened under its card",
                        Action::BoardGroup,
                    ),
                    (
                        b.show_idle,
                        "Show idle",
                        "Show agents that finished and have been quiet for half an hour",
                        Action::BoardIdle,
                    ),
                ] {
                    if chip(ui, draw.theme, on, label, None)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        draw.out.push(Msg::Window(action))
                    }
                }
            }
            let mut query = b.query.clone();
            let r = ui.add(
                egui::TextEdit::singleline(&mut query)
                    .id(search())
                    .hint_text("Search cards")
                    .desired_width(257.)
                    .min_size(vec2(0., 28.))
                    .align(egui::Align2::LEFT_CENTER)
                    .frame(
                        egui::Frame::NONE
                            .inner_margin(egui::Margin {
                                left: 27,
                                right: 8,
                                top: 0,
                                bottom: 0,
                            })
                            .corner_radius(6.)
                            .stroke((1., draw.theme.var("--line-strong"))),
                    ),
            );
            if r.has_focus() {
                ui.painter()
                    .rect_stroke(r.rect, 6., (1., draw.theme.accent), StrokeKind::Inside);
            }
            let at = pos2(r.rect.left() + 15., r.rect.center().y);
            draw.pictures.icon(
                ui,
                tsumugi_core::icons::Icon::Search,
                Rect::from_center_size(at, vec2(13., 13.)),
                draw.theme.quiet,
            );
            crate::a11y::field(&r, "Search the agent board");
            for a in Actions::take(ui, id, tab) {
                if a == V::Reload {
                    r.request_focus()
                } else {
                    r.surrender_focus()
                }
            }
            if r.gained_focus() {
                draw.out.push(Msg::BoardSearching(true))
            }
            if r.changed() {
                draw.out.push(Msg::BoardQuery(query))
            }
            if r.lost_focus() {
                draw.out.push(Msg::BoardSearching(false));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    draw.out.push(Msg::BoardQuery(String::new()))
                }
                draw.out.push(Msg::Focus(Area::Console))
            }
        });
    });
}

fn column(
    ui: &mut Ui,
    id: WindowId,
    rect: Rect,
    lane: Lane,
    cards: &[Card],
    changed: bool,
    draw: &mut Draw<'_>,
) {
    let theme = draw.theme;
    let painter = ui.painter();
    painter.rect_filled(rect, 10., theme.var("--side"));
    let y = rect.top() + 18.;
    let ink = theme.var("--text-2");
    let left = pos2(rect.left() + 12., y);
    painter.text(
        left,
        Align2::LEFT_CENTER,
        lane.label(),
        theme::bold(12.),
        ink,
    );
    let right = pos2(rect.right() - 12., y);
    let font = FontId::proportional(12.);
    let count = cards.len().to_string();
    painter.text(right, Align2::RIGHT_CENTER, count, font, theme.quiet);
    let inner = Rect::from_min_max(rect.min + vec2(0., 37.), rect.max);
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(lane.label())
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    ui.spacing_mut().item_spacing.y = 8.;
    let margin = egui::Margin {
        left: 8,
        right: 12,
        top: 0,
        bottom: 8,
    };
    if cards.is_empty() {
        egui::Frame::NONE.inner_margin(margin).show(&mut ui, |ui| {
            ui.label(egui::RichText::new("None").size(12.).color(theme.quiet));
        });
        return;
    }
    let selected = draw.state.view.board.selected();
    ScrollArea::vertical()
        .id_salt(lane.label())
        .auto_shrink([false, false])
        .content_margin(margin)
        .show_scroll(&mut ui, theme, |ui| {
            for c in cards {
                let on = selected == Some(&c.key());
                let r = card(ui, id, c, on, draw);
                if on && changed {
                    r.scroll_to_me(None)
                }
            }
        });
}

/// Writes in a card from the top down.
struct Pen {
    rect: Rect,
    y: f32,
}

impl Pen {
    /// `text` in at most `lines` lines, after `who` says it.
    fn said(&mut self, ui: &Ui, theme: &Theme, who: &str, text: &str, ink: Color32, lines: usize) {
        use egui::text::{LayoutJob, TextFormat, TextWrapping};
        let font = FontId::proportional(12.);
        let mut job = LayoutJob::default();
        let quiet = theme.var("--text-3");
        if !who.is_empty() {
            job.append(who, 0., TextFormat::simple(theme::bold(12.), quiet));
        }
        let space = if who.is_empty() { 0. } else { 6. };
        // One paragraph: a card has no room for the breaks of a message.
        let words = text.split_whitespace().take(120).collect::<Vec<_>>();
        let words = crate::emoji::plain(&words.join(" "));
        job.append(&words, space, TextFormat::simple(font, ink));
        job.wrap = TextWrapping {
            max_width: self.rect.width() - PAD * 2.,
            max_rows: lines,
            break_anywhere: true,
            ..Default::default()
        };
        let galley = ui.painter().layout_job(job);
        let at = pos2(self.rect.left() + PAD, self.y);
        self.y += galley.size().y + 6.;
        ui.painter().galley(at, galley, ink);
    }

    fn link(
        &mut self,
        ui: &mut Ui,
        key: egui::Id,
        theme: &Theme,
        text: &str,
        ink: Color32,
    ) -> bool {
        let at = pos2(self.rect.left() + PAD, self.y);
        let font = FontId::proportional(12.);
        let room = self.rect.width() - PAD * 2.;
        let galley = theme::line(ui.painter(), text, font, ink, room);
        let rect = Rect::from_min_size(at, vec2(room, galley.size().y + 2.));
        let r = ui.interact(rect, key, Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
        let ink = if r.hovered() {
            theme.var("--text")
        } else {
            ink
        };
        ui.painter()
            .galley_with_override_text_color(at, galley, ink);
        self.y += rect.height() + 4.;
        r.clicked()
    }
}

fn card(ui: &mut Ui, id: WindowId, c: &Card, on: bool, draw: &mut Draw<'_>) -> Response {
    let theme = draw.theme;
    let key = ui.make_persistent_id((&c.environment, &c.id));
    // Its height is what it wrote the last time; nothing jumps, as a card
    // that changes asks for one more frame.
    let height: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(96.);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::ListItem, true, on, &c.name));
    let tone = theme.tone(c.tone());
    let ground = if r.hovered() { "--select" } else { "--raised" };
    let edge = if on || r.has_focus() {
        theme.accent
    } else {
        theme.var("--line")
    };
    let painter = ui.painter().clone();
    painter.rect(rect, 6., theme.var(ground), (1., edge), StrokeKind::Inside);
    let side = Rect::from_min_size(rect.min + vec2(0., 5.), vec2(2., rect.height() - 10.));
    painter.rect_filled(side, 1., tone);

    let y = rect.top() + 8. + 9.;
    let mut left = rect.left() + PAD;
    if let Some(agent) = c.agent {
        let mark = Rect::from_center_size(pos2(left + 7., y).round(), vec2(14., 14.));
        draw.pictures.agent(ui, agent, mark, theme.var("--text-2"));
        left += 21.;
    }
    let mut right = rect.right() - PAD;
    if let Some(icon) = c.standing.icon {
        let mark = Rect::from_center_size(pos2(right - 7., y).round(), vec2(13., 13.));
        draw.pictures.icon(ui, icon, mark, tone);
        right -= 21.;
    }
    let font = if c.unread {
        theme::bold(13.)
    } else {
        FontId::proportional(13.)
    };
    let ink = theme.var("--text");
    (draw.pictures.emoji).line(&painter, pos2(left, y), &c.name, font, ink, right - left);

    let mut pen = Pen {
        rect,
        y: rect.top() + 8. + 24.,
    };
    let (said, quiet) = (theme.var("--text-2"), theme.var("--text-3"));
    if let Some(text) = &c.last_user {
        pen.said(ui, theme, "You", text, quiet, 1);
    }
    if let (Some(text), Some(agent)) = (&c.last_agent, c.agent) {
        pen.said(ui, theme, agent.label(), text, said, 2);
    }
    if !c.progress.is_empty() {
        pen.said(ui, theme, "", &c.progress, said, 1);
    }
    if let Some(ask) = &c.ask {
        pen.said(ui, theme, "", ask, tone, 2);
    }
    let mut taken = false;
    if !c.children.is_empty() {
        let open_now = draw.state.view.board.expanded.contains(&c.key());
        let mark = if open_now { "▾" } else { "▸" };
        let mut label = format!("{mark} {} opened", c.children.len());
        if c.asking > 0 {
            label += &format!(" · {} need you", c.asking);
        }
        let ink = if c.asking > 0 {
            theme.var("--wait")
        } else {
            quiet
        };
        if pen.link(ui, key.with("children"), theme, &label, ink) {
            taken = true;
            draw.out.extend([
                Msg::BoardSelect(c.environment.clone(), c.id.clone()),
                Msg::Window(Action::BoardExpand),
            ])
        }
        if open_now {
            for child in &c.children {
                let name = format!("    {} · {}", child.name, child.standing.word);
                if pen.link(ui, key.with(&child.id), theme, &name, quiet) {
                    taken = true;
                    draw.out
                        .push(open(child.environment.clone(), child.id.clone(), false))
                }
            }
        }
    }
    if c.agent.is_none() {
        taken |= task(ui, key, &mut pen, c, draw);
    }
    let place = if c.worktree.is_empty() {
        c.project.clone()
    } else {
        format!("{} · {}", c.project, c.worktree)
    };
    let font = FontId::proportional(12.);
    let y = pen.y + 8.;
    let mut right = rect.right() - PAD;
    if c.agent.is_some() {
        let when = if c.lane == Lane::Idle {
            c.quiet()
        } else {
            c.age()
        };
        let at = pos2(right, y);
        let when = painter.text(at, Align2::RIGHT_CENTER, when, font.clone(), quiet);
        right = when.left() - 8.;
    }
    let left = rect.left() + PAD;
    let place = theme::line(&painter, &place, font, quiet, right - left);
    painter.galley(pos2(left, y - place.size().y / 2.), place, quiet);

    let wrote = (y + 9. + 8. - rect.top()).ceil();
    if (wrote - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, wrote));
        ui.ctx().request_repaint();
    }
    if r.clicked() && !taken {
        draw.out.extend([
            Msg::WindowFocus(id),
            Msg::BoardSelect(c.environment.clone(), c.id.clone()),
            open(c.environment.clone(), c.id.clone(), c.agent.is_none()),
        ])
    }
    r
}

/// What a task's card offers: start/retry, review changes, merge/clean up,
/// and hide off the list.
fn task(ui: &mut Ui, key: egui::Id, pen: &mut Pen, c: &Card, draw: &mut Draw<'_>) -> bool {
    let work = draw.state.hosts.work(&c.environment);
    let Some(issue) = work.and_then(|w| w.tree.local_issues.iter().find(|i| i.id == c.id)) else {
        return false;
    };
    let ink = draw.theme.accent;
    let quiet = draw.theme.var("--text-3");
    let mut taken = false;
    if matches!(
        issue.state,
        tsumugi_model::LocalIssueState::Open
            | tsumugi_model::LocalIssueState::Failed
            | tsumugi_model::LocalIssueState::Cancelled
    ) && pen.link(ui, key.with("start"), draw.theme, "▸ Start issue", ink)
    {
        taken = true;
        draw.out
            .push(Msg::LocalIssueShow(c.environment.clone(), c.id.clone()));
    }
    if let Some(msg) = board::review(&c.environment, issue)
        && pen.link(ui, key.with("review"), draw.theme, "Review changes", ink)
    {
        taken = true;
        draw.out.push(msg);
    }
    if let Some((_, why)) = issue.orphaned().first() {
        let label = if tsumugi_model::project::kept_unmerged(why) {
            "Merge…"
        } else {
            "Clean up…"
        };
        if pen.link(ui, key.with("inspect"), draw.theme, label, ink) {
            taken = true;
            draw.out
                .push(Msg::BoardInspect(c.environment.clone(), c.id.clone()));
        }
    }
    if issue.state.can_hide()
        && draw.state.reaches(&c.environment)
        && pen.link(ui, key.with("hide"), draw.theme, "× Hide", quiet)
    {
        taken = true;
        draw.state.ask_in(
            &c.environment,
            tsumugi_protocol::Ask::HideLocalIssue {
                id: issue.id.clone(),
                hidden: true,
            },
            |answer| match answer {
                tsumugi_protocol::Answer::Failed { text }
                | tsumugi_protocol::Answer::Unconfirmed { text } => vec![Msg::Notice(text)],
                _ => Vec::new(),
            },
        );
    }
    taken
}
