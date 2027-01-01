//! The rows of the schedules of a session or a bot.

use tsumugi_model::time::{ago, now_ms};
use tsumugi_model::{Cadence, EnvironmentId, Schedule};
use tsumugi_protocol::TreeWork;

use crate::details::{Entry, Group};
use crate::icons::Icon;
use crate::schedules::{self, Kind};

/// How many characters of the prompt a row's tip shows.
const PROMPT: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleRow {
    /// The heading it is under: a session's or a bot's schedules.
    pub group: Group,
    pub id: String,
    pub name: String,
    pub tag: String,
    /// When it next runs, while it will.
    pub upcoming: Option<String>,
    pub icon: Icon,
    pub failed: bool,
    pub waiting: bool,
    pub paused: bool,
    /// A one-time wake, which can be cancelled here.
    pub once: bool,
    pub tip: String,
    /// The bot whose sheet it opens, by its project and id; the schedules
    /// sheet opens for one of no bot.
    pub bot: Option<(String, String)>,
}

impl ScheduleRow {
    fn new(group: Group, schedule: &Schedule, w: &TreeWork, now_ms: u64) -> Self {
        let kind = Kind::of(schedule);
        let failed = schedules::failed(schedule);
        let waiting = schedule.held_ms.is_some();
        let next = schedules::next_label(schedule, now_ms);
        let upcoming =
            (schedule.enabled && !waiting && schedule.next_ms.is_some()).then(|| next.clone());
        let tag = match &upcoming {
            Some(upcoming) if failed => format!("failed · {upcoming}"),
            _ => next,
        };
        let mut tip = vec![format!(
            "{} · {} ({})",
            kind.label(),
            schedule.cadence.describe(),
            schedule.timezone
        )];
        if failed && let Some(run) = &schedule.last {
            let mut line = format!("Last {} · failed", ago(now_ms.saturating_sub(run.at_ms)));
            if let Some(note) = &run.note {
                line = format!("{line} · {note}");
            }
            tip.push(line);
        }
        if let Some(held) = schedule.held_ms {
            tip.push(format!(
                "Waiting for input since {}",
                ago(now_ms.saturating_sub(held))
            ));
        }
        if !schedule.prompt.is_empty() {
            tip.push(schedule.prompt.chars().take(PROMPT).collect());
        }
        let bot = schedules::bot_of(schedule).and_then(|id| {
            w.projects
                .iter()
                .find(|p| p.bots.iter().any(|b| b.id == id))
                .map(|p| (p.id.clone(), id.to_owned()))
        });
        Self {
            group,
            id: schedule.id.clone(),
            name: schedule.name.clone(),
            tag,
            upcoming,
            icon: match kind {
                Kind::Once => Icon::Clock,
                Kind::Tidy => Icon::Refresh,
                Kind::Chat | Kind::Task | Kind::Session => Icon::BellUp,
            },
            failed,
            waiting,
            paused: !schedule.enabled,
            once: matches!(schedule.cadence, Cadence::Once { .. }),
            tip: tip.join("\n"),
            bot,
        }
    }

    /// The class that colours its icon; empty for the panel's own colour.
    pub fn tone(&self) -> &'static str {
        match () {
            () if self.failed => "state-glyph fail",
            () if self.waiting => "state-glyph wait",
            () if self.paused => "state-glyph idle",
            () => "",
        }
    }

    /// The question asked before it is cancelled, when it can be.
    pub fn cancel(&self, environment: &EnvironmentId) -> Option<crate::overlay::confirm::Ask> {
        self.once.then(|| crate::overlay::confirm::Ask::CancelWake {
            environment: environment.clone(),
            id: self.id.clone(),
            name: self.name.clone(),
        })
    }
}

fn rows(group: Group, found: Vec<&Schedule>, w: &TreeWork) -> Vec<Entry> {
    let now = now_ms();
    found
        .into_iter()
        .map(|s| Entry::Schedule(Box::new(ScheduleRow::new(group, s, w, now))))
        .collect()
}

