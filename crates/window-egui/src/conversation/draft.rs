//! A session not started yet: where it starts and what it starts as. The
//! prompt written below starts it.
use crate::{
    client::State,
    forms::parts::{Weight, button},
    logins::{self, Notice},
    sidebar::Draw,
};
use eframe::egui::{self, Rect, RichText};
use std::sync::mpsc;
use tsumugi_connect::journal::PromptContext;
use tsumugi_core::{
    content::{Tab, fresh_name, label_from},
    msg::Msg,
    picker::short,
    profiles,
    prompt::send::Start,
    tree::nav::Item,
};
use tsumugi_model::{AgentPermissions, EnvironmentId, profile::ProfileId};
use tsumugi_protocol::{Answer, Ask, HostPath, Request, SessionStart};
use tsumugi_window_shared::{
    launch::{effort_choices, kept_effort, models_of},
    unsettled,
};

/// What became of a session asked to start: its draft and its id, or why not.
pub type Started = Result<(Tab, String), String>;

pub fn show(ui: &mut egui::Ui, draw: &mut Draw<'_>, tab: &Tab, body: Rect) {
    let Tab::Draft { worktree, .. } = tab else {
        return;
    };
    let view = &draw.state.view;
    let width = body.width().min(400.);
    let place = Rect::from_center_size(body.center(), egui::vec2(width, 350.));
    let mut form = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("draft")
            .max_rect(place)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    form.set_clip_rect(body.intersect(ui.clip_rect()));
    let (mark, _) = form.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::hover());
    draw.pictures.icon(
        &form,
        tsumugi_core::icons::Icon::MessagePlus,
        mark,
        draw.theme.var("--text-3"),
    );
    form.spacing_mut().item_spacing.y = 4.;
    form.add_space(6.);
    form.label(RichText::new("New session").font(crate::theme::bold(16.)));
    form.label(
        RichText::new(short(worktree, &view.picker.home))
            .monospace()
            .size(12.)
            .color(draw.theme.var("--text-3")),
    );
    form.add_space(14.);
    setup(&mut form, draw, Some(tab), width);
    let theme = draw.theme;
    let send = view.chrome.keymap.keys_for(
        tsumugi_core::keymap::Context::Prompt,
        &tsumugi_core::actions::Action::PromptSend,
    );
    form.add_space(12.);
    // The space that does not break keeps the example in one key.
    let hints = [
        send.map(|keys| (keys, "Send the prompt written below")),
        Some((
            "name:\u{a0}…".to_owned(),
            "As its first line, names the session",
        )),
    ];
    let hints: Vec<_> = hints.into_iter().flatten().collect();
    let widest = |of: &dyn Fn(&(String, &str)) -> f32| hints.iter().map(of).fold(0., f32::max);
    let keys = widest(&|(keys, _)| crate::theme::keycap_width(&form, keys, theme));
    let words = widest(&|(_, does)| {
        let font = egui::FontId::proportional(12.);
        let laid = (form.painter()).layout_no_wrap((*does).to_owned(), font, theme.quiet);
        laid.size().x
    });
    form.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(((width - keys - 12. - words) / 2.).max(0.));
        egui::Grid::new("launch-hints")
            .spacing(egui::vec2(12., 6.))
            .show(ui, |ui| {
                for (keys, does) in &hints {
                    crate::theme::keycap(ui, keys, theme);
                    ui.label(RichText::new(*does).size(12.).color(theme.var("--text-3")));
                    ui.end_row();
                }
            });
    });
}

