//! What an ended session was, did and said, read over the window.
use dioxus::prelude::*;
use tsumugi_core::ended::{AiSummary, EndedSheet as Shown, Read, issue};
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::hints;
use tsumugi_core::tone;
use tsumugi_core::viewers::Scroll;
use tsumugi_model::Speaker;
use tsumugi_model::ended::{EndedSession, Resumable};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, Fact, Facts, KeyHint};
use crate::icons::Icon;

pub(crate) fn scroll(scroll: Scroll) {
    let by = match scroll {
        Scroll::Lines(n) => format!("{n} * 40"),
        Scroll::HalfPages(n) => format!("{n} * b.clientHeight / 2"),
        Scroll::Top => "-b.scrollHeight".into(),
        Scroll::Bottom => "b.scrollHeight".into(),
    };
    document::eval(&format!(
        "const b = document.querySelector('.ended-sheet .sheet-body'); if (b) b.scrollBy(0, {by});"
    ));
}

#[component]
pub(crate) fn EndedSheet() -> Element {
    let app = use_context::<AppCtx>();
    let shown = app.overlays.read().ended.clone();
    rsx! {
        if let Some(shown) = shown {
            Sheet { key: "{shown.environment}:{shown.code}", shown }
        }
    }
}

#[component]
fn Sheet(shown: Shown) -> Element {
    let app = use_context::<AppCtx>();
    let title = match shown.told() {
        Some(session) => session.name.clone(),
        None => format!("Session {}", shown.code),
    };
    let chooses = match &shown.read {
        Read::Failed(_) => Some("try again"),
        _ if shown.can_resume() => Some("resume"),
        _ => None,
    };
    let hints = hints::ended(&app.chrome.read().keymap, chooses);
    let leads = issue(&shown, &app.hosts.read()).map(|issue| (issue.number, issue.title.clone()));
    rsx! {
        Dialog { kind: "sheet-dialog ended-sheet", icon: Icon::Clock, title, escapes: true,
            onclose: move |_| app.dispatch(Msg::EndedClose),
            div { class: "sheet-body",
                match shown.read.clone() {
                    Read::Asked => rsx! { div { class: "viewer-empty", "Reading what is kept of it…" } },
                    Read::Failed(why) => rsx! {
                        div { class: "viewer-empty", role: "alert",
                            "{why} "
                            Button { onclick: move |_| app.dispatch(Msg::EndedRetry), "Try again" }
                        }
                    },
                    Read::Told(session) => rsx! {
                        Written { ai: shown.ai.clone() }
                        Told { session: *session }
                    },
                }
            }
            if let Some(session) = shown.told() {
                div { class: "dialog-actions ended-actions",
                    if let Resumable::Refused { why } = &session.resume {
                        span { class: "ended-refused", "Cannot be resumed. {why}" }
                    }
                    if let Some((number, title)) = leads {
                        Button { title: "{title}", onclick: move |_| app.dispatch(Msg::EndedIssue), "Open issue #{number}" }
                    }
                    if shown.can_summarize() && !matches!(shown.ai, AiSummary::Written(_)) {
                        Button {
                            disabled: shown.ai == AiSummary::Writing,
                            onclick: move |_| app.dispatch(Msg::EndedSummarize),
                            if shown.ai == AiSummary::Writing { "Summarizing…" } else { "Summarize with AI" }
                        }
                    }
                    if shown.can_resume() {
                        Button { kind: "primary", onclick: move |_| app.dispatch(Msg::EndedResume), "Resume" }
                    }
                }
            }
            div { class: "keys-help-footer",
                for hint in hints {
                    KeyHint { key: "{hint.keys}", keys: hint.keys.clone(), does: hint.does }
                }
            }
        }
    }
}

/// What a model wrote of the session, above its record.
#[component]
fn Written(ai: AiSummary) -> Element {
    rsx! {
        match ai {
            AiSummary::None => rsx! {},
            AiSummary::Writing => rsx! {
                div { class: "ended-part ended-ai",
                    span { class: "details-label", "AI summary" }
                    div { class: "viewer-empty", "Summarizing what it did…" }
                }
            },
            AiSummary::Written(text) => rsx! {
                div { class: "ended-part ended-ai",
                    span { class: "details-label", "AI summary" }
                    div { class: "ended-words", "{text}" }
                }
            },
            AiSummary::Failed(why) => rsx! {
                div { class: "ended-part ended-ai", role: "alert",
                    span { class: "details-label", "AI summary" }
                    div { class: "ended-refused", "Could not summarize it. {why}" }
                }
            },
        }
    }
}

#[component]
fn Told(session: EndedSession) -> Element {
    let steps = session.steps();
    let end = session.end;
    use_effect(move || {
        document::eval(
            "document.querySelectorAll('.ended-sheet time[data-ms]').forEach(t => {
                const at = new Date(Number(t.dataset.ms));
                if (!isNaN(at)) t.textContent = at.toLocaleString();
            });",
        );
    });
    rsx! {
        div { class: "ended-said",
            span { class: "state-badge {tone::end(end).class()}", "{end.word()}" }
            span { "{session.code} · {session.line()}" }
        }
        if let Some(report) = &session.report {
            div { class: "ended-part",
                span { class: "details-label", "Report" }
                div { class: "ended-words", "{report.summary}" }
                if !report.files.is_empty() {
                    ul { class: "ended-files",
                        for file in &report.files {
                            li { key: "{file}", "{file}" }
                        }
                    }
                }
            }
        }
        Facts {
            Fact { label: "Directory", span { class: "details-facts-value", "{session.cwd.display()}" } }
            Fact { label: "Started", span { class: "details-facts-value", time { "data-ms": "{session.started_ms}" } } }
            if let Some(ended) = session.ended_ms {
                Fact { label: "Ended", span { class: "details-facts-value", time { "data-ms": "{ended}" } } }
            }
        }
        if !steps.is_empty() {
            div { class: "ended-part",
                span { class: "details-label", "Timeline" }
                for (at, step) in steps.into_iter().enumerate() {
                    div { key: "{at}", class: "ended-step", style: "padding-left:{16 * step.depth}px",
                        span { class: "timeline-mark {tone::task_status(step.status).class()}", "{step.symbol}" }
                        span { "{step.title}" }
                    }
                }
            }
        }
        if let Some(tail) = &session.exit_tail {
            div { class: "ended-part",
                span { class: "details-label", "Last on its screen" }
                pre { class: "ended-tail", "{tail}" }
            }
        }
        if let Some(preview) = &session.preview {
            div { class: "ended-part",
                span { class: "details-label", "Conversation" }
                if !preview.first.is_empty() {
                    Turn { who: "First prompt", text: preview.first.clone() }
                }
                for (at, turn) in preview.recent.iter().enumerate() {
                    Turn { key: "{at}",
                        who: match turn.speaker { Speaker::User => "You", Speaker::Agent => "Agent" },
                        text: turn.text.clone(),
                    }
                }
            }
        }
    }
}

#[component]
fn Turn(who: String, text: String) -> Element {
    rsx! {
        div { class: "ended-turn",
            span { class: "ended-who", "{who}" }
            div { class: "ended-words", "{text}" }
        }
    }
}
