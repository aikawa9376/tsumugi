//! What the prompt asks of the work host: the prompts sent before in a
//! project, read afresh each time the user steps back through them, and the
//! commands `/` offers where the prompt's session runs, and how a prompt is
//! typed into the session it goes to.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::{Agent, Command};

use crate::work::set;

/// The prompts an agent kept as sent in a project, oldest first, read for
/// the request numbered `asked`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRead {
    pub asked: u64,
    pub project: PathBuf,
    pub sent: Vec<String>,
}

/// The agent, the folder of a profile's own it runs in, none for its own
/// environment, and the directory whose commands `/` offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandsSight {
    pub agent: Agent,
    pub home: Option<PathBuf>,
    pub dir: PathBuf,
}

/// The commands `/` offers for an agent, in a login and a directory: its own, and those
/// it was found to offer there, however old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandsRead {
    pub agent: Agent,
    pub home: Option<PathBuf>,
    pub dir: PathBuf,
    pub commands: Vec<Command>,
}

impl CommandsRead {
    /// Whether this was read for what `sight` names.
    pub fn is_for(&self, sight: &CommandsSight) -> bool {
        self.agent == sight.agent && self.home == sight.home && self.dir == sight.dir
    }
}

/// One step of typing into a session's program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Typing {
    /// Type this, as keys are typed.
    Text { text: String },
    /// Paste this.
    Paste { text: String },
    /// Press the key by this name.
    Key { name: String },
    /// Leave the program this long, in milliseconds, before the next step.
    Pause { ms: u64 },
}

/// How a question with options is answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum QuestionAnswer {
    /// The option the dialog draws under this number, `1` to `9`.
    Option { number: u8 },
    /// Words of the user's own, written under the number the dialog draws for
    /// them, which follows the options.
    Own { number: u8, text: String },
}

/// How one question of a call is answered, the call's questions in the order
/// the dialog draws them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionReply {
    /// The question takes several options, each ticked, rather than one.
    pub multiple: bool,
    /// How many options the dialog draws for it; the row for words of the
    /// user's own follows them.
    pub options: u8,
    /// The numbers the dialog draws for the options chosen, from `1`.
    #[serde(default)]
    pub picked: Vec<u8>,
    /// Words of the user's own, written on the row after the options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
}

/// The active questions of a session, for the numbered wait they answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionRead {
    pub wait: u64,
    pub questions: Vec<ChoiceQuestion>,
    /// The project Secrets the session's command lacks, for the user to type
    /// and send with [`crate::Ask::AnswerSecrets`]. The one question beside
    /// them says what runs and has only the option that refuses it, which is
    /// all a client that does not know this field can offer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceQuestion {
    pub header: String,
    pub text: String,
    pub options: Vec<ChoiceOption>,
    pub multiple: bool,
    pub allows_own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub label: String,
    pub about: String,
}

/// How a prompt is typed into a session of the agent it goes to, composed
/// for the request numbered `asked`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Composed {
    pub asked: u64,
    /// The agent runs the prompt as a shell command.
    pub shell: bool,
    /// An image attached to it is no longer there.
    pub image_missing: bool,
    /// The steps that type it, Enter last.
    pub typing: Vec<Typing>,
}

/// What the host read for the prompt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PromptWork {
    /// The history last read; none until one is asked for.
    pub history: Option<HistoryRead>,
    /// The commands last read for `/`; none until some are.
    pub commands: Option<CommandsRead>,
    /// The prompt last composed; none until one is asked for.
    pub composed: Option<Composed>,
}

/// One change to what the host read for the prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PromptChange {
    History { read: HistoryRead },
    Commands { read: CommandsRead },
    Composed { composed: Composed },
}

impl PromptWork {
    /// What was read with `change` made; whether that changed it.
    pub fn apply(&mut self, change: PromptChange) -> bool {
        match change {
            PromptChange::History { read } => set(&mut self.history, Some(read)),
            PromptChange::Commands { read } => set(&mut self.commands, Some(read)),
            PromptChange::Composed { composed } => set(&mut self.composed, Some(composed)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_request_s_history_replaces_the_one_before() {
        let mut work = PromptWork::default();
        let read = |asked| PromptChange::History {
            read: HistoryRead {
                asked,
                project: "/w".into(),
                sent: vec!["fix it".into()],
            },
        };
        assert!(work.apply(read(1)));
        assert!(!work.apply(read(1)));
        assert!(work.apply(read(2)), "the same lines read again are news");
        assert_eq!(work.history.map(|h| h.asked), Some(2));
    }

    #[test]
    fn the_commands_read_last_replace_those_before_and_say_what_they_are_for() {
        let mut work = PromptWork::default();
        let read = |dir: &str, names: &[&str]| PromptChange::Commands {
            read: CommandsRead {
                agent: Agent::Claude,
                home: None,
                dir: dir.into(),
                commands: names
                    .iter()
                    .map(|n| Command {
                        name: (*n).into(),
                        description: String::new(),
                        argument_hint: String::new(),
                    })
                    .collect(),
            },
        };
        assert!(work.apply(read("/a", &["compact"])));
        assert!(!work.apply(read("/a", &["compact"])));
        assert!(work.apply(read("/b", &["compact", "review"])));
        let held = work.commands.unwrap();
        let sight = |agent, dir: &str| CommandsSight {
            agent,
            home: None,
            dir: dir.into(),
        };
        assert!(held.is_for(&sight(Agent::Claude, "/b")));
        // Another login of the agent offers commands of its own.
        assert!(!held.is_for(&CommandsSight {
            home: Some("/w".into()),
            ..sight(Agent::Claude, "/b")
        }));
        assert!(!held.is_for(&sight(Agent::Claude, "/a")));
        assert!(!held.is_for(&sight(Agent::Codex, "/b")));
    }
}
