//! The team feedback waiting for the user on a pull request.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use tsumugi_core::host::{Hosts, Link};
use tsumugi_core::msg::Msg;
use tsumugi_model::EnvironmentId;
use tsumugi_model::github::PullKey;
use tsumugi_protocol::{
    Answer, Ask, PULL_REQUEST_COMMENTS, PullRequestComment, PullRequestCommentDelivery,
    PullRequestCommentKind, PullRequestCommentSelection, PullRequestCommentSide,
    PullRequestCommentsDraft, WorkSnapshot,
};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog};

pub(crate) fn supported(hosts: &Hosts, environment: &EnvironmentId) -> bool {
    matches!(hosts.get(environment).map(|host| &host.link),
        Some(Link::Ready { version }) if *version >= PULL_REQUEST_COMMENTS)
}

pub(crate) fn inbox_mark(
    work: Option<&WorkSnapshot>,
    repository: &str,
    number: u64,
) -> Option<String> {
    let row = work?.pull_request_inbox.iter().find(|row| {
        row.pull.key.number == number && row.pull.key.repository.eq_ignore_ascii_case(repository)
    })?;
    if !row.failed_checks.is_empty() {
        return Some(format!("CI failed · {}", row.failed_checks.join(", ")));
    }
    match (row.pending, row.draft_ready) {
        (0, false) => None,
        (0, true) => Some("Draft ready".into()),
        (1, _) => Some("1 new comment".into()),
        (count, _) => Some(format!("{count} new comments")),
    }
}

#[derive(Default)]
struct Inbox {
    pending: Vec<PullRequestComment>,
    draft: Option<PullRequestCommentsDraft>,
    stale: bool,
    send_unavailable: Option<String>,
}

async fn read_inbox(
    app: AppCtx,
    environment: &EnvironmentId,
    pull: &PullKey,
    mut inbox: Signal<Option<Inbox>>,
    mut chosen: Signal<BTreeMap<String, String>>,
) -> Result<(), String> {
    match app
        .ask_in(
            environment,
            Ask::ReadPullRequestComments { pull: pull.clone() },
        )
        .await
    {
        Answer::PullRequestComments {
            pending,
            draft,
            stale,
            send_unavailable,
            ..
        } => {
            chosen.write().retain(|id, revision| {
                pending
                    .iter()
                    .any(|entry| &entry.id == id && &entry.revision == revision)
            });
            inbox.set(Some(Inbox {
                pending,
                draft,
                stale,
                send_unavailable,
            }));
            Ok(())
        }
        Answer::Failed { text } => Err(text),
        _ => Err("The work host did not return review comments".into()),
    }
}

fn selected_revisions<'a>(
    selected: &BTreeMap<String, String>,
    current: impl Iterator<Item = (&'a str, &'a str)>,
) -> Vec<PullRequestCommentSelection> {
    current
        .filter(|(id, revision)| selected.get(*id).is_some_and(|value| value == revision))
        .map(|(id, revision)| PullRequestCommentSelection {
            id: id.into(),
            revision: revision.into(),
        })
        .collect()
}

