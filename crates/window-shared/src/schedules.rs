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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_sessions_with_codes_are_destinations() {
        use tsumugi_model::testing::{session, tree};
        let listed = tree()
            .session(session("Supervisor").cwd("/r").code("k7f3"))
            .session(session("Old").cwd("/r"))
            .session(
                session("Stopped")
                    .cwd("/r")
                    .code("f9vu")
                    .rest(tsumugi_model::Rest::Exited),
            )
            .build();
        assert_eq!(
            destinations(&listed),
            vec![("k7f3".into(), "Supervisor".into())]
        );
    }

    #[test]
    fn bot_schedules_are_offered_only_where_the_work_host_reads_their_target() {
        let ready = |version| Link::Ready { version };
        assert!(addresses_bots(Some(&ready(BOT_SCHEDULE))));
        assert!(!addresses_bots(Some(&ready(
            tsumugi_protocol::REVIEW_MOBILE
        ))));
        assert!(!addresses_bots(None));
    }

    #[test]
    fn deleting_a_schedule_asks_first_and_only_one_row_asks_at_a_time() {
        let mut rows = Rows::default();
        rows.ask_delete("s1".into());
        assert!(!rows.changing, "nothing is sent yet");
        rows.ask_delete("s2".into());
        assert_eq!(rows.asking.as_deref(), Some("s2"));
        rows.keep();
        assert_eq!(rows.asking, None);
    }

    #[test]
    fn a_failed_schedule_change_keeps_the_error_with_its_row() {
        let mut rows = Rows::default();
        rows.ask_delete("s1".into());
        assert!(rows.start());
        rows.finish("s1".into(), Some("no such schedule".into()));
        assert!(!rows.changing);
        assert_eq!(rows.asking, None);
        assert_eq!(rows.failed, Some(("s1".into(), "no such schedule".into())));
    }
}
