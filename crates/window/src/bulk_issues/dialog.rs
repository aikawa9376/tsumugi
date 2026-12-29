use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use tokio::sync::oneshot;
use tsumugi_core::content::{Area, Tab};
use tsumugi_core::msg::Msg;
use tsumugi_core::tree;
use tsumugi_model::{EnvironmentId, Priority, bot::Bot, project::Project};
use tsumugi_protocol::{Answer, Ask};

use super::{Action, DialogState, Group, Outcome, Plan, Scope, Target, draft_text, numbers};
use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, Hue};
use crate::icons::Icon;
use crate::link::Link;
use crate::prompts::{Op, Prompts};
use crate::shell::Ui;

#[component]
pub(crate) fn BulkIssueDialog() -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let Some(state) = app.bulk_issues.read().clone() else {
        return rsx! {};
    };
    let onclose = move |_| dismiss(app);
    let (title, body) = match state {
        DialogState::Menu(target) => ("Selected issues", rsx! { Menu { target } }),
        DialogState::Bot(target, error) => ("Ask a bot", rsx! { ChooseBot { target, error } }),
        DialogState::Priority(target) => ("Choose priority", rsx! { ChoosePriority { target } }),
        DialogState::Confirm(target, plan) => {
            (plan.action.label(), rsx! { Confirm { target, plan } })
        }
        DialogState::Working => ("Selected issues", rsx! { p { role: "status", "Working…" } }),
        DialogState::Results(environment, results, _) => (
            "Issue results",
            rsx! { Results { machine: app.environment_name(&environment), results, onclose } },
        ),
    };
    rsx! {
        Dialog { kind: "bulk-issue-dialog", icon: Icon::ListTree, hue: Hue::Issue, title, escapes: true, onclose,
            div {
                key: "{title}",
                class: "bulk-issue-body",
                tabindex: "-1",
                onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                {body}
            }
        }
    }
}

fn dismiss(app: AppCtx) {
    let mut dialog = app.bulk_issues;
    let from = match dialog.peek().as_ref() {
        Some(
            DialogState::Menu(target)
            | DialogState::Bot(target, _)
            | DialogState::Priority(target)
            | DialogState::Confirm(target, _),
        ) => target.from.clone(),
        Some(DialogState::Results(_, _, from)) => from.clone(),
        Some(DialogState::Working) | None => return,
    };
    dialog.set(None);
    let in_tree = app.focus() == Area::Sidebar
        && app.sidebar.peek().panel == tsumugi_core::sidebar::Panel::Tree
        && app.held().is_empty();
    if let Some(script) = from.script(in_tree, app.overlays.peek().local_issues.as_ref()) {
        document::eval(script);
    }
}

#[component]
fn Menu(target: Target) -> Element {
    let app = use_context::<AppCtx>();
    let mut dialog = app.bulk_issues;
    let count = target.rows.len();
    let tags = numbers(&target.rows);
    let numbered = !tags.is_empty();
    let ask = target.clone();
    let priority = target.clone();
    let hide = target.clone();
    let done = target.clone();
    rsx! {
        p { "{count} selected on {app.environment_name(&target.group.environment)}" }
        div { class: "bulk-issue-menu",
            Button { disabled: !numbered, onclick: move |_| dialog.set(Some(DialogState::Bot(ask.clone(), None))), "Ask a bot…" }
            Button { disabled: !numbered, onclick: move |_| {
                match crate::clipboard::copy_to_clipboard(&tags) {
                    Ok(()) => {
                        app.notice(format!("Copied {tags}"));
                        dismiss(app);
                    }
                    Err(error) => app.notice(format!("Could not copy issue numbers: {error}")),
                }
            }, "Copy numbers" }
            Button { onclick: move |_| preview(app, hide.clone(), Action::Hide), "Hide…" }
            Button { onclick: move |_| dialog.set(Some(DialogState::Priority(priority.clone()))), "Change priority…" }
            Button { onclick: move |_| preview(app, done.clone(), Action::Done), "Mark done…" }
            Button { onclick: move |_| preview(app, target.clone(), Action::Close), "Close issues…" }
        }
    }
}

#[component]
fn ChoosePriority(target: Target) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        div { class: "bulk-issue-options",
            for priority in Priority::ALL {
                Button { onclick: {
                    let target = target.clone();
                    move |_| preview(app, target.clone(), Action::Priority(priority))
                }, "{priority.word()}" }
            }
        }
    }
}

