//! Where a guided review was left, what changed since it was confirmed and
//! what the comments said where they stood: the strip above the guide that
//! offers to continue, to confirm and to read the changes. It draws what the
//! view state holds and reports what the user chose; it writes nothing.

use dioxus::prelude::*;
use tsumugi_core::review_resume::ResumeView;
use tsumugi_model::review::Freshness;
use tsumugi_model::review_resume::{
    CommentHistory, GoneReason, GuideMention, ResumeState, ReviewPosition, SinceChange, SinceFile,
    SpotNow,
};

use crate::details::changes::DiffRows;

fn reason(reason: GoneReason) -> &'static str {
    match reason {
        GoneReason::GuideReplaced => "The guide was generated again",
        GoneReason::GuideDeleted => "The guide was deleted",
        GoneReason::FileRemoved => "The file you were on is no longer in the change",
    }
}

fn place(position: &ReviewPosition) -> String {
    match &position.path {
        Some(path) => format!("{} · {path}", position.title),
        None => position.title.clone(),
    }
}

fn change(file: &SinceFile) -> &'static str {
    match file.change {
        SinceChange::Added => "Added",
        SinceChange::Changed => "Changed",
        SinceChange::Removed => "Removed",
    }
}

fn spot(entry: &CommentHistory) -> String {
    let anchor = &entry.comment.anchor;
    let side = match anchor.side {
        tsumugi_model::review::Side::Old => "old",
        tsumugi_model::review::Side::New => "new",
    };
    if anchor.start == anchor.end {
        format!("{}:{} ({side})", anchor.path, anchor.start)
    } else {
        format!("{}:{}-{} ({side})", anchor.path, anchor.start, anchor.end)
    }
}

#[component]
pub(crate) fn ResumePanel(
    view: ResumeView,
    /// Take the offer to continue, here or where another device went.
    oncontinue: EventHandler<()>,
    /// Go to a file named by what is to be reviewed again.
    ongo: EventHandler<String>,
    onchanges: EventHandler<bool>,
    onconfirm: EventHandler<()>,
) -> Element {
    let since = view.since().cloned();
    let history: Vec<_> = view.history().cloned().collect();
    let gone = view.gone().cloned();
    rsx! {
        div { class: "resume-panel", role: "region", aria_label: "Review progress",
            if let Some(position) = view.offer() {
                div { class: "resume-row",
                    span { "You left off at {place(position)}" }
                    button { class: "guide-generate", onclick: move |_| oncontinue.call(()), "Continue" }
                }
            }
            if let Some(position) = view.elsewhere() {
                div { class: "resume-row", role: "status",
                    span { "Another device moved on to {place(position)}; your move was not kept" }
                    button { class: "guide-generate", onclick: move |_| oncontinue.call(()), "Continue there" }
                }
            }
            if let Some(ResumeState::Gone { reason: why, previous, re_review, missing }) = gone {
                div { class: "resume-gone", role: "status",
                    strong { "{reason(why)}, so where you left off ({place(&previous)}) no longer stands" }
                    p { "Review these again:" }
                    for section in re_review {
                        div { key: "{section.index}-{section.title}", class: "resume-section",
                            span { "{section.title}" }
                            for path in section.paths {
                                if missing.contains(&path) {
                                    span { key: "{path}", class: "resume-path missing", title: "No longer in the change", "{path} (gone)" }
                                } else {
                                    button { key: "{path}", class: "resume-path",
                                        onclick: { let path = path.clone(); move |_| ongo.call(path.clone()) }, "{path}" }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(text) = view.notice() { div { class: "git-error", role: "status", "{text}" } }
            if let Some(since) = &since {
                div { class: "resume-row",
                    button { class: if view.changes_open() { "on" } else { "" },
                        aria_pressed: view.changes_open(),
                        title: "The files added, changed or removed since you last confirmed",
                        onclick: { let open = !view.changes_open(); move |_| onchanges.call(open) },
                        if since.confirmed_at_ms.is_some() { "Changes since last review ({since.files.len()})" }
                        else { "Changes since last review" }
                    }
                    button { title: "Confirm what the changes list shows as reviewed",
                        onclick: move |_| onconfirm.call(()), "Reviewed up to here" }
                    if since.confirmed_at_ms.is_none() {
                        span { class: "resume-note", "No review point is confirmed yet" }
                    } else if since.files.is_empty() {
                        span { class: "resume-note", "Nothing changed since" }
                    }
                }
                if view.changes_open() {
                    div { class: "resume-changes",
                        for file in since.files.iter() {
                            details { key: "{file.path}", class: "resume-file",
                                summary {
                                    span { class: "resume-kind", "{change(file)}" }
                                    span { class: "resume-name", "{file.path}" }
                                    if file.mention == GuideMention::NotInGuide {
                                        span { class: "resume-flag", title: "The guide does not mention this file", "not in the guide" }
                                    }
                                    if file.history_expired {
                                        span { class: "resume-flag", title: "The lines confirmed were given up; the current diff is shown", "history expired" }
                                    }
                                }
                                DiffRows { lines: file.lines.clone() }
                            }
                        }
                        if since.unchanged > 0 { div { class: "resume-note", "{since.unchanged} files read as when you confirmed" } }
                    }
                }
            }
            if !history.is_empty() {
                details { class: "resume-history",
                    summary { "Comment history ({history.len()})" }
                    for entry in history {
                        div { key: "{entry.comment.id}", class: "resume-comment",
                            div { class: "resume-name",
                                "{spot(&entry)}"
                                if entry.freshness == Freshness::Outdated { span { class: "resume-flag", "outdated" } }
                                if entry.comment.resolved { span { class: "resume-flag", "resolved" } }
                            }
                            div { class: "resume-said", "First: {entry.first_text}" }
                            if entry.first_text != entry.comment.text {
                                div { class: "resume-said", "Now: {entry.comment.text}" }
                            }
                            if !entry.before.is_empty() {
                                div { class: "resume-note", "The lines when it was made" }
                                DiffRows { lines: entry.before.clone() }
                            }
                            match &entry.now {
                                SpotNow::Same { lines } => rsx! {
                                    div { class: "resume-note", "The lines read the same now" }
                                    DiffRows { lines: lines.clone() }
                                },
                                SpotNow::Edited { lines } => rsx! {
                                    div { class: "resume-note", "The same lines read differently now" }
                                    DiffRows { lines: lines.clone() }
                                },
                                SpotNow::Moved { lines } => rsx! {
                                    div { class: "resume-note", "The lines it quoted read so elsewhere; the comment stays here, outdated" }
                                    DiffRows { lines: lines.clone() }
                                },
                                SpotNow::Gone => rsx! { div { class: "resume-note", "The lines are gone" } },
                            }
                        }
                    }
                }
            }
        }
    }
}
