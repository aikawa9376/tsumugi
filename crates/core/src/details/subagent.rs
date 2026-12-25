//! Subagent details shared by the window and phone.

use tsumugi_model::subagents::{Agent, Standing, Step};

pub fn badge(kind: Option<&str>) -> String {
    match kind.filter(|kind| !kind.trim().is_empty()) {
        Some(kind) => format!("subagent · {kind}"),
        None => "subagent".into(),
    }
}

/// What a subagent was started as, when a later title replaced it.
pub fn started_as(agent: &Agent) -> Option<&str> {
    agent
        .title
        .as_ref()
        .filter(|t| **t != agent.description && !agent.description.is_empty())
        .map(|_| agent.description.as_str())
}

/// What a subagent that ended reported: the last thing it said.
pub fn report(agent: &Agent) -> Option<&str> {
    if agent.standing == Standing::Running {
        return None;
    }
    agent.steps.iter().rev().find_map(|s| match s {
        Step::Said(text) => Some(text.as_str()),
        Step::Tool { .. } => None,
    })
}

/// The steps shown under the report, the latest first: excluding the report itself.
pub fn shown_steps(agent: &Agent) -> Vec<&Step> {
    let mut steps: Vec<&Step> = agent.steps.iter().collect();
    if report(agent).is_some()
        && let Some(at) = steps.iter().rposition(|s| matches!(s, Step::Said(_)))
    {
        steps.remove(at);
    }
    steps.reverse();
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(standing: Standing, steps: Vec<Step>) -> Agent {
        Agent {
            call: "toolu_1".into(),
            id: Some("a1".into()),
            description: "Survey".into(),
            title: None,
            kind: None,
            prompt: "Look.".into(),
            standing,
            started_ms: None,
            ended_ms: None,
            steps,
        }
    }

    fn tool(name: &str) -> Step {
        Step::Tool {
            name: name.into(),
            about: String::new(),
        }
    }

    fn said(text: &str) -> Step {
        Step::Said(text.into())
    }

    #[test]
    fn a_badge_names_a_subagent_even_without_a_kind() {
        assert_eq!(badge(None), "subagent");
        assert_eq!(badge(Some(" ")), "subagent");
        assert_eq!(badge(Some("research")), "subagent · research");
    }

    #[test]
    fn a_subagent_that_ended_reports_the_last_thing_it_said_apart_from_its_steps() {
        let a = agent(
            Standing::Done,
            vec![
                said("Looking."),
                tool("Read"),
                said("Found it."),
                tool("Bash"),
            ],
        );
        assert_eq!(report(&a), Some("Found it."));
        assert_eq!(
            shown_steps(&a),
            [&tool("Bash"), &tool("Read"), &said("Looking.")]
        );
    }

    #[test]
    fn a_subagent_titled_anew_tells_what_it_was_started_as() {
        let mut a = agent(Standing::Running, Vec::new());
        assert_eq!(started_as(&a), None);
        a.title = Some("Rename hover to detail".into());
        assert_eq!(started_as(&a), Some("Survey"));
        a.title = Some("Survey".into());
        assert_eq!(started_as(&a), None);
    }

    #[test]
    fn a_running_subagent_reports_nothing_yet_and_shows_every_step_latest_first() {
        let a = agent(Standing::Running, vec![tool("Read"), said("Reading.")]);
        assert_eq!(report(&a), None);
        assert_eq!(shown_steps(&a), [&said("Reading."), &tool("Read")]);
    }
}
