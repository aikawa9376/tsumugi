//! The starts the usage guard keeps waiting, as clients show and answer them.

use serde::{Deserialize, Serialize};
use tsumugi_model::Agent;
use tsumugi_model::usage::Window;

use crate::QuestionRead;

/// A start kept waiting for its account's usage, with the question that lets
/// it go on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldStart {
    /// What an answer names in place of a session.
    pub id: String,
    /// What the task or the session to open is called.
    pub name: String,
    /// The local issue it starts; none for a session another opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// The session that opens it, by the id it is listed under; none for what
    /// the queue starts, and while that session has no terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opener: Option<String>,
    /// The name of the profile it would start from, and that profile's agent.
    pub profile: String,
    pub agent: Agent,
    /// The limit that is short, and the whole percentage left of it.
    pub window: Window,
    pub left: u8,
    /// When the limit starts again, in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_ms: Option<u64>,
    /// Whether it waits for the reset rather than for the user, who may still
    /// let it go on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// Whether no configured fallback is among the choices, none being set or
    /// none usable.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_configured_fallbacks: bool,
    pub question: QuestionRead,
}

impl HeldStart {
    /// What every id of a held start opens with, which no session's does.
    const PREFIX: &str = "held-";

    /// The id of the held start `key` names.
    pub fn id_of(key: &str) -> String {
        format!("{}{key}", Self::PREFIX)
    }

    /// Whether `id` names a held start rather than a session.
    pub fn is_id(id: &str) -> bool {
        id.starts_with(Self::PREFIX)
    }

    /// The limit and what is left of it, as `Session 14% left`.
    pub fn reading(&self) -> String {
        format!("{} {}% left", window_name(&self.window), self.left)
    }
}

/// What a limit is called where a start is held for it.
pub fn window_name(window: &Window) -> String {
    match window {
        Window::Session => "Session".into(),
        Window::Week => "Week".into(),
        Window::WeekOf(name) => format!("Week · {name}"),
        Window::Other(kind) => kind.replace('_', " "),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{ChoiceOption, ChoiceQuestion, TreeChange, TreeWork, WorkSnapshot};

    pub(crate) fn held() -> HeldStart {
        HeldStart {
            id: HeldStart::id_of("1"),
            name: "Fix the login".into(),
            issue: Some("i".into()),
            opener: None,
            profile: "Claude Work".into(),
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
                    text: "Start it?".into(),
                    options: vec![ChoiceOption {
                        label: "Start it anyway, this once".into(),
                        about: String::new(),
                    }],
                    multiple: false,
                    allows_own: false,
                }],
                secrets: Vec::new(),
            },
        }
    }

    #[test]
    fn a_held_start_crosses_the_wire_and_work_written_before_it_reads_with_none() {
        let paused = HeldStart {
            issue: None,
            opener: Some("ab".into()),
            resets_ms: None,
            paused: true,
            window: Window::Week,
            ..held()
        };
        let change = TreeChange::HeldStarts {
            starts: vec![held(), paused],
        };
        assert_eq!(
            crate::decode::<TreeChange>(&crate::encode(&change)).unwrap(),
            change
        );
        let mut work = TreeWork::default();
        assert!(work.apply(change.clone()));
        assert!(!work.apply(change));
        assert_eq!(work.held_starts.len(), 2);
        let snapshot = WorkSnapshot {
            tree: work,
            ..WorkSnapshot::default()
        };
        let mut written = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_value::<WorkSnapshot>(written.clone()).unwrap(),
            snapshot
        );
        written["tree"]
            .as_object_mut()
            .unwrap()
            .remove("held_starts");
        let old: WorkSnapshot = serde_json::from_value(written).unwrap();
        assert!(old.tree.held_starts.is_empty());
    }

    #[test]
    fn the_lack_of_a_configured_fallback_crosses_the_wire_and_is_none_where_unsaid() {
        let mut written = serde_json::to_value(held()).unwrap();
        assert!(written.get("no_configured_fallbacks").is_none());
        let none = HeldStart {
            no_configured_fallbacks: true,
            ..held()
        };
        let sent = serde_json::to_value(&none).unwrap();
        assert_eq!(serde_json::from_value::<HeldStart>(sent).unwrap(), none);
        written
            .as_object_mut()
            .unwrap()
            .remove("no_configured_fallbacks");
        let old: HeldStart = serde_json::from_value(written).unwrap();
        assert!(!old.no_configured_fallbacks);
    }

    #[test]
    fn a_held_start_is_told_from_a_session_by_its_id_and_says_what_is_left() {
        assert!(HeldStart::is_id(&held().id));
        assert!(!HeldStart::is_id("0f3a"));
        assert_eq!(held().reading(), "Session 14% left");
    }
}
