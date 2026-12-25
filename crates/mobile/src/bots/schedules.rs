//! A bot's schedules in its editor: what each does and when, and the draft of a
//! new one.

use tsumugi_core::schedules::{Draft, MODES, Owner, TRIGGERS, mode_label, of_bot};
use tsumugi_core::tone;
use tsumugi_model::{NewSchedule, Schedule};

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
    fn a_draft_starts_with_choices_the_editor_offers() {
        let draft = new_bot_schedule();
        assert_eq!(modes()[0].id, draft.mode);
        assert!(triggers().iter().any(|offered| offered.id == draft.trigger));
        assert_ne!(draft.id, new_bot_schedule().id);
    }
}
