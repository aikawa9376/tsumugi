//! Asking a project for a task: a short title and the request, as a local
//! issue is asked, with no directory: the work host keeps the task's folder
//! and starts its work.
use dioxus::prelude::*;
use tsumugi_core::attach::{Input, with_references};
use tsumugi_core::config::Config;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::NewTask;
use tsumugi_core::profiles::{offered_as, startable};
use tsumugi_model::profile::{AgentProfile, ProfileId};
use tsumugi_model::project::{TASK_TITLE_CHARS, task_title};
use tsumugi_model::{Agent, NewLocalIssue, ProfileModels, SessionId, TryAs};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{
    Button, Dialog, EffortSelect, Hue, ModelPicker, effort_choices, kept_effort, models_of,
};

#[component]
pub(crate) fn NewTaskSheet() -> Element {
    let app = use_context::<AppCtx>();
    let asked = app.overlays.read().new_task.clone();
    rsx! {
        if let Some(asked) = asked {
            Sheet { key: "{asked.environment}:{asked.project}", asked }
        }
    }
}

#[component]
fn Sheet(asked: NewTask) -> Element {
    let app = use_context::<AppCtx>();
    // What was left unsent when the sheet was last put away comes back.
    let kept = app
        .overlays
        .peek()
        .drafts
        .task(&asked.environment, &asked.project);
    let mut id = use_signal(|| {
        kept.id
            .clone()
            .unwrap_or_else(|| SessionId::new().to_string())
    });
    let mut title = use_signal(|| kept.title.clone());
    let mut request = use_signal(|| kept.body.clone());
    let leader = use_signal(LaunchPick::default);
    let worker = use_signal(LaunchPick::default);
    let mut as_bot = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let environment = asked.environment.clone();
    let hosts = app.hosts.read();
    let work = hosts.work(&environment);
    let kept_project =
        work.and_then(|work| work.tree.projects.iter().find(|p| p.id == asked.project));
    let name = kept_project.map(|p| p.name.clone()).unwrap_or_default();
    let bots = kept_project.map(|p| p.bots.clone()).unwrap_or_default();
    let settings = work
        .map(|w| Config::of_work(&w.config).settings)
        .unwrap_or_default();
    let profiles = startable(&settings);
    let default = settings.profile_of(settings.default_agent());
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let close = move || app.dispatch(Msg::NewTaskClose);
    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        match crate::keys::of_field(&event) {
            Some(key) if key.key == "Escape" => close(),
            Some(key) if crate::attach::opens_menu(app, &key) => {
                event.prevent_default();
                crate::attach::open_menu(app, Input::NewTask);
            }
            _ => {}
        }
    };
    let allowed = profiles.iter().filter(|p| p.agent() != Agent::Generic);
    let (launch, leader_fields) = launch_fields(
        ("Leader", "new-task-leader"),
        allowed,
        &default,
        catalog,
        (
            leader(),
            EventHandler::new(move |value| {
                let mut leader = leader;
                leader.set(value);
            }),
        ),
        busy(),
        (field_key, close),
    );
    let (worker, worker_fields) = launch_fields(
        ("Worker", "new-task-worker"),
        profiles.iter(),
        &default,
        catalog,
        (
            worker(),
            EventHandler::new(move |value| {
                let mut worker = worker;
                worker.set(value);
            }),
        ),
        busy(),
        (field_key, close),
    );
    let attached = asked.attached.clone();
    let keep = {
        let (environment, project) = (asked.environment.clone(), asked.project.clone());
        move |title: String, request: String| {
            app.dispatch(Msg::TaskDraft {
                environment: environment.clone(),
                project: project.clone(),
                id: id(),
                title,
                body: request,
            });
        }
    };
    let (keep_title, keep_request) = (keep.clone(), keep.clone());
    let send = move |_| {
        let Some(trimmed) = task_title(&title()).map(str::to_owned) else {
            return;
        };
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        let new = NewLocalIssue {
            id: id(),
            dir: Default::default(),
            title: trimmed,
            body: with_references(&request(), &attached),
            project: Some(asked.project.clone()),
            priority: Default::default(),
            after: Vec::new(),
            bot: as_bot(),
        };
        let environment = environment.clone();
        let keep = keep.clone();
        let ask = if asked.start {
            Ask::StartTask {
                issue: new,
                launch: launch.clone(),
                worker: worker.clone(),
            }
        } else {
            Ask::CreateLocalIssue(new)
        };
        spawn(async move {
            match app.ask_in(&environment, ask).await {
                Answer::Done => {
                    // Sent: nothing is left to come back to.
                    id.set(SessionId::new().to_string());
                    title.set(String::new());
                    request.set(String::new());
                    keep(String::new(), String::new());
                    app.dispatch(Msg::AttachClear(Input::NewTask));
                    app.dispatch(Msg::NewTaskClose);
                }
                Answer::Failed { text } | Answer::Unconfirmed { text } => error.set(Some(text)),
                _ => error.set(Some("The work host did not confirm the task".into())),
            }
            busy.set(false);
        });
    };
    let typed = title().trim().chars().count();
    rsx! {
        Dialog { kind: "sheet-dialog", icon: crate::icons::Icon::ListTree, hue: Hue::Issue, title: "New Task · {name}", escapes: true, onclose: move |_| close(),
            div { class: "sheet-body",
                p { class: "adding-note", "Name the task shortly and say what it is. Its leader finds the repositories it needs." }
                div { class: "form",
                    div { class: "form-label-line",
                        label { r#for: "new-task-title", "Title" }
                        span { class: if typed > TASK_TITLE_CHARS { "new-task-count over" } else { "new-task-count" },
                            "{typed}/{TASK_TITLE_CHARS}" }
                    }
                    input { id: "new-task-title", class: "form-field", value: "{title}", disabled: busy(),
                        onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                        onkeydown: field_key, oninput: move |e| { title.set(e.value()); keep_title(e.value(), request()); } }
                    label { r#for: "new-task-request", "Request" }
                    textarea { id: "new-task-request", class: "form-field", value: "{request}", disabled: busy(),
                        rows: 8, onkeydown: field_key, oninput: move |e| { request.set(e.value()); keep_request(title(), e.value()); } }
                    crate::attach::FormAttachments { input: Input::NewTask, environment: asked.environment.clone(), paths: asked.attached.clone(), disabled: busy() }
                    if asked.start {
                        div { class: "new-task-roles",
                            {bot_field("new-task-bot", &asked.environment, &bots, as_bot(), EventHandler::new(move |bot| as_bot.set(bot)), busy())}
                            {leader_fields}
                            {worker_fields}
                        }
                    }
                    if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                    div { class: "form-actions",
                        Button { onclick: move |_| close(), "Close" }
                        Button { kind: "primary", disabled: busy() || task_title(&title()).is_none(), onclick: send,
                            if !asked.start { "Save issue" } else if busy() { "Starting…" } else { "Start task" }
                        }
                    }
                }
            }
        }
    }
}

/// The choice of the bot of the project a task's leader is, by id: none for
/// a leader of no bot. A bot's own profile and model are used where the
/// Leader's are left at Default.
pub(crate) fn bot_field(
    id: &str,
    environment: &tsumugi_model::EnvironmentId,
    bots: &[tsumugi_model::bot::Bot],
    picked: Option<String>,
    onpick: EventHandler<Option<String>>,
    busy: bool,
) -> Element {
    if bots.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "new-task-bot",
            label { r#for: "{id}", "As bot" }
            BotPicker { id: id.to_string(), environment: environment.clone(), bots: bots.to_vec(), picked, onpick, busy }
        }
    }
}