/// The model, effort and permissions it starts with, those `profile` offers.
pub(crate) fn setup(form: &mut egui::Ui, draw: &mut Draw<'_>, tab: Option<&Tab>, width: f32) {
    let view = &draw.state.view;
    let environment = view.hosts.environment_of(tab);
    let settings = view.hosts.settings(environment, &view.config.settings);
    let current = tsumugi_core::content::profile_of(view, tab);
    let offered = profiles::offered(settings);
    let options_now = tsumugi_core::content::options_of(&view.content, environment, tab);
    let label = offered
        .iter()
        .find(|p| p.id == current)
        .map_or_else(|| current.to_string(), profiles::offered_as);
    let label = options_now.preset.clone().unwrap_or(label);
    let presets = settings.presets.clone();
    let default = settings.profile.clone();
    let theme = draw.theme;
    egui::Frame::NONE
        .fill(theme.var("--panel"))
        .stroke((1., theme.var("--line")))
        .corner_radius(10)
        .inner_margin(16.)
        .show(form, |ui| {
            let field_width = (width - 134.).max(60.);
            ui.set_width((width - 34.).max(1.));
            egui::Grid::new("launch-options")
                .num_columns(2)
                .spacing(egui::vec2(16., 8.))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Agent setup")
                            .size(12.)
                            .color(theme.var("--text-3")),
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(field_width, 32.),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if let Some(keys) = view.chrome.keymap.keys_for(
                                tsumugi_core::keymap::Context::Draft,
                                &tsumugi_core::actions::Action::SessionProfileNext,
                            ) {
                                crate::theme::keycap(ui, &keys, theme);
                            }
                            let field_width = ui.available_width().max(60.);
                            let choice_id = ui.make_persistent_id(("draft-profile", tab));
                            crate::forms::parts::choice(
                                ui,
                                theme,
                                choice_id,
                                &label,
                                eframe::egui::vec2(field_width, 32.),
                                |ui| {
                                    for preset in &presets {
                                        let text = if preset.description.is_empty() {
                                            preset.name.clone()
                                        } else {
                                            format!("{} · {}", preset.name, preset.description)
                                        };
                                        if super::complete::option(
                                            ui,
                                            theme,
                                            &text,
                                            options_now.preset.as_ref() == Some(&preset.name),
                                        ) {
                                            ui.close();
                                            draw.out.push(Msg::DraftOptions {
                                                tab: tab.cloned(),
                                                options: tsumugi_core::content::DraftOptions {
                                                    permissions: options_now.permissions.clone(),
                                                    preset: Some(preset.name.clone()),
                                                    profile: Some(
                                                        preset
                                                            .profile
                                                            .clone()
                                                            .unwrap_or_else(|| default.clone()),
                                                    ),
                                                    ..Default::default()
                                                },
                                            });
                                        }
                                    }
                                    for profile in &offered {
                                        if super::complete::option(
                                            ui,
                                            theme,
                                            &profiles::offered_as(profile),
                                            options_now.preset.is_none() && profile.id == current,
                                        ) {
                                            ui.close();
                                            draw.out.push(Msg::DraftProfile {
                                                tab: tab.cloned(),
                                                profile: profile.id.clone(),
                                            });
                                        }
                                    }
                                },
                            );
                        },
                    );
                    ui.end_row();
                    options(ui, draw, tab, &current, field_width);
                    login(ui, draw, tab, &current, field_width);
                });
        });
}

fn options(
    ui: &mut egui::Ui,
    draw: &mut Draw<'_>,
    tab: Option<&Tab>,
    profile: &ProfileId,
    field_width: f32,
) {
    let view = &draw.state.view;
    let catalog = view
        .hosts
        .work(view.hosts.environment_of(tab))
        .map_or(&[][..], |work| work.profile_models.as_slice());
    let agent = tsumugi_core::content::agent_of(view, tab);
    let chosen =
        tsumugi_core::content::options_of(&view.content, view.hosts.environment_of(tab), tab);
    let mut next = chosen.clone();
    let model = chosen.model.clone().unwrap_or_default();
    let named = |name: &str| {
        if name.is_empty() {
            "Default".to_owned()
        } else {
            name.to_owned()
        }
    };
    let choose = |ui: &mut egui::Ui, title: &str, said: String, list: &[(String, String)]| {
        ui.label(
            RichText::new(title)
                .size(12.)
                .color(draw.theme.var("--text-3")),
        );
        let mut picked = None;
        let choice_id = ui.make_persistent_id((title, tab));
        crate::forms::parts::choice(
            ui,
            draw.theme,
            choice_id,
            &said,
            eframe::egui::vec2(field_width, 32.),
            |ui| {
                for (value, name) in list {
                    if super::complete::option(ui, draw.theme, name, *name == said) {
                        picked = Some(value.clone());
                        ui.close();
                    }
                }
            },
        );
        ui.end_row();
        picked
    };
    {
        if chosen.preset.is_none() {
            let models = models_of(catalog, profile, Some(agent));
            let efforts = effort_choices(catalog, profile, agent, &model);
            let list: Vec<_> = std::iter::once((String::new(), named("")))
                .chain(models.iter().map(|m| (m.id.clone(), m.name.clone())))
                .collect();
            let said = models.iter().find(|m| m.id == model);
            let said = said.map_or_else(|| named(&model), |m| m.name.clone());
            if let Some(value) = choose(ui, "Model", said, &list) {
                next.effort = next
                    .effort
                    .take()
                    .map(|e| kept_effort(catalog, profile, agent, &value, &e))
                    .filter(|e| !e.is_empty());
                next.model = (!value.is_empty()).then_some(value);
            }
            if !efforts.is_empty() {
                let said = named(chosen.effort.as_deref().unwrap_or_default());
                if let Some(value) = choose(ui, "Effort", said, &efforts) {
                    next.effort = (!value.is_empty()).then_some(value);
                }
            }
        }
        let reads = [
            ("".to_owned(), named("")),
            ("read".to_owned(), "Read only".to_owned()),
        ];
        let read = chosen.permissions == AgentPermissions::ReadOnly;
        let said = reads[usize::from(read)].1.clone();
        if let Some(value) = choose(ui, "Permissions", said, &reads) {
            next.permissions = if value.is_empty() {
                AgentPermissions::Default
            } else {
                AgentPermissions::ReadOnly
            };
        }
    }
    if next != chosen {
        draw.out.push(Msg::DraftOptions {
            tab: tab.cloned(),
            options: next,
        });
    }
}

