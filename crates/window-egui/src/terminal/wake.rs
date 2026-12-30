use super::*;
use tsumugi_model::Rest;
use tsumugi_protocol::{Answer, Ask};

pub(super) fn automatic(rest: Option<Rest>) -> bool {
    rest == Some(Rest::Hibernated)
}

pub(super) enum Wake {
    Pending(mpsc::Receiver<Answer>),
    ListedSoon,
    Failed(String),
}

pub(super) fn show(
    ui: &mut egui::Ui,
    services: &Services,
    theme: &crate::theme::Theme,
    tab: &Tab,
    rest: Option<Rest>,
    wakes: &mut HashMap<Tab, Wake>,
) {
    let Tab::Session(_, session) = tab else {
        return;
    };
    let retry = match wakes.get(tab) {
        Some(Wake::Pending(_) | Wake::ListedSoon) => {
            ui.label("Waking session…");
            return;
        }
        Some(Wake::Failed(error)) => {
            ui.label(error.as_str());
            crate::forms::parts::button(
                ui,
                theme,
                crate::forms::parts::Weight::Plain,
                "Retry",
                true,
            )
        }
        None => {
            automatic(rest)
                || rest == Some(Rest::Exited)
                    && crate::forms::parts::button(
                        ui,
                        theme,
                        crate::forms::parts::Weight::Plain,
                        "Restart",
                        true,
                    )
        }
    };
    if !retry {
        return;
    }
    let Some(link) = services.link(tab.environment()) else {
        return;
    };
    let (tx, rx) = mpsc::channel();
    let ctx = services.ctx.clone();
    let answer = link.ask(Ask::BringBack {
        ids: vec![session.clone()],
    });
    wakes.insert(tab.clone(), Wake::Pending(rx));
    services.runtime.spawn(async move {
        if tx.send(answer.await).is_ok() {
            ctx.request_repaint();
        }
    });
}

pub(super) fn receive(wakes: &mut HashMap<Tab, Wake>, out: &mut Vec<Msg>) {
    for (tab, wake) in wakes {
        let Wake::Pending(rx) = wake else { continue };
        *wake = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => continue,
            Ok(Answer::BroughtBack { outcomes }) => {
                let failure = outcomes.first().and_then(|o| o.refused.clone());
                out.push(Msg::BroughtBack {
                    environment: tab.environment().clone(),
                    outcomes,
                });
                failure.map_or(Wake::ListedSoon, Wake::Failed)
            }
            Ok(Answer::Failed { text }) => Wake::Failed(text),
            _ => Wake::Failed("The work host did not confirm the restart".into()),
        }
    }
}
