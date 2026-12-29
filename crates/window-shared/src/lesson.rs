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
