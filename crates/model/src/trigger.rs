//! What a project has a bot start on by itself: an event the work host
//! observes from outside, and what the run it starts is told apart by.

use serde::{Deserialize, Serialize};

/// The kind of event that starts a bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerSource {
    /// A review comment on a pull request.
    GithubReviewComment,
    /// A check that failed on the commit a pull request ends at.
    GithubCheckFailed,
}

impl TriggerSource {
    pub const ALL: [Self; 2] = [Self::GithubReviewComment, Self::GithubCheckFailed];

    /// The word it is kept and sent under.
    pub fn word(self) -> &'static str {
        match self {
            Self::GithubReviewComment => "github_review_comment",
            Self::GithubCheckFailed => "github_check_failed",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.word() == word)
    }

    /// What the user reads for it.
    pub fn label(self) -> &'static str {
        match self {
            Self::GithubReviewComment => "Review comment",
            Self::GithubCheckFailed => "Failed check",
        }
    }
}

/// What a run may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    /// Read, and report the cause and how it would be fixed.
    #[default]
    Investigate,
    /// Write the fix too, in a worktree of the run's own.
    DraftFix,
}

impl TriggerMode {
    pub const ALL: [Self; 2] = [Self::Investigate, Self::DraftFix];

    pub fn word(self) -> &'static str {
        match self {
            Self::Investigate => "investigate",
            Self::DraftFix => "draft_fix",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.word() == word)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Investigate => "Investigate only",
            Self::DraftFix => "Draft a fix",
        }
    }
}

/// How long a trigger rests after a run unless the user chooses otherwise.
pub const DEFAULT_COOLDOWN_MINUTES: u32 = 30;
/// The longest it may rest.
pub const MAX_COOLDOWN_MINUTES: u32 = 24 * 60;
/// The rests an editor offers, in minutes.
pub const COOLDOWNS: [u32; 5] = [0, 10, 30, 60, 240];

/// What the user reads for a rest of `minutes`.
pub fn cooldown_label(minutes: u32) -> String {
    match minutes {
        0 => "No rest".into(),
        60 => "1 hour".into(),
        hours if hours % 60 == 0 => format!("{} hours", hours / 60),
        1 => "1 minute".into(),
        minutes => format!("{minutes} minutes"),
    }
}

/// The bot a project starts on an event, off until the user turns it on. A
/// project has at most one for each source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    pub project: String,
    pub source: TriggerSource,
    /// The bot, by its id, which is one of the project's.
    pub bot: String,
    #[serde(default)]
    pub mode: TriggerMode,
    pub cooldown_minutes: u32,
    #[serde(default)]
    pub enabled: bool,
}

impl Trigger {
    /// The trigger of `source` as an editor first offers it: off.
    pub fn new(project: impl Into<String>, source: TriggerSource, bot: impl Into<String>) -> Self {
        Self {
            project: project.into(),
            source,
            bot: bot.into(),
            mode: TriggerMode::default(),
            cooldown_minutes: DEFAULT_COOLDOWN_MINUTES,
            enabled: false,
        }
    }

    /// Why it cannot be kept, if it cannot.
    pub fn refusal(&self) -> Option<&'static str> {
        (self.cooldown_minutes > MAX_COOLDOWN_MINUTES)
            .then_some("A trigger rests for at most a day after a run")
    }
}

/// The triggers `bot` of `project` is offered, one for each source: the one
/// kept, whichever bot has it, taken over by `bot` and off when another has it.
pub fn offered(project: &crate::project::Project, bot: &str) -> Vec<Trigger> {
    TriggerSource::ALL
        .into_iter()
        .map(|source| {
            project
                .triggers
                .iter()
                .find(|kept| kept.source == source && kept.bot == bot)
                .cloned()
                .unwrap_or_else(|| Trigger::new(&project.id, source, bot))
        })
        .collect()
}

/// The other bot of `project` that `source` starts now, by its name.
pub fn held_by_another<'a>(
    project: &'a crate::project::Project,
    source: TriggerSource,
    bot: &str,
) -> Option<&'a str> {
    let kept = project
        .triggers
        .iter()
        .find(|kept| kept.source == source && kept.enabled && kept.bot != bot)?;
    project
        .bots
        .iter()
        .find(|other| other.id == kept.bot)
        .map(|other| other.name.as_str())
}

/// The event that started a task and what came of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerRun {
    pub source: TriggerSource,
    #[serde(default)]
    pub mode: TriggerMode,
    /// What the event happened on: `owner/repo#12`.
    pub subject: String,
    /// Where it is read on the web.
    pub url: String,
    /// What happened there: the names of the failed checks, or whose comments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    /// What the bot reported; none until it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<TriggerReport>,
}

