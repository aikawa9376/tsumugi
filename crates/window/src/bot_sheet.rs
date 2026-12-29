//! Making a bot of a project and changing one: its name, description and
//! launch, the soul and memory of its home, a new Home Chat, and deleting
//! it.
use dioxus::prelude::*;
use tsumugi_core::host::Link;
use tsumugi_core::msg::Msg;
use tsumugi_model::bot::Bot;
use tsumugi_model::{EnvironmentId, SessionId};
use tsumugi_protocol::{
    Answer, Ask, BOT_CROSS_PROJECT_READ, BOT_HOME_CHAT, BotConnector, EVENT_TRIGGERS,
};

use crate::bridge::AppCtx;
use crate::components::{
    Button, Dialog, EffortSelect, Hue, ModelPicker, effort_choices, kept_effort, models_of,
};
use crate::shell::Ui;

mod mcp;
mod sign_in;
mod slack;

#[component]
pub(crate) fn BotSheet() -> Element {
    let app = use_context::<AppCtx>();
    let asked = app.overlays.read().bot_sheet.clone();
    rsx! {
        if let Some(asked) = asked {
            Sheet { key: "{asked.environment}:{asked.project}:{asked.bot:?}", asked }
        }
    }
}

#[component]
fn DefaultVaultRow(environment: EnvironmentId) -> Element {
    use crate::settings_window::obsidian::{read, status_text};

    let app = use_context::<AppCtx>();
    let mut loaded = use_resource({
        let environment = environment.clone();
        move || {
            let link = app.exact_link(&environment);
            async move {
                let link = link.ok_or("The Bot's work host is unavailable")?;
                read(link.ask(Ask::ReadObsidianVault).await)
            }
        }
    });
    let current = loaded.read();
    let (path, status) = match current.as_ref() {
        Some(Ok(vault)) => (
            vault.path.as_ref().map(|path| path.display().to_string()),
            status_text(vault.status),
        ),
        Some(Err(text)) => (None, text.as_str()),
        None => (None, "Checking availability…"),
    };
    rsx! {
        section { class: "sheet-part",
            h3 { class: "sheet-heading", "Default Obsidian Vault" }
            if let Some(path) = path {
                code { style: "overflow-wrap: anywhere; user-select: text;", "{path}" }
            }
            p { class: "adding-note", role: "status", "{status}" }
            p { class: "adding-note", "Change the default in the work machine's Settings → General." }
            div { class: "form-actions",
                Button { onclick: move |_| app.open_settings(&environment), "Open Settings" }
                Button { onclick: move |_| loaded.restart(), "Refresh" }
            }
        }
    }
}