/// What to do before a session can start, when the login of `profile` says
/// there is something.
fn login(
    ui: &mut egui::Ui,
    draw: &mut Draw<'_>,
    tab: Option<&Tab>,
    profile: &ProfileId,
    field_width: f32,
) {
    let state = draw.state;
    let theme = draw.theme;
    let environment = state.view.hosts.environment_of(tab);
    let settings = state
        .view
        .hosts
        .settings(environment, &state.view.config.settings);
    let Some(profile) = settings.profiles.iter().find(|p| p.id == *profile) else {
        return;
    };
    let known = crate::logins::watch(state, environment, profile);
    let remote = state.is_remote(environment);
    let Some(notice) = logins::notice(&known, profile.agent(), remote) else {
        return;
    };
    ui.label(
        RichText::new("Login")
            .size(12.)
            .color(theme.var("--text-3")),
    );
    ui.vertical(|ui| {
        ui.set_width(field_width);
        let said = match &notice {
            Notice::Waiting(_) => "Waiting for login…",
            Notice::LoggedOut(said, _) | Notice::Missing(said) => said,
        };
        ui.add(egui::Label::new(RichText::new(said).size(12.).color(theme.var("--text-2"))).wrap());
        ui.horizontal_wrapped(|ui| match &notice {
            Notice::Waiting(terminal) => {
                if button(ui, theme, Weight::Plain, "Check again", true) {
                    crate::logins::check(state, environment, profile);
                }
                if button(ui, theme, Weight::Plain, "Cancel", true)
                    && let Some(link) = state.link_in(environment)
                {
                    link.send(Request::EndTerminal { id: *terminal });
                }
            }
            Notice::LoggedOut(_, true) => {
                if button(ui, theme, Weight::Primary, "Open login terminal", true) {
                    draw.out.push(Msg::OpenLogin {
                        environment: environment.clone(),
                        profile: profile.id.clone(),
                    });
                }
            }
            Notice::LoggedOut(_, false) => {}
            Notice::Missing(_) => {
                if button(ui, theme, Weight::Plain, "Check again", !known.asking) {
                    crate::logins::check(state, environment, profile);
                }
            }
        });
    });
    ui.end_row();
}

/// Asks the host to start what `start` says.
pub fn start(state: &State, start: Start, tell: mpsc::Sender<Started>, ctx: egui::Context) {
    let Tab::Draft {
        environment,
        worktree,
        ..
    } = &start.draft
    else {
        let _ = tell.send(Err("Only a draft starts a session".into()));
        return;
    };
    let environment = environment.clone();
    let written = unsettled::context(&start.draft, &start.taken.text, &start.taken.images);
    let ask = SessionStart {
        agent: start.taken.agent,
        profile: start.options.preset.is_none().then_some(start.profile),
        preset: start.options.preset,
        name: start.name.clone(),
        name_given: start.name_given,
        cwd: HostPath::local(worktree),
        draft: true,
        model: start.options.model,
        effort: start.options.effort,
        permissions: start.options.permissions,
        prompt: start.text,
        images: start.taken.pictures(),
        resume: None,
        fork: false,
        home: None,
        pull_request_comments_draft: start.claim,
        cols: 120,
        rows: 40,
    };
    let draft = start.draft;
    launch(state, &environment, ask, written, ctx, move |started| {
        let _ = tell.send(started.map(|id| (draft, id)));
    });
}