/// How a run says it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerReport {
    pub succeeded: bool,
    pub summary: String,
}

impl TriggerRun {
    /// What came of it: the report, or, once it `ended`, that there is none.
    pub fn told(&self, ended: bool) -> Option<String> {
        match &self.report {
            Some(report) => Some(report.summary.clone()),
            None => ended.then(|| "It ended without a report".into()),
        }
    }

    /// The event in one line: `Failed check · owner/repo#12 · build, lint`.
    pub fn line(&self) -> String {
        let mut line = format!("{} · {}", self.source.label(), self.subject);
        if !self.items.is_empty() {
            line.push_str(" · ");
            line.push_str(&self.items.join(", "));
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_and_a_mode_are_kept_under_the_words_they_are_sent_under() {
        for source in TriggerSource::ALL {
            assert_eq!(serde_json::to_value(source).unwrap(), source.word());
            assert_eq!(TriggerSource::parse(source.word()), Some(source));
        }
        for mode in TriggerMode::ALL {
            assert_eq!(serde_json::to_value(mode).unwrap(), mode.word());
            assert_eq!(TriggerMode::parse(mode.word()), Some(mode));
        }
        assert_eq!(TriggerMode::default(), TriggerMode::Investigate);
    }

    #[test]
    fn a_trigger_is_offered_off_and_only_investigates_until_the_user_says_otherwise() {
        let offered = Trigger::new("p", TriggerSource::GithubCheckFailed, "b");
        assert!(!offered.enabled);
        assert_eq!(offered.mode, TriggerMode::Investigate);
        assert!(COOLDOWNS.contains(&offered.cooldown_minutes));
        assert_eq!(offered.refusal(), None);
        let long = Trigger {
            cooldown_minutes: MAX_COOLDOWN_MINUTES + 1,
            ..offered
        };
        assert!(long.refusal().is_some());
    }

    #[test]
    fn a_bot_is_offered_each_event_and_told_which_other_bot_has_it() {
        let mut project = crate::testing::project("p", "Shop")
            .bot("a", "Ops", "/a")
            .bot("b", "Desk", "/b")
            .build();
        let kept = Trigger {
            enabled: true,
            mode: TriggerMode::DraftFix,
            cooldown_minutes: 60,
            ..Trigger::new("p", TriggerSource::GithubCheckFailed, "a")
        };
        let sent = serde_json::to_string(&project).unwrap();
        assert!(!sent.contains("triggers"), "{sent}");
        project.triggers = vec![kept.clone()];
        let sent = serde_json::to_string(&project).unwrap();
        let read: crate::project::Project = serde_json::from_str(&sent).unwrap();
        assert_eq!(read, project);
        assert_eq!(
            offered(&project, "a"),
            [
                Trigger::new("p", TriggerSource::GithubReviewComment, "a"),
                kept
            ]
        );
        assert!(
            offered(&project, "b")
                .iter()
                .all(|t| !t.enabled && t.bot == "b")
        );
        let held = |bot| held_by_another(&project, TriggerSource::GithubCheckFailed, bot);
        assert_eq!((held("a"), held("b")), (None, Some("Ops")));
        project.triggers[0].enabled = false;
        assert_eq!(
            held_by_another(&project, TriggerSource::GithubCheckFailed, "b"),
            None
        );
    }

    #[test]
    fn a_rest_is_told_in_the_largest_whole_unit() {
        let told: Vec<_> = COOLDOWNS.into_iter().map(cooldown_label).collect();
        assert_eq!(
            told,
            ["No rest", "10 minutes", "30 minutes", "1 hour", "4 hours"]
        );
        assert_eq!(cooldown_label(90), "90 minutes");
    }

    #[test]
    fn a_run_is_told_in_a_line_and_reads_back_as_sent() {
        let mut run = TriggerRun {
            source: TriggerSource::GithubCheckFailed,
            mode: TriggerMode::DraftFix,
            subject: "o/r#12".into(),
            url: "https://github.com/o/r/pull/12".into(),
            items: vec!["build".into(), "lint".into()],
            report: None,
        };
        assert_eq!(run.line(), "Failed check · o/r#12 · build, lint");
        let sent = serde_json::to_string(&run).unwrap();
        assert!(!sent.contains("report"), "{sent}");
        assert_eq!(serde_json::from_str::<TriggerRun>(&sent).unwrap(), run);
        run.report = Some(TriggerReport {
            succeeded: true,
            summary: "A missing import".into(),
        });
        let sent = serde_json::to_string(&run).unwrap();
        assert_eq!(serde_json::from_str::<TriggerRun>(&sent).unwrap(), run);
    }
}
