//! The lesson candidates Catch Up offers, as the phone lists and settles them.
//! Which places a candidate may go to, and what each is called, are decided
//! here, so the app only shows them.

use tsumugi_model::{Lesson, LessonDestination};
use tsumugi_protocol::Ask;

/// Where an approved lesson is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LessonPlace {
    ProjectResource,
    Obsidian,
    BotMemory,
}

impl From<LessonDestination> for LessonPlace {
    fn from(destination: LessonDestination) -> Self {
        match destination {
            LessonDestination::ProjectResource => Self::ProjectResource,
            LessonDestination::Obsidian => Self::Obsidian,
            LessonDestination::BotMemory => Self::BotMemory,
        }
    }
}

impl From<LessonPlace> for LessonDestination {
    fn from(place: LessonPlace) -> Self {
        match place {
            LessonPlace::ProjectResource => Self::ProjectResource,
            LessonPlace::Obsidian => Self::Obsidian,
            LessonPlace::BotMemory => Self::BotMemory,
        }
    }
}

/// A place a candidate may go to, as the user reads it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LessonPlaceChoice {
    pub place: LessonPlace,
    pub label: String,
}

/// A pending lesson candidate.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LessonEntry {
    pub id: u64,
    pub title: String,
    pub lesson: String,
    /// Where the work host recommends writing it.
    pub place: LessonPlace,
    /// What it came from: `#318 Title · Task report`.
    pub source: String,
    pub at_ms: u64,
    /// Where it may go, the recommended first.
    pub places: Vec<LessonPlaceChoice>,
}

impl From<Lesson> for LessonEntry {
    fn from(lesson: Lesson) -> Self {
        let mut places: Vec<LessonPlaceChoice> = LessonDestination::ALL
            .into_iter()
            .filter(|place| lesson.offers(*place))
            .map(|place| LessonPlaceChoice {
                place: place.into(),
                label: match (place, &lesson.bot_name) {
                    (LessonDestination::BotMemory, Some(bot)) => format!("{bot}'s memory"),
                    _ => place.label().to_owned(),
                },
            })
            .collect();
        places.sort_by_key(|choice| LessonDestination::from(choice.place) != lesson.destination);
        Self {
            id: lesson.id,
            source: format!("{} · {}", lesson.source(), lesson.origin.label()),
            title: lesson.title,
            lesson: lesson.lesson,
            place: lesson.destination.into(),
            at_ms: lesson.at_ms,
            places,
        }
    }
}

/// A candidate as the user approves it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LessonEdit {
    pub title: String,
    pub lesson: String,
    pub place: LessonPlace,
}

/// What settling a candidate came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LessonOutcome {
    /// Written where it was asked, or dismissed: it leaves the list.
    Settled,
    /// The work machine does not settle lessons.
    Unsupported,
    /// The work machine refused it, writing nothing: it stays.
    Refused { why: String },
    /// It could not be asked, or what came of it was lost.
    Failed { why: String },
}

/// The ask that approves `id` as `edit` says, or dismisses it without one.
pub(crate) fn settle_ask(id: u64, edit: Option<LessonEdit>) -> Ask {
    match edit {
        Some(edit) => Ask::ApplyLesson {
            id,
            title: edit.title,
            lesson: edit.lesson,
            destination: edit.place.into(),
        },
        None => Ask::DismissLesson { id },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::LessonOrigin;

    fn lesson(bot: Option<&str>, destination: LessonDestination) -> Lesson {
        Lesson {
            id: 5,
            title: "Run tests through xtask".into(),
            lesson: "Bare cargo test reaches the live socket.".into(),
            destination,
            origin: LessonOrigin::GateRecovery,
            at_ms: 9,
            project: None,
            issue: None,
            number: Some(318),
            task: Some("知見".into()),
            bot: bot.map(|_| "b".into()),
            bot_name: bot.map(Into::into),
        }
    }

    #[test]
    fn a_candidate_offers_its_recommended_place_first_and_a_bots_memory_only_with_a_bot() {
        let entry = LessonEntry::from(lesson(Some("Reviewer"), LessonDestination::BotMemory));
        assert_eq!(entry.source, "#318 知見 · Gate recovery");
        assert_eq!(entry.place, LessonPlace::BotMemory);
        let labels: Vec<_> = entry.places.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Reviewer's memory", "Project memo", "Obsidian"]);
        let alone = LessonEntry::from(lesson(None, LessonDestination::Obsidian));
        let places: Vec<_> = alone.places.iter().map(|c| c.place).collect();
        assert_eq!(
            places,
            [LessonPlace::Obsidian, LessonPlace::ProjectResource]
        );
    }

    #[test]
    fn saving_asks_with_what_was_written_and_dismissing_with_the_id_alone() {
        let edit = LessonEdit {
            title: "T".into(),
            lesson: "W".into(),
            place: LessonPlace::Obsidian,
        };
        assert_eq!(
            settle_ask(5, Some(edit)),
            Ask::ApplyLesson {
                id: 5,
                title: "T".into(),
                lesson: "W".into(),
                destination: LessonDestination::Obsidian,
            }
        );
        assert_eq!(settle_ask(5, None), Ask::DismissLesson { id: 5 });
    }
}
