//! A fixed Find field above the Tree and Agents sections, with room following focus.
use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::content::Area;
use tsumugi_core::msg::Msg;
use tsumugi_core::sidebar::{Counts, Identity, Panel, Row};

use crate::bridge::AppCtx;
use crate::components::{StateGlyph, standing_glyph};
use crate::connection;
use crate::icons::{Icon, IconView};
use crate::rename::{Place as RenamePlace, SessionName};
use crate::shell::Ui;

#[derive(Clone, Copy)]
struct Minute(Signal<u64>);

pub(crate) fn use_minute_clock() {
    let mut now = use_signal(tsumugi_model::time::now_ms);
    use_context_provider(move || Minute(now));
    use_future(move || async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            now.set(tsumugi_model::time::now_ms());
        }
    });
}

#[component]
pub(crate) fn WorkElapsed(since: u64) -> Element {
    let Minute(now) = use_context::<Minute>();
    let label = tsumugi_model::work_elapsed(since, now());
    rsx! { span { class: "work-elapsed", "{label}" } }
}

#[component]
fn SidebarFrame(
    panel: Panel,
    find: Element,
    tree: Element,
    agents: Element,
    onfocus: EventHandler<Panel>,
) -> Element {
    rsx! {
        div { class: "sidebar-frame",
            div { class: "sidebar-fixed-find", {find} }
            div { class: if panel == Panel::Agents { "sidebar-sections agents-focused" } else { "sidebar-sections" },
                for (section, label, id, heading, body) in [
                    (Panel::Tree, "Tree", "sidebar-tree", "sidebar-heading-tree", tree),
                    (Panel::Agents, "Agents", "sidebar-agents", "sidebar-heading-agents", agents),
                ] {
                    section { key: "{section:?}", id, role: "region", "aria-labelledby": heading,
                        class: if panel == section { "sidebar-section active" } else { "sidebar-section" },
                        onclick: move |_| { if panel != section { onfocus.call(section); } },
                        onfocusin: move |_| onfocus.call(section),
                        div { class: "sidebar-section-header",
                            button { id: heading, r#type: "button", class: "sidebar-section-title",
                                "aria-pressed": panel == section,
                                onclick: move |_| onfocus.call(section),
                                span { "{label}" }
                                span { class: "sidebar-section-key", "Tab" }
                            }
                        }
                        div { class: "sidebar-section-body", {body} }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn SidebarPanel(focused: bool, children: Element) -> Element {
    let app = use_context::<AppCtx>();

    let (shown, width) = {
        let chrome = app.chrome.read();
        (chrome.panels.layout.show_sidebar, chrome.panels.drawn().0)
    };
    let panel = use_memo(move || app.sidebar.read().panel);
    rsx! {
        div {
            class: if focused { "app-panel sidebar focused" } else { "app-panel sidebar" },
            hidden: !shown, style: "width:{width}px",
            onmousedown: move |_| app.dispatch(Msg::Focus(Area::Sidebar)),
            SidebarFrame {
                panel: panel(),
                find: rsx! { SidebarFind {} },
                tree: children,
                agents: rsx! { AgentsPanel {} },
                onfocus: move |panel| {
                    if app.sidebar.peek().panel != panel { app.dispatch(Msg::SidebarPanel(panel)); }
                },
            }
        }
    }
}

#[component]
fn SidebarFind() -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let panel = app.sidebar.read().panel;
    let every = app.tree.read().every_worktree;
    rsx! {
        div { class: "sidebar-bar",
            crate::tree::FilterField {
                panel,
                field: ui.local.filter_field,
                ontaken: move |_| app.dispatch(Msg::Focus(Area::Sidebar)),
                onfocus: move |on| ui.local.focus_filter(on),
            }
            span { class: "sidebar-tools",
                button { r#type: "button", class: if every { "sidebar-tool on" } else { "sidebar-tool" },
                    "aria-pressed": every, title: "Toggle empty worktrees in Tree",
                    onclick: move |_| {
                        app.dispatch(Msg::SidebarPanel(Panel::Tree));
                        ui.perform(Action::WorktreesToggle, None);
                    },
                    IconView { icon: Icon::ListTree }
                }
                button { r#type: "button", class: "sidebar-tool", title: "Start a session",
                    onclick: move |_| app.dispatch(Msg::PickerOpen), IconView { icon: Icon::Plus }
                }
            }
        }
    }
}

#[component]
fn AgentsPanel() -> Element {
    let app = use_context::<AppCtx>();
    let view = use_memo(move || {
        let mut view = app.sidebar.read().clone();
        // Moving the cursor changes only the two rows whose selection changed.
        view.selected = None;
        view.filtering = false;
        view
    });
    let selected = use_memo(move || app.sidebar.read().selected.clone());
    let focused = use_memo(move || app.sidebar.read().panel);
    use_effect(move || {
        let _ = (selected(), focused());
        document::eval(
            "{ const reveal = () => { const list = document.querySelector('#sidebar-agents .agents-list'); const row = list?.querySelector('.agent-row.selected'); if (!row) return; const a = list.getBoundingClientRect(); const b = row.getBoundingClientRect(); if (b.top < a.top) list.scrollTop += b.top - a.top; else if (b.bottom > a.bottom) list.scrollTop += b.bottom - a.bottom; }; requestAnimationFrame(reveal); setTimeout(reveal, 200); }",
        );
    });
    let rows = view.read().rows().to_vec();
    let totals = view.read().totals.clone();
    let total_label = if totals.total() == 1 {
        "agent"
    } else {
        "agents"
    };
    let mut environment = None;
    rsx! {
        div { class: "sidebar-view",
            div { class: "agents-overview", aria_label: "Agent totals across environments",
                AgentCount {
                    class: "agent-total agents-overview-title", icon: Icon::UsersGroup,
                    count: totals.total(), label: total_label,
                }
                StateCounts { counts: totals }
            }
            div { class: "agents-list", role: "tree", aria_label: "Agents by parent session",
                if rows.is_empty() { div { class: "agents-empty", "No matching agents" } }
                for row in rows.iter() {
                  div { key: "{row.key:?}", role: "none",
                    if environment.as_ref() != Some(&row.key.environment) {
                        { environment = Some(row.key.environment.clone()); rsx! { AgentEnvironment { environment: row.key.environment.clone() } } }
                    }
                    AgentRow {
                        row: row.clone(),
                        parent_name: row.parent.as_ref().and_then(|key| rows.iter().find(|r| &r.key == key)).map(row_name),
                    }
                  }
                }
            }
        }
    }
}

#[component]
fn AgentEnvironment(environment: tsumugi_model::EnvironmentId) -> Element {
    let app = use_context::<AppCtx>();
    let standing = connection::standing_of(&app, &environment);
    let name = app.environment_name(&environment);
    rsx! {
        div { class: "agents-environment",
            connection::StandingDot { mark: standing.mark }
            span { "{name}" }
            if let Some(note) = standing.note { connection::StandingPill { note } }
            if standing.mark == connection::Mark::Stopped { span { "Last reported" } }
        }
    }
}

fn row_name(row: &Row) -> String {
    row.session
        .as_ref()
        .map(|s| s.name.clone())
        .unwrap_or_else(|| match &row.key.identity {
            Identity::Parent(id) => format!("Parent {}", &id[..id.len().min(8)]),
            Identity::Session(id) => id.clone(),
        })
}

/// What a row says of where its session came from, in muted words: the
/// requester of a task's leader, whether it is the row above or no longer
/// listed, else the parent that started it.
fn origin(row: &Row, parent_name: Option<&str>) -> Option<String> {
    match row.session.as_ref().and_then(|s| s.requester.as_ref()) {
        Some(requester) => Some(format!("Requested by {}", requester.name)),
        None => parent_name.map(|parent| format!("Started by {parent}")),
    }
}

#[component]
fn AgentRow(row: Row, parent_name: Option<String>) -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let key = row.key.clone();
    let selected = use_memo(move || app.sidebar.read().selected.as_ref() == Some(&key));
    let name = row_name(&row);
    let state_word = row.standing.as_ref().map_or("idle", |s| s.word);
    let state_tone = row.standing.as_ref().map_or("idle", |s| s.tone.class());
    let title = row
        .session
        .as_ref()
        .map(|s| {
            format!(
                "{} · {}\n{}\n{}",
                s.name,
                state_word,
                s.cwd.display(),
                s.status_message.as_deref().unwrap_or_default()
            )
        })
        .unwrap_or_else(|| match &row.key.identity {
            Identity::Parent(id) => format!("The parent session is no longer listed: {id}"),
            _ => name.clone(),
        });
    let fold_key = row.key.clone();
    let open_key = row.key.clone();
    let can_open = row.session.is_some();
    let menu = row.session.as_ref().map(|session| {
        crate::shell::overlays::menu_opener(
            app,
            tsumugi_core::overlay::context_menu::Target::Agent(
                row.key.environment.clone(),
                session.id.clone(),
            ),
        )
    });
    let depth = row.depth.min(12);
    rsx! {
        div { class: if selected() { "agent-row selected" } else { "agent-row" },
            role: "treeitem", "aria-level": row.depth + 1, "aria-selected": selected(),
            "aria-expanded": if row.children > 0 { Some(row.open) } else { None },
            title, style: "padding-left:{8 + depth * 14}px",
            oncontextmenu: move |event: MouseEvent| {
                if let Some(menu) = menu { menu.call(event); } else { event.prevent_default(); }
            },
            onclick: move |_| {
                app.dispatch(Msg::SidebarPanel(Panel::Agents));
                app.dispatch(Msg::SidebarSelect(open_key.clone()));
                if can_open { ui.perform(Action::CursorGo, None); }
            },
            div { class: "agent-row-heading",
                if row.children > 0 {
                    button { class: "agent-fold", r#type: "button", aria_label: if row.open { "Fold agent family" } else { "Expand agent family" },
                        onclick: move |e| { e.stop_propagation(); app.dispatch(Msg::SidebarPanel(Panel::Agents)); app.dispatch(Msg::SidebarFold(fold_key.clone())); },
                        IconView { icon: if row.open { Icon::ChevronDown } else { Icon::ChevronRight }, size: 12 }
                    }
                } else { span { class: "agent-leaf" } }
                if let Some(session) = &row.session {
                    if let Some((class, icon, title)) = row.standing.as_ref().and_then(standing_glyph) {
                        StateGlyph { class, icon, title, size: 13 }
                    }
                    span { class: "agent-name",
                        SessionName { environment: row.key.environment.clone(), id: session.id.clone(), name: name.clone(), place: RenamePlace::Sidebar, sidebar_panel: Panel::Agents }
                    }
                    if let Some(since) = session.working_since_ms {
                        WorkElapsed { since }
                    }
                    span { class: "agent-state {state_tone}", "{state_word}" }
                } else {
                    IconView { icon: Icon::Link, size: 13 }
                    span { class: "agent-name", "{name}" }
                    span { class: "agent-state", "Not listed" }
                }
            }
            if let Some(session) = &row.session {
                div { class: "agent-row-meta",
                    span { "{session.agent.label()}" }
                    if let Some(code) = &session.code { span { "{code}" } }
                    span { class: "agent-directory", "{session.cwd.display()}" }
                }
            }
            if let Some(origin) = origin(&row, parent_name.as_deref()) { div { class: "agent-origin", "{origin}" } }
            if row.children > 0 {
                div { class: "agent-family", title: "Reported states of this session and its descendants",
                    span { "Family" }
                    StateCounts { counts: row.counts.clone() }
                }
            }
        }
    }
}

#[component]
fn StateCounts(counts: Counts) -> Element {
    rsx! {
        span { class: "agent-counts",
            for (count, class, icon, label) in [
                (counts.active(), "agent-total active", Icon::Loader, "active"),
                (counts.waiting, "agent-total waiting", Icon::Bell, "waiting"),
                (counts.failed, "agent-total failed", Icon::AlertTriangle, "failed"),
                (counts.idle, "agent-total idle", Icon::Circle, "idle"),
                (counts.resting, "agent-total resting", Icon::SunMoon, "asleep"),
            ] {
                if count > 0 { AgentCount { class, icon, count, label } }
            }
        }
    }
}

#[component]
fn AgentCount(class: &'static str, icon: Icon, count: usize, label: &'static str) -> Element {
    let title = format!("{count} {label}");
    rsx! {
        span { class, role: "img", aria_label: title.clone(), title,
            IconView { icon, size: 13 }
            "{count}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;

    #[test]
    fn agent_overview_keeps_totals_on_one_line_when_the_sidebar_is_narrow() {
        let css = include_str!("../assets/css/sidebar.css");
        let rule = |selector: &str| {
            css.lines()
                .find(|line| line.starts_with(&format!("{selector} {{")))
                .unwrap_or_else(|| panic!("no rule for {selector}"))
        };
        let overview = rule(".agents-overview");
        assert!(overview.contains("align-items: center"), "{overview}");
        assert!(!overview.contains("flex-direction: column"), "{overview}");
        assert!(overview.contains("overflow-x: auto"), "{overview}");
        let counts = rule(".agent-counts");
        assert!(!counts.contains("flex-wrap: wrap"), "{counts}");
        assert!(counts.contains("flex-shrink: 0"), "{counts}");
    }

    #[test]
    fn a_leader_says_who_requested_its_task_and_any_other_session_who_started_it() {
        let row = |session: tsumugi_model::Session| Row {
            key: tsumugi_core::sidebar::NodeKey::session(
                tsumugi_model::EnvironmentId::default(),
                session.id.clone(),
            ),
            standing: Some(tsumugi_core::standing::of(&session, None)),
            session: Some(session),
            parent: None,
            depth: 0,
            children: 0,
            counts: Counts::default(),
            open: true,
        };
        let leader = tsumugi_model::testing::session("leader")
            .requested_by("Reviewer", None)
            .build();
        assert_eq!(
            origin(&row(leader.clone()), None).as_deref(),
            Some("Requested by Reviewer"),
            "a leader whose requester is gone still names it"
        );
        assert_eq!(
            origin(&row(leader), Some("Home")).as_deref(),
            Some("Requested by Reviewer"),
            "and never says it was started by the session that holds its reports"
        );
        let worker = tsumugi_model::testing::session("worker").build();
        assert_eq!(
            origin(&row(worker.clone()), Some("Leader")).as_deref(),
            Some("Started by Leader")
        );
        assert_eq!(origin(&row(worker), None), None);
    }

    #[derive(Clone, Default)]
    struct Observed {
        active: Rc<Cell<Option<Signal<Panel>>>>,
        mounts: Rc<RefCell<BTreeMap<&'static str, usize>>>,
    }

    #[component]
    fn Probe(name: &'static str) -> Element {
        let observed = use_context::<Observed>();
        use_hook(move || {
            *observed.mounts.borrow_mut().entry(name).or_default() += 1;
        });
        rsx! { input { id: name } }
    }

    #[component]
    fn Frame() -> Element {
        let observed = use_context::<Observed>();
        let panel = use_signal(Panel::default);
        observed.active.set(Some(panel));
        rsx! { SidebarFrame {
            panel: panel(),
            find: rsx! { Probe { name: "find" } },
            tree: rsx! { Probe { name: "tree" } },
            agents: rsx! { Probe { name: "agents" } },
            onfocus: move |_| {},
        } }
    }

    #[tokio::test]
    async fn both_lists_stay_mounted_and_find_keeps_its_input_when_focus_changes() {
        let observed = Observed::default();
        let mut dom = VirtualDom::new(Frame).with_root_context(observed.clone());
        dom.rebuild_in_place();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let expected = BTreeMap::from([("find", 1), ("tree", 1), ("agents", 1)]);
        assert_eq!(*observed.mounts.borrow(), expected);
        for panel in [Panel::Agents, Panel::Tree] {
            dom.in_runtime(|| *observed.active.get().unwrap().write() = panel);
            dom.wait_for_work().await;
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(*observed.mounts.borrow(), expected);
        }
    }
}
