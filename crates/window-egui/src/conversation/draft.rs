//! A session not started yet: where it starts and what it starts as. The
//! prompt written below starts it.
use crate::{client::State, sidebar::Draw};
use eframe::egui::{self, ComboBox, Rect, RichText};
use std::sync::mpsc;
use tsumugi_core::{
    content::{Tab, fresh_name, label_from},
    msg::Msg,
    picker::short,
    profiles,
    prompt::send::Start,
    tree::nav::Item,
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask, HostPath, Request, SessionStart};

/// What became of a session asked to start: its draft and its id, or why not.
pub type Started = Result<(Tab, String), String>;

pub fn show(ui: &mut egui::Ui, draw: &mut Draw<'_>, tab: &Tab, body: Rect) {
    let Tab::Draft {
        environment,
        worktree,
        ..
    } = tab
    else {
        return;
    };
    let view = &draw.state.view;
    let settings = view.hosts.settings(environment, &view.config.settings);
    let current = tsumugi_core::content::profile_of(view, Some(tab));
    let offered = profiles::offered(settings);
    let width = body.width().min(520.);
    let place = Rect::from_center_size(
        body.center() - egui::vec2(0., body.height() * 0.08),
        egui::vec2(width, 150.),
    );
    let mut form = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("draft")
            .max_rect(place)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    form.label(RichText::new("New session").font(crate::theme::bold(20.)));
    form.colored_label(draw.theme.quiet, short(worktree, &view.picker.home));
    form.add_space(12.);
    let label = offered
        .iter()
        .find(|p| p.id == current)
        .map_or_else(|| current.to_string(), profiles::offered_as);
    ComboBox::from_id_salt(("draft-profile", tab))
        .width(260.)
        .selected_text(label)
        .show_ui(&mut form, |ui| {
            for profile in &offered {
                let on = profile.id == current;
                if ui
                    .selectable_label(on, profiles::offered_as(profile))
                    .clicked()
                {
                    draw.out.push(Msg::DraftProfile {
                        tab: Some(tab.clone()),
                        profile: profile.id.clone(),
                    });
                }
            }
        });
    form.add_space(8.);
    form.weak("Write what it is to do below; Ctrl+s starts it");
}

/// Asks the host to start what `start` says.
pub fn start(state: &State, start: Start, tell: mpsc::Sender<Started>, ctx: egui::Context) {
    let Tab::Draft { worktree, .. } = &start.draft else {
        let _ = tell.send(Err("Only a draft starts a session".into()));
        return;
    };
    let ask = Box::new(SessionStart {
        agent: start.taken.agent,
        profile: Some(start.profile),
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
    });
    let draft = start.draft;
    launch(state, *ask, ctx, move |started| {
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
    launch(state, start, ctx, move |started| {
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
    start: SessionStart,
    ctx: egui::Context,
    tell: impl FnOnce(Result<String, String>) + Send + 'static,
) {
    let (Some(link), Some(runtime)) = (state.link.clone(), &state.runtime) else {
        return tell(Err("Not connected to the work host".into()));
    };
    let name = start.name.clone();
    let answer = link.ask(Ask::StartSession(Box::new(start)));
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
