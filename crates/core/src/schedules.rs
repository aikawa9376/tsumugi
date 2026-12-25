//! The form that makes a schedule and the schedules of a bot, as the window and
//! the phone both show them.

use tsumugi_model::{BotScheduleMode, Cadence, NewSchedule, Schedule, ScheduleTarget, SessionId};

/// What the schedules a form makes are for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    /// The local issues of this working directory.
    Directory(String),
    /// Keep the selection even if the session disappears from the listing.
    Session { code: String, running: bool },
    /// The bot of this id.
    Bot(String),
}

/// What is typed into the form that makes a schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub trigger: String,
    pub every: String,
    pub at: String,
    pub days: String,
    pub zone: String,
    pub mode: BotScheduleMode,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            id: SessionId::new().to_string(),
            name: String::new(),
            prompt: String::new(),
            trigger: "daily".to_owned(),
            every: "30m".into(),
            at: "09:00".to_owned(),
            days: String::new(),
            zone: String::new(),
            mode: BotScheduleMode::default(),
        }
    }
}

impl Draft {
    /// The draft for the schedule after this one, which keeps when it runs.
    pub fn next(self) -> Self {
        Self {
            id: SessionId::new().to_string(),
            name: String::new(),
            prompt: String::new(),
            ..self
        }
    }

    pub fn is_ready(&self, owner: &Owner) -> bool {
        let placed = match owner {
            Owner::Directory(dir) => !dir.trim().is_empty(),
            Owner::Session { code, running } => *running && !code.trim().is_empty(),
            Owner::Bot(_) => true,
        };
        let written = |text: &str| !text.trim().is_empty();
        let timed = match self.trigger.as_str() {
            "every" => written(&self.every),
            "weekly" => written(&self.at) && written(&self.days),
            _ => written(&self.at),
        };
        placed && timed && written(&self.name) && written(&self.prompt)
    }

    pub fn schedule(&self, owner: &Owner) -> Result<NewSchedule, String> {
        let (dir, target) = match owner {
            Owner::Directory(dir) => (dir.clone(), ScheduleTarget::Queue),
            Owner::Session { code, running } => {
                if code.trim().is_empty() {
                    return Err("Choose a running session".into());
                }
                if !running {
                    return Err(format!(
                        "Session {code} is no longer running. Choose another destination."
                    ));
                }
                (
                    String::new(),
                    ScheduleTarget::Session { code: code.clone() },
                )
            }
            Owner::Bot(bot) => (
                String::new(),
                ScheduleTarget::Bot {
                    bot: bot.clone(),
                    mode: self.mode,
                },
            ),
        };
        let time = if self.trigger == "every" {
            &self.every
        } else {
            &self.at
        };
        Ok(NewSchedule {
            id: self.id.clone(),
            name: self.name.clone(),
            prompt: self.prompt.clone(),
            dir: dir.into(),
            profile: None,
            timezone: self.zone.trim().to_owned(),
            cadence: Cadence::compose(&self.trigger, time, &self.days)?,
            target,
            grace_minutes: tsumugi_model::DEFAULT_GRACE_MINUTES,
        })
    }
}

/// How often a form offers to run a schedule, in the words
/// [`Cadence::compose`] reads.
pub const TRIGGERS: [&str; 5] = ["hourly", "daily", "weekdays", "weekly", "every"];

/// Where a form offers a bot to do the work, the usual first.
pub const MODES: [BotScheduleMode; 2] = [BotScheduleMode::Chat, BotScheduleMode::Task];

/// The schedules that wake `bot` or queue a task for it, each with where it
/// does the work.
pub fn of_bot(schedules: &[Schedule], bot: &str) -> Vec<(Schedule, String)> {
    schedules
        .iter()
        .filter_map(|schedule| {
            let mode = schedule.target.bot_mode(bot)?;
            Some((schedule.clone(), mode_label(mode).to_owned()))
        })
        .collect()
}

