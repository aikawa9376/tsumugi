//! The timeline as the panel draws it: the trees with their tasks, and a
//! task opened with its history.

use dioxus::prelude::*;
use tsumugi_core::details::{
    Bar, Below, CutLine, Entry, NodeCard, StepLine, SummaryBar, TaskDetail, TaskLine, TreeCard,
    standing_tone, status_label, status_tone,
};
use tsumugi_core::msg::Msg;
use tsumugi_model::time::ago;
use tsumugi_model::timeline::rollup::{Kind, Standing};
use tsumugi_model::timeline::{Status, percent};

use crate::bridge::AppCtx;
use crate::components::{Breadcrumbs, Fact, Facts, ListRow};

/// A bar split by the status of the work, drawn in each status's tone.
#[component]
fn StackBar(bar: Bar, #[props(default)] kind: String) -> Element {
    rsx! {
        div { class: "timeline-bar {kind}",
            for (status , width) in bar.parts() {
                if width > 0.0 {
                    div { class: "timeline-bar-part {status_tone(status)}", style: "width:{width}%" }
                }
            }
        }
    }
}

#[component]
fn Chip(status: Status) -> Element {
    rsx! {
        span { class: "state-badge {status_tone(status)}", "{status_label(status)}" }
    }
}

/// The row standing for the trees not shown, which shows them all.
#[component]
fn MoreRow(hidden: usize, at: usize, selected: bool) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        ListRow {
            kind: "details-link details-more",
            selected,
            onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
            crate::icons::IconView { icon: crate::icons::Icon::Dots, size: 13 }
            span { class: "list-row-name", "Show all" }
            span { class: "details-link-tag", "{hidden} more" }
        }
    }
}

/// The timeline sheet's rows, each with the row it is in the entries.
#[component]
pub(super) fn TimelineRows(
    rows: Vec<(usize, Entry)>,
    selected: Option<usize>,
    now_ms: u64,
) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        div { class: "details-block details-links timeline",
            for (at , entry) in rows.into_iter() {
                match entry {
                    Entry::Completed{count,open}=>rsx!{
                        ListRow {kind:"details-link details-more", selected:selected==Some(at),
                            onclick:move |_|app.dispatch(Msg::DetailsClick(at)),
                            crate::icons::IconView {icon:if open {crate::icons::Icon::ChevronDown} else {crate::icons::Icon::ChevronRight},size:12}
                            span {class:"list-row-name","Completed ({count})"}
                        }
                    },
                    Entry::Tree(card) => rsx! {
                        TreeRow { key: "{card.key}", card, at, selected: selected == Some(at), now_ms }
                    },
                    Entry::Task(line) => rsx! {
                        TaskRow { key: "{line.id}", line, at, selected: selected == Some(at) }
                    },
                    Entry::Below(below) => rsx! {
                        BelowRow { key: "{below.key()}", below, at, selected: selected == Some(at), now_ms }
                    },
                    Entry::More { hidden, .. } => rsx! {
                        MoreRow { key: "more-{at}", hidden, at, selected: selected == Some(at) }
                    },
                    _ => rsx! {},
                }
            }
        }
    }
}

/// A row of the work below the session: its summary bar, a node's card, a
/// task a node's agent recorded, or the count of the finished ones left out.
#[component]
fn BelowRow(below: Below, at: usize, selected: bool, now_ms: u64) -> Element {
    match below {
        Below::Summary(bar) => rsx! {
            SummaryRow { bar, at, selected }
        },
        Below::Node(card) => rsx! {
            NodeRow { card, at, selected, now_ms }
        },
        Below::Step(step) => rsx! {
            StepRow { step, at, selected }
        },
        Below::Cut(cut) => rsx! {
            CutRow { cut, at, selected }
        },
    }
}

/// The left padding of a row `depth` levels below the session shown.
fn indent(depth: usize) -> usize {
    8 + 16 * depth
}

/// A standing's word, in the tone of its state.
#[component]
fn StandingChip(standing: Standing, word: &'static str) -> Element {
    rsx! {
        span { class: "state-badge {standing_tone(standing)}", "{word}" }
    }
}

