//! A session started from a draft on a work machine, whose journal keeps the
//! prompt until the start is settled.
use super::draft::Started;
use crate::client::State;
use eframe::egui;
use std::{sync::mpsc, time::Duration};
use tsumugi_core::{content::Tab, host, prompt::send::Start};
use tsumugi_protocol::{Answer, Ask, HostPath, PRESETS, Request, SessionStart};
use tsumugi_window_shared::{link::refusal, unsettled};

/// Asks the work machine to start what `start` says.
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
    let (Some(link), Some(runtime)) = (state.link_in(environment).cloned(), &state.runtime) else {
        let _ = tell.send(Err("Not connected to the work host".into()));
        return;
    };
    let presets = (state.view.hosts.get(environment))
        .is_some_and(|h| matches!(&h.link, host::Link::Ready { version } if *version >= PRESETS));
    if start.options.preset.is_some() && !presets {
        let _ = tell.send(Err("Update the work host to use presets".into()));
        return;
    }
    let written = unsettled::context(&start.draft, &start.taken.text, &start.taken.images);
    let ask = Ask::StartSession(Box::new(SessionStart {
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
        pull_request_comments_draft: start.claim,
        cols: 120,
        rows: 40,
        ..Default::default()
    }));
    let answer = state.ask_prompt(environment, ask, written);
    let (draft, name) = (start.draft, start.name);
    runtime.spawn(async move {
        let started = match answer.await {
            Answer::Session { id } => Ok(id),
            Answer::Unconfirmed { text } => Err(text),
            other => Err(refusal(other)),
        };
        let held = (started.as_deref().ok()).and_then(tsumugi_model::daemon::id_of);
        let told = started
            .map(|id| (draft, id))
            .map_err(|why| format!("Cannot confirm the start of {name}: {why}"));
        let _ = tell.send(told);
        ctx.request_repaint();
        // Held until its console is attached, which the tab does once shown.
        if let Some(id) = held {
            tokio::time::sleep(Duration::from_secs(1)).await;
            link.send(Request::Release { id });
        }
    });
}