/// Goes on with a conversation an agent kept, in a session of its own; with a
/// copy of it when `fork`.
pub fn resume(
    state: &State,
    environment: EnvironmentId,
    past: tsumugi_model::Past,
    fork: bool,
    tell: mpsc::Sender<Vec<Msg>>,
    ctx: egui::Context,
) {
    let listed = tsumugi_core::tree::listed(state.view.hosts.work(&environment));
    let taken: Vec<&str> = listed.sessions().map(|(_, s)| s.name.as_str()).collect();
    let start = SessionStart {
        agent: past.agent,
        name: fresh_name(&label_from(&past.title), &taken),
        profile: Some(past.profile),
        cwd: HostPath::local(&past.cwd),
        resume: Some(past.id),
        fork,
        home: past.home,
        cols: 120,
        rows: 40,
        ..Default::default()
    };
    let env = environment.clone();
    launch(state, &env, start, None, ctx, move |started| {
        let _ = tell.send(match started {
            Ok(id) => vec![
                Msg::Relist,
                Msg::TreeSelect(Some(Item::Session(environment.clone(), id.clone()))),
                Msg::Show {
                    thing: Tab::Session(environment, id),
                    place: None,
                    how: None,
                },
            ],
            Err(text) => vec![Msg::Notice(text)],
        });
    });
}

fn launch(
    state: &State,
    environment: &EnvironmentId,
    start: SessionStart,
    written: Option<PromptContext>,
    ctx: egui::Context,
    tell: impl FnOnce(Result<String, String>) + Send + 'static,
) {
    let (Some(link), Some(runtime)) = (state.link_in(environment).cloned(), &state.runtime) else {
        return tell(Err("Not connected to the work host".into()));
    };
    let name = start.name.clone();
    if start.preset.is_some() && !state.view.hosts.get(environment).is_some_and(|host|matches!(&host.link,tsumugi_core::host::Link::Ready{version} if *version>=tsumugi_protocol::PRESETS)){return tell(Err("Update the work host to use presets".into()));}
    let ask = Ask::StartSession(Box::new(start));
    let answer = state.ask_prompt(environment, ask, written);
    runtime.spawn(async move {
        let started = match answer.await {
            Answer::Session { id } => Ok(id),
            Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
            other => Err(format!("the work host answered {other:?}")),
        };
        let held = started
            .as_deref()
            .ok()
            .and_then(tsumugi_model::daemon::id_of);
        tell(started.map_err(|why| format!("Cannot confirm the start of {name}: {why}")));
        ctx.request_repaint();
        // Held until its console is attached, which the tab does once shown.
        if let Some(id) = held {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            link.send(Request::Release { id });
        }
    });
}

#[test]
fn pictures_alone_keep_a_draft_mark() {
    assert!(written("", 1));
    assert!(!written("", 0));
}

fn written(text: &str, pictures: usize) -> bool {
    !text.is_empty() || pictures > 0
}

impl super::Editors {
    pub(crate) fn has_draft(&self, tab: &Tab) -> bool {
        self.tabs
            .borrow()
            .get(tab)
            .is_some_and(|e| written(&e.text, e.images.len()))
    }
}

#[test]
fn scratch_choices_stay_separate_from_an_open_draft() {
    use tsumugi_core::content::{ContentView, DraftOptions, options_of};
    let mut content = ContentView::default();
    let env = EnvironmentId::new("local");
    let draft = Tab::draft(env.clone(), "/w");
    let next = DraftOptions {
        model: Some("scratch".into()),
        ..Default::default()
    };
    content.drafts.next.insert(env.clone(), next.clone());
    assert_eq!(options_of(&content, &env, None), next);
    assert_eq!(
        options_of(&content, &env, Some(&draft)),
        DraftOptions::default()
    );
}
