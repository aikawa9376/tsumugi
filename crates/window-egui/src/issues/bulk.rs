//! What is done of the selected issues at once, previewed and confirmed
//! before it is, and told issue by issue.
use crate::{forms::parts, pictures::Portrait, sidebar::Draw};
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    content::{Area, Showing, Tab},
    msg::Msg,
    overlay::LocalIssues,
    tree::{self, listed_issues},
};
use tsumugi_model::Priority;
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::{
    bot_picture,
    bulk_issues::{
        self, Action, Group, Issue, Outcome, Plan, Selection, SheetList, draft_text, home_tab,
        numbers,
    },
    link::refusal,
};

const HOME_CHAT_TIMEOUT: Duration = Duration::from_secs(8);

pub(crate) struct Bulk {
    group: Group,
    rows: Vec<Issue>,
    screen: Screen,
}

enum Screen {
    Menu,
    Bot { error: Option<String> },
    Priority,
    Confirm(Plan),
    Working(mpsc::Receiver<Vec<(Issue, Outcome)>>),
    EnteringBot(Box<EnteringBot>),
    Results(Vec<(Issue, Outcome)>),
}

struct EnteringBot {
    project: String,
    bot: String,
    draft: String,
    before: Showing,
    before_sheet: Option<LocalIssues>,
    step: BotStep,
}

enum BotStep {
    Asking(mpsc::Receiver<Result<String, String>>),
    Waiting { terminal: String, started: Instant },
}

impl Bulk {
    pub fn of(selection: &Selection, list: &SheetList) -> Option<Self> {
        Self::of_group(selection, list.group.clone()?, &list.rows)
    }

    pub fn of_group(selection: &Selection, group: Group, rows: &[Issue]) -> Option<Self> {
        let rows = selection.ordered(&group, rows);
        (!rows.is_empty()).then_some(Self {
            group,
            rows,
            screen: Screen::Menu,
        })
    }

    /// Whether it may be put away: not while the changes are being sent.
    pub fn closes(&self) -> bool {
        !matches!(self.screen, Screen::Working(_) | Screen::EnteringBot(_))
    }

