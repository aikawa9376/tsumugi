//! A bot's schedules in its editor: what each does and when, and the draft of a
//! new one.

use tsumugi_core::schedules::{
    Draft, Kind, MODES, Owner, TRIGGERS, failed, mode_label, of_bot, of_listed,
};
use tsumugi_core::tone;
use tsumugi_model::project::Project;
use tsumugi_model::{NewSchedule, Schedule, Session};

use super::{EditorChoice, choice};
use crate::tone::MobileStatusTone;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotSchedule {
    pub id: String,
    pub name: String,
    /// When it runs and where the bot does the work, in a line.
    pub about: String,
    pub enabled: bool,
    /// When it is next due, while it is enabled.
    pub next_ms: Option<u64>,
    pub last: Option<BotScheduleRun>,
    /// Since when a tick waits for the bot to be free.
    pub held_ms: Option<u64>,
}

/// How the time a schedule was last due ended.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotScheduleRun {
    pub due_ms: u64,
    pub outcome: String,
    pub tone: MobileStatusTone,
    pub note: Option<String>,
}

/// What is typed of a new schedule. Its `id` stays while it is sent again, so
/// one that was saved without an answer is not made twice.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotScheduleDraft {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// The one of `BotChoices::schedule_modes` it runs as, by id.
    pub mode: String,
    /// The one of `BotChoices::schedule_triggers` it runs on, by id.
    pub trigger: String,
    pub at: String,
    pub days: String,
    pub zone: String,
    pub every: String,
}

impl From<Draft> for BotScheduleDraft {
    fn from(draft: Draft) -> Self {
        Self {
            id: draft.id,
            name: draft.name,
            prompt: draft.prompt,
            mode: draft.mode.word().into(),
            trigger: draft.trigger,
            at: draft.at,
            days: draft.days,
            zone: draft.zone,
            every: draft.every,
        }
    }
}

impl BotScheduleDraft {
    pub(super) fn schedule(self, bot: &str) -> Result<NewSchedule, String> {
        let draft = Draft {
            mode: MODES
                .into_iter()
                .find(|mode| mode.word() == self.mode)
                .ok_or("This app does not know that choice")?,
            id: self.id,
            name: self.name,
            prompt: self.prompt,
            trigger: self.trigger,
            at: self.at,
            days: self.days,
            zone: self.zone,
            every: self.every,
        };
        let owner = Owner::Bot(bot.to_owned());
        if !draft.is_ready(&owner) {
            let unnamed = draft.name.trim().is_empty() || draft.prompt.trim().is_empty();
            return Err(match unnamed {
                true => "Write a name and a prompt",
                false => "Choose when it runs",
            }
            .into());
        }
        draft.schedule(&owner)
    }
}

/// An empty draft of a schedule with an identity of its own.
#[uniffi::export]
pub fn new_bot_schedule() -> BotScheduleDraft {
    Draft::default().into()
}

/// The icon a session's schedule is listed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ScheduleIcon {
    Clock,
    Refresh,
    BellUp,
}

/// A schedule of a session, as its details list it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionSchedule {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub icon: ScheduleIcon,
    pub cadence: String,
    pub timezone: String,
    pub prompt: String,
    pub enabled: bool,
    /// A one-time wake, which can be cancelled from the list.
    pub once: bool,
    pub next_ms: Option<u64>,
    /// Since when a tick waits for input.
    pub held_ms: Option<u64>,
    /// When the time it was last due failed, if that is how it ended.
    pub failed_ms: Option<u64>,
    pub note: Option<String>,
}

/// How many characters of a prompt an opened row shows.
const PROMPT: usize = 500;

