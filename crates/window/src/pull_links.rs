//! The pull request links drawn beside local task and issue state.

use dioxus::prelude::*;
use tsumugi_core::content::{Area, Opening};
use tsumugi_core::msg::Msg;
use tsumugi_core::pull_change::stage_label;
use tsumugi_core::tree::linked_pull_tab;
use tsumugi_model::EnvironmentId;
use tsumugi_model::github::LinkedPull;
use tsumugi_protocol::WorkSnapshot;

use crate::bridge::AppCtx;

#[component]
pub(crate) fn PullLinks(
    environment: EnvironmentId,
    pulls: Vec<LinkedPull>,
    #[props(default)] close_sheet: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let host = environment.clone();
    let open = EventHandler::new(move |pull: LinkedPull| {
        let action = open_pull(app.hosts.peek().work(&host), &host, pull);
        let shows_pull = matches!(action, Msg::Show { .. });
        if close_sheet {
            app.dispatch(Msg::LocalIssuesClose);
        }
        app.dispatch(action);
        if shows_pull {
            app.dispatch(Msg::Focus(Area::Console));
        }
    });
    rsx! {
        if !pulls.is_empty() {
            div { class: "linked-pulls",
                for pull in pulls {
                    PullLink { key: "{pull.key.repository}#{pull.key.number}", environment: environment.clone(), pull, open }
                }
            }
        }
    }
}

fn open_pull(work: Option<&WorkSnapshot>, environment: &EnvironmentId, pull: LinkedPull) -> Msg {
    match linked_pull_tab(work, environment, &pull) {
        Some(thing) => Msg::Show {
            thing,
            place: None,
            how: Some(Opening::Existing),
        },
        None => Msg::OpenLink {
            environment: environment.clone(),
            url: pull.url,
            modifier: false,
        },
    }
}

#[component]
fn PullLink(
    environment: EnvironmentId,
    pull: LinkedPull,
    open: EventHandler<LinkedPull>,
) -> Element {
    let app = use_context::<AppCtx>();
    let label = pull_label(&pull);
    let mark = crate::pull_comments::inbox_mark(
        app.hosts.read().work(&environment),
        &pull.key.repository,
        pull.key.number,
    );
    let title = pull.title.clone();
    rsx! {
        button {
            class: "linked-pull",
            r#type: "button",
            title,
            onclick: move |event| {
                event.stop_propagation();
                open.call(pull.clone());
            },
            "{label}"
            if let Some(mark) = mark { " · {mark}" }
        }
    }
}

fn pull_label(pull: &LinkedPull) -> String {
    let stage = pull.stage.map_or("Unavailable", stage_label);
    let last_known = if pull.stale && pull.stage.is_some() {
        " (last known)"
    } else {
        ""
    };
    format!(
        "{}#{} · {stage}{last_known}",
        pull.key.repository, pull.key.number
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::content::Tab;
    use tsumugi_model::github::{Listing, PullKey, PullStage, Repository};

    fn pull() -> LinkedPull {
        LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 7,
            },
            title: "Handoff".into(),
            url: "https://github.com/org/repo/pull/7".into(),
            stage: Some(PullStage::Merged),
            stale: true,
        }
    }

    #[test]
    fn a_link_names_its_repository_and_marks_stale_stages_as_last_known() {
        let mut pull = pull();
        assert_eq!(pull_label(&pull), "org/repo#7 · Merged (last known)");
        pull.stage = None;
        assert_eq!(pull_label(&pull), "org/repo#7 · Unavailable");
    }

    #[test]
    fn a_link_opens_the_pull_tab_when_its_checkout_is_known() {
        let environment = EnvironmentId::new("work");
        let mut work = WorkSnapshot::default();
        work.tree.github.insert(
            "/main/repo".into(),
            Repository {
                slug: "org/repo".into(),
                ..Repository::default()
            },
        );
        assert_eq!(
            open_pull(Some(&work), &environment, pull()),
            Msg::Show {
                thing: Tab::GitHub {
                    environment,
                    repository: "/main/repo".into(),
                    listing: Listing::Pulls,
                    number: 7,
                },
                place: None,
                how: Some(Opening::Existing),
            },
        );
    }

    #[test]
    fn a_link_opens_its_saved_url_when_its_checkout_is_unknown() {
        let environment = EnvironmentId::new("work");
        let work = WorkSnapshot::default();
        assert_eq!(
            open_pull(Some(&work), &environment, pull()),
            Msg::OpenLink {
                environment,
                url: pull().url,
                modifier: false,
            },
        );
    }
}
