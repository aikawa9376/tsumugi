//! The pull request links drawn beside local task and issue state.

use dioxus::prelude::*;
use tsumugi_core::content::{Area, Opening};
use tsumugi_core::msg::Msg;
use tsumugi_core::pull_change::stage_label;
use tsumugi_core::tree::linked_pull_tab;
use tsumugi_model::EnvironmentId;
use tsumugi_model::github::LinkedPull;

use crate::bridge::AppCtx;

#[component]
pub(crate) fn PullLinks(
    environment: EnvironmentId,
    pulls: Vec<LinkedPull>,
    #[props(default)] close_sheet: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let open = EventHandler::new(move |pull: LinkedPull| {
        let tab = linked_pull_tab(app.hosts.peek().work(&environment), &environment, &pull);
        if let Some(thing) = tab {
            if close_sheet {
                app.dispatch(Msg::LocalIssuesClose);
            }
            app.dispatch(Msg::Show {
                thing,
                place: None,
                how: Some(Opening::Existing),
            });
            app.dispatch(Msg::Focus(Area::Console));
        }
    });
    rsx! {
        if !pulls.is_empty() {
            div { class: "linked-pulls",
                for pull in pulls {
                    PullLink { key: "{pull.key.repository}#{pull.key.number}", pull, open }
                }
            }
        }
    }
}

#[component]
fn PullLink(pull: LinkedPull, open: EventHandler<LinkedPull>) -> Element {
    let label = pull_label(&pull);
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
    use tsumugi_model::github::{PullKey, PullStage};

    #[test]
    fn a_link_names_its_repository_and_marks_stale_stages_as_last_known() {
        let mut pull = LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 7,
            },
            title: "Handoff".into(),
            url: "https://github.com/org/repo/pull/7".into(),
            stage: Some(PullStage::Merged),
            stale: true,
        };
        assert_eq!(pull_label(&pull), "org/repo#7 · Merged (last known)");
        pull.stage = None;
        assert_eq!(pull_label(&pull), "org/repo#7 · Unavailable");
    }
}
