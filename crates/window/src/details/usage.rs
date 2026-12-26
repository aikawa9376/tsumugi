//! The agent's usage: the account's limits and how full the context is;
//! and the whole machine's.

use dioxus::prelude::*;
use tsumugi_core::details::{Gauge, SystemGauge};
use tsumugi_model::usage::Severity;

use crate::icons::IconView;

/// The account's gauges, in lines of those beside each other. The link to
/// the agent's usage page stays on its profile in the environment's card,
/// where it would not take a line of its own above the gauges.
#[component]
pub(super) fn AgentUsage(lines: Vec<Vec<Gauge>>) -> Element {
    let lines: Vec<Vec<Gauge>> = lines.into_iter().filter(|l| !l.is_empty()).collect();
    rsx! {
        if !lines.is_empty() {
            div { class: "details-usage",
                title: "Account limits and context utilization reported by the session's agent",
                for (at , gauges) in lines.into_iter().enumerate() {
                    div { key: "{at}", class: "usage-gauge-line", style: "--beside:{gauges.len()}",
                        Gauges { gauges: gauges.clone() }
                    }
                }
            }
        }
    }
}

/// A bar for each of `gauges`, with what is left and when it resets.
#[component]
pub(crate) fn Gauges(gauges: Vec<Gauge>) -> Element {
    // What the user chose to see, which a window without the choice, as the
    // settings specimen, shows as what is left.
    let left = try_use_context::<crate::bridge::AppCtx>()
        .is_none_or(|app| app.config.read().settings.usage_left);
    rsx! {
        for g in gauges.into_iter() {
            div { key: "{g.label}", class: "usage-gauge",
                div { class: "usage-gauge-head",
                    span { class: "usage-gauge-label", "{g.label}" }
                    if g.warning() {
                        span { class: "usage-gauge-chip", title: "Passed 80% used", "Low" }
                    }
                    span { class: "usage-gauge-left", "{g.shown(left)}" }
                }
                div { class: "usage-gauge-track",
                    div {
                        class: match g.severity {
                            _ if g.context() => "usage-gauge-fill context",
                            Severity::Normal => "usage-gauge-fill",
                            Severity::Warning => "usage-gauge-fill warning",
                            Severity::Critical => "usage-gauge-fill critical",
                        },
                        style: "width:{g.used}%",
                    }
                }
                span { class: "usage-gauge-note", title: "{g.note}", "{g.note}" }
            }
        }
    }
}

/// The whole machine's usage, as its host last sampled it, in lines of the
/// meters beside each other.
#[component]
pub(crate) fn MachineUsage(lines: Vec<Vec<SystemGauge>>) -> Element {
    let lines: Vec<Vec<SystemGauge>> = lines.into_iter().filter(|l| !l.is_empty()).collect();
    rsx! {
        if !lines.is_empty() {
            div { class: "details-system-usage",
                title: "Whole-machine resource usage",
                for (at , system) in lines.into_iter().enumerate() {
                div { key: "{at}", class: "system-usage-grid", style: "--beside:{system.len()}",
                    for g in system.iter().cloned() {
                        div { key: "{g.label}", class: "{g.class}",
                            div { class: "usage-resource-head",
                                span { class: "usage-resource-label",
                                    IconView { icon: g.icon, size: 14 }
                                    "{g.label}"
                                }
                                span { class: "usage-resource-value", "{g.value}" }
                            }
                            div { class: "usage-resource-track",
                                div { class: "usage-resource-fill", style: "width:{g.used}%" }
                            }
                            if !g.note.is_empty() {
                                span { class: "usage-resource-note", title: "{g.note}", "{g.note}" }
                            }
                        }
                    }
                }
                }
            }
        }
    }
}

#[component]
pub(super) fn HostProcesses(environment: tsumugi_model::EnvironmentId) -> Element {
    let app = use_context::<crate::bridge::AppCtx>();
    let samples = app.system_usage.read();
    process_rows(
        samples
            .get(&environment)
            .and_then(Option::as_ref)
            .and_then(|usage| usage.host_processes.as_ref()),
    )
}

pub(crate) fn process_rows(usage: Option<&tsumugi_protocol::HostProcessUsage>) -> Element {
    let recent = usage.map_or(0, |u| u.counts.iter().map(|row| row.recent).sum::<u64>());
    let cpu = usage
        .and_then(|u| u.cpu_us)
        .map(|us| format!("{:.1}", us as f64 / 1000.0));
    let state = match usage {
        None => "No reading".to_owned(),
        Some(usage) => usage
            .idle_secs
            .map_or_else(|| "Active".to_owned(), |secs| format!("Idle · {secs}s")),
    };
    rsx! {
        div { class: "details-system-usage",
            div { class: "usage-resource",
                div { class: "usage-resource-head",
                    span { class: "usage-resource-label",
                        IconView { icon: crate::icons::Icon::Activity, size: 14 }
                        "Host processes"
                    }
                    span { class: "usage-resource-value", "{state}" }
                }
                if let Some(usage) = usage {
                    if usage.idle_warning {
                        div { class: "usage-resource-head",
                            span { class: "usage-gauge-chip", "High while idle" }
                            span { class: "usage-resource-value", "{recent} launches / 60s" }
                        }
                    }
                    if usage.counts.is_empty() {
                        span { class: "usage-resource-note", "No launches since startup" }
                    } else {
                        div { class: "host-process-counts",
                            span { class: "usage-resource-note", "Launches" }
                            span { class: "usage-resource-note", "Last 60s" }
                            span { class: "usage-resource-note", "Since start" }
                            for row in &usage.counts {
                                span { class: "usage-resource-label", "{row.kind}" }
                                span { class: "usage-resource-value", "{row.recent}" }
                                span { class: "usage-resource-value", "{row.total}" }
                            }
                        }
                    }
                    if let Some(cpu) = cpu {
                        span { class: "usage-resource-note", title: "CPU time of all children reaped by the work host", "Child CPU since start · {cpu} ms" }
                    }
                }
            }
        }
    }
}