/// A share completed, from 0 to 100, as a bar and its figure.
#[component]
fn ShareBar(progress: u8, label: String) -> Element {
    let bar = Bar {
        completed: u16::from(progress.min(100)) * 100,
        pending: (100 - u16::from(progress.min(100))) * 100,
        ..Bar::default()
    };
    rsx! {
        div { class: "timeline-tree-bar",
            StackBar { bar }
            span { class: "timeline-share", "{label}" }
        }
    }
}

#[component]
fn SummaryRow(bar: SummaryBar, at: usize, selected: bool) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        ListRow {
            kind: "timeline-summary",
            selected,
            onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
            div { class: "timeline-summary-counts",
                for (standing , n) in bar.counts.iter().copied() {
                    span { key: "{standing:?}", class: "timeline-count {standing_tone(standing)}", title: "{standing.word()}",
                        "{n} {standing.word()}"
                    }
                }
            }
            if let Some(progress) = bar.progress {
                ShareBar { progress, label:"{progress}%" }
            }
        }
    }
}

#[component]
fn NodeRow(card: NodeCard, at: usize, selected: bool, now_ms: u64) -> Element {
    let app = use_context::<AppCtx>();
    let jump = app;
    let kind = if card.marked() {
        format!("timeline-node marked {}", standing_tone(card.standing))
    } else {
        "timeline-node".to_owned()
    };
    let what = match card.kind {
        Kind::Session => "session",
        Kind::Task => "task",
    };
    let mut tag = vec![what.to_owned()];
    tag.extend(card.code.clone());
    tag.extend(card.took(now_ms));
    if card.below > 0 {
        tag.push(format!("{} below", card.below));
    }
    let tag = tag.join(" · ");
    let opens = match (&card.session, card.ended()) {
        (Some(_), _) => Some("Show this session"),
        (None, Some(_)) => Some("Show how this session ended"),
        (None, None) => None,
    };
    rsx! {
        ListRow {
            kind,
            selected,
            style: "padding-left:{indent(card.depth)}px",
            title: if !card.expandable {
                ""
            } else if card.folded {
                "Show what is below it"
            } else {
                "Hide what is below it"
            },
            onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
            div { class: "timeline-tree-head",
                if card.expandable {
                    crate::icons::IconView {
                        icon: if card.folded { crate::icons::Icon::ChevronRight } else { crate::icons::Icon::ChevronDown },
                        size: 12,
                    }
                } else {
                    span { class: "timeline-node-spacer" }
                }
                if let Some(opens) = opens {
                    span {
                        class: "list-row-name timeline-tree-title timeline-node-open",
                        title: "{opens}",
                        onclick: move |e| {
                            e.stop_propagation();
                            jump.dispatch(Msg::DetailsJump(at));
                        },
                        "{card.title}"
                        crate::icons::IconView { icon: crate::icons::Icon::ArrowUpRight, size: 11 }
                    }
                } else {
                    span { class: "list-row-name timeline-tree-title", "{card.title}" }
                }
                StandingChip { standing: card.standing, word: card.word }
            }
            if let Some(progress) = card.progress {
                ShareBar { progress, label:card.label }
            }
            if let Some(current)=&card.current {
                span {class:"timeline-current",title:"{current}","{current}"}
            }
            span { class: "details-link-tag timeline-tree-tag", "{tag}" }
        }
    }
}

#[component]
fn StepRow(step: StepLine, at: usize, selected: bool) -> Element {
    rsx! { TaskRow {line:step.line,at,selected} }
}

#[component]
fn CutRow(cut: CutLine, at: usize, selected: bool) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        ListRow {
            kind: "details-link timeline-cut",
            selected,
            style: "padding-left:{indent(cut.depth) + 18}px",
            onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
            span { class: "list-row-name", "{cut.text()}" }
        }
    }
}

