//! Telling the user, outside the window, that a start waits for their choice
//! while its account has little usage left: once each time one is asked about.

use tsumugi_model::EnvironmentId;

use crate::effect::Effect;
use crate::state::ViewState;

/// `environment`'s host said something: tell the user of each start it holds
/// that began to ask since it was last heard from, as the settings say. What
/// asked when this window first heard from the host is not news.
pub(crate) fn heard(state: &mut ViewState, environment: &EnvironmentId) -> Vec<Effect> {
    let Some(work) = state.hosts.work(environment) else {
        return Vec::new();
    };
    let asking = || work.tree.held_starts.iter().filter(|held| !held.paused);
    let told: Vec<(String, String)> = match state.notices.held_told.get(environment) {
        None => Vec::new(),
        Some(before) => asking()
            .filter(|held| !before.contains(&held.id))
            .map(|held| {
                (
                    held.name.clone(),
                    format!("Not started: {}, {}", held.profile, held.reading()),
                )
            })
            .collect(),
    };
    let now = asking().map(|held| held.id.clone()).collect();
    state.notices.held_told.insert(environment.clone(), now);
    if told.is_empty() || !state.config.settings.notify_waiting {
        return Vec::new();
    }
    vec![Effect::NotifyNotices(told)]
}

#[cfg(test)]
mod tests {
    use tsumugi_protocol::testing::{patch, snapshot};
    use tsumugi_protocol::{HeldStart, TreeChange};

    use super::*;
    use crate::config::testing::configured;
    use crate::held::tests::held;
    use crate::scenario::Scenario;

    fn told(run: &Scenario) -> Vec<Vec<(String, String)>> {
        run.effects()
            .iter()
            .filter_map(|effect| match effect {
                Effect::NotifyNotices(of) => Some(of.clone()),
                _ => None,
            })
            .collect()
    }

    fn holding(starts: Vec<HeldStart>) -> TreeChange {
        TreeChange::HeldStarts { starts }
    }

    #[test]
    fn a_start_that_begins_to_ask_is_told_once() {
        let first = held(1, Some("i"), None);
        let run = Scenario::new()
            .event(snapshot().seq(0).with({
                let first = first.clone();
                move |work| work.tree.held_starts = vec![first]
            }))
            .event(patch(1).change(holding(vec![first.clone(), held(2, None, None)])))
            .event(patch(2).change(holding(vec![held(2, None, None)])));
        assert_eq!(
            told(&run),
            [vec![(
                "Fix the login".to_string(),
                "Not started: Main, Session 14% left".to_string()
            )]]
        );
        let paused = HeldStart {
            paused: true,
            ..held(3, None, None)
        };
        let run = run.event(patch(3).change(holding(vec![paused])));
        assert_eq!(told(&run).len(), 1);
    }

    #[test]
    fn nothing_is_told_while_waiting_sessions_are_not_either() {
        let run = Scenario::new()
            .event(configured("notify_waiting = false\n"))
            .event(snapshot().seq(0))
            .event(patch(1).change(holding(vec![held(1, None, None)])));
        assert!(told(&run).is_empty());
    }
}
