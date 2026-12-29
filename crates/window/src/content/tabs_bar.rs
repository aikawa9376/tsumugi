//! Tabs named after their focused windows.

use std::collections::HashSet;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::standing;
use tsumugi_core::tree as tree_view;
use tsumugi_model::AgentPermissions;

use crate::bridge::AppCtx;
use crate::components::{
    DraftMark, Hue, IconButton, PlaceMark, SessionMark, StateGlyph, TerminalMark, runs_of,
    session_mark, standing_glyph,
};
use crate::content::{DropAt, Tab, WindowId, thing_code, thing_name};
use crate::icons::Icon;
use crate::nav;
use crate::rename::{Place as RenamePlace, SessionName};
use crate::shell::overlays::menu_opener;
use tsumugi_core::overlay::context_menu::Target;

#[derive(Clone, PartialEq)]
struct TabRow {
    tab: Tab,
    name: String,
    bot: Option<crate::bot_picture::Picture>,
    code: Option<tsumugi_model::SessionCode>,
    state: Option<standing::Standing>,
    mark: Option<(Icon, &'static str)>,
    count: usize,
    focused: WindowId,
    shell: Option<tsumugi_model::TerminalProgram>,
    conversation: bool,
}

fn tab_rows(
    hosts: &tsumugi_core::host::Hosts,
    view: &tsumugi_core::content::ContentView,
) -> Vec<TabRow> {
    view.windows
        .tabs()
        .iter()
        .map(|tab| {
            let shows = tab.focused().shows.clone();
            let work = hosts.work(shows.environment());
            let (t, terms) = (tree_view::listed(work), tree_view::terminals(work));
            let (state, mark) = match &shows {
                Tab::Session(_, id) => nav::find(t, id).map_or((None, None), |(_, s)| {
                    (
                        Some(standing::of(s, tree_view::replies(work))),
                        session_mark(s.reads_only()),
                    )
                }),
                Tab::Draft { .. } => {
                    let reader = view
                        .drafts
                        .options
                        .get(&shows)
                        .is_some_and(|o| o.permissions == AgentPermissions::ReadOnly);
                    (None, session_mark(reader))
                }
                Tab::Browser { .. }
                | Tab::Terminal(_, _)
                | Tab::Viewer(_, _)
                | Tab::Drawn { .. }
                | Tab::GitHub { .. }
                | Tab::CheckLog { .. }
                | Tab::Board(_)
                | Tab::BotHome { .. }
                | Tab::Diff { .. } => (None, None),
            };
            let name = tree_view::github_title(work, &shows)
                .or_else(|| tree_view::issue_title(tree_view::listed_issues(work), &shows))
                .or_else(|| crate::browser::title(&shows))
                .unwrap_or_else(|| thing_name(t, terms, &shows));
            let code = thing_code(t, &shows);
            let shell = match &shows {
                Tab::Terminal(_, id) => Some(runs_of(terms, *id)),
                _ => None,
            };
            TabRow {
                shell,
                conversation: view.conversation(&shows),
                bot: crate::bot_picture::of_tab(work, &shows).map(crate::bot_picture::Picture::of),
                tab: shows,
                name,
                code,
                state,
                mark,
                count: tab.windows().len(),
                focused: tab.focused().id,
            }
        })
        .collect::<Vec<_>>()
}

fn tab_position(
    view: &tsumugi_core::content::ContentView,
) -> (Option<usize>, Option<Option<DropAt>>, Option<usize>) {
    let shown_at = (!view.windows.previewing()).then(|| view.windows.current_index());
    let (dropping, from) = view
        .moving
        .as_ref()
        .filter(|m| m.dragging)
        .map_or((None, None), |m| (Some(m.over), m.tab));
    (shown_at, dropping, from)
}

/// The bar. `drafted` are the tabs with something written for them kept
/// aside.
#[component]
pub(super) fn TabsBar(drafted: ReadSignal<HashSet<Tab>>, onclose: EventHandler<Target>) -> Element {
    let app = use_context::<AppCtx>();
    let tabs = use_memo(move || tab_rows(&app.hosts.read(), &app.content.read()));
    let position = use_memo(move || tab_position(&app.content.read()));
    let (shown_at, dropping, from) = position();
    let dragging = dropping.is_some();
    // A tab dragged among the tabs is drawn where it would land, the others
    // making room, so the order it leaves is seen before it is let go.
    let rows = tabs();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    let ghost = match (dropping, from) {
        (Some(Some(DropAt::Place(to))), Some(from)) if from < rows.len() && to < rows.len() => {
            let tab = order.remove(from);
            order.insert(to, tab);
            Some(from)
        }
        _ => None,
    };
    let laid: Vec<_> = order
        .into_iter()
        .enumerate()
        .map(|(place, at)| (place, at, rows[at].clone()))
        .collect();
    let groups: Vec<bool> = laid
        .iter()
        .map(|(_, _, row)| row.tab.is_conversation())
        .collect();
    let tabs: Vec<Element> = laid
        .into_iter()
        .enumerate()
        .map(|(n, (place, at, row))| {
            let TabRow { tab, name, bot, code, state, mark, count, focused, shell, conversation } = row;
            let is_active = Some(at) == shown_at;
            let conversation_tab = groups[n];
            // The first tab of the other group stands a little apart.
            let apart = n > 0 && groups[n - 1] != conversation_tab;
            let class = [
                Some("tab"),
                Some(if conversation_tab { "conversation" } else { "tool" }),
                apart.then_some("apart"),
                is_active.then_some("active"),
                shell.is_some().then_some("shell"),
                (dropping == Some(Some(DropAt::Tab(at)))).then_some("drop"),
                (ghost == Some(at)).then_some("ghost"),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            let glyph_class = state.as_ref().and_then(standing_glyph);
            let target = Target::Tab(tab.clone());
            let closing = Target::Tab(tab.clone());
            let has_draft = drafted.read().contains(&tab);
            let switching = tab.clone();
            let number = place + 1;
            let windows = if count == 1 { "1 window".to_string() } else { format!("{count} windows") };
            rsx! {
                span {
                    key: "{at}",
                    class: "{class}",
                    onclick: move |_| app.dispatch(Msg::TabShow(at)),
                    onmousedown: move |e: Event<MouseData>| press(app, e, at, focused),
                    onmousemove: move |e: Event<MouseData>| hover(app, e, place, dragging),
                    oncontextmenu: menu_opener(app, target),
                    span { class: "tab-number", "{number}" }
                    if let Some(runs) = shell { TerminalMark { runs } }
                    else if let Some(bot) = &bot { {bot.render(tab.environment(), crate::bot_picture::TAB)} }
                    else { PlaceMark { icon: kind_icon(&tab), size: 13, hue: kind_hue(&tab) } }
                    if let Some((g, icon, tip)) = glyph_class {
                        StateGlyph { class: g, icon, size: 13, title: tip }
                    }
                    if let (Tab::Session(environment, id), true) = (&tab, is_active) {
                        SessionName {
                            environment: environment.clone(), id: id.clone(), name: name.clone(), place: RenamePlace::Tab,
                        }
                    } else { "{name}" }
                    if let Some(code) = code {
                        span { class: "tab-code", title: "The code it keeps", "{code}" }
                    }
                    SessionMark { mark }
                    if count > 1 {
                        span { class: "tab-count", title: "{windows}", "{count}" }
                    }
                    if has_draft {
                        DraftMark {}
                    }
                    if matches!(tab, Tab::Session(..)) {
                        IconButton {
                            icon: if conversation { Icon::Terminal2 } else { Icon::Message },
                            title: if conversation { "Show console" } else { "Read conversation" },
                            onmousedown: move |e: Event<MouseData>| e.stop_propagation(),
                            onclick: move |e: Event<MouseData>| {
                                e.stop_propagation();
                                app.dispatch(Msg::TabShow(at));
                                app.dispatch(Msg::SessionConversation { tab: switching.clone(), shown: !conversation });
                            },
                        }
                    }
                    IconButton {
                        icon: Icon::X,
                        place: "tab-close",
                        title: "Close the tab; what its windows show runs on",
                        onclick: move |e: Event<MouseData>| {
                            e.stop_propagation();
                            app.dispatch(Msg::TabShow(at));
                            onclose.call(closing.clone());
                        },
                    }
                }
            }
        })
        .collect();
    rsx! {
        div { class: "tabs",
            for tab in tabs {
                {tab}
            }
        }
    }
}

/// The icon that tells the kind of the thing a tab shows: a conversation or
/// a tool.
pub(crate) fn kind_icon(tab: &Tab) -> Icon {
    match tab {
        Tab::Session(..) => Icon::Message,
        Tab::Draft { .. } => Icon::MessagePlus,
        Tab::Terminal(..) => Icon::Terminal2,
        Tab::Browser { .. } => Icon::World,
        Tab::Viewer(..) => Icon::FileText,
        Tab::Drawn { .. } => Icon::Photo,
        Tab::Diff { .. } => Icon::FileDiff,
        Tab::GitHub { .. } => Icon::BrandGithub,
        Tab::CheckLog { .. } => Icon::ListTree,
        Tab::Board(_) => Icon::LayoutDashboard,
        Tab::BotHome { .. } => Icon::MessagePlus,
    }
}

/// The kind whose colour a tab's icon is drawn in: a conversation's always,
/// another's while it is the tab shown. A shell, a file and a picture are of
/// no kind, and their icons stay grey.
pub(crate) fn kind_hue(tab: &Tab) -> Option<Hue> {
    match tab {
        Tab::Session(..) | Tab::Draft { .. } => Some(Hue::Session),
        Tab::BotHome { .. } => Some(Hue::Bot),
        Tab::Browser { .. } => Some(Hue::Port),
        Tab::Diff { .. } | Tab::GitHub { .. } | Tab::CheckLog { .. } => Some(Hue::Repo),
        Tab::Board(_) => Some(Hue::Project),
        Tab::Terminal(..) | Tab::Viewer(..) | Tab::Drawn { .. } => None,
    }
}

/// The pointer pressed the tab at `tab`, to drag it, or its focused window
/// `window`.
fn press(app: AppCtx, e: Event<MouseData>, tab: usize, window: WindowId) {
    if e.trigger_button() != Some(MouseButton::Primary) {
        return;
    }
    e.prevent_default();
    let at = e.client_coordinates();
    app.dispatch(Msg::WindowMoveStart {
        window,
        tab: Some(tab),
        x: at.x,
        y: at.y,
    });
}

/// The pointer moved over the tab drawn at `at` among the tabs, into which
/// a window `dragging` would go, or whose place a tab dragged would take.
fn hover(app: AppCtx, e: Event<MouseData>, at: usize, dragging: bool) {
    if !dragging {
        return;
    }
    e.stop_propagation();
    let pos = e.client_coordinates();
    app.dispatch(Msg::WindowMoveOver {
        x: pos.x,
        y: pos.y,
        over: Some(DropAt::Tab(at)),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::EnvironmentId;
    #[tokio::test]
    async fn tabs_redraw_only_for_visible_changes() {
        use tsumugi_core::{content::Area, update::step};
        use tsumugi_model::testing::session;
        use tsumugi_protocol::testing::{listed, snapshot};
        crate::input::redraw::check(
            |s| (tab_rows(&s.hosts, &s.content), tab_position(&s.content)),
            &[
                (
                    |s| {
                        s.content
                            .windows
                            .open_tab(Tab::Viewer(s.hosts.environment.clone(), "/r/a".into()))
                    },
                    1,
                ),
                (|s| s.content.focus = Area::Console, 0),
                (|s| s.content.focus = Area::Prompt, 0),
                (
                    |s| {
                        let mut other = tsumugi_core::state::ViewState::default();
                        let environment = other.hosts.environment.clone();
                        let event = tsumugi_protocol::Event::Snapshot(Box::new(
                            snapshot()
                                .listed(listed().session(session("other").cwd("/r")))
                                .build(),
                        ));
                        let _ = step(&mut other, Msg::Host { environment, event });
                        assert!(other.hosts.work(&other.hosts.environment).is_some());
                        s.hosts = other.hosts;
                    },
                    0,
                ),
                (
                    |s| {
                        s.content
                            .windows
                            .open_tab(Tab::Viewer(s.hosts.environment.clone(), "/r/b".into()))
                    },
                    1,
                ),
            ],
        );
    }

    #[test]
    fn a_tab_s_icon_takes_the_colour_of_the_kind_of_thing_it_shows() {
        let here = EnvironmentId::default;
        let bot = Tab::BotHome {
            environment: here(),
            project: "p".into(),
            bot: "b".into(),
        };
        for (tab, hue) in [
            (Tab::Session(here(), "s".into()), Some(Hue::Session)),
            (Tab::draft(here(), "/r"), Some(Hue::Session)),
            (bot, Some(Hue::Bot)),
            (Tab::browser(here(), "/r"), Some(Hue::Port)),
            (Tab::Board(here()), Some(Hue::Project)),
            (Tab::Terminal(here(), 1), None),
            (Tab::Viewer(here(), "/r/a.md".into()), None),
        ] {
            assert_eq!(kind_hue(&tab), hue, "{tab:?}");
        }
    }

    #[test]
    fn a_conversation_is_marked_by_a_message_and_every_tool_by_an_icon_of_its_own() {
        let here = EnvironmentId::default();
        assert_eq!(
            kind_icon(&Tab::Session(here.clone(), "a".into())),
            Icon::Message
        );
        let tools = [
            kind_icon(&Tab::Terminal(here.clone(), 1)),
            kind_icon(&Tab::Viewer(here.clone(), "/r/a.md".into())),
            kind_icon(&Tab::Board(here)),
        ];
        assert!(tools.iter().all(|i| *i != Icon::Message));
        assert_eq!(
            tools.iter().collect::<std::collections::HashSet<_>>().len(),
            tools.len()
        );
    }
}