#[component]
fn TreeRow(card: TreeCard, at: usize, selected: bool, now_ms: u64) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        ListRow {
            kind: "timeline-tree",
            selected,
            title: if !card.expandable {""} else if card.folded {
                "Show its tasks"
            } else {
                "Hide its tasks"
            },
            onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
            div { class: "timeline-tree-head",
                if card.expandable {
                crate::icons::IconView {
                    icon: if card.folded { crate::icons::Icon::ChevronRight } else { crate::icons::Icon::ChevronDown },
                    size: 12,
                }
                }
                span { class: "list-row-name timeline-tree-title", "{card.title}" }
                Chip { status: card.status }
            }
            div { class: "timeline-tree-bar",
                StackBar { bar: card.bar }
                span { class: "timeline-share", "{card.label}" }
            }
            if let Some(current)=&card.current {
                span {class:"timeline-current",title:"{current}","{current}"}
            }
            span { class: "details-link-tag timeline-tree-tag", "{card.tag(now_ms)}" }
        }
    }
}

#[component]
fn TaskRow(line: TaskLine, at: usize, selected: bool) -> Element {
    let app = use_context::<AppCtx>();
    let indent = 18 + 14 * line.depth;
    rsx! {
        ListRow {
            kind: "details-link timeline-task",
            selected,
            title: "{line.title}",
            style: "padding-left:{indent}px",
            onclick: move |_| app.dispatch(Msg::DetailsClick(at)),
            span { class: "timeline-mark {status_tone(line.status)}", title: "{status_label(line.status)}", "{line.status.symbol()}" }
            span { class: "list-row-name", "{line.title}" }
            StackBar { bar: line.bar, kind: "small" }
            span { class: "timeline-share", "{line.bar.percent()}" }
        }
    }
}

/// A task opened: what it is for, what came of it, and its history, told
/// at `now_ms`; `on_back` goes back to its tree, as `back_keys` do.
#[component]
pub(super) fn TaskView(
    detail: TaskDetail,
    now_ms: u64,
    back_keys: String,
    on_back: EventHandler<()>,
) -> Element {
    let status = detail.status;
    let task = detail.task;
    rsx! {
        Breadcrumbs {
            title: "Back to the timeline ({back_keys})",
            crumbs: vec![detail.tree.clone(), task.title.clone()],
            onback: move |_| on_back.call(()),
        }
        div { class: "details-block",
            div { class: "timeline-task-head",
                span { class: "details-label timeline-task-title", "{task.title}" }
                Chip { status }
            }
            if let Some(description) = &task.description {
                div { class: "message-text", "{description}" }
            }
            if let Some(note) = &task.note {
                div { class: "timeline-note", "{note}" }
            }
            div { class: "timeline-tree-bar",
                StackBar { bar: detail.bar }
                span { class: "timeline-share", "{detail.bar.percent()}" }
            }
            Facts {
                Fact { label: "Completed", span { class: "details-facts-value", "{detail.bar.percent()}" } }
                Fact { label: "Weight", span { class: "details-facts-value", "{task.weight}" } }
                Fact { label: "Leaf tasks", span { class: "details-facts-value", "{detail.leaves_done} / {detail.leaves}" } }
            }
        }
        div { class: "details-block",
            span { class: "details-label", "History" }
            for (n , r) in detail.history.into_iter().enumerate() {
                div { key: "{n}", class: "timeline-revision",
                    div { class: "timeline-revision-head",
                        span { class: "timeline-mark {status_tone(r.to)}", "{r.to.symbol()}" }
                        span { class: "timeline-revision-status", "{status_label(r.to)}" }
                        span { class: "details-link-tag", "{ago(now_ms.saturating_sub(r.at_ms))}" }
                    }
                    div { class: "timeline-revision-share",
                        if r.from.is_none() {
                            "Added · weight {r.weight}"
                        } else {
                            "{percent(r.before)} → {percent(r.after)} · weight {r.weight}"
                        }
                    }
                    if let Some(description) = &r.description {
                        div { class: "timeline-revision-text", "{description}" }
                    }
                    if let Some(note) = &r.note {
                        div { class: "timeline-revision-text timeline-note", "{note}" }
                    }
                }
            }
        }
    }
}
