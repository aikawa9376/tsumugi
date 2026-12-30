//! The local issues, a project's New Task and schedules (#542).
mod after;
pub(crate) mod bulk;
mod card;
pub(crate) use card::Overview;
mod edit;
mod held;
mod leader;
mod list;
pub(crate) mod schedules;
mod start;
mod task;

use crate::{
    client::State,
    forms::parts::{self, Pending},
    part::Part,
    sidebar::Draw,
};
use eframe::egui::{self, Ui};
use std::{collections::HashMap, sync::mpsc};
use tsumugi_core::{
    msg::Msg,
    overlay::{self, Holder, LocalIssues},
    state::ViewState,
    tree::listed_issues,
};
use tsumugi_model::{EnvironmentId, LocalIssue};
use tsumugi_protocol::{Answer, Ask};

/// What a change of the issues leads to once the host confirmed it.
#[derive(Default, Clone, Copy)]
enum Then {
    #[default]
    Nothing,
    /// The new issue's form is empty again.
    Created,
    Close,
    Edited,
}

/// The one change of an issue on its way to the host.
#[derive(Default)]
struct Change {
    pending: Pending,
    then: Then,
}

impl Change {
    fn busy(&self) -> bool {
        self.pending.busy()
    }

    fn send(&mut self, state: &State, env: &EnvironmentId, ask: Ask, then: Then) {
        if !self.busy() {
            self.then = then;
            self.pending.send(state, env, ask);
        }
    }

    fn confirmed(&mut self) -> Option<Then> {
        self.pending.done().then(|| std::mem::take(&mut self.then))
    }
}

/// An ask whose answer a part of a sheet reads itself.
fn ask(state: &State, env: &EnvironmentId, ask: Ask) -> mpsc::Receiver<Answer> {
    let (tx, rx) = mpsc::channel();
    if !state.connected_in(env) {
        let text = "This work host is not connected here.".into();
        let _ = tx.send(Answer::Failed { text });
    } else {
        state.ask_in(env, ask, move |answer| {
            let _ = tx.send(answer);
            Vec::new()
        });
    }
    rx
}

/// The answer to what [`ask`] sent, once.
fn answered(waiting: &mut Option<mpsc::Receiver<Answer>>) -> Option<Answer> {
    let answer = match waiting.as_ref()?.try_recv() {
        Ok(answer) => answer,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => Answer::Unconfirmed {
            text: "The work host did not answer.".into(),
        },
    };
    *waiting = None;
    Some(answer)
}

/// The issues of the sheet's environment, as its list and its forms know it.
struct Listed<'a> {
    env: &'a EnvironmentId,
    sheet: &'a LocalIssues,
    all: &'a [LocalIssue],
}

/// What the open sheet holds; dropped when it closes or is opened on
/// something else.
struct Issues {
    target: (EnvironmentId, std::path::PathBuf, Option<String>, bool),
    editing: bool,
    /// A field is to give the keys back to the list.
    blur: bool,
    change: Change,
    list: list::List,
    new: edit::New,
    edit: Option<edit::Edit>,
    cards: HashMap<String, card::Card>,
    leader: leader::Leader,
    bulk: Option<bulk::Bulk>,
    schedules: schedules::Editor,
}

impl Issues {
    fn open(view: &ViewState, sheet: &LocalIssues) -> Self {
        Self {
            target: target(sheet),
            editing: false,
            blur: false,
            change: Change::default(),
            list: list::List::default(),
            new: edit::New::open(view, sheet),
            edit: None,
            cards: HashMap::new(),
            leader: leader::Leader::default(),
            bulk: None,
            schedules: schedules::Editor::default(),
        }
    }

    fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        let Some(sheet) = &state.view.overlays.local_issues else {
            return crate::part::held(event, out);
        };
        let pressed = |wanted: egui::Key| matches!(event, egui::Event::Key { key, pressed: true, .. } if *key == wanted);
        if self.bulk.is_some() {
            if pressed(egui::Key::Escape) && self.bulk.as_ref().is_some_and(bulk::Bulk::closes) {
                self.bulk = None;
            }
            return matches!(event, egui::Event::Key { .. } | egui::Event::Text(_));
        }
        let listing = sheet.selected.is_none() && !sheet.leader;
        if listing && pressed(egui::Key::Escape) && !self.list.selection.is_empty() {
            self.list.selection.clear();
            return true;
        }
        if listing && self.editing && pressed(egui::Key::F2) {
            self.blur = true;
            return true;
        }
        if listing && !self.editing && matches!(event, egui::Event::Text(text) if text == "n") {
            self.new.start();
            return true;
        }
        if listing && !self.editing && self.list.key(state, sheet, event, &mut self.bulk) {
            return true;
        }
        parts::input(self.editing, &state.view, event, out)
    }

    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, sheet: &LocalIssues) {
        let state = draw.state;
        let env = &sheet.place.environment;
        match self.change.confirmed() {
            Some(Then::Created) => self.new.sent(draw.out),
            Some(Then::Close) => draw.out.push(Msg::LocalIssuesClose),
            Some(Then::Edited) => draw.out.push(Msg::IssueEdit(None)),
            Some(Then::Nothing) | None => {}
        }
        if std::mem::take(&mut self.blur) {
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
        }
        self.editing = false;
        let name = state.name(env);
        let title = if sheet.leader {
            format!("Let the leader handle it · {name}")
        } else {
            format!("Local Issues · {name}")
        };
        let closed = parts::Sheet::new("local-issues", &title).width(820.).show(
            ctx,
            draw,
            |ui, draw| self.body(ui, draw, sheet),
            |ui, draw| {
                if parts::button(ui, draw.theme, parts::Weight::Plain, "Close", true) {
                    draw.out.push(Msg::LocalIssuesClose);
                }
                parts::closes(ui, draw);
            },
        );
        if closed {
            draw.out.push(Msg::LocalIssuesClose);
        }
        if let Some(bulk) = &mut self.bulk
            && bulk.show(ctx, draw, &mut self.list.selection)
        {
            self.bulk = None;
        }
    }

    fn body(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, sheet: &LocalIssues) {
        let state = draw.state;
        let env = &sheet.place.environment;
        let listed = Listed {
            env,
            sheet,
            all: listed_issues(state.view.hosts.work(env)),
        };
        self.change.pending.status(ui, draw.theme);
        if sheet.leader {
            self.leader
                .show(ui, draw, &listed, &mut self.change, &mut self.editing);
        } else if let Some(id) = &sheet.selected {
            if !sheet.trail.is_empty()
                && parts::button(ui, draw.theme, parts::Weight::Plain, "← Back", true)
            {
                draw.out.push(Msg::LocalIssueBack);
            }
            match listed.all.iter().find(|issue| issue.id == *id) {
                Some(issue) => self.cards.entry(issue.id.clone()).or_default().show(
                    ui,
                    draw,
                    &listed,
                    issue,
                    card::Held {
                        change: &mut self.change,
                        edit: &mut self.edit,
                        editing: &mut self.editing,
                    },
                    true,
                ),
                None => parts::note(ui, draw.theme, "This issue is no longer listed."),
            }
        } else {
            parts::note(
                ui,
                draw.theme,
                "Save issues for later, then choose an agent and model to start, or try one \
                 several ways, each in a worktree of its own. One issue runs at a time in each \
                 working directory.",
            );
            self.new
                .show(ui, draw, &listed, &mut self.change, &mut self.editing);
            ui.add_space(6.);
            self.list.show(
                ui,
                draw,
                &listed,
                &mut self.cards,
                card::Held {
                    change: &mut self.change,
                    edit: &mut self.edit,
                    editing: &mut self.editing,
                },
                &mut self.bulk,
            );
            self.schedules
                .directory(ui, draw, env, &self.new.dir, &mut self.editing);
        }
    }
}