#[component]
pub(crate) fn ReviewComments(
    environment: EnvironmentId,
    pull: PullKey,
    close: EventHandler<()>,
) -> Element {
    let app = use_context::<AppCtx>();
    let inbox = use_signal(|| None::<Inbox>);
    let mut chosen = use_signal(BTreeMap::<String, String>::new);
    let mut busy = use_signal(|| true);
    let mut problem = use_signal(|| None::<String>);
    let mut delivery = use_signal(|| None::<String>);
    let mut uncertain = use_signal(|| false);
    let dismiss = move || {
        if !*busy.peek() {
            close.call(());
        }
    };
    let reload = {
        let (environment, pull) = (environment.clone(), pull.clone());
        move || {
            busy.set(true);
            problem.set(None);
            let (environment, pull) = (environment.clone(), pull.clone());
            spawn(async move {
                match read_inbox(app, &environment, &pull, inbox, chosen).await {
                    Ok(()) => uncertain.set(false),
                    Err(why) => problem.set(Some(why)),
                }
                busy.set(false);
            });
        }
    };
    use_hook({
        let mut reload = reload.clone();
        move || reload()
    });
    let send = {
        let (environment, pull) = (environment.clone(), pull.clone());
        move |_| {
            let entries = inbox.peek().as_ref().map_or_else(Vec::new, |inbox| {
                selected_revisions(
                    &chosen.peek(),
                    inbox
                        .pending
                        .iter()
                        .map(|entry| (entry.id.as_str(), entry.revision.as_str())),
                )
            });
            if entries.is_empty() || *busy.peek() || *uncertain.peek() || problem.peek().is_some() {
                return;
            }
            busy.set(true);
            delivery.set(None);
            let (environment, pull) = (environment.clone(), pull.clone());
            spawn(async move {
                match app
                    .ask_in(
                        &environment,
                        Ask::SendPullRequestComments {
                            pull: pull.clone(),
                            entries,
                        },
                    )
                    .await
                {
                    Answer::PullRequestCommentsSent { delivery: sent } => {
                        chosen.write().clear();
                        delivery.set(Some(match sent {
                            PullRequestCommentDelivery::Session {
                                session,
                                queued: true,
                            } => format!("Queued for session {session}"),
                            PullRequestCommentDelivery::Session {
                                session,
                                queued: false,
                            } => format!("Sent to session {session}"),
                            PullRequestCommentDelivery::Draft { .. } => {
                                "A new session’s draft is ready".into()
                            }
                        }));
                    }
                    Answer::Failed { text } => delivery.set(Some(text)),
                    answer => {
                        chosen.write().clear();
                        uncertain.set(true);
                        let why = match answer {
                            Answer::Unconfirmed { text } => text,
                            _ => "The work host did not confirm delivery.".into(),
                        };
                        delivery.set(Some(format!(
                            "{why} Refresh before choosing any more comments."
                        )));
                        busy.set(false);
                        return;
                    }
                }
                problem.set(
                    read_inbox(app, &environment, &pull, inbox, chosen)
                        .await
                        .err(),
                );
                busy.set(false);
            });
        }
    };
    let reading = inbox.read();
    let can_send = !busy()
        && !uncertain()
        && problem.read().is_none()
        && !chosen.read().is_empty()
        && reading
            .as_ref()
            .is_some_and(|inbox| !inbox.stale && inbox.send_unavailable.is_none());
    let button_environment = environment.clone();
    let open_draft = move |_| {
        if let Some(draft) = inbox.peek().as_ref().and_then(|inbox| inbox.draft.clone()) {
            close.call(());
            app.dispatch(Msg::OpenPullRequestDraft {
                environment: button_environment.clone(),
                pull: pull.clone(),
                draft,
            });
        }
    };
    let mut reload = reload;
    rsx! {
        Dialog { kind: "review-comments-dialog", title: "Pull request feedback", escapes: !busy(), onclose: move |_| dismiss(),
            div { class: "review-comments-body", tabindex: "-1",
                onmounted: move |event| async move { let _ = event.data().set_focus(true).await; },
                if let Some(message) = delivery.read().as_ref() {
                    p { role: "status", "{message}" }
                }
                if let Some(why) = problem.read().as_ref() {
                    p { role: "status", "{why}" }
                }
                if let Some(inbox) = reading.as_ref() {
                    if inbox.stale {
                        p { "Comments could not be refreshed. Showing the last reading." }
                    }
                    if let Some(why) = &inbox.send_unavailable {
                        p { "{why}" }
                    }
                    if inbox.pending.is_empty() {
                        p { "No pending comments." }
                    }
                    for comment in &inbox.pending {
                        ReviewComment {
                            key: "{comment.id}:{comment.revision}",
                            environment: environment.clone(),
                            comment: comment.clone(),
                            checked: chosen.read().get(&comment.id) == Some(&comment.revision),
                            disabled: busy(),
                            onchoose: move |(id, revision, checked): (String, String, bool)| {
                                if checked { chosen.write().insert(id, revision); }
                                else { chosen.write().remove(&id); }
                            },
                        }
                    }
                } else if busy() {
                    p { "Reading comments…" }
                }
            }
            div { class: "review-comments-actions",
                Button { disabled: busy(), onclick: move |_| reload(), "Refresh" }
                Button { disabled: busy(), onclick: move |_| dismiss(), "Close" }
                if reading.as_ref().is_some_and(|inbox| inbox.draft.is_some()) {
                    Button { disabled: busy() || problem.read().is_some(), onclick: open_draft, "Open draft" }
                }
                Button { kind: "primary", disabled: !can_send, onclick: send, "Send" }
            }
        }
    }
}

