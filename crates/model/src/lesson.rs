//! What a task taught that would keep the next worker from the same trap,
//! offered to the user as a candidate before it is written anywhere.
use serde::{Deserialize, Serialize};

/// The longest a lesson's title may be, in characters.
pub const MAX_TITLE: usize = 120;
/// The longest a lesson's words may be, in characters.
pub const MAX_LESSON: usize = 1000;
/// How many lines a lesson holds at most.
pub const MAX_LINES: usize = 3;

/// Where an approved lesson is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonDestination {
    /// The project's memo of lessons, kept as one of its resources.
    ProjectResource,
    /// A note of the project in the default Obsidian vault.
    Obsidian,
    /// The `MEMORY.md` of the bot that led the task.
    BotMemory,
}

impl LessonDestination {
    pub const ALL: [Self; 3] = [Self::ProjectResource, Self::Obsidian, Self::BotMemory];

    pub fn key(self) -> &'static str {
        match self {
            Self::ProjectResource => "project_resource",
            Self::Obsidian => "obsidian",
            Self::BotMemory => "bot_memory",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.key() == key)
    }

    /// As the user reads it.
    pub fn label(self) -> &'static str {
        match self {
            Self::ProjectResource => "Project memo",
            Self::Obsidian => "Obsidian",
            Self::BotMemory => "Bot memory",
        }
    }
}

/// What a candidate was drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonOrigin {
    /// A task's worker or leader reported its end.
    TaskReport,
    /// A commit passed the gate after one of the same directory failed.
    GateRecovery,
}

impl LessonOrigin {
    pub fn key(self) -> &'static str {
        match self {
            Self::TaskReport => "task_report",
            Self::GateRecovery => "gate_recovery",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Self::TaskReport, Self::GateRecovery]
            .into_iter()
            .find(|o| o.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TaskReport => "Task report",
            Self::GateRecovery => "Gate recovery",
        }
    }
}

/// A pending lesson candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    /// Never given to another candidate of the host.
    pub id: u64,
    pub title: String,
    /// One to three lines.
    pub lesson: String,
    /// Where the model recommends writing it.
    pub destination: LessonDestination,
    pub origin: LessonOrigin,
    /// When it was made.
    pub at_ms: u64,
    /// The project it belongs to, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The local issue it came from, by id, and its number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    /// The title of that issue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The bot that led the task, by id, whose memory it may go to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_name: Option<String>,
}

impl Lesson {
    /// Whether it may be written to `destination`: a bot's memory needs a bot.
    pub fn offers(&self, destination: LessonDestination) -> bool {
        destination != LessonDestination::BotMemory || self.bot.is_some()
    }

    /// `#318 Title` of its task, or what it was drawn from.
    pub fn source(&self) -> String {
        match (self.number, &self.task) {
            (Some(number), Some(task)) => format!("#{number} {task}"),
            (Some(number), None) => format!("#{number}"),
            (None, Some(task)) => task.clone(),
            (None, None) => self.origin.label().to_owned(),
        }
    }
}

/// The title and words of an edit, trimmed, or why they cannot be written.
pub fn checked_edit(title: &str, lesson: &str) -> Result<(String, String), String> {
    let title = title.trim();
    let lesson = lesson.trim();
    if title.is_empty() {
        return Err("A lesson needs a title".into());
    }
    if lesson.is_empty() {
        return Err("A lesson needs its words".into());
    }
    if title.contains('\n') || title.chars().count() > MAX_TITLE {
        return Err(format!(
            "A lesson's title is one line of at most {MAX_TITLE} characters"
        ));
    }
    if lesson.chars().count() > MAX_LESSON {
        return Err(format!("A lesson holds at most {MAX_LESSON} characters"));
    }
    Ok((title.to_owned(), lesson.to_owned()))
}

/// What tells two lessons of a project apart: their words in lower case,
/// with every run of spaces and punctuation one space.
pub fn fingerprint(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_and_an_origin_read_back_from_their_keys() {
        for destination in LessonDestination::ALL {
            assert_eq!(
                LessonDestination::parse(destination.key()),
                Some(destination)
            );
            let json = serde_json::to_string(&destination).unwrap();
            assert_eq!(json, format!("\"{}\"", destination.key()));
        }
        assert_eq!(LessonDestination::parse("agents_md"), None);
        for origin in [LessonOrigin::TaskReport, LessonOrigin::GateRecovery] {
            assert_eq!(LessonOrigin::parse(origin.key()), Some(origin));
        }
    }

    #[test]
    fn an_empty_or_overlong_edit_is_refused() {
        assert_eq!(
            checked_edit(" Title ", " words \n"),
            Ok(("Title".into(), "words".into()))
        );
        assert!(checked_edit(" ", "words").is_err());
        assert!(checked_edit("Title", " \n").is_err());
        assert!(checked_edit("two\nlines", "words").is_err());
        assert!(checked_edit(&"題".repeat(MAX_TITLE), "w").is_ok());
        assert!(checked_edit(&"題".repeat(MAX_TITLE + 1), "w").is_err());
        assert!(checked_edit("t", &"字".repeat(MAX_LESSON + 1)).is_err());
    }

    #[test]
    fn a_fingerprint_ignores_case_spaces_and_punctuation() {
        assert_eq!(
            fingerprint("  Run `cargo xtask test`, not cargo test! "),
            fingerprint("run cargo XTASK test not  cargo-test")
        );
        assert_eq!(fingerprint("ビルドの罠。"), "ビルドの罠");
        assert_ne!(fingerprint("a b"), fingerprint("ab"));
    }

    #[test]
    fn a_bot_memory_is_offered_only_with_a_bot() {
        let mut lesson = Lesson {
            id: 1,
            title: "t".into(),
            lesson: "l".into(),
            destination: LessonDestination::ProjectResource,
            origin: LessonOrigin::TaskReport,
            at_ms: 0,
            project: None,
            issue: None,
            number: Some(318),
            task: Some("知見".into()),
            bot: None,
            bot_name: None,
        };
        assert!(!lesson.offers(LessonDestination::BotMemory));
        assert!(lesson.offers(LessonDestination::Obsidian));
        assert_eq!(lesson.source(), "#318 知見");
        lesson.bot = Some("b".into());
        assert!(lesson.offers(LessonDestination::BotMemory));
    }
}
