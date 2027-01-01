//! The starts the usage guard keeps waiting, as the phone shows and answers
//! them.

use tsumugi_protocol::{HeldStart, WorkSnapshot};

use crate::sessions::{PendingQuestion, from_host_question};

/// A start kept waiting for its account's usage, with the question that lets
/// it go on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HeldStartEntry {
    /// What a choice names as its session.
    pub id: String,
    pub name: String,
    /// The name of the profile it would start from.
    pub profile: String,
    pub agent_key: String,
    /// The limit and what is left of it, as `Session 14% left`.
    pub reading: String,
    pub resets_ms: Option<u64>,
    /// Whether it waits for the reset rather than for the user.
    pub paused: bool,
    /// Whether no configured fallback is among the choices.
    pub no_configured_fallbacks: bool,
    /// The issue it starts; none for a session another opens.
    pub issue: Option<String>,
    /// The session that opens it.
    pub opener: Option<String>,
    pub wait: u64,
    pub questions: Vec<PendingQuestion>,
}

impl From<&HeldStart> for HeldStartEntry {
    fn from(held: &HeldStart) -> Self {
        Self {
            id: held.id.clone(),
            name: held.name.clone(),
            profile: held.profile.clone(),
            agent_key: held.agent.key().into(),
            reading: held.reading(),
            resets_ms: held.resets_ms,
            paused: held.paused,
            no_configured_fallbacks: held.no_configured_fallbacks,
            issue: held.issue.clone(),
            opener: held.opener.clone(),
            wait: held.question.wait,
            questions: held
                .question
                .questions
                .iter()
                .map(from_host_question)
                .collect(),
        }
    }
}

pub(crate) fn entries(work: &WorkSnapshot) -> Vec<HeldStartEntry> {
    work.tree.held_starts.iter().map(Into::into).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tsumugi_model::Agent;
    use tsumugi_model::usage::Window;
    use tsumugi_protocol::{ChoiceOption, ChoiceQuestion, QuestionRead};

    pub(crate) fn held() -> HeldStart {
        HeldStart {
            id: HeldStart::id_of("3"),
            name: "Fix the login".into(),
            issue: Some("i".into()),
            opener: None,
            profile: "Main".into(),
            agent: Agent::Claude,
            window: Window::Session,
            left: 14,
            resets_ms: Some(9),
            paused: false,
            no_configured_fallbacks: false,
            question: QuestionRead {
                wait: 3,
                questions: vec![ChoiceQuestion {
                    header: "Usage".into(),
                    text: "Held.".into(),
                    options: vec![ChoiceOption {
                        label: "Start it as it is".into(),
                        about: "This once".into(),
                    }],
                    multiple: false,
                    allows_own: false,
                }],
                secrets: Vec::new(),
            },
        }
    }

    #[test]
    fn a_held_start_reads_with_its_limit_and_its_question() {
        let mut work = WorkSnapshot::default();
        work.tree.held_starts = vec![held()];
        let read = entries(&work);
        assert_eq!(read[0].reading, "Session 14% left");
        assert_eq!((read[0].id.as_str(), read[0].wait), ("held-3", 3));
        assert_eq!(read[0].questions[0].options[0].label, "Start it as it is");
        assert!(!read[0].questions[0].allows_own);
        assert!(!read[0].no_configured_fallbacks);
        work.tree.held_starts[0].no_configured_fallbacks = true;
        assert!(entries(&work)[0].no_configured_fallbacks);
    }
}