pub fn mode_label(mode: BotScheduleMode) -> &'static str {
    match mode {
        BotScheduleMode::Chat => "Home Chat",
        BotScheduleMode::Task => "Project task",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft {
            name: "Triage".into(),
            prompt: "Look at the open reviews".into(),
            ..Draft::default()
        }
    }

    fn kept(id: &str, target: ScheduleTarget) -> Schedule {
        Schedule {
            id: id.into(),
            number: 1,
            name: id.into(),
            prompt: String::new(),
            dir: "/r".into(),
            profile: None,
            timezone: "UTC".into(),
            cadence: Cadence::Daily { hour: 9, minute: 0 },
            target,
            enabled: false,
            grace_minutes: 0,
            next_ms: None,
            last: None,
            held_ms: None,
        }
    }

    #[test]
    fn an_interval_can_wake_only_a_running_session_without_a_directory() {
        let form = Draft {
            trigger: "every".into(),
            at: "invalid".into(),
            days: "invalid".into(),
            ..draft()
        };
        let owner = |code: &str, running| Owner::Session {
            code: code.into(),
            running,
        };
        let new = form.schedule(&owner("abcd", true)).unwrap();
        assert_eq!(new.cadence, Cadence::Every { minutes: 30 });
        assert_eq!(
            new.target,
            ScheduleTarget::Session {
                code: "abcd".into()
            }
        );
        assert_eq!(tsumugi_model::refuse_schedule(&new), None);
        assert!(new.dir.as_os_str().is_empty() && new.profile.is_none());
        assert!(form.schedule(&owner(" ", true)).is_err());
        assert!(
            form.schedule(&owner("abcd", false))
                .unwrap_err()
                .contains("no longer running")
        );
    }

    #[test]
    fn the_form_makes_a_schedule_for_the_bot_in_its_home_chat_or_as_a_project_task() {
        let owner = Owner::Bot("b".into());
        assert!(draft().is_ready(&owner));
        for mode in MODES {
            let new = Draft { mode, ..draft() }.schedule(&owner).unwrap();
            assert_eq!(
                new.target,
                ScheduleTarget::Bot {
                    bot: "b".into(),
                    mode
                }
            );
            assert!(new.dir.as_os_str().is_empty(), "the bot has the location");
            assert_eq!(tsumugi_model::refuse_schedule(&new), None);
        }
    }

    #[test]
    fn the_form_of_the_issue_sheet_queues_in_its_directory_whatever_the_mode() {
        let owner = Owner::Directory("/r".into());
        let new = Draft {
            mode: BotScheduleMode::Task,
            ..draft()
        }
        .schedule(&owner)
        .unwrap();
        assert_eq!(new.target, ScheduleTarget::Queue);
        assert_eq!(new.dir, std::path::Path::new("/r"));
        assert!(!draft().is_ready(&Owner::Directory(" ".into())));
    }

    #[test]
    fn a_time_or_day_that_cannot_be_read_makes_no_schedule_in_either_sheet() {
        for owner in [Owner::Directory("/r".into()), Owner::Bot("b".into())] {
            let at = Draft {
                at: "9 o'clock".into(),
                ..draft()
            };
            assert!(at.schedule(&owner).is_err());
            let days = Draft {
                trigger: "weekly".into(),
                days: "someday".into(),
                ..draft()
            };
            assert!(days.schedule(&owner).is_err());
        }
    }

    #[test]
    fn a_form_missing_what_it_needs_or_naming_a_stopped_session_is_not_ready() {
        let owner = Owner::Bot("b".into());
        let session = |running| Owner::Session {
            code: "abcd".into(),
            running,
        };
        assert!(draft().is_ready(&session(true)));
        assert!(!draft().is_ready(&session(false)));
        let timed = |trigger: &str, every: &str, at: &str, days: &str| {
            Draft {
                trigger: trigger.into(),
                every: every.into(),
                at: at.into(),
                days: days.into(),
                ..draft()
            }
            .is_ready(&owner)
        };
        assert!(timed("weekly", "", "09:00", "mon"));
        assert!(!timed("weekly", "30m", "09:00", " "));
        assert!(!timed("weekly", "30m", "", "mon"));
        assert!(timed("every", "30m", "", ""));
        assert!(!timed("every", " ", "09:00", "mon"));
        for trigger in ["hourly", "daily", "weekdays"] {
            assert!(timed(trigger, "", "09:00", ""), "{trigger}");
            assert!(!timed(trigger, "30m", " ", "mon"), "{trigger}");
        }
    }

    #[test]
    fn a_bots_sheet_lists_only_the_schedules_that_give_that_bot_work() {
        let bot = |bot: &str, mode| ScheduleTarget::Bot {
            bot: bot.into(),
            mode,
        };
        let all = [
            kept("queue", ScheduleTarget::Queue),
            kept("chat", bot("b", BotScheduleMode::Chat)),
            kept("other", bot("c", BotScheduleMode::Chat)),
            kept("tidy", ScheduleTarget::Tidy { bot: "b".into() }),
            kept("task", bot("b", BotScheduleMode::Task)),
        ];
        let listed: Vec<_> = of_bot(&all, "b")
            .into_iter()
            .map(|(schedule, place)| (schedule.id, place))
            .collect();
        assert_eq!(
            listed,
            [
                ("chat".to_owned(), "Home Chat".to_owned()),
                ("task".to_owned(), "Project task".to_owned())
            ]
        );
    }

    #[test]
    fn the_next_draft_is_another_schedule_that_keeps_when_it_runs() {
        let first = Draft {
            at: "18:30".into(),
            ..draft()
        };
        let next = first.clone().next();
        assert_ne!(next.id, first.id);
        assert_eq!((next.name.as_str(), next.prompt.as_str()), ("", ""));
        assert_eq!(next.at, "18:30");
    }
}