pub(crate) fn bot_schedule_rows(w: &TreeWork, bot: &str) -> Vec<Entry> {
    rows(
        Group::BotSchedules,
        schedules::of_session(&w.schedules, None, Some(bot)),
        w,
    )
}

/// The rows of the session by the id `session`, a bot's Home Chat listing the
/// bot's with its own.
pub(crate) fn session_schedule_rows(w: &TreeWork, session: &str) -> Vec<Entry> {
    let Some(session) = w.sessions().iter().find(|s| s.id == session) else {
        return Vec::new();
    };
    rows(
        Group::Schedules,
        schedules::of_listed(&w.schedules, &w.projects, session),
        w,
    )
}

/// What the rows come to, what is wrong said first.
pub(crate) fn schedules_summary(rows: &[Entry]) -> String {
    let rows: Vec<&ScheduleRow> = rows
        .iter()
        .filter_map(|e| match e {
            Entry::Schedule(row) => Some(&**row),
            _ => None,
        })
        .collect();
    let count = |f: fn(&ScheduleRow) -> bool| rows.iter().filter(|r| f(r)).count();
    let mut said = format!("Schedules · {}", rows.len());
    let (failed, waiting) = (count(|r| r.failed), count(|r| r.waiting));
    if failed > 0 {
        said = format!("{said} · {failed} failed");
    } else if waiting > 0 {
        said = format!("{said} · {waiting} waiting");
    } else if let Some(next) = rows.iter().find_map(|r| r.upcoming.as_ref()) {
        said = format!("{said} · {next}");
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::{RunOutcome, ScheduleRun, ScheduleTarget};

    fn kept(id: &str, cadence: Cadence) -> Schedule {
        Schedule {
            id: id.into(),
            number: 1,
            name: id.into(),
            prompt: "x".repeat(200),
            dir: "/r".into(),
            profile: None,
            timezone: "UTC".into(),
            cadence,
            target: ScheduleTarget::Tidy { bot: "b".into() },
            enabled: true,
            grace_minutes: 0,
            next_ms: Some(now_ms() + 14 * 60_000 + 30_000),
            last: None,
            held_ms: None,
        }
    }

    fn listed(schedules: Vec<Schedule>) -> Vec<Entry> {
        let w = TreeWork {
            schedules,
            ..TreeWork::default()
        };
        bot_schedule_rows(&w, "b")
    }

    #[test]
    fn only_a_one_time_wake_can_be_cancelled() {
        let rows = listed(vec![
            kept("daily", Cadence::Daily { hour: 9, minute: 0 }),
            kept("wake", Cadence::once("2027-01-02 09:00").unwrap()),
        ]);
        let cancellable: Vec<_> = rows
            .iter()
            .filter_map(|e| match e {
                Entry::Schedule(row) => Some((
                    row.name.as_str(),
                    row.cancel(&EnvironmentId::default()).is_some(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(cancellable, [("daily", false), ("wake", true)]);
    }

    #[test]
    fn the_summary_says_what_is_wrong_before_what_is_next() {
        let daily = || kept("a", Cadence::Daily { hour: 9, minute: 0 });
        assert_eq!(
            schedules_summary(&listed(vec![daily()])),
            "Schedules · 1 · next in 14 min"
        );
        let held = Schedule {
            held_ms: Some(1),
            ..daily()
        };
        assert_eq!(
            schedules_summary(&listed(vec![daily(), held.clone()])),
            "Schedules · 2 · 1 waiting"
        );
        let failed = Schedule {
            last: Some(ScheduleRun {
                due_ms: 1,
                at_ms: 1,
                outcome: RunOutcome::Failed,
                issue: None,
                note: None,
            }),
            ..daily()
        };
        assert_eq!(
            schedules_summary(&listed(vec![held, failed])),
            "Schedules · 2 · 1 failed"
        );
        assert!(listed(Vec::new()).is_empty());
    }
}
