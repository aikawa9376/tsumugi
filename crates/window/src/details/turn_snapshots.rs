//! The recorded turns of the session in the Code tab.

use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_model::repository::{Rev, Spot};
use tsumugi_model::time::ago;
use tsumugi_model::{EnvironmentId, Session, State};
use tsumugi_protocol::{Answer, Ask, TurnSnapshot, TurnSnapshotKind, TurnSnapshotsRead};

use crate::bridge::AppCtx;
use crate::components::ListRow;

fn comparison(from: Option<&TurnSnapshot>, to: Option<&TurnSnapshot>) -> Option<Spot> {
    let (from, to) = (from?, to?);
    (from.number != to.number)
        .then(|| Spot::Files(Rev::Range(from.commit.clone(), to.commit.clone())))
}

fn title(point: &TurnSnapshot) -> String {
    match point.kind {
        TurnSnapshotKind::Start => "Before the first turn".into(),
        TurnSnapshotKind::Turn => format!("Turn snapshot {}", point.number),
        TurnSnapshotKind::BeforeRewind => format!("Before rewind ({})", point.number),
    }
}

#[component]
pub(super) fn SnapshotList(
    session: Session,
    read: TurnSnapshotsRead,
    environment: EnvironmentId,
    now_ms: u64,
    selected: bool,
    on_open: EventHandler<()>,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut from = use_signal(|| None::<u64>);
    let mut to = use_signal(|| None::<u64>);
    let mut confirm = use_signal(|| None::<u64>);
    let mut busy = use_signal(|| false);
    let mut feedback = use_signal(|| None::<String>);
    let chosen = |number| {
        read.snapshots
            .iter()
            .find(|point| Some(point.number) == number)
    };
    let target = chosen(to()).or_else(|| read.snapshots.last());
    let source = chosen(from()).or_else(|| read.snapshots.iter().rev().nth(1));
    let compare = comparison(source, target);
    let number = target.map_or(0, |point| point.number);
    let disabled = busy() || !matches!(session.state, State::Idle | State::Done | State::Failed);
    let display = |point: &TurnSnapshot| {
        format!(
            "{} · {}",
            title(point),
            ago(now_ms.saturating_sub(point.at_ms))
        )
    };
    let open = {
        let (environment, worktree) = (environment.clone(), read.worktree.clone());
        move |_| {
            if let Some(spot) = compare.clone() {
                app.dispatch(Msg::OpenDiff {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    spot,
                    neovim: false,
                    line: None,
                });
            }
        }
    };
    let mut request = move |number| {
        let asked = app.ask_in(
            &environment,
            Ask::RewindTurn {
                session: session.id.clone(),
                worktree: read.worktree.clone(),
                number,
            },
        );
        confirm.set(None);
        busy.set(true);
        feedback.set(None);
        spawn(async move {
            let text = match asked.await {
                Answer::Done => "Turn snapshot applied.".into(),
                Answer::Failed { text } | Answer::Unconfirmed { text } => text,
                _ => "The work host did not answer the rewind request".into(),
            };
            feedback.set(Some(text));
            busy.set(false);
        });
    };

    rsx! {
        section { class: "details-block turn-snapshots", aria_label: "Turn snapshots",
            if let (Some(source), Some(target)) = (source, target) {
                ListRow {
                    selected,
                    onclick: move |_| on_open.call(()),
                    span { class: "list-row-name", "Turn snapshots" }
                }
                label {
                    span { "Compare from" }
                    select {
                        class: "adding-input",
                        onchange: move |evt| from.set(evt.value().parse().ok()),
                        for point in read.snapshots.iter().rev() {
                            option { key: "{point.number}", selected: point.number == source.number, value: "{point.number}", "{display(point)}" }
                        }
                    }
                }
                label {
                    span { "Compare to or rewind to" }
                    select {
                        class: "adding-input snapshot-target",
                        size: read.snapshots.len().min(5),
                        onchange: move |evt| {
                            to.set(evt.value().parse().ok());
                            confirm.set(None);
                        },
                        for point in read.snapshots.iter().rev() {
                            option { key: "{point.number}", selected: point.number == number, value: "{point.number}", "{display(point)}" }
                        }
                    }
                }
                if confirm() == Some(number) {
                    p { "Restore the files from {title(target)}? Your current files will be saved as a snapshot." }
                    div { class: "turn-snapshot-actions",
                        button {
                            class: "button",
                            onmounted: |e| async move { let _ = e.data().set_focus(true).await; },
                            onclick: move |_| {
                                confirm.set(None);
                                document::eval("document.querySelector('.details-scroll .snapshot-target')?.focus()");
                            },
                            "Cancel"
                        }
                        button { class: "button danger", disabled, onclick: move |_| { request(number); }, "Confirm rewind" }
                    }
                } else {
                    div { class: "turn-snapshot-actions",
                        button { class: "button", disabled: source.number == number, onclick: open, "Compare" }
                        button {
                            class: "button",
                            disabled,
                            title: if disabled && !busy() { "Wait for the agent to finish its turn" } else { "Rewind to the selected snapshot" },
                            onclick: move |_| confirm.set(Some(number)),
                            "Rewind"
                        }
                    }
                }
            } else {
                div { class: "details-label", "Turn snapshots" }
                span { class: "details-facts-key", "No turn snapshots yet" }
            }
            div { role: "status",
                if busy() {
                    "Rewinding worktree…"
                } else if let Some(text) = feedback() {
                    "{text}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
