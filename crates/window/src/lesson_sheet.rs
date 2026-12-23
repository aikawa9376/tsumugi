//! A lesson candidate, reworded and sent where the user chooses, or
//! dismissed. The work host writes it; the window only asks.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_model::time::{ago, now_ms};
use tsumugi_model::{EnvironmentId, Lesson, LessonDestination};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, Hue};
use crate::icons::Icon;

#[component]
pub(crate) fn LessonSheet() -> Element {
    let app = use_context::<AppCtx>();
    let shown = app.overlays.read().lesson.clone();
    rsx! {
        if let Some(shown) = shown {
            Sheet { key: "{shown.environment}:{shown.lesson.id}", shown }
        }
    }
}

/// What the work host is asked to approve `lesson` as written, or to
/// dismiss it.
pub(crate) fn settle_ask(
    lesson: &Lesson,
    written: Option<(String, String, LessonDestination)>,
) -> Ask {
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

/// Ask `environment`'s host to settle `lesson`, and drop it once settled:
/// `Err` says why it was not.
pub(crate) async fn settle(
    app: AppCtx,
    environment: EnvironmentId,
    lesson: &Lesson,
    written: Option<(String, String, LessonDestination)>,
) -> Result<(), String> {
    let id = lesson.id;
    let answer = app.ask_in(&environment, settle_ask(lesson, written)).await;
    match answer {
        Answer::Kept { .. } | Answer::Done => {
            app.dispatch(Msg::LessonSettled(environment, id));
            Ok(())
        }
        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
        _ => Err("The work host returned an unexpected reply".into()),
    }
}

/// Where `lesson` may go, as the user reads each place.
pub(crate) fn places(lesson: &Lesson) -> Vec<(LessonDestination, String)> {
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

#[component]
fn Sheet(shown: tsumugi_core::lesson::LessonSheet) -> Element {
    let app = use_context::<AppCtx>();
    let lesson = shown.lesson.clone();
    let mut title = use_signal(|| lesson.title.clone());
    let mut words = use_signal(|| lesson.lesson.clone());
    let mut place = use_signal(|| lesson.destination);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let close = move || app.dispatch(Msg::LessonClose);
    let run = {
        let environment = shown.environment.clone();
        let lesson = lesson.clone();
        move |written: Option<(String, String, LessonDestination)>| {
            let (environment, lesson) = (environment.clone(), lesson.clone());
            busy.set(true);
            error.set(None);
            spawn(async move {
                if let Err(why) = settle(app, environment, &lesson, written).await {
                    error.set(Some(why));
                }
                busy.set(false);
            });
        }
    };
    let save = {
        let mut run = run.clone();
        move |_| run(Some((title(), words(), place())))
    };
    let dismiss = {
        let mut run = run.clone();
        move |_| run(None)
    };
    let field_key = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        if crate::keys::of_field(&event).is_some_and(|key| key.key == "Escape") {
            close();
        }
    };
    let said = format!(
        "{} · {} · {}",
        lesson.source(),
        lesson.origin.label(),
        ago(now_ms().saturating_sub(lesson.at_ms))
    );
    let empty = title().trim().is_empty() || words().trim().is_empty();
    rsx! {
        Dialog { kind: "sheet-dialog lesson-sheet", icon: Icon::Book, hue: Hue::Project, title: "Lesson", escapes: true,
            onclose: move |_| close(),
            div { class: "sheet-body",
                div { class: "form",
                    div { class: "report-said", span { "{said}" } }
                    label { r#for: "lesson-title", "Title" }
                    input { id: "lesson-title", class: "form-field", value: "{title}", disabled: busy(),
                        autofocus: true, onkeydown: field_key, oninput: move |e| title.set(e.value()) }
                    label { r#for: "lesson-words", "Lesson" }
                    textarea { id: "lesson-words", class: "form-field", value: "{words}", disabled: busy(),
                        rows: 4, onkeydown: field_key, oninput: move |e| words.set(e.value()) }
                    label { "Save to" }
                    div { class: "lesson-places", role: "radiogroup",
                        for (each, label) in places(&lesson) {
                            label { class: "lesson-place",
                                input { r#type: "radio", name: "lesson-place", checked: place() == each,
                                    disabled: busy(), onchange: move |_| place.set(each) }
                                " {label}"
                            }
                        }
                    }
                    if let Some(why) = error() {
                        div { class: "catch-up-error", role: "alert", "{why}" }
                    }
                    div { class: "form-actions",
                        Button { disabled: busy(), onclick: dismiss, "Dismiss" }
                        Button { kind: "primary", disabled: busy() || empty, onclick: save, "Save" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::LessonOrigin;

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
