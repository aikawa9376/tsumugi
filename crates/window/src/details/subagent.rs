//! A subagent of the overview, opened: what it was asked, its latest steps,
//! and what it reported once it ended.

use dioxus::prelude::*;
use tsumugi_model::subagents::{Agent, Standing, Step};

use crate::components::{Breadcrumbs, Section, StateGlyph};
use crate::details::{agent_glyph, shown_agent};

use tsumugi_core::details::subagent::{badge, report, shown_steps, started_as};

/// A subagent opened from the overview, told at `now_ms`; `on_back` goes
/// back to the overview, as `back_keys` do.
#[component]
pub fn SubagentView(
    agent: Agent,
    now_ms: u64,
    back_keys: String,
    on_back: EventHandler<()>,
) -> Element {
    let (label, tag) = shown_agent(&agent, now_ms);
    let kind = badge(agent.kind.as_deref());
    let report = report(&agent).map(str::to_string);
    let started = started_as(&agent).map(str::to_string);
    let steps: Vec<Step> = shown_steps(&agent).into_iter().cloned().collect();
    let doing = if agent.standing == Standing::Running {
        "Doing"
    } else {
        "Steps"
    };
    rsx! {
        Breadcrumbs {
            title: "Back to the overview ({back_keys})",
            crumbs: vec![label],
            onback: move |_| on_back.call(()),
        }
        div { class: "details-block",
            span { class: "details-label",
                {
                    let (class, icon) = agent_glyph(agent.standing);
                    rsx! { StateGlyph { class, icon, size: 12 } }
                }
                " {tag}"
                span { class: "commit-mark details-link-badge", style: "margin-left: 6px", "{kind}" }
            }
        }
        if let Some(description) = started {
            Section { label: "Started as",
                div { class: "subagent-text", "{description}" }
            }
        }
        Section { label: "Prompt",
            div { class: "subagent-text", "{agent.prompt}" }
        }
        if let Some(text) = report {
            Section { label: "Report",
                div { class: "subagent-text", "{text}" }
            }
        }
        if !steps.is_empty() {
            Section { label: "{doing}",
                div { class: "subagent-steps",
                    for (i , step) in steps.iter().enumerate() {
                        match step {
                            Step::Tool { name, about } => rsx! {
                                div { key: "{i}", class: "subagent-step", title: "{about}",
                                    span { class: "subagent-step-tool", "{name}" }
                                    span { class: "subagent-step-about", "{about}" }
                                }
                            },
                            Step::Said(text) => rsx! {
                                div { key: "{i}", class: "subagent-step",
                                    span { class: "subagent-step-said", "{text}" }
                                }
                            },
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn subagent_view_identifies_the_call_even_without_a_kind() {
    assert_eq!(badge(None), "subagent");
    assert_eq!(badge(Some("research")), "subagent · research");
}
