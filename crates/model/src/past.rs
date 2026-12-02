use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Agent;

/// A conversation an agent kept, which a new session can resume.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    pub agent: Agent,
    /// The folder of a profile's own that keeps it, none for its agent's own
    /// environment, which it is resumed in alone, and the profile it was
    /// listed through, which a resume starts from.
    pub home: Option<PathBuf>,
    pub profile: crate::profile::ProfileId,
    /// What that profile was called when it was listed.
    #[serde(default)]
    pub profile_name: String,
    /// The conversation's id, which the agent resumes it by.
    pub id: String,
    /// The directory it ran in.
    pub cwd: PathBuf,
    /// The name it was given, or else its first prompt.
    pub title: String,
    /// When it was last written to, in milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// The file its agent keeps it in, when it keeps one a person can read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<PathBuf>,
    /// The shell line that resumes it from a terminal, in its directory and
    /// login; empty for an agent that cannot.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
}

/// Who spoke a turn of a conversation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    #[default]
    User,
    Agent,
}

/// One thing said in a conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub speaker: Speaker,
    pub text: String,
}

/// What a conversation says, read for a person to look at before choosing
/// it: the first prompt whole and the latest turns, each cut short.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub first: String,
    pub recent: Vec<Turn>,
}

impl Preview {
    /// How the conversation ended, as one short line: the last thing the
    /// agent said, or none when the agent said nothing in the turns kept.
    pub fn outcome(&self) -> Option<String> {
        let last = self
            .recent
            .iter()
            .rev()
            .find(|t| t.speaker == Speaker::Agent)?;
        let line: String = title_of(&last.text).chars().take(OUTCOME_CHARS).collect();
        (!line.is_empty()).then_some(line)
    }
}

/// A conversation found holding the words searched for: the first turn that
/// holds them, cut around them, and how many of its turns do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub past: Past,
    pub turn: Turn,
    pub turns: usize,
}

/// The most an outcome keeps of what the agent last said, in characters.
const OUTCOME_CHARS: usize = 140;

/// The most a title keeps of what it is made from, in characters.
const TITLE_CHARS: usize = 200;

/// `text` as a title: on one line, its runs of white space made one space,
/// and cut short.
pub fn title_of(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(TITLE_CHARS).collect()
}

/// `pasts` with the most recently written first.
pub fn newest_first(mut pasts: Vec<Past>) -> Vec<Past> {
    pasts.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.id.cmp(&b.id)));
    pasts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(id: &str, at_ms: u64) -> Past {
        Past {
            agent: Agent::Claude,
            id: id.into(),
            cwd: "/r".into(),
            title: id.into(),
            at_ms,
            ..Default::default()
        }
    }

    #[test]
    fn a_title_is_one_line_cut_short_by_characters() {
        assert_eq!(title_of("  fix\n\tthe  login \n"), "fix the login");
        let long = "あ".repeat(300);
        assert_eq!(title_of(&long).chars().count(), 200);
    }

    fn turn(speaker: Speaker, text: &str) -> Turn {
        Turn {
            speaker,
            text: text.into(),
        }
    }

    #[test]
    fn a_conversation_ended_as_its_agent_last_said_on_one_line() {
        let preview = Preview {
            first: "fix it".into(),
            recent: vec![
                turn(Speaker::Agent, "looking"),
                turn(Speaker::User, "ok?"),
                turn(Speaker::Agent, "Done.\n\nThe login\tis fixed."),
                turn(Speaker::User, "thanks"),
            ],
        };
        assert_eq!(
            preview.outcome().as_deref(),
            Some("Done. The login is fixed.")
        );
    }

    #[test]
    fn an_outcome_is_cut_short_and_none_without_the_agent_having_spoken() {
        let long = Preview {
            recent: vec![turn(Speaker::Agent, &"あ".repeat(300))],
            ..Default::default()
        };
        assert_eq!(long.outcome().unwrap().chars().count(), 140);
        let silent = Preview {
            recent: vec![turn(Speaker::User, "hello"), turn(Speaker::Agent, "  ")],
            ..Default::default()
        };
        assert_eq!(silent.outcome(), None);
    }

    #[test]
    fn the_conversation_written_to_last_comes_first() {
        let got = newest_first(vec![past("a", 1), past("b", 3), past("c", 2)]);
        let ids: Vec<&str> = got.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }
}
