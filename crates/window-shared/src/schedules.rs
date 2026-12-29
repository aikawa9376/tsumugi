//! What the lists of schedules work out besides drawing them.

use tsumugi_core::host::Link;
use tsumugi_model::{Schedule, ScheduleTarget};
use tsumugi_protocol::{Answer, BOT_SCHEDULE};

/// What an interval schedule takes, as [`tsumugi_core::schedules::Draft::schedule`] holds it to.
pub const INTERVAL_RANGE: &str = "5 minutes to 24 hours";

/// Whether the work host of `link` takes schedules that address a bot.
pub fn addresses_bots(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_SCHEDULE)
}

pub fn destinations(tree: &tsumugi_model::Tree) -> Vec<(String, String)> {
    tree.sessions()
        .filter(|(_, session)| session.rest.is_none())
        .filter_map(|(_, session)| Some((session.code.as_ref()?.to_string(), session.name.clone())))
        .collect()
}

/// What the listed schedules have under way, apart from the form's.
#[derive(Debug, Default)]
pub struct Rows {
    /// The schedule whose deletion is being asked about.
    pub asking: Option<String>,
    pub changing: bool,
    /// The schedule whose change failed, and why.
    pub failed: Option<(String, String)>,
}

impl Rows {
    pub fn ask_delete(&mut self, id: String) {
        self.failed = None;
        self.asking = Some(id);
    }

    pub fn keep(&mut self) {
        self.asking = None;
    }

    /// Whether a change may be sent: one at a time.
    pub fn start(&mut self) -> bool {
        if self.changing {
            return false;
        }
        self.changing = true;
        self.failed = None;
        true
    }

    pub fn finish(&mut self, id: String, failed: Option<String>) {
        self.changing = false;
        if self.asking.as_ref() == Some(&id) {
            self.asking = None;
        }
        self.failed = failed.map(|text| (id, text));
    }
}

/// Why `answer` says a change was not made.
pub fn refusal(answer: Answer) -> Option<String> {
    match answer {
        Answer::Done => None,
        Answer::Failed { text } | Answer::Unconfirmed { text } => Some(text),
        _ => Some("The work host did not confirm the schedule change".into()),
    }
}

pub fn target_label(schedule: &Schedule, projects: &[tsumugi_model::project::Project]) -> String {
    match &schedule.target {
        ScheduleTarget::Queue => schedule.dir.display().to_string(),
        ScheduleTarget::Session { code } => format!("wakes session {code}"),
        ScheduleTarget::Tidy { .. } => "tidies a bot's memory".to_owned(),
        ScheduleTarget::Bot { bot, mode } => {
            let name = projects
                .iter()
                .flat_map(|project| &project.bots)
                .find(|found| found.id == *bot)
                .map_or(bot.as_str(), |found| &found.name);
            format!("bot {name} ({})", mode.word())
        }
    }
}
