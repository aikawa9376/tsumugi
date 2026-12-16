//! An issue tried several ways: the attempts to start it as, and those it
//! was started as, each opened, read against its start, compared with
//! another or discarded.
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::settings::Settings;
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{Attempt, EnvironmentId, LocalIssue, TryAs};
use tsumugi_protocol::Ask;

use crate::bridge::AppCtx;
use crate::components::Button;
use crate::icons::{Icon, IconView};

/// An attempt's profile, by the name it has, and model as the sheet says
/// them.
fn tried_label(tried: &TryAs, settings: &Settings) -> String {
    let profile = match &tried.profile {
        None => "default profile".to_owned(),
        Some(id) => match id.parse::<ProfileId>() {
            Ok(id) => settings.profile_label(&id),
            Err(_) => id.clone(),
        },
    };
    let named = match &tried.model {
        Some(model) => format!("{profile} · {model}"),
        None => profile,
    };
    match &tried.effort {
        Some(effort) => format!("{named} · {effort}"),
        None => named,
    }
}

/// The attempts to start `issue` as, two of the first profile to begin
/// with, each with the profile and model chosen.
#[component]
pub(super) fn TryForm(
    environment: EnvironmentId,
    issue: String,
    busy: bool,
    mutate: EventHandler<Ask>,
) -> Element {
    let app = use_context::<AppCtx>();
    let hosts = app.hosts.read();
    let work = hosts.work(&environment);
    let settings = work
        .map(|w| tsumugi_core::config::Config::of_work(&w.config).settings)
        .unwrap_or_default();
    let profiles = tsumugi_core::profiles::startable(&settings);
    let default = settings.profile_of(settings.default_agent());
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let mut tries = use_signal(|| vec![crate::new_task::LaunchPick::default(); 2]);
    let choices: Vec<_> = tries()
        .into_iter()
        .enumerate()
        .map(|(at, pick)| {
            crate::new_task::launch_fields(
                (
                    &format!("Attempt {}", at + 1),
                    &format!("issue-{issue}-attempt-{at}"),
                ),
                profiles.iter(),
                &default,
                catalog,
                (
                    pick,
                    EventHandler::new(move |pick| {
                        let mut now = tries();
                        now[at] = pick;
                        tries.set(now);
                    }),
                ),
                busy,
                (
                    move |e: Event<KeyboardData>| {
                        e.stop_propagation();
                        if crate::keys::of_field(&e).is_some_and(|key| key.key == "Escape") {
                            app.dispatch(Msg::LocalIssuesClose);
                        }
                    },
                    move || app.dispatch(Msg::LocalIssuesClose),
                ),
            )
        })
        .collect();
    let selections: Vec<TryAs> = choices
        .iter()
        .map(|(selection, _)| selection.clone())
        .collect();
    let count = tries().len();
    rsx! {
        details { class: "local-issue-try-form",
            summary { "Try several ways" }
            p { class: "adding-note", "Each attempt is a session in a worktree of its own, all made from the directory's current commit." }
            for (at, (_, fields)) in choices.into_iter().enumerate() {
                div { key: "{at}", class: "local-issue-try",
                    {fields}
                    if count > 1 {
                        button { r#type: "button", class: "icon-button", title: "Remove attempt {at + 1}",
                            aria_label: "Remove attempt {at + 1}", disabled: busy,
                            onclick: move |_| {
                                let mut now = tries();
                                now.remove(at);
                                tries.set(now);
                            },
                            IconView { icon: Icon::X, size: 12 }
                        }
                    }
                }
            }
            div { class: "local-issue-actions",
                Button { disabled: busy, onclick: move |_| {
                    let mut now = tries();
                    now.push(now.last().cloned().unwrap_or_default());
                    tries.set(now);
                }, "Add attempt" }
                Button { kind: "primary", disabled: busy,
                    onclick: move |_| mutate.call(Ask::TryLocalIssue { id: issue.clone(), tries: selections.clone() }),
                    "▸ Start {count} attempts"
                }
            }
        }
    }
}

