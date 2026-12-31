use crate::{forms::parts, sidebar::Draw};
use eframe::egui::{RichText, Ui};
use tsumugi_core::{host::Link, msg::Msg};
use tsumugi_model::{EnvironmentId, Session};
use tsumugi_protocol::Ask;

#[test]
fn auto_nudge_needs_a_ready_peer_that_speaks_103() {
    assert!(!supported(&Link::Opening));
    assert!(!supported(&Link::Ready {
        version: tsumugi_protocol::SKILL_UPDATES
    }));
    assert!(supported(&Link::Ready {
        version: tsumugi_protocol::AUTO_NUDGE
    }));
}

fn supported(link: &Link) -> bool {
    matches!(link,Link::Ready{version} if *version>=tsumugi_protocol::AUTO_NUDGE)
}

pub(super) fn show(ui: &mut Ui, draw: &Draw<'_>, environment: &EnvironmentId, s: &Session) {
    if s.delegation.is_none()
        || s.rest.is_some()
        || !draw.state.reaches(environment)
        || !draw
            .state
            .hosts
            .get(environment)
            .is_some_and(|host| supported(&host.link))
    {
        return;
    }
    let mut enabled = s.auto_nudge.is_some();
    let label = s.auto_nudge.map_or_else(
        || "Auto-nudge".to_string(),
        |a| format!("Auto-nudge · {}/{}", a.consecutive_nudges, a.max_nudges),
    );
    ui.horizontal(|ui| {
        ui.set_min_height(crate::tokens::height::FACT);
        ui.add_space(8.);
        ui.label(
            RichText::new(&label)
                .size(12.)
                .color(draw.theme.var("--text-3")),
        );
        if parts::switch(ui, draw.theme, &label, &mut enabled) {
            draw.state.ask_in(
                environment,
                Ask::SetSessionAutoNudge {
                    session: s.id.clone(),
                    enabled,
                    idle_minutes: 10,
                    max_nudges: 3,
                },
                |answer| {
                    tsumugi_window_shared::link::failure(answer)
                        .map(Msg::Notice)
                        .into_iter()
                        .collect()
                },
            );
        }
    });
}