fn target(sheet: &LocalIssues) -> (EnvironmentId, std::path::PathBuf, Option<String>, bool) {
    (
        sheet.place.environment.clone(),
        sheet.place.worktree.clone(),
        sheet.selected.clone(),
        sheet.leader,
    )
}

#[derive(Default)]
struct Stage {
    issues: Option<Issues>,
    task: Option<task::Open>,
}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

impl Part for Stage {
    fn draws(&self, _: &ViewState, holder: Holder) -> bool {
        matches!(holder, Holder::LocalIssues | Holder::NewTask)
    }

    /// Hiding a task from the tree's menu reaches the host this way.
    fn effect(
        &mut self,
        state: &State,
        effect: tsumugi_core::effect::Effect,
        _: &mut Vec<Msg>,
    ) -> Option<tsumugi_core::effect::Effect> {
        use tsumugi_core::effect::Effect;
        match effect {
            Effect::ChangeProject {
                environment,
                ask: ask @ Ask::HideLocalIssue { .. },
            } if state.reaches(&environment) => {
                state.ask_in(&environment, ask, |answer| {
                    tsumugi_window_shared::schedules::refusal(answer)
                        .map(Msg::Notice)
                        .into_iter()
                        .collect()
                });
                None
            }
            other => Some(other),
        }
    }

    fn input(&mut self, state: &State, event: &egui::Event, out: &mut Vec<Msg>) -> bool {
        match overlay::holder(&state.view) {
            Some(Holder::NewTask) => {
                let editing = self.task.as_ref().is_some_and(|task| task.editing);
                parts::input(editing, &state.view, event, out)
            }
            Some(Holder::LocalIssues) => match &mut self.issues {
                Some(issues) => issues.input(state, event, out),
                None => crate::part::held(event, out),
            },
            _ => crate::part::held(event, out),
        }
    }

    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        if let Some(issues) = &mut self.issues
            && let Some(bulk) = &mut issues.bulk
            && bulk.poll(ctx, draw)
        {
            issues.bulk = None;
        }
    }

    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        let state = draw.state;
        let view = &state.view;
        match &view.overlays.local_issues {
            Some(sheet) => {
                let same = self.issues.as_ref();
                if same.is_none_or(|issues| issues.target != target(sheet)) {
                    self.issues = Some(Issues::open(view, sheet));
                }
                if let Some(issues) = &mut self.issues {
                    issues.show(ctx, draw, sheet);
                }
            }
            None => self.issues = None,
        }
        match &view.overlays.new_task {
            Some(asked) => {
                if self.task.as_ref().is_none_or(|task| !task.is_for(asked)) {
                    self.task = Some(task::Open::new(view, asked));
                }
                if let Some(task) = &mut self.task {
                    task.show(ctx, draw, asked);
                }
            }
            None => self.task = None,
        }
    }
}

fn disclosure(ui: &mut Ui, draw: &mut Draw<'_>, label: &str, open: bool) -> egui::Response {
    use tsumugi_core::icons::Icon;
    let theme = draw.theme;
    let width = if label.is_empty() {
        18.
    } else {
        ui.available_width()
    };
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 28.), egui::Sense::click());
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 6., theme.var("--raised"));
    }
    let icon = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let ink = theme.var("--text-2");
    let mark = egui::Rect::from_center_size(
        rect.left_center() + egui::vec2(9., 0.),
        egui::vec2(12., 12.),
    );
    draw.pictures.icon(ui, icon, mark, ink);
    if !label.is_empty() {
        ui.painter().text(
            rect.left_center() + egui::vec2(23., 0.),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.),
            ink,
        );
        crate::a11y::toggle(&r, open, label);
    }
    r
}

fn expanded(ui: &mut Ui, draw: &mut Draw<'_>, issue: &LocalIssue, label: &str) -> bool {
    let id = ui.make_persistent_id(("issue-fold", &issue.id, label));
    let mut open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or(false);
    if disclosure(ui, draw, label, open).clicked() {
        open = !open;
        ui.ctx().data_mut(|data| data.insert_temp(id, open));
    }
    open
}