    /// Advances background asks and home-chat polling. True once the dialog
    /// finished and should close.
    pub fn poll(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) -> bool {
        if let Screen::Working(waiting) = &self.screen {
            match waiting.try_recv() {
                Ok(results) => self.screen = Screen::Results(results),
                Err(mpsc::TryRecvError::Disconnected) => {
                    draw.out.push(Msg::Notice(
                        "The outcome is unknown; check the issues before trying again".into(),
                    ));
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            return false;
        }
        let Screen::EnteringBot(entering) = &mut self.screen else {
            return false;
        };
        if let BotStep::Asking(waiting) = &entering.step {
            match waiting.try_recv() {
                Ok(Ok(terminal)) => {
                    entering.step = BotStep::Waiting {
                        terminal,
                        started: Instant::now(),
                    };
                }
                Ok(Err(error)) => {
                    self.screen = Screen::Bot { error: Some(error) };
                    return false;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.screen = Screen::Bot {
                        error: Some("The work connection is unavailable.".into()),
                    };
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
            }
        }
        let BotStep::Waiting { terminal, started } = &entering.step else {
            return false;
        };
        let state = draw.state;
        let environment = &self.group.environment;
        if state.link_in(environment).is_none() {
            self.screen = Screen::Bot {
                error: Some("The bot’s work machine is no longer available.".into()),
            };
            return false;
        }
        let work = state.view.hosts.work(environment);
        let Some(bot) = tree::listed_bot(work, &entering.project, &entering.bot) else {
            self.screen = Screen::Bot {
                error: Some("The bot is no longer available.".into()),
            };
            return false;
        };
        if let Some(tab) = home_tab(environment, tree::listed(work), bot, terminal) {
            state.editors.add(&tab, &entering.draft);
            let showing = state.view.content.showing();
            if (showing == entering.before || showing.tab.as_ref() == Some(&tab))
                && state.view.overlays.local_issues == entering.before_sheet
            {
                if entering.before_sheet.is_some() {
                    draw.out.push(Msg::LocalIssuesClose);
                }
                if let Tab::Session(environment, id) = tab {
                    draw.out.push(Msg::ShowSession(environment, id));
                    draw.out.push(Msg::Focus(Area::Prompt));
                }
            } else {
                draw.out
                    .push(Msg::Notice("Added the draft to the bot’s Home Chat".into()));
            }
            return true;
        }
        if started.elapsed() >= HOME_CHAT_TIMEOUT {
            self.screen = Screen::Bot {
                error: Some("The Home Chat did not appear in the work listing.".into()),
            };
            return false;
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        false
    }

    /// Draws it; true once it is put away.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        draw: &mut Draw<'_>,
        selection: &mut Selection,
    ) -> bool {
        if self.poll(ctx, draw) {
            return true;
        }
        let title = match &self.screen {
            Screen::Menu | Screen::Working(_) | Screen::EnteringBot(_) => "Selected issues",
            Screen::Bot { .. } => "Ask a bot",
            Screen::Priority => "Choose priority",
            Screen::Confirm(plan) => plan.action.label(),
            Screen::Results(_) => "Issue results",
        };
        let mut done = false;
        let closed = parts::Sheet::new("issue-bulk", title).width(460.).show(
            ctx,
            draw,
            |ui, draw| done = self.body(ui, draw, selection),
            |ui, draw| parts::closes(ui, draw),
        );
        done || (closed && self.closes())
    }

    fn body(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, selection: &mut Selection) -> bool {
        let state = draw.state;
        let theme = draw.theme;
        ui.spacing_mut().item_spacing.y = 12.;
        let machine = state.name(&self.group.environment);
        let plain = parts::Weight::Plain;
        let mut next = None;
        let mut over = false;
        match &self.screen {
            Screen::Menu => {
                ui.label(format!("{} selected on {machine}", self.rows.len()));
                let tags = numbers(&self.rows);
                let numbered = !tags.is_empty();
                let mut preview = None;
                egui::Grid::new("issue-bulk-menu")
                    .num_columns(2)
                    .spacing(vec2(8., 8.))
                    .show(ui, |ui| {
                        if parts::button(ui, theme, plain, "Ask a bot…", numbered) {
                            next = Some(Screen::Bot { error: None });
                        }
                        if parts::button(ui, theme, plain, "Copy numbers", numbered) {
                            ui.ctx().copy_text(tags.clone());
                            draw.out.push(Msg::Notice(format!("Copied {tags}")));
                            over = true;
                        }
                        ui.end_row();
                        if parts::button(ui, theme, plain, "Hide…", true) {
                            preview = Some(Action::Hide);
                        }
                        if parts::button(ui, theme, plain, "Change priority…", true) {
                            next = Some(Screen::Priority);
                        }
                        ui.end_row();
                        if parts::button(ui, theme, plain, "Mark done…", true) {
                            preview = Some(Action::Done);
                        }
                        if parts::button(ui, theme, plain, "Close issues…", true) {
                            preview = Some(Action::Close);
                        }
                    });
                if let Some(action) = preview {
                    next = Some(self.preview(draw, action));
                }
            }
            Screen::Bot { error } => {
                let error = error.clone();
                let draft = draft_text(&self.rows);
                parts::note(ui, theme, "Append to the Home Chat draft");
                ui.label(&draft);
                if let Some(error) = &error {
                    parts::failed(ui, theme, error);
                }
                let env = self.group.environment.clone();
                let work = state.view.hosts.work(&env);
                let choices: Vec<_> =
                    bulk_issues::projects(&self.group, tree::listed_projects(work)).collect();
                if choices.is_empty() {
                    parts::note(ui, theme, "No bots are available for these issues.");
                }
                let mut picked = None;
                for project in choices {
                    ui.add_space(4.);
                    ui.strong(&project.name);
                    ui.horizontal_wrapped(|ui| {
                        for bot in &project.bots {
                            if bot_choice(ui, draw, &env, bot) {
                                picked = Some((project.id.clone(), bot.id.clone()));
                            }
                        }
                    });
                }
                ui.add_space(4.);
                if parts::button(ui, theme, plain, "Back", true) {
                    next = Some(Screen::Menu);
                }
                if let Some((project, bot)) = picked {
                    next = Some(self.enter_bot(draw, project, bot, draft));
                }
            }
            Screen::Priority => {
                for priority in Priority::ALL {
                    if parts::button(ui, theme, plain, priority.word(), true) {
                        next = Some(self.preview(draw, Action::Priority(priority)));
                    }
                }
            }
            Screen::Confirm(plan) => {
                let eligible = plan.eligible();
                ui.label(format!(
                    "{eligible} of {} selected issues can change on {machine}.",
                    plan.rows.len()
                ));
                ui.label(plan.action.explanation());
                for (issue, reason) in &plan.rows {
                    let mut line = format!("{} · {}", issue.label(), issue.state.word());
                    if let Some(reason) = reason {
                        line = format!("{line} — {reason}");
                    }
                    parts::note(ui, theme, &line);
                }
                ui.horizontal(|ui| {
                    if parts::button(ui, theme, plain, "Back", true) {
                        next = Some(Screen::Menu);
                    }
                    let label = format!("Confirm ({eligible})");
                    if parts::button(ui, theme, parts::Weight::Primary, &label, eligible > 0) {
                        if selection.group.as_ref() == Some(&self.group) {
                            selection.clear();
                        }
                        next = Some(self.run(draw, plan.clone()));
                    }
                });
            }
            Screen::Working(_) | Screen::EnteringBot(_) => parts::note(ui, theme, "Working…"),
            Screen::Results(results) => {
                let changed = results
                    .iter()
                    .filter(|(_, outcome)| *outcome == Outcome::Succeeded)
                    .count();
                ui.label(format!(
                    "{changed} of {} changes confirmed on {machine}.",
                    results.len()
                ));
                for (issue, result) in results {
                    let told = match result {
                        Outcome::Succeeded => "Changed".to_string(),
                        Outcome::Failed(reason) => format!("Failed — {reason}"),
                        Outcome::Unknown(reason) => format!(
                            "Outcome unknown — {reason}. Check this issue before trying again."
                        ),
                        Outcome::Skipped(reason) => format!("Skipped — {reason}"),
                    };
                    parts::note(ui, theme, &format!("{} · {told}", issue.label()));
                }
                if parts::button(ui, theme, plain, "Dismiss", true) {
                    over = true;
                }
            }
        }
        if let Some(screen) = next {
            self.screen = screen;
        }
        over
    }

    fn preview(&self, draw: &Draw<'_>, action: Action) -> Screen {
        let work = draw.state.view.hosts.work(&self.group.environment);
        let mut plan = Plan::new(action, self.rows.clone());
        plan.refresh(listed_issues(work));
        Screen::Confirm(plan)
    }

    fn enter_bot(&self, draw: &Draw<'_>, project: String, bot: String, draft: String) -> Screen {
        let state = draw.state;
        let (tx, rx) = mpsc::channel();
        let link = state.link_in(&self.group.environment).cloned();
        let epoch = link.as_ref().and_then(|link| link.writable_epoch());
        if let (Some(runtime), Some(ctx)) = (&state.runtime, state.context()) {
            let ctx = ctx.clone();
            let ask = Ask::EnterBotChat {
                project: project.clone(),
                bot: bot.clone(),
            };
            runtime.spawn(async move {
                let result = match (link, epoch) {
                    (Some(link), Some(epoch)) => match link.ask_on(epoch, ask).await {
                        Some(Answer::BotChat { session }) => Ok(session),
                        Some(Answer::Failed { text } | Answer::Unconfirmed { text }) => Err(text),
                        Some(answer) => Err(refusal(answer)),
                        None => Err("The work connection is unavailable.".into()),
                    },
                    _ => Err("The work connection is unavailable.".into()),
                };
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        } else {
            let _ = tx.send(Err("The work connection is unavailable.".into()));
        }
        Screen::EnteringBot(Box::new(EnteringBot {
            project,
            bot,
            draft,
            before: state.view.content.showing(),
            before_sheet: state.view.overlays.local_issues.clone(),
            step: BotStep::Asking(rx),
        }))
    }

    /// Sends the changes one after another, on the connection they were
    /// confirmed on.
    fn run(&self, draw: &Draw<'_>, plan: Plan) -> Screen {
        let state = draw.state;
        let (tx, rx) = mpsc::channel();
        let link = state.link_in(&self.group.environment).cloned();
        if let (Some(runtime), Some(ctx)) = (&state.runtime, state.context()) {
            let ctx = ctx.clone();
            let epoch = link.as_ref().and_then(|link| link.writable_epoch());
            runtime.spawn(async move {
                let results = plan
                    .run(move |ask| {
                        let link = link.clone();
                        async move {
                            match (link, epoch) {
                                (Some(link), Some(epoch)) => link.ask_on(epoch, ask).await,
                                _ => None,
                            }
                        }
                    })
                    .await;
                let _ = tx.send(results);
                ctx.request_repaint();
            });
        }
        Screen::Working(rx)
    }
}

fn bot_choice(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    env: &tsumugi_model::EnvironmentId,
    bot: &tsumugi_model::bot::Bot,
) -> bool {
    let theme = draw.theme;
    let size = bot_picture::ROW as f32;
    let font = FontId::proportional(13.);
    let ink = theme.var("--text");
    let galley = ui.painter().layout_no_wrap(bot.name.clone(), font, ink);
    let width = 10. + size + 6. + galley.size().x + 10.;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
    crate::a11y::button(&response, &bot.name);
    let fill = if response.hovered() {
        theme.var("--select")
    } else {
        theme.var("--raised")
    };
    ui.painter().rect(
        rect,
        6.,
        fill,
        (1., theme.var("--line-strong")),
        egui::StrokeKind::Inside,
    );
    let portrait = Portrait::new(env, bot);
    let pic = Rect::from_center_size(
        pos2(rect.left() + 10. + size * 0.5, rect.center().y),
        egui::Vec2::splat(size),
    );
    draw.pictures
        .portrait(ui, draw.state, &portrait, theme, pic);
    ui.painter().text(
        pos2(pic.right() + 6., rect.center().y),
        Align2::LEFT_CENTER,
        &bot.name,
        FontId::proportional(13.),
        ink,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{EnvironmentId, LocalIssueState};
    use tsumugi_window_shared::bulk_issues::Scope;

    #[test]
    fn menu_aligns_right_below_or_flips_above_and_stays_inside() {
        let room = Rect::from_min_size(pos2(10., 20.), vec2(600., 400.));
        let anchor = Rect::from_min_size(pos2(420., 40.), vec2(80., 30.));
        let menu = menu_rect(room, anchor, 192.);
        assert_eq!(menu.right_top(), anchor.right_bottom());
        assert_eq!(menu.size(), vec2(220., 192.));
        let low = anchor.translate(vec2(-400., 300.));
        let menu = menu_rect(room, low, 216.);
        assert_eq!(menu.bottom(), low.top());
        assert!(room.contains_rect(menu));
    }

    #[test]
    fn priority_has_its_own_cursor_and_back_after_the_three_levels() {
        use egui::Key;
        let mut menu = Menu::default();
        assert_eq!(menu.cursor, 0);
        menu.key(Key::J, ACTIONS);
        menu.key(Key::ArrowDown, ACTIONS);
        menu.key(Key::Enter, ACTIONS);
        assert_eq!(menu.chosen, Some(Choice::Priority));
        let mut menu = Menu::default();
        menu.key(Key::K, PRIORITIES);
        menu.key(Key::ArrowUp, PRIORITIES);
        menu.key(Key::Space, PRIORITIES);
        assert_eq!(menu.chosen.take(), Some(Choice::Preview(Action::Priority(Priority::Low))));
        menu.key(Key::J, PRIORITIES);
        menu.key(Key::Enter, PRIORITIES);
        assert_eq!(menu.chosen, Some(Choice::Back));
    }

    #[test]
    fn of_group_keeps_visible_order_and_closes_when_not_working() {
        let group = Group {
            environment: EnvironmentId::new("local"),
            scope: Scope::Project("p".into()),
        };
        let rows = [
            Issue {
                id: "a".into(),
                number: 10,
                state: LocalIssueState::Open,
            },
            Issue {
                id: "b".into(),
                number: 12,
                state: LocalIssueState::Open,
            },
        ];
        let mut selection = Selection::default();
        assert!(Bulk::of_group(&selection, group.clone(), &rows).is_none());
        selection.toggle(&group, "b");
        selection.toggle(&group, "a");
        let bulk = Bulk::of_group(&selection, group, &rows).unwrap();
        assert_eq!(numbers(&bulk.rows), "#10、#12");
        assert!(bulk.closes());
    }
}