fn preview(app: AppCtx, target: Target, action: Action) {
    let hosts = app.hosts.peek();
    let mut plan = Plan::new(action, target.rows.clone());
    plan.refresh(tree::listed_issues(hosts.work(&target.group.environment)));
    let mut dialog = app.bulk_issues;
    dialog.set(Some(DialogState::Confirm(target, plan)));
}

#[component]
fn Confirm(target: Target, plan: Plan) -> Element {
    let app = use_context::<AppCtx>();
    let mut dialog = app.bulk_issues;
    let eligible = plan.eligible();
    let total = plan.rows.len();
    let explanation = plan.action.explanation();
    let machine = app.environment_name(&target.group.environment);
    let back = target.clone();
    let execution = plan.clone();
    let run = move |_| {
        if !matches!(*dialog.peek(), Some(DialogState::Confirm(..))) {
            return;
        }
        let plan = execution.clone();
        let from = target.from.clone();
        let environment = target.group.environment.clone();
        let link = target.link.clone();
        let epoch = link.as_ref().and_then(|link| link.writable_epoch());
        let mut selection = target.selection;
        if let Ok(mut selected) = selection.try_write()
            && selected.group.as_ref() == Some(&target.group)
        {
            selected.clear();
        }
        dialog.set(Some(DialogState::Working));
        app.keep(async move {
            let results = plan
                .run(|ask| send(app, &environment, link.as_ref(), epoch, ask))
                .await;
            dialog.set(Some(DialogState::Results(environment, results, from)));
        });
    };
    rsx! {
        p { "{eligible} of {total} selected issues can change on {machine}." }
        p { "{explanation}" }
        ul { class: "sheet-list",
            for (issue, reason) in plan.rows.iter() {
                li { key: "{issue.id}", "{issue.label()} · {issue.state.word()}",
                    if let Some(reason) = reason { " — {reason}" }
                }
            }
        }
        div { class: "form-actions",
            Button { onclick: move |_| dialog.set(Some(DialogState::Menu(back.clone()))), "Back" }
            Button { kind: "primary", disabled: eligible == 0, onclick: run, "Confirm ({eligible})" }
        }
    }
}

#[component]
fn Results(
    machine: String,
    results: Vec<(super::Issue, Outcome)>,
    onclose: EventHandler<()>,
) -> Element {
    let changed = results
        .iter()
        .filter(|(_, outcome)| *outcome == Outcome::Succeeded)
        .count();
    let total = results.len();
    rsx! {
        p { role: "status", "{changed} of {total} changes confirmed on {machine}." }
        ul { class: "sheet-list",
            for (issue, result) in results {
                li { key: "{issue.id}", "{issue.label()} · ",
                    match result {
                        Outcome::Succeeded => rsx! { "Changed" },
                        Outcome::Failed(reason) => rsx! { "Failed — {reason}" },
                        Outcome::Unknown(reason) => rsx! { "Outcome unknown — {reason}. Check this issue before trying again." },
                        Outcome::Skipped(reason) => rsx! { "Skipped — {reason}" },
                    }
                }
            }
        }
        div { class: "dialog-actions",
            Button { onclick: move |_| onclose.call(()), "Dismiss" }
        }
    }
}

pub(super) fn projects<'a>(
    group: &Group,
    projects: &'a [Project],
) -> impl Iterator<Item = &'a Project> {
    projects.iter().filter(move |project| {
        !project.archived
            && !project.bots.is_empty()
            && match &group.scope {
                Scope::Project(id) => project.id == *id,
                Scope::Directory(_) => true,
            }
    })
}

#[component]
fn ChooseBot(target: Target, error: Option<String>) -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let prompts = ui.consoles.prompts;
    let mut dialog = app.bulk_issues;
    let hosts = app.hosts.read();
    let work = hosts.work(&target.group.environment);
    let choices: Vec<_> = projects(&target.group, tree::listed_projects(work)).collect();
    let back = target.clone();
    let draft = draft_text(&target.rows);
    rsx! {
        p { "Append to the Home Chat draft" }
        p { class: "local-issue-request", "{draft}" }
        if let Some(error) = error {
            p { class: "adding-error", role: "alert", "{error}" }
        }
        if choices.is_empty() {
            p { "No bots are available for these issues." }
        }
        for project in choices {
            div { key: "{project.id}", class: "bulk-issue-bots",
                strong { "{project.name}" }
                div { class: "bulk-issue-options",
                    for bot in &project.bots {
                        Button { onclick: {
                            let target = target.clone();
                            let project = project.id.clone();
                            let bot = bot.clone();
                            move |_| {
                                if matches!(*dialog.peek(), Some(DialogState::Bot(..))) {
                                    ask_bot(app, prompts, target.clone(), project.clone(), bot.clone());
                                }
                            }
                        }, {crate::bot_picture::picture(&target.group.environment, bot, crate::bot_picture::ROW)} "{bot.name}" }
                    }
                }
            }
        }
        div { class: "dialog-actions",
            Button { onclick: move |_| dialog.set(Some(DialogState::Menu(back.clone()))), "Back" }
        }
    }
}

