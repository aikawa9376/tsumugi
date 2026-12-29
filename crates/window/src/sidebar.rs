//! Tree and Agents share the sidebar status line and Find field.
use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::content::Area;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::context_menu::Target;
use tsumugi_core::sidebar::{Counts, Identity, Panel, Row};
use tsumugi_core::tree::nav::Item;

use crate::bridge::AppCtx;
use crate::components::{AgentNamed, IconButton, RowSlot, SlotMark, standing_glyph};
use crate::connection;
use crate::icons::{Icon, IconView};
use crate::rename::{Place as RenamePlace, SessionName};
use crate::shell::Ui;
use crate::tree::CardMeta;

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
    status: Element,
    find: Element,
    tree: Element,
    agents: Element,
    onfocus: EventHandler<Panel>,
) -> Element {
    rsx! {
        div { class: "sidebar-frame",
            div { class: "sidebar-tabs", role:"tablist", aria_label:"Sidebar",
                for (section,label,id) in [(Panel::Tree,"Tree","sidebar-tree"),(Panel::Agents,"Agents","sidebar-agents")] {
                    button { key:"{id}", id:"{id}-tab", r#type:"button", role:"tab", aria_controls:id,
                        aria_selected: if panel==section {"true"} else {"false"},
                        tabindex: if panel==section {"0"} else {"-1"},
                        onclick:move |_| onfocus.call(section), "{label}"
                    }
                }
            }
            div { class:"sidebar-status", {status} }
            div { class: "sidebar-fixed-find", {find} }
            div { class:"sidebar-panels",
                for (section,id,body) in [(Panel::Tree,"sidebar-tree",tree),(Panel::Agents,"sidebar-agents",agents)] {
                    section { key:"{id}", id, role:"tabpanel", aria_labelledby:"{id}-tab",
                        aria_hidden: if panel==section {"false"} else {"true"},
                        class:"sidebar-section", {body}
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
                status: rsx! { SidebarStatus {} },
                find: rsx! { SidebarFind {} },
                tree: children,
                agents: rsx! { AgentsPanel {} },
                onfocus: move |panel| {
                    app.dispatch(Msg::SidebarPanel(panel));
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
    let active = app.tree.read().active_only();
    rsx! {
        div { class: "sidebar-bar",
            crate::tree::FilterField {
                panel,
                field: ui.local.filter_field,
                ontaken: move |_| app.dispatch(Msg::Focus(Area::Sidebar)),
                onfocus: move |on| ui.local.focus_filter(on),
            }
            span { class: "sidebar-tools",
                button { r#type: "button", class: "sidebar-tool active-only",
                    "aria-pressed": active,
                    title: "Show only active and waiting work",
                    aria_label: "Show only active and waiting work",
                    onclick: move |_| {
                        app.dispatch(Msg::SidebarPanel(Panel::Tree));
                        app.dispatch(Msg::TreeActiveOnly);
                    },
                    IconView { icon: Icon::Activity }
                }
                button { r#type: "button", class: "sidebar-tool", title: "Start a session",
                    onclick: move |_| app.dispatch(Msg::PickerOpen), IconView { icon: Icon::Plus }
                }
            }
        }
    }
}

fn summary(c: &Counts) -> impl Iterator<Item = (usize, &'static str, Icon, &'static str)> {
    [
        (c.active(), "agent-total active", Icon::Loader, "run"),
        (c.waiting, "agent-total waiting", Icon::Bell, "wait"),
        (c.failed, "agent-total failed", Icon::AlertTriangle, "fail"),
        (c.idle + c.resting, "agent-total idle", Icon::Circle, "idle"),
    ]
    .into_iter()
    .filter(|(n, _, _, label)| !matches!(*label, "wait" | "fail") || *n > 0)
}

#[component]
fn SidebarStatus() -> Element {
    let app = use_context::<AppCtx>();
    if app.sidebar.read().panel == Panel::Tree
        && let Some(group) = app.bulk_tree.read().group().cloned()
    {
        let bulk = crate::bulk_issues::tree_rows(&app.tree.read(), &app.hosts.read(), Some(&group));
        return rsx! {crate::bulk_issues::ActionsBar { group, rows:bulk.rows, selection:app.bulk_tree }};
    }
    let counts = app.sidebar.read().totals.clone();
    let total = counts.total();
    let noun = if total == 1 { "agent" } else { "agents" };
    rsx! {
        div { class:"sidebar-summary", aria_label:"Agent totals across environments",
            span { title:"{total} {noun}", "{total}", span { " {noun}" } }
            for (count,class,icon,label) in summary(&counts) {
                span { class,title:"{count} {label}",aria_label:"{count} {label}",
                    CountMark { icon }
                    "{count}"
                    span { class: "agents-count-word", "{label}" }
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

    use_effect(move || {
        let _ = selected();
        document::eval(
            "{ const reveal = () => { const list = document.querySelector('#sidebar-agents .agents-list'); const row = list?.querySelector('.list-row.selected'); if (!row) return; const a = list.getBoundingClientRect(); const b = row.getBoundingClientRect(); if (b.top < a.top) list.scrollTop += b.top - a.top; else if (b.bottom > a.bottom) list.scrollTop += b.bottom - a.bottom; }; requestAnimationFrame(reveal); }",
        );
    });
    let rows = view.read().rows().to_vec();
    let several = app.hosts.read().each().count() > 1;
    let mut environment = None;
    rsx! {
        div { class: "sidebar-view",
            div { class: "agents-list", role: "tree", aria_label: "Agents by project and parent session",
                if rows.is_empty() { div { class: "agents-empty", "No matching agents" } }
                for row in rows.iter() {
                  div { key: "{row.key:?}", role: "none",
                    if environment.as_ref() != Some(&row.key.environment) {
                        { environment = Some(row.key.environment.clone()); rsx! { AgentEnvironment { environment: row.key.environment.clone(), several } } }
                    }
                    if row.heading.is_some() {
                        ProjectHeading { row: row.clone() }
                    } else {
                        AgentRow { row: row.clone() }
                    }
                  }
                }
            }
        }
    }
}

/// A project's heading: it folds, counts and starts work as the tree's row
/// of the project does.
#[component]
fn ProjectHeading(row: Row) -> Element {
    let app = use_context::<AppCtx>();
    let key = row.key.clone();
    let selected = use_memo(move || app.sidebar.read().selected.as_ref() == Some(&key));
    let name = row.heading.clone().unwrap_or_default();
    let project = match &row.key.identity {
        Identity::Project(Some(id)) => Some(Item::Project(
            app.hosts.read().environment.clone(),
            id.clone(),
        )),
        _ => None,
    };
    let menu = project
        .clone()
        .map(|item| crate::shell::overlays::menu_opener(app, Target::Heading(item)));
    let start = project.map(|item| crate::shell::overlays::menu_opener(app, Target::Start(item)));
    let fold = row.key.clone();
    rsx! {
        div { class: if selected() { "list-row agents-project selected" } else { "list-row agents-project" },
            role: "treeitem", "aria-level": "1", "aria-selected": selected(), "aria-expanded": row.open,
            title: "{name}",
            oncontextmenu: move |event: MouseEvent| {
                if let Some(menu) = menu { menu.call(event); } else { event.prevent_default(); }
            },
            onclick: move |_| {
                app.dispatch(Msg::SidebarPanel(Panel::Agents));
                app.dispatch(Msg::SidebarSelect(fold.clone()));
                app.dispatch(Msg::SidebarFold(fold.clone()));
            },
            RowSlot { mark: SlotMark::Place { icon: if row.open { Icon::ChevronDown } else { Icon::ChevronRight }, hue: None } }
            span { class: "list-row-name", "{name}" }
            StateCounts { counts: row.counts.clone(), words: true }
            if let Some(start) = start {
                IconButton {
                    icon: Icon::Plus,
                    place: "list-row-start",
                    title: "Start work in this project",
                    onclick: move |event| start.call(event),
                }
            }
        }
    }
}

/// The states a project's heading counts: those it has any of.
fn project_counts(c: &Counts) -> impl Iterator<Item = (usize, &'static str, Icon, &'static str)> {
    summary(c).filter(|(n, ..)| *n > 0)
}

/// The environment's heading: it goes with just one environment that stands
/// well, as it would say nothing.
#[component]
fn AgentEnvironment(environment: tsumugi_model::EnvironmentId, several: bool) -> Element {
    let app = use_context::<AppCtx>();
    let standing = connection::standing_of(&app, &environment);
    let name = app.environment_name(&environment);
    if !several && standing.note.is_none() && standing.mark != connection::Mark::Stopped {
        return rsx! {};
    }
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
            Identity::Project(_) => row.heading.clone().unwrap_or_default(),
        })
}

/// What the second line of a session says after its agent's icon: its code,
/// then what is under it, who requested it, or where it runs. The guide line
/// says who started it.
fn agent_meta(row: &Row) -> String {
    let session = row.session.as_ref();
    let last = if row.children > 0 {
        Some("Family".to_owned())
    } else {
        session.map(|s| match &s.requester {
            Some(requester) => format!("Requested by {}", requester.name),
            None => crate::tree::short_dir(&s.cwd),
        })
    };
    crate::tree::card_meta([
        session.and_then(|s| s.code.as_ref().map(ToString::to_string)),
        last,
    ])
}

#[component]
fn AgentRow(row: Row) -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let key = row.key.clone();
    let selected = use_memo(move || app.sidebar.read().selected.as_ref() == Some(&key));
    let name = row_name(&row);
    let meta = agent_meta(&row);
    let agent = row
        .session
        .as_ref()
        .map(|s| AgentNamed::of(&app.config.read().settings, s));
    let bot = use_memo(use_reactive(
        (&row.key.environment, &row.session),
        move |(environment, session)| {
            let session = session.as_ref()?;
            let hosts = app.hosts.read();
            let work = hosts.work(&environment);
            crate::bot_picture::of_session(work, session).map(crate::bot_picture::Picture::of)
        },
    ));
    let state_word = row.standing.as_ref().map_or("idle", |s| s.word);
    let state_tone = row.standing.as_ref().map_or("idle", |s| s.tone.class());
    let title = row
        .session
        .as_ref()
        .map(|s| {
            format!(
                "{} · {}\n{}\n{}\n{}",
                s.name,
                state_word,
                agent.as_ref().map_or_else(String::new, |a| a.name.clone()),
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
    let mut class = String::from("list-row row-card agent-row");
    if selected() {
        class.push_str(" selected");
    }
    if depth > 0 {
        class.push_str(" nested");
    }
    let mark = match row.standing.as_ref().and_then(standing_glyph) {
        Some((class, icon, title)) => SlotMark::State {
            class: class.into(),
            icon,
            title,
        },
        None if row.session.is_some() => SlotMark::Dot { unstarted: false },
        None => SlotMark::Place {
            icon: Icon::Link,
            hue: None,
        },
    };
    rsx! {
        div { class,
            role: "treeitem", "aria-level": row.depth + 2, "aria-selected": selected(),
            "aria-expanded": if row.children > 0 { Some(row.open) } else { None },
            title, style: "padding-left:{8 + depth * 14}px;--depth:{depth}",
            oncontextmenu: move |event: MouseEvent| {
                if let Some(menu) = menu { menu.call(event); } else { event.prevent_default(); }
            },
            onclick: move |_| {
                app.dispatch(Msg::SidebarPanel(Panel::Agents));
                app.dispatch(Msg::SidebarSelect(open_key.clone()));
                if can_open { ui.perform(Action::CursorGo, None); }
            },
            div { class: "row-card-head",
                RowSlot { mark }
                if let Some(bot) = bot.read().as_ref() {
                    {bot.render(&row.key.environment, crate::bot_picture::ROW)}
                }
                span { class: "row-card-name agent-name",
                    if let Some(session) = &row.session {
                        SessionName { environment: row.key.environment.clone(), id: session.id.clone(), name: name.clone(), place: RenamePlace::Sidebar, sidebar_panel: Panel::Agents }
                    } else {
                        "{name}"
                    }
                }
                // After the name, so that a family's name starts where any other does.
                if row.children > 0 {
                    button { class: "agent-fold", r#type: "button", aria_label: if row.open { "Fold agent family" } else { "Expand agent family" },
                        onclick: move |e| { e.stop_propagation(); app.dispatch(Msg::SidebarPanel(Panel::Agents)); app.dispatch(Msg::SidebarFold(fold_key.clone())); },
                        IconView { icon: if row.open { Icon::ChevronDown } else { Icon::ChevronRight }, size: 12 }
                    }
                }
                span { class: "agent-end",
                    if let Some(since) = row.session.as_ref().and_then(|s| s.working_since_ms) {
                        WorkElapsed { since }
                    }
                    if row.session.is_some() {
                        span { class: "row-card-state {state_tone}", "{state_word}" }
                    } else {
                        span { class: "row-card-state", "Not listed" }
                    }
                }
            }
            if row.children > 0 {
                CardMeta { agent, text: meta, place: "agent-family", title: "Reported states of this session and its descendants",
                    StateCounts { counts: row.counts.clone(), words: false }
                }
            } else {
                CardMeta { agent, text: meta }
            }
        }
    }
}

/// The states of the sessions of a project or a family, in words where
/// there is room for them.
#[component]
fn StateCounts(counts: Counts, words: bool) -> Element {
    let spoken = project_counts(&counts)
        .map(|(n, _, _, label)| format!("{n} {label}"))
        .collect::<Vec<_>>()
        .join(", ");
    rsx! {
        span { class: "agents-counts", role: "img", aria_label: spoken.clone(), title: spoken,
            for (count, class, icon, label) in project_counts(&counts) {
                span { class,
                    CountMark { icon }
                    "{count}"
                    if words { span { class: "agents-count-word", " {label}" } }
                }
            }
        }
    }
}

/// Running and idle are dots, as the rows' slots mark them.
#[component]
fn CountMark(icon: Icon) -> Element {
    if matches!(icon, Icon::Loader | Icon::Circle) {
        rsx! { span { class: "row-dot" } }
    } else {
        rsx! { IconView { icon, size: 11 } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::rc::Rc;

    #[test]
    fn summary_counts_each_state_once_and_omits_alarms_at_zero() {
        let mut counts = Counts {
            starting: 1,
            working: 2,
            background: 3,
            waiting: 4,
            idle: 5,
            resting: 6,
            failed: 0,
        };
        assert_eq!(
            summary(&counts)
                .map(|(n, _, _, label)| (n, label))
                .collect::<Vec<_>>(),
            [(6, "run"), (4, "wait"), (11, "idle")]
        );
        counts.waiting = 0;
        assert!(summary(&counts).all(|(_, _, _, label)| label != "wait"));
        counts.waiting = 4;
        counts.failed = 7;
        assert_eq!(
            summary(&counts).map(|(n, _, _, _)| n).sum::<usize>(),
            counts.total()
        );
        let css = include_str!("../assets/css/sidebar.css");
        for (state, color) in [
            ("active", "run"),
            ("waiting", "wait"),
            ("failed", "fail"),
            ("idle", "text-3"),
        ] {
            assert!(css.contains(&format!(".agent-total.{state} {{ color: var(--{color})")));
        }
        assert!(css.contains(".sidebar-status { height: 30px"));
    }

    #[test]
    fn a_project_counts_only_the_states_it_has() {
        let counts = Counts {
            working: 2,
            idle: 1,
            resting: 1,
            ..Counts::default()
        };
        assert_eq!(
            project_counts(&counts)
                .map(|(n, _, _, label)| (n, label))
                .collect::<Vec<_>>(),
            [(2, "run"), (2, "idle")]
        );
    }

    #[test]
    fn tree_totals_leave_the_row_background_visible() {
        let css = include_str!("../assets/css/tree.css");
        assert!(css.contains(".tree-total { color: var(--text-2); }"));
    }

    #[test]
    fn card_selection_overrides_waiting_and_shown_with_only_a_fill() {
        let css = include_str!("../assets/css/tree.css");
        let mut rules = css.lines();
        for rule in [
            ".list-row.row-card.shown { background-color: var(--accent-tint-soft); }",
            ".list-row.row-card.tinted { background-color: var(--wait-tint); }",
            ".list-row.row-card.selected { background-color: var(--raised); }",
            ".app-panel.focused .list-row.row-card.selected { background-color: var(--select); }",
        ] {
            assert!(rules.any(|line| line.ends_with(rule)), "{rule}");
        }
    }

    #[test]
    fn rows_and_headings_keep_one_line_and_names_share_one_start() {
        let css = include_str!("../assets/css/sidebar.css");
        for rule in [
            ".agents-counts { display: inline-flex; align-items: center; flex: 0 100 auto; min-width: 0; overflow: hidden;",
            ".agent-row .row-card-name { flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; }",
            ".agent-family { display: flex;",
        ] {
            assert!(css.contains(rule), "{rule}");
        }
        let tree = include_str!("../assets/css/tree.css");
        assert!(
            tree.contains(
                ".row-card-meta { min-width: 0; padding-left: calc(16px + var(--space-4));"
            )
        );
        assert!(
            tree.contains(
                ".row-card-head { display: flex; align-items: center; gap: var(--space-4);"
            )
        );
    }

    #[test]
    fn the_second_line_says_who_requested_a_leader_what_is_under_a_parent_or_where_a_session_runs()
    {
        let row = |session: tsumugi_model::Session| Row {
            heading: None,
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
        assert!(agent_meta(&row(leader)).ends_with("Requested by Reviewer"));
        let mut worker = tsumugi_model::testing::session("worker").build();
        worker.cwd = "/home/me/tsumugi-wt/355-win".into();
        let mut row = row(worker);
        assert!(agent_meta(&row).ends_with("tsumugi-wt/355-win"));
        let agent = row.session.as_ref().unwrap().agent.label();
        assert!(!agent_meta(&row).contains(agent), "the icon says the agent");
        row.children = 1;
        assert!(agent_meta(&row).ends_with("Family"));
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
        let mut panel = use_signal(Panel::default);
        observed.active.set(Some(panel));
        rsx! { SidebarFrame {
            panel: panel(),
            status: rsx! {},
            find: rsx! { Probe { name: "find" } },
            tree: rsx! { Probe { name: "tree" } },
            agents: rsx! { Probe { name: "agents" } },
            onfocus: move |next| panel.set(next),
        } }
    }

    #[tokio::test]
    async fn both_lists_stay_mounted_and_find_keeps_its_input_when_focus_changes() {
        let observed = Observed::default();
        let mut dom = VirtualDom::new(Frame).with_root_context(observed.clone());
        set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
        let mut changes = dioxus::core::Mutations::default();
        dom.rebuild(&mut changes);
        let tabs = changes
            .edits
            .into_iter()
            .filter_map(|edit| match edit {
                dioxus::core::Mutation::NewEventListener { name, id } if name == "click" => {
                    Some(id)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(tabs.len(), 2);
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let expected = BTreeMap::from([("find", 1), ("tree", 1), ("agents", 1)]);
        assert_eq!(*observed.mounts.borrow(), expected);
        for (id, panel) in [(tabs[1], Panel::Agents), (tabs[0], Panel::Tree)] {
            let event = Event::new(
                Rc::new(PlatformEventData::new(Box::<SerializedMouseData>::default()))
                    as Rc<dyn std::any::Any>,
                true,
            );
            dom.runtime().handle_event("click", event, id);
            dom.in_runtime(|| assert_eq!(observed.active.get().unwrap()(), panel));
            dom.wait_for_work().await;
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(*observed.mounts.borrow(), expected);
        }
    }
}