pub(crate) fn session_schedules(
    kept: &[Schedule],
    projects: &[Project],
    session: &Session,
) -> Vec<SessionSchedule> {
    of_listed(kept, projects, session)
        .into_iter()
        .map(|schedule| {
            let kind = Kind::of(schedule);
            SessionSchedule {
                id: schedule.id.clone(),
                name: schedule.name.clone(),
                kind: kind.label().into(),
                icon: match kind {
                    Kind::Once => ScheduleIcon::Clock,
                    Kind::Tidy => ScheduleIcon::Refresh,
                    Kind::Chat | Kind::Task | Kind::Session => ScheduleIcon::BellUp,
                },
                cadence: schedule.cadence.describe(),
                timezone: schedule.timezone.clone(),
                prompt: schedule.prompt.chars().take(PROMPT).collect(),
                enabled: schedule.enabled,
                once: kind == Kind::Once,
                next_ms: schedule.next_ms,
                held_ms: schedule.held_ms,
                failed_ms: schedule
                    .last
                    .as_ref()
                    .filter(|_| failed(schedule))
                    .map(|run| run.at_ms),
                note: schedule.last.as_ref().and_then(|run| run.note.clone()),
            }
        })
        .collect()
}

pub(crate) fn schedules(kept: &[Schedule], bot: &str) -> Vec<BotSchedule> {
    of_bot(kept, bot)
        .into_iter()
        .map(|(schedule, place)| BotSchedule {
            about: format!(
                "{} · {} · {place}",
                schedule.cadence.describe(),
                schedule.timezone
            ),
            id: schedule.id,
            name: schedule.name,
            enabled: schedule.enabled,
            next_ms: schedule.next_ms,
            last: schedule.last.map(|run| BotScheduleRun {
                due_ms: run.due_ms,
                outcome: run.outcome.word().replace('_', " "),
                tone: tone::run_outcome(run.outcome).into(),
                note: run.note,
            }),
            held_ms: schedule.held_ms,
        })
        .collect()
}

pub(super) fn modes() -> Vec<EditorChoice> {
    MODES
        .into_iter()
        .map(|mode| choice(mode.word().into(), mode_label(mode).into()))
        .collect()
}