async fn send(
    app: AppCtx,
    environment: &EnvironmentId,
    link: Option<&Rc<Link>>,
    epoch: Option<u64>,
    ask: Ask,
) -> Option<Answer> {
    let link = link?;
    if app
        .exact_link(environment)
        .is_some_and(|current| Rc::ptr_eq(&current, link))
    {
        link.ask_on(epoch?, ask).await
    } else {
        None
    }
}

fn ask_bot(app: AppCtx, prompts: Prompts, target: Target, project: String, bot: Bot) {
    let mut dialog = app.bulk_issues;
    let epoch = target.link.as_ref().and_then(|link| link.writable_epoch());
    let before = app.content.peek().showing();
    let before_sheet = app.overlays.peek().local_issues.clone();
    let draft = draft_text(&target.rows);
    dialog.set(Some(DialogState::Working));
    app.keep(async move {
        let result = open_and_draft(app, prompts, &target, epoch, project, bot, draft).await;
        match result {
            Ok(tab) => {
                dialog.set(None);
                let showing = app.content.peek().showing();
                if (showing == before || showing.tab.as_ref() == Some(&tab))
                    && app.overlays.peek().local_issues == before_sheet
                {
                    if before_sheet.is_some() {
                        app.dispatch(Msg::LocalIssuesClose);
                    }
                    if let Tab::Session(environment, id) = tab {
                        app.dispatch(Msg::ShowSession(environment, id));
                        app.dispatch(Msg::Focus(Area::Prompt));
                    }
                } else {
                    app.notice("Added the draft to the bot’s Home Chat".into());
                }
            }
            Err(error) => dialog.set(Some(DialogState::Bot(target, Some(error)))),
        }
    });
}

async fn open_and_draft(
    app: AppCtx,
    prompts: Prompts,
    target: &Target,
    epoch: Option<u64>,
    project: String,
    bot: Bot,
    draft: String,
) -> Result<Tab, String> {
    let environment = &target.group.environment;
    let ask = Ask::EnterBotChat {
        project: project.clone(),
        bot: bot.id.clone(),
    };
    let terminal = match send(app, environment, target.link.as_ref(), epoch, ask).await {
        Some(Answer::BotChat { session }) => session,
        Some(Answer::Failed { text } | Answer::Unconfirmed { text }) => return Err(text),
        Some(answer) => return Err(crate::link::refusal(answer)),
        None => return Err("The work connection is unavailable.".into()),
    };
    // The answer names the daemon session. The work listing can arrive after it.
    let chat = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let actual = app.exact_link(environment);
            if !matches!((&actual, &target.link), (Some(a), Some(b)) if Rc::ptr_eq(a, b)) {
                return Err("The bot’s work machine is no longer available.".to_string());
            }
            let listed = {
                let hosts = app.hosts.peek();
                let work = hosts.work(environment);
                let bot = tree::listed_bot(work, &project, &bot.id)
                    .ok_or("The bot is no longer available.")?;
                home_tab(environment, tree::listed(work), bot, &terminal)
            };
            if let Some(tab) = listed {
                return Ok(tab);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| "The Home Chat did not appear in the work listing.")??;
    let (took, taken) = oneshot::channel();
    prompts
        .send(Op::Add(Some(chat.clone()), vec![draft], Some(took)))
        .map_err(|_| "The prompt is unavailable.")?;
    if !taken.await.unwrap_or(false) {
        return Err("The prompt could not take the draft.".into());
    }
    Ok(chat)
}

pub(super) fn home_tab(
    environment: &EnvironmentId,
    tree: &tsumugi_model::Tree,
    bot: &Bot,
    terminal: &str,
) -> Option<Tab> {
    tree::nav::home_chats(tree, bot)
        .iter()
        .any(|id| id == terminal)
        .then(|| Tab::Session(environment.clone(), terminal.into()))
}
