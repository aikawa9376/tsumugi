//! A string that is sent and never shown.

use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSecretKind {
    Secret,
    Variable,
}

/// Only Variables include their value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSecret {
    pub name: String,
    pub kind: ProjectSecretKind,
    pub description: String,
    pub allowed_commands: Vec<Vec<String>>,
    pub updated_ms: u64,
    pub set: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// A secret on the wire: it serializes as the plain string, but debug output
/// says only that it is one, so that an ask carrying it can be logged. It has
/// no `Display`, so it cannot be formatted into a message by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The secret itself, for whoever must use it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<secret>")
    }
}

#[test]
fn project_entries_round_trip_without_journaling() {
    use crate::{Answer, Ask, PROJECT_SECRETS, SPOKEN, Version};
    assert_eq!(PROJECT_SECRETS, Version(89));
    assert!(SPOKEN.contains(&PROJECT_SECRETS));
    let entry = ProjectSecret {
        name: "TOKEN".into(),
        kind: ProjectSecretKind::Secret,
        description: String::new(),
        allowed_commands: vec![vec!["test".into()]],
        updated_ms: 42,
        set: true,
        value: None,
    };
    for ask in [
        Ask::ListProjectSecrets {
            project: "p".into(),
        },
        Ask::SaveProjectSecret {
            project: "p".into(),
            name: entry.name.clone(),
            kind: entry.kind,
            description: String::new(),
            allowed_commands: entry.allowed_commands.clone(),
            value: Some(Secret::new("sensitive")),
        },
        Ask::DeleteProjectSecret {
            project: "p".into(),
            name: entry.name.clone(),
        },
        Ask::AnswerSecrets {
            session: "s".into(),
            wait: 7,
            values: [("TOKEN".to_owned(), Secret::new("sensitive"))].into(),
        },
    ] {
        assert!(!ask.mutates());
        assert!(!format!("{ask:?}").contains("sensitive"));
        assert_eq!(
            serde_json::from_value::<Ask>(serde_json::to_value(&ask).unwrap()).unwrap(),
            ask
        );
    }
    let answer = Answer::ProjectSecrets {
        entries: vec![entry],
    };
    assert_eq!(
        serde_json::from_value::<Answer>(serde_json::to_value(&answer).unwrap()).unwrap(),
        answer
    );
}