#[component]
fn Sheet(asked: tsumugi_core::overlay::BotSheet) -> Element {
    let app = use_context::<AppCtx>();
    let ui = use_context::<Ui>();
    let environment = asked.environment.clone();
    let id = use_signal(|| {
        asked
            .bot
            .clone()
            .unwrap_or_else(|| SessionId::new().to_string())
    });
    let hosts = app.hosts.read();
    let work = hosts.work(&environment);
    let vault_supported =
        crate::settings_window::obsidian::supported(hosts.get(&environment).map(|host| &host.link));
    let kept: Option<Bot> = tsumugi_core::tree::listed_bot(work, &asked.project, &id()).cloned();
    let project_name = tsumugi_core::tree::listed_projects(work)
        .iter()
        .find(|p| p.id == asked.project)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let settings = work
        .map(|w| tsumugi_core::config::Config::of_work(&w.config).settings)
        .unwrap_or_default();
    let profiles = tsumugi_core::profiles::startable(&settings);
    let default = settings.profile_of(settings.default_agent());
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let mut name = use_signal(|| kept.as_ref().map(|b| b.name.clone()).unwrap_or_default());
    let mut description = use_signal(|| {
        kept.as_ref()
            .map(|b| b.description.clone())
            .unwrap_or_default()
    });
    let mut role = use_signal(|| kept.as_ref().and_then(|b| b.role.clone()));
    let mut profile = use_signal(|| kept.as_ref().and_then(|b| b.profile.clone()));
    let mut model = use_signal(|| {
        kept.as_ref()
            .and_then(|b| b.model.clone())
            .unwrap_or_default()
    });
    let mut effort = use_signal(|| {
        kept.as_ref()
            .and_then(|b| b.effort.clone())
            .unwrap_or_default()
    });
    let mut busy = use_signal(|| false);
    // Whether the saved Agent, Model or Effort is offered a new Home Chat to take effect.
    let mut offer = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let schedules = work.map_or_else(Vec::new, |w| {
        crate::schedules::of_bot(&w.tree.schedules, &id())
    });
    let schedulable =
        crate::schedules::addresses_bots(hosts.get(&environment).map(|host| &host.link));
    let made = kept.is_some();
    let running_chat = kept
        .as_ref()
        .is_some_and(|bot| tsumugi_core::tree::running_home_chat(work, bot));
    let mut refresh = use_signal(|| 0u32);
    let mut show_diff = use_signal(|| false);
    let tidy = use_resource({
        let environment = environment.clone();
        move || {
            refresh();
            let environment = environment.clone();
            async move {
                if !made {
                    return None;
                }
                match app
                    .ask_in(&environment, Ask::ReadBotTidy { id: id() })
                    .await
                {
                    Answer::BotTidy { tidy } => Some(tidy),
                    _ => None,
                }
            }
        }
    });
    use_effect(move || {
        if tidy
            .read()
            .as_ref()
            .is_some_and(|state| state.as_ref().is_some_and(|t| t.running))
        {
            spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                refresh += 1;
            });
        }
    });
    let tidy = tidy.read().clone().flatten();
    let mut reload = use_signal(|| 0u32);
    // The connector whose sign-in panel is open under its row.
    let mut signing = use_signal(|| None::<String>);
    let in_window = sign_in::speaks(hosts.get(&environment).map(|host| &host.link));
    let lets_read = lets_read_projects(hosts.get(&environment).map(|host| &host.link));
    let connectors = use_resource({
        let environment = environment.clone();
        let project = asked.project.clone();
        move || {
            reload();
            let (environment, project) = (environment.clone(), project.clone());
            async move {
                if !made {
                    return None;
                }
                match app
                    .ask_in(&environment, Ask::ReadBotConnectors { project, bot: id() })
                    .await
                {
                    Answer::BotConnectors { connectors } => Some(connectors),
                    _ => None,
                }
            }
        }
    });
    let connectors = connectors.read().clone().flatten().unwrap_or_default();
    let close = move || app.dispatch(Msg::BotSheetClose);
    let ask = {
        let environment = environment.clone();
        move |asked: Ask, then: Option<Box<dyn FnOnce()>>| {
            if busy() {
                return;
            }
            busy.set(true);
            error.set(None);
            let environment = environment.clone();
            spawn(async move {
                match app.ask_in(&environment, asked).await {
                    Answer::Done => {
                        if let Some(then) = then {
                            then();
                        }
                    }
                    Answer::Failed { text } | Answer::Unconfirmed { text } => {
                        error.set(Some(text));
                    }
                    _ => error.set(Some("The work host did not confirm it".into())),
                }
                busy.set(false);
            });
        }
    };
    let pictures = crate::bot_picture::supported(hosts.get(&environment).map(|host| &host.link));
    let drawing = crate::bot_picture::can_draw(hosts.get(&environment).map(|host| &host.link));
    let choose_picture = {
        let ask = ask.clone();
        move |_| {
            let mut ask = ask.clone();
            busy.set(true);
            error.set(None);
            spawn(async move {
                let picked = crate::bot_picture::choose().await;
                busy.set(false);
                match picked {
                    Ok(Some(data)) => ask(
                        Ask::SetBotPicture {
                            id: id(),
                            data: Some(data),
                        },
                        None,
                    ),
                    Ok(None) => {}
                    Err(why) => error.set(Some(why)),
                }
            });
        }
    };
    let automatic = {
        let mut ask = ask.clone();
        move |_| {
            ask(
                Ask::SetBotPicture {
                    id: id(),
                    data: None,
                },
                None,
            )
        }
    };
    let save = {
        let mut ask = ask.clone();
        let project = asked.project.clone();
        let environment = environment.clone();
        let kept = kept.clone();
        move |_| {
            let fields = Fields {
                name: name(),
                description: description(),
                role: role(),
                profile: profile(),
                model: model(),
                effort: effort(),
            };
            offer.set(false);
            // What the bot had is read now: `kept` follows the tree, which the
            // save changes.
            let before = Launch::of(
                kept.as_ref().and_then(|b| b.profile.as_deref()),
                kept.as_ref().and_then(|b| b.model.as_deref()),
                kept.as_ref().and_then(|b| b.effort.as_deref()),
            );
            let after = Launch::of(
                fields.profile.as_deref(),
                Some(fields.model.as_str()),
                Some(fields.effort.as_str()),
            );
            let then: Option<Box<dyn FnOnce()>> = (made && before != after).then(|| {
                let (environment, project, bot) = (environment.clone(), project.clone(), id());
                Box::new(move || {
                    let mut offer = offer;
                    spawn(async move {
                        let has_chat = has_home_chat(app, &environment, &project, &bot).await;
                        offer.set(offers_switch(&before, &after, has_chat));
                    });
                }) as Box<dyn FnOnce()>
            });
            let asked = bot_ask(made, id(), &project, fields);
            ask(asked, then);
        }
    };
    let open = {
        let environment = environment.clone();
        move |path: std::path::PathBuf| {
            let environment = environment.clone();
            move |_| {
                app.dispatch(Msg::BotSheetClose);
                app.dispatch(Msg::OpenFile(environment.clone(), path.clone()));
            }
        }
    };
    let connector_toggle = {
        let ask = ask.clone();
        move |connector: &'static str| {
            let mut ask = ask.clone();
            move |event: Event<FormData>| {
                ask(
                    Ask::SetBotConnector {
                        id: id(),
                        connector: connector.to_owned(),
                        on: event.checked(),
                    },
                    None,
                );
            }
        }
    };
    let sign_in = {
        let environment = environment.clone();
        let home = kept.as_ref().map(|b| b.home.clone());
        move |row: &BotConnector| {
            let (label, script) = (format!("Sign in {}", row.label), row.sign_in.clone());
            let (environment, home) = (environment.clone(), home.clone());
            let ui = ui.clone();
            let id = row.id.clone();
            move |_| {
                // A work host that speaks the sign-in has it done here.
                if in_window {
                    signing.set(Some(id.clone()));
                    return;
                }
                if let Some(home) = home.clone().filter(|home| !home.as_os_str().is_empty()) {
                    // Behind nothing: the user types into it, so it is shown.
                    ui.run_saved_command(
                        tsumugi_core::tree::Place::at(&environment, home),
                        label.clone(),
                        script.clone(),
                        false,
                    );
                    app.dispatch(Msg::BotSheetClose);
                }
            }
        }
    };
    let sign_out = {
        let ask = ask.clone();
        let project = asked.project.clone();
        move |connector: String| {
            let project = project.clone();
            let mut ask = ask.clone();
            move |_| {
                ask(
                    Ask::SignOutBotConnector {
                        project: project.clone(),
                        bot: id(),
                        connector: connector.clone(),
                    },
                    Some(Box::new(move || reload += 1)),
                );
            }
        }
    };
    let read_projects_toggle = {
        let mut ask = ask.clone();
        move |event: Event<FormData>| {
            ask(
                Ask::SetBotCrossProjectRead {
                    id: id(),
                    on: event.checked(),
                },
                None,
            );
        }
    };
    let triggers = tsumugi_core::tree::listed_projects(work)
        .iter()
        .find(|p| {
            p.id == asked.project
                && made
                && takes_triggers(hosts.get(&environment).map(|host| &host.link))
        })
        .map(|project| {
            tsumugi_model::offered(project, &id())
                .into_iter()
                .map(|trigger| {
                    let holder =
                        tsumugi_model::held_by_another(project, trigger.source, &trigger.bot);
                    (trigger, holder.map(str::to_owned))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let set_trigger = {
        let ask = ask.clone();
        EventHandler::new(move |trigger: tsumugi_model::Trigger| {
            let mut ask = ask.clone();
            ask(Ask::SetTrigger { trigger }, None);
        })
    };
    let set_server = {
        let ask = ask.clone();
        EventHandler::new(move |(server, on): (String, bool)| {
            let mut ask = ask.clone();
            ask(
                Ask::SetBotMcpServer {
                    id: id(),
                    server,
                    on,
                },
                None,
            );
        })
    };
    // The saved agent's, not the one being edited: it is what a session gets.
    let saved_agent = profiles
        .iter()
        .find(|p| kept.as_ref().and_then(|b| b.profile.as_deref()) == Some(p.id.as_str()))
        .unwrap_or(&*default)
        .agent();
    let nightly_toggle = {
        let mut ask = ask.clone();
        move |event: Event<FormData>| {
            ask(
                Ask::SetBotTidy {
                    id: id(),
                    on: event.checked(),
                },
                Some(Box::new(move || refresh += 1)),
            );
        }
    };
    let new_chat_toggle = {
        let mut ask = ask.clone();
        move |event: Event<FormData>| {
            ask(
                Ask::SetBotNewChat {
                    id: id(),
                    on: event.checked(),
                },
                Some(Box::new(move || refresh += 1)),
            );
        }
    };
    let tidy_now = |end_chat| {
        let mut ask = ask.clone();
        move |_| {
            ask(
                Ask::TidyBot { id: id(), end_chat },
                Some(Box::new(move || refresh += 1)),
            );
        }
    };
    // The New Home Chat button and the offer after a save do the same.
    let reset = {
        let environment = environment.clone();
        move |_| {
            app.dispatch(Msg::BotSheetClose);
            app.new_bot_chat(environment.clone(), id(), name(), false);
        }
    };
    let delete = {
        let environment = environment.clone();
        move |_| {
            app.dispatch(Msg::BotSheetClose);
            app.dispatch(Msg::Confirm(Box::new(
                tsumugi_core::overlay::confirm::Ask::DeleteBot {
                    environment: environment.clone(),
                    id: id(),
                    name: name(),
                },
            )));
        }
    };
    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        if crate::keys::of_field(&event).is_some_and(|key| key.key == "Escape") {
            close();
        }
    };
    let title = if made {
        format!("Bot · {}", name())
    } else {
        format!("New Bot · {project_name}")
    };
    let chosen_role = role().unwrap_or_default();
    let chosen = profile().unwrap_or_default();
    let effective = profiles
        .iter()
        .find(|p| p.id.as_str() == chosen)
        .unwrap_or(&*default);
    let offered = models_of(catalog, &effective.id, Some(effective.agent()));
    let chosen_model = model();
    let chosen_effort = effort();
    let efforts = effort_choices(catalog, &effective.id, effective.agent(), &chosen_model);
    rsx! {
        Dialog { kind: "sheet-dialog", icon: crate::icons::Icon::Message, hue: Hue::Bot, title, escapes: true, onclose: move |_| close(),
            div { class: "sheet-body",
                p { class: "adding-note", "A bot starts every session it leads, its Home Chat and the tasks led as it, from its SOUL.md and its MEMORY.md." }
                div { class: "form",
                    if let Some(bot) = &kept {
                        span { "Picture" }
                        div { class: "bot-picture-controls",
                            {crate::bot_picture::picture(&environment, bot, crate::bot_picture::HERO)}
                            if pictures {
                                Button { disabled: busy(), onclick: choose_picture, "Choose image…" }
                                Button { disabled: busy() || bot.picture.is_none(), onclick: automatic, "Use automatic" }
                            }
                        }
                        if drawing {
                            span { "AI picture" }
                            crate::bot_picture::DrawingControls { environment: environment.clone(), id: bot.id.clone(), busy: busy() }
                        }
                    }
                    label { r#for: "bot-name", "Name" }
                    input { id: "bot-name", class: "form-field", value: "{name}", disabled: busy(),
                        autofocus: true, onkeydown: field_key, oninput: move |e| name.set(e.value()) }
                    label { r#for: "bot-description", "Description" }
                    textarea { id: "bot-description", class: "form-field", value: "{description}", disabled: busy(),
                        rows: 2, onkeydown: field_key, oninput: move |e| description.set(e.value()) }
                    label { r#for: "bot-role", "Role" }
                    select { id: "bot-role", class: "form-field", disabled: busy(), value: "{chosen_role}",
                        onkeydown: field_key,
                        onchange: move |e| {
                            let value = e.value();
                            let next = (!value.is_empty()).then_some(value);
                            if !made {
                                description.set(prefilled(&description(), role().as_deref(), next.as_deref()));
                            }
                            role.set(next);
                        },
                        option { value: "", selected: chosen_role.is_empty(), "None" }
                        for r in tsumugi_model::bot::roles() {
                            option { key: "{r.id}", value: "{r.id}", selected: r.id == chosen_role, title: "{r.description}", "{r.name}" }
                        }
                        if !chosen_role.is_empty() && tsumugi_model::bot::role(&chosen_role).is_none() {
                            option { value: "{chosen_role}", selected: true, "{chosen_role}" }
                        }
                    }
                    label { r#for: "bot-profile", "Agent" }
                    select { id: "bot-profile", onkeydown: field_key, class: "form-field", disabled: busy(), value: "{chosen}",
                        onchange: move |e| {
                            let value = e.value();
                            profile.set((!value.is_empty()).then_some(value));
                            model.set(String::new());
                            effort.set(String::new());
                        },
                        option { value: "", selected: chosen.is_empty(), "Default" }
                        for p in profiles.iter() {
                            option { key: "{p.id}", value: "{p.id}", selected: p.id.as_str() == chosen, "{tsumugi_core::profiles::offered_as(p)}" }
                        }
                    }
                    label { r#for: "bot-model", "Model" }
                    ModelPicker {
                        id: "bot-model",
                        class: "form-field",
                        aria_label: "Bot model",
                        disabled: busy(),
                        value: chosen_model.clone(),
                        models: offered.to_vec(),
                        onescape: move |_| close(),
                        onchange: {
                            let (catalog, id, agent) = (catalog.to_vec(), effective.id.clone(), effective.agent());
                            move |next: String| {
                                effort.set(kept_effort(&catalog, &id, agent, &next, &effort()));
                                model.set(next);
                            }
                        },
                    }
                    if !efforts.is_empty() {
                        label { r#for: "bot-effort", "Effort" }
                        div { onkeydown: field_key,
                            EffortSelect {
                                id: "bot-effort",
                                class: "form-field",
                                label: "Bot effort",
                                disabled: busy(),
                                value: chosen_effort.clone(),
                                choices: efforts,
                                onchange: move |next: String| effort.set(next),
                            }
                        }
                    }
                    div { class: "form-actions",
                        if !made {
                            Button { onclick: move |_| close(), "Close" }
                        }
                        Button { kind: "primary", disabled: busy() || name().trim().is_empty(), onclick: save,
                            if made { "Save" } else { "Make bot" }
                        }
                    }
                    if offer() {
                        p { class: "adding-note", role: "status",
                            "Settings saved. To use them, switch to a new Home Chat; the current conversation stays in the conversation history."
                        }
                        div { class: "form-actions",
                            Button { kind: "primary", onclick: reset.clone(), disabled: busy(), "Switch now" }
                            Button { onclick: move |_| offer.set(false), "Later" }
                        }
                    }
                }
                if made && vault_supported {
                    DefaultVaultRow { environment: environment.clone() }
                }
                if made {
                    section { class: "sheet-part",
                        h3 { class: "sheet-heading", "Connectors" }
                        p { class: "adding-note", "Connectors give this bot's Claude Code, Codex and OpenCode sessions tools in other services. Each needs its own sign-in." }
                        for found in tsumugi_model::connector::CATALOG.iter() {
                            div { key: "{found.id}",
                                div { class: "connector-row",
                                    label { class: "form-check", title: "{found.summary}",
                                        input { r#type: "checkbox", disabled: busy(),
                                            checked: kept.as_ref().is_some_and(|b| b.connectors.iter().any(|c| c == found.id)),
                                            onchange: connector_toggle(found.id) }
                                        "{found.label}"
                                    }
                                    if let Some(row) = connectors.iter().find(|row| row.id == found.id) {
                                        span { class: "connector-state {sign_in_state(row).1}", "{sign_in_state(row).0}" }
                                        Button { kind: "compact", onclick: sign_in(row), disabled: busy(),
                                            "{sign_in_label(row)}"
                                        }
                                        if in_window && row.signed_in {
                                            Button { kind: "compact", onclick: sign_out(row.id.clone()), disabled: busy(), "Sign out" }
                                        }
                                    }
                                }
                                if in_window && signing().as_deref() == Some(found.id)
                                    && let Some(row) = connectors.iter().find(|row| row.id == found.id)
                                {
                                    sign_in::SignInPanel {
                                        key: "{found.id}",
                                        environment: environment.clone(),
                                        project: asked.project.clone(),
                                        bot: id(),
                                        row: row.clone(),
                                        onsigned: move |_| reload += 1,
                                        onclose: move |_| signing.set(None),
                                    }
                                }
                            }
                        }
                        div { class: "form-actions",
                            Button { onclick: move |_| reload += 1, "Refresh" }
                        }
                    }
                }
                if made && mcp::speaks(hosts.get(&environment).map(|host| &host.link)) {
                    mcp::Servers {
                        environment: environment.clone(),
                        agent: saved_agent,
                        on: kept.as_ref().map(|b| b.mcp_servers.clone()).unwrap_or_default(),
                        disabled: busy(),
                        onset: set_server,
                    }
                }
                if let Some(saved) = kept.as_ref() && slack::speaks(hosts.get(&environment).map(|host| &host.link)) {
                    slack::SlackMessages { environment: environment.clone(), project: asked.project.clone(), bot: id(), name: saved.name.clone() }
                }
                if made && lets_read {
                    section { class: "sheet-part",
                        h3 { class: "sheet-heading", "Other projects" }
                        label { class: "form-check",
                            input { r#type: "checkbox", disabled: busy(),
                                checked: kept.as_ref().is_some_and(|b| b.cross_project_read),
                                onchange: read_projects_toggle }
                            "Read all projects' progress"
                        }
                        p { class: "adding-note", "Each project's name, how many sessions run and wait, and the titles of its open and running tasks. It changes nothing there." }
                    }
                }
                if !triggers.is_empty() {
                    section { class: "sheet-part",
                        h3 { class: "sheet-heading", "GitHub events" }
                        p { class: "adding-note", "Starts the bot by itself on an event of a pull request checked out here. It reports to Catch Up and never pushes, merges or posts." }
                        for (trigger , holder) in triggers {
                            TriggerRow { key: "{trigger.source.word()}", trigger, holder, disabled: busy(), onset: set_trigger }
                        }
                    }
                }
                if made {
                    section { class: "sheet-part",
                        h3 { class: "sheet-heading", "Memory" }
                        p { class: "adding-note", "The memory is tidied in a session of its own: MEMORY.md is rewritten short and what it replaced is kept in the bot's home." }
                        label { class: "form-check",
                            input { r#type: "checkbox", disabled: busy() || tidy.is_none(),
                                checked: tidy.as_ref().is_some_and(|t| t.nightly),
                                onchange: nightly_toggle }
                            "Tidy the memory each night"
                        }
                        label { class: "form-check", title: "A Home Chat that neither works nor waits is ended and a new one started; the earlier conversation stays in the conversation history.",
                            input { r#type: "checkbox", disabled: busy() || tidy.is_none(),
                                checked: tidy.as_ref().is_some_and(|t| t.new_chat),
                                onchange: new_chat_toggle }
                            "Move to a new Home Chat after a tidy"
                        }
                        div { class: "form-actions",
                            Button { onclick: tidy_now(false), disabled: busy() || tidy.as_ref().is_some_and(|t| t.running),
                                if tidy.as_ref().is_some_and(|t| t.running) { "Tidying…" } else { "Tidy now" }
                            }
                            if running_chat {
                                Button { onclick: tidy_now(true), disabled: busy() || tidy.as_ref().is_some_and(|t| t.running),
                                    "Tidy & end"
                                }
                            }
                            if tidy.as_ref().is_some_and(|t| t.last.is_some()) {
                                Button { onclick: move |_| show_diff.set(!show_diff()),
                                    if show_diff() { "Hide last tidy" } else { "Show last tidy" }
                                }
                            }
                        }
                        if show_diff() && let Some(last) = tidy.as_ref().and_then(|t| t.last.as_ref().map(|l| (l, &t.diff))) {
                            p { class: "adding-note", "{tidied(last.0)}" }
                            if !last.1.is_empty() {
                                pre { class: "bot-tidy-diff", "{last.1}" }
                            }
                        }
                    }
                }
                if made && schedulable {
                    section { class: "sheet-part",
                        h3 { class: "sheet-heading", "Schedules" }
                        p { class: "adding-note", "Ask the bot for recurring work, in its Home Chat or as a project task it leads. Schedules are saved paused." }
                        crate::schedules::ScheduleEditor {
                            environment: environment.clone(),
                            schedules,
                            owner: crate::schedules::Owner::Bot(id()),
                        }
                    }
                }
                if let Some(text) = error() { p { class: "adding-error", role: "alert", "{text}" } }
                if let Some(bot) = kept.clone() {
                    div { class: "form-actions",
                        Button { onclick: open(bot.soul()), disabled: busy(), "Open SOUL.md" }
                        Button { onclick: open(bot.memory()), disabled: busy(), "Open MEMORY.md" }
                        Button { onclick: reset, disabled: busy(), "New Home Chat" }
                        Button { kind: "danger", onclick: delete, disabled: busy(), "Delete bot…" }
                        Button { onclick: move |_| close(), "Close" }
                    }
                } else if made {
                    div { class: "form-actions",
                        Button { onclick: move |_| close(), "Close" }
                    }
                }
            }
        }
    }
}

/// What an event starts the bot to do: whether at all, how far it goes and how
/// long the trigger rests afterwards. `holder` is the other bot it starts now.
#[component]
fn TriggerRow(
    trigger: tsumugi_model::Trigger,
    holder: Option<String>,
    disabled: bool,
    onset: EventHandler<tsumugi_model::Trigger>,
) -> Element {
    use tsumugi_model::{COOLDOWNS, TriggerMode, cooldown_label};
    let (on, runs, rests) = (trigger.clone(), trigger.clone(), trigger.clone());
    let label = trigger.source.label();
    let rest = trigger.cooldown_minutes;
    rsx! {
        div { class: "trigger-row",
            label { class: "form-check",
                input { r#type: "checkbox", disabled, checked: trigger.enabled,
                    onchange: move |event| {
                        onset.call(tsumugi_model::Trigger { enabled: event.checked(), ..on.clone() })
                    } }
                "{label}"
            }
            select { class: "form-field", aria_label: "What the bot does on {label}", disabled, value: "{trigger.mode.word()}",
                onchange: move |event| {
                    if let Some(mode) = TriggerMode::parse(&event.value()) {
                        onset.call(tsumugi_model::Trigger { mode, ..runs.clone() });
                    }
                },
                for mode in TriggerMode::ALL {
                    option { key: "{mode.word()}", value: "{mode.word()}", selected: mode == trigger.mode, "{mode.label()}" }
                }
            }
            select { class: "form-field", aria_label: "Rest after a run on {label}", title: "How long later events wait after a run", disabled, value: "{rest}",
                onchange: move |event| {
                    if let Ok(cooldown_minutes) = event.value().parse() {
                        onset.call(tsumugi_model::Trigger { cooldown_minutes, ..rests.clone() });
                    }
                },
                for minutes in COOLDOWNS {
                    option { key: "{minutes}", value: "{minutes}", selected: minutes == rest, "{cooldown_label(minutes)}" }
                }
                if !COOLDOWNS.contains(&rest) {
                    option { value: "{rest}", selected: true, "{cooldown_label(rest)}" }
                }
            }
        }
        if let Some(holder) = holder {
            p { class: "adding-note", "{holder} answers this now. Turning it on here moves it to this bot." }
        }
    }
}

/// Whether the work host of `link` starts a bot on an event.
fn takes_triggers(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= EVENT_TRIGGERS)
}

/// Whether the work host lets a bot read every project: it speaks protocol 76.
fn lets_read_projects(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_CROSS_PROJECT_READ)
}

/// How a connector's sign-in stands: the word for its row and its class.
fn sign_in_state(row: &BotConnector) -> (&'static str, &'static str) {
    let (word, tone) = tsumugi_core::tone::connector(row.client, row.signed_in);
    (word, tone.class())
}

/// What the button that signs a connector in says: signing in again when it
/// is signed in already.
fn sign_in_label(row: &BotConnector) -> &'static str {
    if row.signed_in {
        "Sign in again…"
    } else {
        "Sign in…"
    }
}

/// How the last tidy ended, in a line.
fn tidied(last: &tsumugi_protocol::BotTidyLast) -> String {
    let mut text = if last.changed {
        "The last tidy changed the memory:".to_owned()
    } else {
        "The last tidy changed nothing.".to_owned()
    };
    if last.soul_restored {
        text.push_str(" It changed SOUL.md, which was put back.");
    }
    if last.chat_ended {
        text.push_str(" The Home Chat ended.");
    } else if last.chat_switched_ms.is_some() {
        text.push_str(" The Home Chat was switched to a new one after it.");
    } else if last.chat_left {
        text.push_str(
            " The Home Chat was busy, waiting or received input, so it was left as it was.",
        );
    }
    text
}

/// The description after the role changes from `before` to `after`: the one
/// typed stays unless it is empty or is the previous role's own, which the
/// new role's replaces, so a description the user wrote is never lost.
fn prefilled(typed: &str, before: Option<&str>, after: Option<&str>) -> String {
    let own = |role: Option<&str>| {
        role.and_then(tsumugi_model::bot::role)
            .map(|role| role.description)
    };
    if typed.trim().is_empty() || own(before).is_some_and(|d| d == typed.trim()) {
        own(after).unwrap_or_default().to_owned()
    } else {
        typed.to_owned()
    }
}

/// Whether the Home Chat of the bot `bot` of `project` runs or would be
/// resumed: what the work host says, or, from one that cannot say, whether
/// one runs in the tree.
async fn has_home_chat(app: AppCtx, environment: &EnvironmentId, project: &str, bot: &str) -> bool {
    let speaks = matches!(
        app.hosts.read().get(environment).map(|h| &h.link),
        Some(Link::Ready { version }) if *version >= BOT_HOME_CHAT
    );
    if speaks
        && let Answer::BotHomeChat { exists } = app
            .ask_in(environment, Ask::ReadBotChat { id: bot.to_owned() })
            .await
    {
        return exists;
    }
    let hosts = app.hosts.read();
    let work = hosts.work(environment);
    tsumugi_core::tree::listed_bot(work, project, bot).is_some_and(|bot| {
        !tsumugi_core::tree::nav::home_chats(tsumugi_core::tree::listed(work), bot).is_empty()
    })
}

/// The Agent, Model and Effort a bot launches with, as the sheet compares
/// them: one left empty is Default.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Launch {
    profile: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

impl Launch {
    fn of(profile: Option<&str>, model: Option<&str>, effort: Option<&str>) -> Self {
        let kept = |text: Option<&str>| {
            text.map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Self {
            profile: kept(profile),
            model: kept(model),
            effort: kept(effort),
        }
    }
}

/// Whether a saved edit offers a switch to a new Home Chat: the Agent, Model or
/// Effort changed, to or from Default included, and the bot has a Home Chat
/// that runs or would be resumed, which keeps the launch it began with.
fn offers_switch(before: &Launch, after: &Launch, has_chat: bool) -> bool {
    has_chat && before != after
}

/// What the sheet holds of a bot to save, the model and effort as typed and
/// chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fields {
    name: String,
    description: String,
    role: Option<String>,
    profile: Option<String>,
    model: String,
    effort: String,
}

/// The text of a model or effort for the host: none when it is empty, which
/// is Default.
fn named(text: String) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// What the host is asked to make or change a bot as: the effort goes with
/// every edit, since an edit that names none clears it.
fn bot_ask(made: bool, id: String, project: &str, fields: Fields) -> Ask {
    let Fields {
        name,
        description,
        role,
        profile,
        model,
        effort,
    } = fields;
    let (model, effort) = (named(model), named(effort));
    if made {
        Ask::EditBot {
            was: None,
            id,
            name,
            description,
            role,
            profile,
            model,
            effort,
        }
    } else {
        Ask::CreateBot {
            id,
            project: project.to_owned(),
            name,
            description,
            role,
            profile,
            model,
            effort,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Fields {
        /// What `bot` has, which saving the sheet unchanged sends again.
        fn of(bot: &Bot) -> Self {
            Self {
                name: bot.name.clone(),
                description: bot.description.clone(),
                role: bot.role.clone(),
                profile: bot.profile.clone(),
                model: bot.model.clone().unwrap_or_default(),
                effort: bot.effort.clone().unwrap_or_default(),
            }
        }
    }

    #[test]
    fn the_bot_sheet_offers_the_roles_and_fills_in_the_description_of_the_one_chosen() {
        let reviewer = tsumugi_model::bot::role("reviewer").unwrap().description;
        let ops = tsumugi_model::bot::role("ops").unwrap().description;
        assert_eq!(prefilled("", None, Some("reviewer")), reviewer);
        assert_eq!(prefilled(reviewer, Some("reviewer"), Some("ops")), ops);
        assert_eq!(prefilled(reviewer, Some("reviewer"), None), "");
        assert_eq!(prefilled("Mine", Some("reviewer"), Some("ops")), "Mine");
        assert_eq!(prefilled("Mine", None, Some("ops")), "Mine");
    }

    #[test]
    fn events_are_offered_only_where_the_work_host_starts_a_bot_on_them() {
        let ready = |version| Link::Ready { version };
        assert!(takes_triggers(Some(&ready(EVENT_TRIGGERS))));
        assert!(!takes_triggers(Some(&ready(BOT_CROSS_PROJECT_READ))));
        assert!(!takes_triggers(None));
    }

    #[test]
    fn reading_every_project_is_offered_only_where_the_work_host_takes_it() {
        let ready = |version| Link::Ready { version };
        assert!(lets_read_projects(Some(&ready(BOT_CROSS_PROJECT_READ))));
        assert!(!lets_read_projects(Some(&ready(
            tsumugi_protocol::CI_FAILURES
        ))));
        assert!(!lets_read_projects(None));
    }

    #[test]
    fn a_connector_row_says_how_far_its_sign_in_is_and_offers_to_make_it_again_once_made() {
        let row = |client, signed_in| BotConnector {
            id: "google".into(),
            label: "Google Workspace".into(),
            enabled: true,
            client,
            signed_in,
            sign_in: String::new(),
        };
        assert_eq!(sign_in_state(&row(false, false)), ("no client", "idle"));
        assert_eq!(sign_in_state(&row(true, false)), ("not signed in", "wait"));
        assert_eq!(sign_in_state(&row(true, true)), ("signed in", "done"));
        assert_eq!(sign_in_label(&row(true, false)), "Sign in…");
        assert_eq!(sign_in_label(&row(true, true)), "Sign in again…");
    }

    #[test]
    fn the_last_tidy_is_told_with_whether_the_soul_was_put_back_and_what_became_of_the_home_chat() {
        let last = |changed, soul_restored| tsumugi_protocol::BotTidyLast {
            started_ms: 1,
            ended_ms: 2,
            changed,
            soul_restored,
            chat_switched_ms: None,
            chat_ended: false,
            chat_left: false,
        };
        assert_eq!(
            tidied(&last(true, false)),
            "The last tidy changed the memory:"
        );
        assert_eq!(
            tidied(&last(false, false)),
            "The last tidy changed nothing."
        );
        assert!(tidied(&last(false, true)).ends_with("SOUL.md, which was put back."));
        let ended = tsumugi_protocol::BotTidyLast {
            chat_ended: true,
            ..last(false, false)
        };
        assert!(tidied(&ended).contains("Home Chat ended"));
        let switched = tsumugi_protocol::BotTidyLast {
            chat_switched_ms: Some(3),
            ..last(true, false)
        };
        assert!(tidied(&switched).ends_with("switched to a new one after it."));
        let left = tsumugi_protocol::BotTidyLast {
            chat_left: true,
            ..last(true, false)
        };
        assert!(tidied(&left).ends_with("so it was left as it was."));
    }

    #[test]
    fn a_saved_change_of_agent_or_model_offers_a_new_home_chat_only_where_one_runs_or_would_be_resumed()
     {
        let launch = |profile, model| Launch::of(profile, model, None);
        let same = launch(Some("claude"), Some("opus"));
        assert!(!offers_switch(&same, &same, true), "only the name changed");
        assert!(offers_switch(&same, &launch(Some("codex"), None), true));
        assert!(
            offers_switch(&same, &launch(Some("claude"), Some("sonnet")), true),
            "a model within the same agent"
        );
        assert!(offers_switch(&same, &launch(Some("claude"), None), true));
        assert!(offers_switch(&same, &launch(None, Some("opus")), true));
        assert!(offers_switch(&launch(None, None), &same, true));
        assert!(
            !offers_switch(&same, &launch(Some("codex"), None), false),
            "no Home Chat to switch"
        );
        assert_eq!(
            launch(Some(" "), Some("")),
            launch(None, None),
            "empty is Default"
        );
    }

    #[test]
    fn saving_the_sheet_sends_the_effort_the_bot_has_so_an_edit_does_not_clear_it() {
        let mut bot: Bot = serde_json::from_str(
            r#"{"id":"b","project":"p","name":"Ops","home":"/h","effort":"high"}"#,
        )
        .unwrap();
        bot.model = Some("opus".into());
        let renamed = Fields {
            name: "Ops 2".into(),
            ..Fields::of(&bot)
        };
        let Ask::EditBot { effort, model, .. } = bot_ask(true, "b".into(), "p", renamed.clone())
        else {
            panic!("an existing bot is edited");
        };
        assert_eq!(
            (effort.as_deref(), model.as_deref()),
            (Some("high"), Some("opus"))
        );
        // Cleared in the sheet, it is cleared by the edit; a new bot has its own.
        let cleared = Fields {
            effort: " ".into(),
            ..renamed.clone()
        };
        assert!(matches!(
            bot_ask(true, "b".into(), "p", cleared),
            Ask::EditBot { effort: None, .. }
        ));
        assert!(matches!(
            bot_ask(false, "b".into(), "p", renamed),
            Ask::CreateBot {
                effort: Some(_),
                ..
            }
        ));
    }
}