pub(super) fn triggers() -> Vec<EditorChoice> {
    TRIGGERS
        .into_iter()
        .map(|word| choice(word.into(), crate::tone::capitalized(word)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::{BotAction, BotAddress};
    use tsumugi_model::{BotScheduleMode, Cadence, RunOutcome, ScheduleRun, ScheduleTarget};
    use tsumugi_protocol::Ask;

    fn address() -> BotAddress {
        BotAddress {
            project: "p".into(),
            bot: "b".into(),
        }
    }

    fn typed() -> BotScheduleDraft {
        BotScheduleDraft {
            name: "Triage".into(),
            prompt: "Look at the open reviews".into(),
            ..new_bot_schedule()
        }
    }

    #[test]
    fn a_bot_can_repeat_at_a_valid_interval() {
        assert!(triggers().iter().any(|choice| choice.id == "every"));
        let mut form = typed();
        assert_eq!(form.every, "30m");
        form.trigger = "every".into();
        form.every = "2h".into();
        assert_eq!(
            form.clone().schedule("b").unwrap().cadence,
            Cadence::Every { minutes: 120 }
        );
        form.every = "4".into();
        assert!(form.schedule("b").is_err());
    }

    #[test]
    fn a_new_schedule_is_asked_for_the_bot_in_the_mode_chosen() {
        for (id, mode) in [
            ("chat", BotScheduleMode::Chat),
            ("task", BotScheduleMode::Task),
        ] {
            let draft = BotScheduleDraft {
                mode: id.into(),
                trigger: "weekly".into(),
                at: "18:30".into(),
                days: "mon,thu".into(),
                ..typed()
            };
            let kept = draft.id.clone();
            let Ok(Ask::SaveSchedule(new)) = BotAction::CreateSchedule { draft }.ask(&address())
            else {
                panic!("a schedule is saved");
            };
            assert_eq!(new.id, kept);
            assert_eq!(new.cadence.describe(), "weekly mon,thu 18:30");
            assert_eq!(
                new.target,
                ScheduleTarget::Bot {
                    bot: "b".into(),
                    mode
                }
            );
        }
    }

    #[test]
    fn a_draft_that_cannot_be_read_is_refused_before_it_is_sent() {
        let refused = |draft| BotAction::CreateSchedule { draft }.ask(&address()).is_err();
        assert!(!refused(typed()));
        assert!(refused(new_bot_schedule()), "it says nothing to do");
        assert!(refused(BotScheduleDraft {
            at: "9am".into(),
            ..typed()
        }));
        assert!(refused(BotScheduleDraft {
            mode: "newer".into(),
            ..typed()
        }));
    }

    #[test]
    fn the_editor_shows_only_the_bots_schedules_with_when_they_run_and_how_the_last_ended() {
        let schedule = |id: &str, target| Schedule {
            id: id.into(),
            number: 1,
            name: "Triage".into(),
            prompt: String::new(),
            dir: Default::default(),
            profile: None,
            timezone: "Asia/Tokyo".into(),
            cadence: Cadence::Daily { hour: 9, minute: 0 },
            target,
            enabled: true,
            grace_minutes: 0,
            next_ms: Some(7),
            last: Some(ScheduleRun {
                due_ms: 3,
                at_ms: 4,
                outcome: RunOutcome::SkippedMissed,
                issue: None,
                note: Some("Asleep".into()),
            }),
            held_ms: None,
        };
        let bot = |bot: &str| ScheduleTarget::Bot {
            bot: bot.into(),
            mode: BotScheduleMode::Task,
        };
        let kept = [
            schedule("mine", bot("b")),
            schedule("other", bot("c")),
            schedule("queue", ScheduleTarget::Queue),
            schedule("tidy", ScheduleTarget::Tidy { bot: "b".into() }),
        ];
        assert_eq!(
            schedules(&kept, "b"),
            [BotSchedule {
                id: "mine".into(),
                name: "Triage".into(),
                about: "daily 09:00 · Asia/Tokyo · Project task".into(),
                enabled: true,
                next_ms: Some(7),
                last: Some(BotScheduleRun {
                    due_ms: 3,
                    outcome: "skipped missed".into(),
                    tone: MobileStatusTone::Attention,
                    note: Some("Asleep".into()),
                }),
                held_ms: None,
            }]
        );
    }

    #[test]
    fn a_home_chat_lists_its_bot_s_tidy_and_wakes_and_not_a_queue() {
        let schedule = |id: &str, cadence, target| Schedule {
            id: id.into(),
            number: 1,
            name: id.into(),
            prompt: String::new(),
            dir: Default::default(),
            profile: None,
            timezone: "UTC".into(),
            cadence,
            target,
            enabled: true,
            grace_minutes: 0,
            next_ms: Some(if id == "wake" { 1 } else { 2 }),
            last: None,
            held_ms: None,
        };
        let daily = Cadence::Daily { hour: 3, minute: 0 };
        let kept = [
            schedule(
                "tidy",
                daily.clone(),
                ScheduleTarget::Tidy { bot: "b".into() },
            ),
            schedule(
                "wake",
                Cadence::once("2027-01-02 09:00").unwrap(),
                ScheduleTarget::Bot {
                    bot: "b".into(),
                    mode: BotScheduleMode::Chat,
                },
            ),
            schedule("queue", daily, ScheduleTarget::Queue),
        ];
        let home = Session {
            home_chat: Some("b".into()),
            ..Session::default()
        };
        let listed: Vec<_> = session_schedules(&kept, &[], &home)
            .into_iter()
            .map(|s| (s.name, s.kind, s.icon, s.once))
            .collect();
        assert_eq!(
            listed,
            [
                ("wake".into(), "Wake once".into(), ScheduleIcon::Clock, true),
                (
                    "tidy".into(),
                    "Memory tidy".into(),
                    ScheduleIcon::Refresh,
                    false
                ),
            ]
        );
        assert!(session_schedules(&kept, &[], &Session::default()).is_empty());
    }

    #[test]
    fn a_draft_starts_with_choices_the_editor_offers() {
        let draft = new_bot_schedule();
        assert_eq!(modes()[0].id, draft.mode);
        assert!(triggers().iter().any(|offered| offered.id == draft.trigger));
        assert_ne!(draft.id, new_bot_schedule().id);
    }
}