#[component]
fn ReviewComment(
    environment: EnvironmentId,
    comment: PullRequestComment,
    checked: bool,
    disabled: bool,
    onchoose: EventHandler<(String, String, bool)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let kind = match comment.kind {
        _ if comment.id.starts_with("ci:") => "CI failure",
        PullRequestCommentKind::Inline => "Inline comment",
        PullRequestCommentKind::Review => "Review",
        PullRequestCommentKind::Conversation => "Conversation comment",
    };
    let author = comment.author.as_deref().unwrap_or("Unknown author");
    rsx! {
        article { class: "review-comment",
            div { class: "review-comment-heading",
                label {
                    input {
                        r#type: "checkbox",
                        checked,
                        disabled,
                        onchange: move |event| onchoose.call((comment.id.clone(), comment.revision.clone(), event.checked())),
                    }
                    span { "{author} · {kind}" }
                    if let Some(state) = &comment.review_state { span { " · {state}" } }
                }
                if !comment.url.is_empty() {
                    Button { onclick: move |_| app.dispatch(Msg::OpenLink {
                        environment: environment.clone(), url: comment.url.clone(), modifier: false,
                    }), "Open on GitHub" }
                }
            }
            if let Some(location) = &comment.location {
                div {
                    code { "{location.path}" }
                    if let Some(side) = location.side {
                        span { if side == PullRequestCommentSide::Old { " · old side" } else { " · new side" } }
                    }
                    if let Some(start) = location.start_line.or(location.end_line) {
                        span { " · line {start}" }
                        if let Some(end) = location.end_line.filter(|line| *line != start) { span { "–{end}" } }
                    }
                    if location.outdated { span { " · outdated" } }
                    if location.resolved { span { " · resolved" } }
                }
                if let Some(quote) = &location.quote { pre { "{quote}" } }
            }
            if !comment.body.is_empty() { p { class: "review-comment-text", "{comment.body}" } }
        }
    }
}
/// A live inbox independent of Catch Up's activity checkpoint.
#[component]
pub(crate) fn FailedChecks(environment: EnvironmentId) -> Element {
    let app = use_context::<AppCtx>();
    let mut chosen = use_signal(|| None::<PullKey>);
    let hosts = app.hosts.read();
    if !matches!(hosts.get(&environment).map(|host| &host.link),
        Some(Link::Ready { version }) if *version >= tsumugi_protocol::CI_FAILURES)
    {
        return rsx! {};
    }
    let rows = hosts
        .work(&environment)
        .into_iter()
        .flat_map(|work| &work.pull_request_inbox)
        .filter(|row| !row.failed_checks.is_empty())
        .map(|row| (row.pull.key.clone(), row.failed_checks.join(", ")))
        .collect::<Vec<_>>();
    rsx! {
        for (pull, names) in rows {
            button {
                class: "linked-pull",
                r#type:"button",
                onclick: { let key = pull.clone(); move |_| chosen.set(Some(key.clone())) },
                "{pull.repository}#{pull.number} · CI failed · {names}"
            }
        }
        if let Some(pull) = chosen() {
            ReviewComments { environment, pull, close:move |_| chosen.set(None) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reloaded_comment_must_be_selected_again_if_its_revision_changed() {
        let selected = BTreeMap::from([
            ("unchanged".into(), "1".into()),
            ("edited".into(), "1".into()),
            ("removed".into(), "1".into()),
        ]);
        let selection = |id: &str, revision: &str| PullRequestCommentSelection {
            id: id.into(),
            revision: revision.into(),
        };
        let current = [selection("unchanged", "1"), selection("edited", "2")];
        assert_eq!(
            selected_revisions(
                &selected,
                current
                    .iter()
                    .map(|entry| (entry.id.as_str(), entry.revision.as_str()))
            ),
            vec![selection("unchanged", "1")],
        );
    }
}