/// The attempts `issue` was started as, two of which can be chosen to be
/// compared.
#[component]
pub(super) fn Attempts(environment: EnvironmentId, issue: LocalIssue) -> Element {
    let app = use_context::<AppCtx>();
    let mut chosen = use_signal(Vec::<u32>::new);
    let attempts = issue.attempts.clone();
    let pair: Option<(Attempt, Attempt)> = match chosen().as_slice() {
        [first, second] => {
            let find = |n: &u32| attempts.iter().find(|a| a.number == *n).cloned();
            find(first).zip(find(second))
        }
        _ => None,
    };
    let compare_label = pair
        .as_ref()
        .map(|(first, second)| format!("Compare #{} with #{}", first.number, second.number));
    rsx! {
        div { class: "local-issue-attempts",
            for attempt in attempts.clone() {
                AttemptRow { key: "{attempt.number}", environment: environment.clone(), attempt: attempt.clone(),
                    chosen: chosen().contains(&attempt.number),
                    onchoose: move |(number, on): (u32, bool)| {
                        let mut now = chosen();
                        now.retain(|held| *held != number);
                        if on {
                            now.push(number);
                            if now.len() > 2 { now.remove(0); }
                        }
                        chosen.set(now);
                    }
                }
            }
            if let (Some((first, second)), Some(label)) = (pair, compare_label) {
                div { class: "local-issue-actions",
                    span { class: "adding-note", "What either has not committed is left out." }
                    Button { onclick: move |_| {
                        let compared = {
                            let hosts = app.hosts.read();
                            let tree = tsumugi_core::tree::listed(hosts.work(&environment));
                            tsumugi_core::attempts::compare(&environment, tree, &first, &second)
                        };
                        match compared {
                            Ok(open) => {
                                app.dispatch(Msg::LocalIssuesClose);
                                app.dispatch(open);
                            }
                            Err(why) => app.dispatch(Msg::Notice(why)),
                        }
                    }, "{label}" }
                }
            } else if attempts.len() > 1 {
                p { class: "adding-note", "Check two attempts to compare them." }
            }
        }
    }
}

#[component]
fn AttemptRow(
    environment: EnvironmentId,
    attempt: Attempt,
    chosen: bool,
    onchoose: EventHandler<(u32, bool)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let state = attempt.state.word();
    let tone = tsumugi_core::tone::local_issue_state(attempt.state).class();
    let number = attempt.number;
    let change = tsumugi_core::attempts::change(&environment, &attempt);
    let tried = {
        let hosts = app.hosts.read();
        let settings = hosts
            .work(&environment)
            .map(|w| tsumugi_core::config::Config::of_work(&w.config).settings)
            .unwrap_or_default();
        tried_label(&attempt.tried_as, &settings)
    };
    let session = attempt.session.clone();
    let worktree = attempt.worktree.clone();
    let no_worktree = worktree.is_none();
    let (to_show, to_discard) = (environment.clone(), environment.clone());
    rsx! {
        div { class: "local-issue-attempt",
            div { class: "local-issue-attempt-head",
                input { r#type: "checkbox", aria_label: "Compare attempt {number}", checked: chosen,
                    disabled: no_worktree,
                    onchange: move |e| onchoose.call((number, e.checked())) }
                span { class: "local-issue-attempt-name", "#{number} {tried}" }
                span { class: "local-issue-state {tone}", "{state}" }
            }
            if let Some(path) = &worktree { div { class: "local-issue-directory", "{path.display()}" } }
            if let Some(text) = &attempt.error { p { class: "adding-error", "{text}" } }
            div { class: "local-issue-actions",
                if let Some(session) = session {
                    Button { onclick: move |_| {
                        app.dispatch(Msg::LocalIssuesClose);
                        app.dispatch(Msg::ShowSession(to_show.clone(), session.clone()));
                    }, "Open session" }
                }
                if let Some(open) = change {
                    Button { onclick: move |_| {
                        app.dispatch(Msg::LocalIssuesClose);
                        app.dispatch(open.clone());
                    }, "Diff" }
                }
                if let Some(path) = worktree {
                    Button { kind: "danger", onclick: move |_| app.dispatch(Msg::WorktreeDiscard {
                        environment: to_discard.clone(),
                        path: path.clone(),
                    }), "Discard" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attempt_is_called_by_its_profile_and_its_model_when_it_has_one() {
        let settings =
            Settings::parse("[[profiles]]\nid = 'k3m9x2qa'\nname = 'Review'\nagent = 'codex'\n")
                .unwrap();
        let tried = |word: &str| tried_label(&TryAs::parse(word).unwrap(), &settings);
        // A profile goes by its name, never its id.
        assert_eq!(tried("k3m9x2qa"), "Review");
        assert_eq!(tried("claude:opus"), "Claude Code · opus");
        assert_eq!(tried_label(&TryAs::default(), &settings), "default profile");
        let with_effort = TryAs {
            effort: Some("high".into()),
            ..TryAs::parse("claude:opus").unwrap()
        };
        assert_eq!(
            tried_label(&with_effort, &settings),
            "Claude Code · opus · high"
        );
    }
}
