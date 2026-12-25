//! Project changes from the phone. A new draft keeps its id across retries.
use tsumugi_model::{SessionId, project};
use tsumugi_protocol::Ask;

#[uniffi::export]
pub fn new_project_id() -> String {
    SessionId::new().to_string()
}

#[derive(Debug, uniffi::Enum)]
pub enum ProjectChange {
    Create {
        id: String,
        name: String,
        description: String,
    },
    Edit {
        id: String,
        name: String,
        description: String,
    },
    Archive {
        id: String,
        archived: bool,
    },
}

impl ProjectChange {
    pub(crate) fn ask(self) -> Result<Ask, String> {
        fn checked(name: String, description: &str) -> Result<String, String> {
            let name = name.trim();
            if let Some(why) =
                project::refuse_name(name).or_else(|| project::refuse_description(description))
            {
                return Err(why.into());
            }
            Ok(name.into())
        }
        Ok(match self {
            Self::Create {
                id,
                name,
                description,
            } => Ask::CreateProject {
                id,
                name: checked(name, &description)?,
                description,
            },
            Self::Edit {
                id,
                name,
                description,
            } => Ask::EditProject {
                id,
                name: checked(name, &description)?,
                description,
            },
            Self::Archive { id, archived } => Ask::ArchiveProject { id, archived },
        })
    }
}

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectOutcome {
    Done,
    Refused { why: String },
    Unconfirmed { why: String },
    Failed { why: String },
}

impl From<crate::reply::Outcome> for ProjectOutcome {
    fn from(outcome: crate::reply::Outcome) -> Self {
        use crate::reply::Outcome;
        match outcome {
            Outcome::Sent => Self::Done,
            Outcome::NotSent { why } => Self::Failed { why },
            Outcome::Refused { why } => Self::Refused { why },
            Outcome::Unknown { why } => Self::Unconfirmed { why },
        }
    }
}