#[component]
fn BotPicker(
    id: String,
    environment: tsumugi_model::EnvironmentId,
    bots: Vec<tsumugi_model::bot::Bot>,
    picked: Option<String>,
    onpick: EventHandler<Option<String>>,
    busy: bool,
) -> Element {
    let mut open = use_signal(|| false);
    let chosen = bots
        .iter()
        .position(|b| Some(&b.id) == picked.as_ref())
        .map_or(0, |i| i + 1);
    let mut cursor = use_signal(|| chosen);
    let len = bots.len();
    let ids = bots.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
    let pick = move |at: usize| {
        open.set(false);
        onpick.call(at.checked_sub(1).and_then(|i| ids.get(i).cloned()));
    };
    let key_pick = pick.clone();
    let label = |at: usize| match at.checked_sub(1).and_then(|i| bots.get(i)) {
        Some(bot) => {
            rsx! { {crate::bot_picture::picture(&environment, bot, 16)} span { class: "model-picker-name", "{bot.name}" } }
        }
        None => rsx! { span { class: "model-picker-name", "No bot" } },
    };
    rsx! {
        div { class: "model-picker bot-picker",
            button { id, r#type: "button", class: "form-field", disabled: busy,
                aria_haspopup: "listbox", aria_expanded: open(),
                title: "The bot the leader starts as",
                onclick: move |_| { cursor.set(chosen); open.toggle(); },
                onblur: move |_| open.set(false),
                onkeydown: move |event: KeyboardEvent| {
                    let Some(key) = crate::keys::of_field(&event) else { return };
                    match key.key.as_str() {
                        "ArrowUp" | "ArrowDown" => {
                            let at = if open() { cursor().min(len) } else { chosen };
                            cursor.set(if key.key == "ArrowUp" { at.saturating_sub(1) } else { (at+1).min(len) });
                            open.set(true);
                        }
                        "Enter" | " " if open() => key_pick(cursor().min(len)),
                        "Escape" if open() => open.set(false),
                        _ => return,
                    }
                    event.prevent_default();
                    event.stop_propagation();
                },
                {label(chosen)}
            }
            if open() {
                div { class: "model-picker-list", role: "listbox",
                    for at in 0..=len {
                        div { key: "{at}", role: "option", aria_selected: at == chosen,
                            class: if cursor() == at { "model-picker-row on" } else { "model-picker-row" },
                            onmousedown: move |e| e.prevent_default(),
                            onclick: {let pick = pick.clone(); move |_| pick(at)},
                            {label(at)}
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct LaunchPick {
    profile: Option<ProfileId>,
    model: Option<(ProfileId, String)>,
    effort: Option<String>,
}

/// The Agent, Model and Effort of a launch, chosen in a group of fields:
/// `escape` is told an Escape that closes what the fields are in.
pub(crate) fn launch_fields<'a>(
    (role, prefix): (&str, &str),
    profiles: impl Iterator<Item = &'a AgentProfile> + Clone,
    default: &AgentProfile,
    catalog: &[ProfileModels],
    (picked, onpick): (LaunchPick, EventHandler<LaunchPick>),
    busy: bool,
    (field_key, escape): (
        impl Fn(Event<KeyboardData>) + Copy + 'static,
        impl Fn() + Copy + 'static,
    ),
) -> (TryAs, Element) {
    let chosen = profiles
        .clone()
        .find(|p| Some(&p.id) == picked.profile.as_ref());
    let effective = chosen.unwrap_or(default);
    let models = models_of(catalog, &effective.id, Some(effective.agent()));
    let launch = launch_selection(chosen.map(|p| &p.id), effective, &picked, models, catalog);
    let chosen_profile = chosen.map(|p| p.id.as_str()).unwrap_or_default();
    let chosen_model = launch.model.as_deref().unwrap_or_default();
    let chosen_effort = launch.effort.clone().unwrap_or_default();
    let efforts = effort_choices(catalog, &effective.id, effective.agent(), chosen_model);
    let (model_profile, agent) = (effective.id.clone(), effective.agent());
    let (model_catalog, model_picked) = (catalog.to_vec(), picked.clone());
    let effort_picked = picked.clone();
    let fields = rsx! {
        div { class: "launch-form new-task-launch", role: "group", aria_labelledby: "{prefix}",
            h3 { class: "new-task-role", id: "{prefix}", "{role}" }
            label { r#for: "{prefix}-agent", "Agent" }
            select { id: "{prefix}-agent", disabled: busy, onkeydown: field_key,
                value: "{chosen_profile}",
                onchange: move |e| onpick.call(LaunchPick { profile: e.value().parse().ok(), ..Default::default() }),
                option { value: "", selected: chosen_profile.is_empty(), "Default" }
                for p in profiles {
                    option { key: "{p.id}", value: "{p.id}", selected: p.id.as_str() == chosen_profile, "{offered_as(p)}" }
                }
            }
            label { r#for: "{prefix}-model", "Model" }
            ModelPicker {
                id: "{prefix}-model",
                aria_label: "{role} model",
                disabled: busy,
                value: chosen_model.to_owned(),
                models: models.to_vec(),
                onescape: move |_| escape(),
                onchange: move |value: String| {
                    let mut next = model_picked.clone();
                    next.model = (!value.is_empty()).then(|| (model_profile.clone(), value.clone()));
                    next.effort = next
                        .effort
                        .take()
                        .map(|effort| kept_effort(&model_catalog, &model_profile, agent, &value, &effort))
                        .filter(|effort| !effort.is_empty());
                    onpick.call(next);
                },
            }
            if !efforts.is_empty() {
                label { r#for: "{prefix}-effort", "Effort" }
                div { onkeydown: field_key,
                    EffortSelect {
                        id: "{prefix}-effort",
                        label: "{role} effort",
                        disabled: busy,
                        value: chosen_effort,
                        choices: efforts,
                        onchange: move |value: String| {
                            let mut next = effort_picked.clone();
                            next.effort = (!value.is_empty()).then_some(value);
                            onpick.call(next);
                        },
                    }
                }
            }
        }
    };
    (launch, fields)
}

/// What a group of fields starts: the model and effort chosen when they
/// are still the ones of `effective`, the profile that has them listed, and
/// the model one the profile lists, or any while its provider has listed
/// none.
fn launch_selection(
    chosen: Option<&ProfileId>,
    effective: &AgentProfile,
    picked: &LaunchPick,
    models: &[tsumugi_model::ProviderModel],
    catalog: &[ProfileModels],
) -> TryAs {
    let model = picked
        .model
        .as_ref()
        .filter(|(profile, id)| {
            *profile == effective.id && (models.is_empty() || models.iter().any(|m| &m.id == id))
        })
        .map(|(_, id)| id.clone());
    let effort = picked
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .filter(|effort| {
            let model = model.as_deref().unwrap_or_default();
            kept_effort(catalog, &effective.id, effective.agent(), model, effort) == *effort
        })
        .map(str::to_owned);
    TryAs {
        profile: chosen
            .or(model.as_ref().map(|_| &effective.id))
            .map(ToString::to_string),
        model,
        effort,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::ProviderModel;

    fn pick(model: Option<(&str, &str)>, effort: Option<&str>) -> LaunchPick {
        LaunchPick {
            profile: None,
            model: model.map(|(profile, id)| (profile.parse().unwrap(), id.to_owned())),
            effort: effort.map(str::to_owned),
        }
    }

    fn profile_of(id: &str, agent: Agent) -> AgentProfile {
        AgentProfile {
            id: id.parse().unwrap(),
            ..AgentProfile::builtin(agent)
        }
    }

    #[test]
    fn choosing_a_model_with_default_agent_keeps_the_profile_that_offered_it() {
        let profile = profile_of("review", Agent::Codex);
        let picked = pick(Some(("review", "shared")), None);
        let models = [ProviderModel {
            id: "shared".into(),
            name: "Shared model".into(),
            ..Default::default()
        }];
        assert_eq!(
            launch_selection(None, &profile, &picked, &models, &[]),
            TryAs::parse("review:shared").unwrap(),
        );
        let other = profile_of("other", Agent::Codex);
        assert_eq!(
            launch_selection(None, &other, &picked, &models, &[]),
            TryAs::default(),
        );
        // A model the provider has not listed yet is the text typed.
        assert_eq!(
            launch_selection(Some(&profile.id), &profile, &picked, &[], &[]),
            TryAs::parse("review:shared").unwrap(),
        );
        assert_eq!(
            launch_selection(None, &profile, &LaunchPick::default(), &models, &[]),
            TryAs::default(),
        );
    }

    #[test]
    fn an_effort_goes_with_the_launch_only_while_the_model_takes_it() {
        let profile = profile_of("claude", Agent::Claude);
        let listed = |id: &str, efforts: &[&str]| ProviderModel {
            id: id.into(),
            name: id.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            ..Default::default()
        };
        let models = vec![listed("opus", &["high"]), listed("haiku", &[])];
        let catalog = [ProfileModels {
            profile: profile.id.clone(),
            agent: Agent::Claude,
            home: None,
            default: true,
            models: Some(models.clone()),
        }];
        let tried = |model: &str| {
            launch_selection(
                None,
                &profile,
                &pick(Some(("claude", model)), Some("high")),
                &models,
                &catalog,
            )
        };
        assert_eq!(tried("opus").effort.as_deref(), Some("high"));
        assert_eq!(tried("haiku").effort, None);
    }
}
