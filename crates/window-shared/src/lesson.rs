//! What settling a lesson candidate asks, and where it may go, for either
//! window.
use tsumugi_model::{Lesson, LessonDestination};
use tsumugi_protocol::Ask;

/// What the work host is asked to approve `lesson` as written, or to
/// dismiss it.
pub fn settle_ask(lesson: &Lesson, written: Option<(String, String, LessonDestination)>) -> Ask {
    match written {
        Some((title, words, destination)) => Ask::ApplyLesson {
            id: lesson.id,
            title,
            lesson: words,
            destination,
        },
        None => Ask::DismissLesson { id: lesson.id },
    }
}

/// Where `lesson` may go, as the user reads each place.
pub fn places(lesson: &Lesson) -> Vec<(LessonDestination, String)> {
    LessonDestination::ALL
        .into_iter()
        .filter(|place| lesson.offers(*place))
        .map(|place| {
            let label = match (place, &lesson.bot_name) {
                (LessonDestination::BotMemory, Some(bot)) => format!("{bot}'s memory"),
                _ => place.label().to_owned(),
            };
            (place, label)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::LessonOrigin;
    use tsumugi_protocol::Ask;

    fn lesson(bot: Option<&str>) -> Lesson {
        Lesson {
            id: 5,
            title: "t".into(),
            lesson: "l".into(),
            destination: LessonDestination::ProjectResource,
            origin: LessonOrigin::TaskReport,
            at_ms: 0,
            project: None,
            issue: None,
            number: None,
            task: None,
            bot: bot.map(|_| "b".into()),
            bot_name: bot.map(Into::into),
        }
    }

    #[test]
    fn a_bots_memory_is_offered_by_its_name_only_for_a_task_with_a_bot() {
        let places_of = |lesson: &Lesson| {
            places(lesson)
                .into_iter()
                .map(|(_, label)| label)
                .collect::<Vec<_>>()
        };
        assert_eq!(places_of(&lesson(None)), ["Project memo", "Obsidian"]);
        assert_eq!(
            places_of(&lesson(Some("Reviewer"))),
            ["Project memo", "Obsidian", "Reviewer's memory"]
        );
    }

    #[test]
    fn saving_asks_with_what_was_written_and_dismissing_with_the_id_alone() {
        let lesson = lesson(None);
        assert_eq!(
            settle_ask(
                &lesson,
                Some(("T".into(), "W".into(), LessonDestination::Obsidian))
            ),
            Ask::ApplyLesson {
                id: 5,
                title: "T".into(),
                lesson: "W".into(),
                destination: LessonDestination::Obsidian,
            }
        );
        assert_eq!(settle_ask(&lesson, None), Ask::DismissLesson { id: 5 });
    }
}
