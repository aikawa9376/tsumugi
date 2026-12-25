//! Subagents in the open session's timeline.
use crate::tone::MobileStatusTone;
use tsumugi_core::details::{
    agent_title, standing_word,
    subagent::{report, shown_steps, started_as},
};
use tsumugi_model::subagents::{Agent, Standing, Step};
use tsumugi_protocol::SessionRead;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubagentEntry {
    pub call: String,
    pub title: String,
    pub started_as: Option<String>,
    pub kind: Option<String>,
    pub prompt: String,
    pub standing: String,
    pub word: String,
    pub tone: MobileStatusTone,
    pub started_ms: Option<u64>,
    pub ended_ms: Option<u64>,
    pub report: Option<String>,
    pub steps: Vec<SubagentStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubagentStep {
    pub tool: Option<String>,
    pub text: String,
}

pub(crate) fn entries(read: &SessionRead) -> Vec<SubagentEntry> {
    read.links
        .iter()
        .flat_map(|links| &links.agents)
        .map(entry)
        .collect()
}

fn entry(agent: &Agent) -> SubagentEntry {
    let tone = match agent.standing {
        Standing::Running => MobileStatusTone::Working,
        Standing::Done => MobileStatusTone::Done,
        Standing::Failed => MobileStatusTone::Error,
        Standing::Stopped => MobileStatusTone::Idle,
    };
    let standing = standing_word(agent.standing);
    let mut word = standing.to_owned();
    word[..1].make_ascii_uppercase();
    SubagentEntry {
        call: agent.call.clone(),
        title: agent_title(agent),
        started_as: started_as(agent).map(str::to_owned),
        kind: agent.kind.clone(),
        prompt: agent.prompt.clone(),
        standing: standing.into(),
        word,
        tone,
        started_ms: agent.started_ms,
        ended_ms: agent.ended_ms,
        report: report(agent).map(str::to_owned),
        steps: shown_steps(agent)
            .into_iter()
            .map(|step| match step {
                Step::Tool { name, about } => SubagentStep {
                    tool: Some(name.clone()),
                    text: about.clone(),
                },
                Step::Said(text) => SubagentStep {
                    tool: None,
                    text: text.clone(),
                },
            })
            .collect(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use MobileStatusTone::*;

    #[test]
    fn links_show_the_latest_steps_apart_from_the_final_report() {
        for (standing, word, tone) in [
            (Standing::Running, "Running", Working),
            (Standing::Done, "Done", Done),
            (Standing::Failed, "Failed", Error),
            (Standing::Stopped, "Stopped", Idle),
        ] {
            let agent = Agent {
                call: "a".into(),
                id: None,
                description: "Survey".into(),
                title: Some("Review".into()),
                kind: None,
                prompt: "Look".into(),
                standing,
                started_ms: Some(1),
                ended_ms: None,
                steps: vec![
                    Step::Said("First".into()),
                    Step::Tool {
                        name: "Read".into(),
                        about: "file".into(),
                    },
                    Step::Said("Last".into()),
                ],
            };
            let read = SessionRead {
                links: Some(tsumugi_model::links::Links {
                    agents: vec![agent],
                    ..Default::default()
                }),
                ..Default::default()
            };
            let entry = entries(&read).remove(0);
            assert_eq!(entry.started_as.as_deref(), Some("Survey"));
            assert_eq!(entry.word, word);
            assert_eq!(entry.standing, word.to_lowercase());
            assert_eq!(entry.tone, tone);
            let running = standing == Standing::Running;
            assert_eq!(entry.report.as_deref(), (!running).then_some("Last"));
            let texts: Vec<_> = entry.steps.iter().map(|s| s.text.as_str()).collect();
            let expected = ["Last", "file", "First"];
            assert_eq!(texts, &expected[usize::from(!running)..]);
        }
    }
}
