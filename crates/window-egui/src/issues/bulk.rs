//! What is done of the selected issues at once, previewed and confirmed
//! before it is, and told issue by issue.
use crate::{forms::parts, sidebar::Draw};
use eframe::egui::{self, Ui};
use std::sync::mpsc;
use tsumugi_core::{msg::Msg, tree::listed_issues};
use tsumugi_model::Priority;
use tsumugi_window_shared::bulk_issues::{
    Action, Group, Issue, Outcome, Plan, Selection, SheetList, numbers,
};

pub(super) struct Bulk {
    group: Group,
    rows: Vec<Issue>,
    screen: Screen,
}

enum Screen {
    Menu,
    Priority,
    Confirm(Plan),
    Working(mpsc::Receiver<Vec<(Issue, Outcome)>>),
    Results(Vec<(Issue, Outcome)>),
}

impl Bulk {
    pub fn of(selection: &Selection, list: &SheetList) -> Option<Self> {
        let group = list.group.clone()?;
        let rows = selection.ordered(&group, &list.rows);
        (!rows.is_empty()).then_some(Self {
            group,
            rows,
            screen: Screen::Menu,
        })
    }

    /// Whether it may be put away: not while the changes are being sent.
    pub fn closes(&self) -> bool {
        !matches!(self.screen, Screen::Working(_))
    }

    /// Draws it; true once it is put away.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        draw: &mut Draw<'_>,
        selection: &mut Selection,
    ) -> bool {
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
        }
        let title = match &self.screen {
            Screen::Menu | Screen::Working(_) => "Selected issues",
            Screen::Priority => "Choose priority",
            Screen::Confirm(_) => "Confirm the change",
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
        let machine = state.name(&self.group.environment);
        let plain = parts::Weight::Plain;
        let mut next = None;
        let mut over = false;
        match &self.screen {
            Screen::Menu => {
                ui.label(format!("{} selected on {machine}", self.rows.len()));
                let tags = numbers(&self.rows);
                if parts::button(ui, theme, plain, "Copy numbers", !tags.is_empty()) {
                    ui.ctx().copy_text(tags.clone());
                    draw.out.push(Msg::Notice(format!("Copied {tags}")));
                    over = true;
                }
                let mut preview = None;
                if parts::button(ui, theme, plain, "Hide…", true) {
                    preview = Some(Action::Hide);
                }
                if parts::button(ui, theme, plain, "Change priority…", true) {
                    next = Some(Screen::Priority);
                }
                if parts::button(ui, theme, plain, "Mark done…", true) {
                    preview = Some(Action::Done);
                }
                if parts::button(ui, theme, plain, "Close issues…", true) {
                    preview = Some(Action::Close);
                }
                if let Some(action) = preview {
                    next = Some(self.preview(draw, action));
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
                        selection.clear();
                        next = Some(self.run(draw, plan.clone()));
                    }
                });
            }
            Screen::Working(_) => parts::note(ui, theme, "Working…"),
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

    /// Sends the changes one after another, on the connection they were
    /// confirmed on.
    fn run(&self, draw: &Draw<'_>, plan: Plan) -> Screen {
        let state = draw.state;
        let (tx, rx) = mpsc::channel();
        let link = state
            .link
            .clone()
            .filter(|_| self.group.environment == state.view.hosts.environment);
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
