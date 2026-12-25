//! A window of the content: the strip on top that names what it shows, the
//! body under it, and the borders between windows that a drag moves.

use std::path::PathBuf;

use dioxus::prelude::*;
use tsumugi_core::standing::{self, Replies, Standing};
use tsumugi_core::tree as tree_view;
use tsumugi_model::{TerminalProgram, TerminalSession, Tree};

use super::short;
use crate::bridge::AppCtx;
use crate::components::{
    AgentIcon, AgentNamed, FileGlyph, IconButton, Spacer, StateGlyph, TerminalMark, runs_of,
    standing_glyph,
};
use crate::content::{Axis, Border, Dir, DropAt, Rect, Tab, WindowId, side_at, thing_name};
use crate::file_icons;
use crate::icons::Icon;
use crate::nav;
use tsumugi_core::actions::Action;
use tsumugi_core::msg::Msg;

/// What a window's strip says of what it shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Strip {
    mark: StripMark,
    name: String,
    agent: Option<AgentNamed>,
    worktree: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
enum StripMark {
    Browser,
    /// A session, as it stands; none while it is not listed.
    Session(Option<Standing>),
    Terminal(TerminalProgram),
    Draft,
    /// A file's glyph, and the style that colours it.
    File(&'static str, String),
}

pub(super) fn window_strip(
    tree: &Tree,
    terminals: &[TerminalSession],
    replies: Replies,
    settings: &tsumugi_core::settings::Settings,
    shows: &Tab,
    title: Option<String>,
) -> Strip {
    let session = match shows {
        Tab::Session(_, id) => nav::find(tree, id).map(|(_, s)| s),
        _ => None,
    };
    let mark = match shows {
        Tab::Session(_, _) => StripMark::Session(session.map(|s| standing::of(s, replies))),
        Tab::Terminal(_, id) => StripMark::Terminal(runs_of(terminals, *id)),
        Tab::Draft { .. } => StripMark::Draft,
        Tab::Browser { .. } => StripMark::Browser,
        Tab::GitHub { .. }
        | Tab::CheckLog { .. }
        | Tab::Board(_)
        | Tab::BotHome { .. }
        | Tab::Diff { .. } => StripMark::File(
            file_icons::find(std::path::Path::new("README.md"), file_icons::Kind::File).glyph,
            String::new(),
        ),
        Tab::Viewer(_, _) | Tab::Drawn { .. } => {
            // A drawn image is marked as a picture file is, being kept as one.
            let path = match shows {
                Tab::Viewer(_, path) => path.as_path(),
                _ => std::path::Path::new("drawn.png"),
            };
            let icon = file_icons::find(path, file_icons::Kind::File);
            let colour = icon
                .colour
                .map(|c| format!("color:{}", c.css()))
                .unwrap_or_default();
            StripMark::File(icon.glyph, colour)
        }
    };
    Strip {
        mark,
        name: title.unwrap_or_else(|| thing_name(tree, terminals, shows)),
        agent: session.map(|s| AgentNamed::of(settings, s)),
        worktree: tree_view::place_of_tab(tree, terminals, shows).map(|p| p.worktree),
    }
}

/// The strip on top of a window: what it shows, by its state, name and
/// agent, the worktree it is in, and a button that closes the window `id`.
#[component]
fn WindowStrip(id: WindowId, strip: Strip) -> Element {
    let app = use_context::<AppCtx>();
    let state_mark = match &strip.mark {
        StripMark::Session(standing) => standing.as_ref().and_then(standing_glyph),
        StripMark::Draft => Some(("place-mark", Icon::MessagePlus, "new session".to_owned())),
        StripMark::Browser => Some(("place-mark", Icon::World, "browser".to_owned())),
        StripMark::Terminal(_) | StripMark::File(..) => None,
    };
    let shell = matches!(strip.mark, StripMark::Terminal(_));
    rsx! {
        div { class: if shell { "win-bar shell" } else { "win-bar" },
            title: "Drag onto a side of a window, or onto a tab, to move the window there",
            onmousedown: move |e: Event<MouseData>| {
                e.prevent_default();
                let at = e.client_coordinates();
                app.dispatch(Msg::WindowMoveStart { window: id, tab: None, x: at.x, y: at.y });
            },
            match strip.mark {
                StripMark::Terminal(runs) => rsx! { TerminalMark { runs } },
                StripMark::File(glyph, colour) => rsx! { FileGlyph { glyph, style: colour } },
                _ => rsx! {
                    if let Some((g, icon, tip)) = state_mark {
                        StateGlyph { class: g, icon, size: 13, title: tip }
                    }
                },
            }
            span { class: "win-name", "{strip.name}" }
            if let Some(AgentNamed { agent, name }) = strip.agent {
                AgentIcon { agent, title: name }
            }
            Spacer {}
            if let Some(w) = &strip.worktree {
                span { class: "win-where", title: "{short(w)}",
                    "{super::where_named(w, app.hosts.read().own().work.as_ref())}"
                }
            }
            IconButton {
                icon: Icon::X,
                place: "win-close",
                title: "Close the window; what it shows runs on",
                onclick: move |e: Event<MouseData>| {
                    e.stop_propagation();
                    app.dispatch(Msg::WindowFocus(id));
                    app.dispatch(Msg::Window(Action::WindowQuit));
                },
            }
        }
    }
}

/// The window `id`, where its share `r` of the content puts it, with its
/// strip and `body`, marked while it has the keys; pressing it gives it the
/// focus.
#[component]
pub(super) fn ContentWindow(
    id: WindowId,
    r: Rect,
    marked: bool,
    strip: Strip,
    body: Element,
) -> Element {
    let app = use_context::<AppCtx>();
    let style = format!(
        "left:calc({}% + 2px);top:calc({}% + 2px);width:calc({}% - 4px);height:calc({}% - 4px)",
        r.left * 100.0,
        r.top * 100.0,
        r.width * 100.0,
        r.height * 100.0
    );
    rsx! {
        div {
            class: if marked { "win focused" } else { "win" },
            style: "{style}",
            onmousedown: move |e: Event<MouseData>| {
                // The panel would give the keys back to the console.
                e.stop_propagation();
                app.dispatch(Msg::WindowFocus(id));
            },
            WindowStrip { id, strip }
            {body}
        }
    }
}

/// Where a window being dragged would drop onto the window `id`, drawn over
/// it at its share `r` of the content, `drawn` being how large the content's
/// windows are drawn; `over` is the side it would drop onto now, if any.
#[component]
pub(super) fn WindowDrop(
    id: WindowId,
    r: Rect,
    drawn: ReadSignal<(f64, f64)>,
    over: Option<Dir>,
) -> Element {
    let app = use_context::<AppCtx>();
    let style = format!(
        "left:{}%;top:{}%;width:{}%;height:{}%",
        r.left * 100.0,
        r.top * 100.0,
        r.width * 100.0,
        r.height * 100.0
    );
    let side = over.map(|d| format!("win-drop-side {}", super::view::side_class(d)));
    rsx! {
        div {
            class: "win-drop",
            style: "{style}",
            onmousemove: move |e: Event<MouseData>| {
                e.stop_propagation();
                let (w, h) = *drawn.peek();
                let inside = e.element_coordinates();
                let at = e.client_coordinates();
                let side = (w > 0.0 && h > 0.0)
                    .then(|| side_at(inside.x / (r.width * w), inside.y / (r.height * h)))
                    .flatten();
                app.dispatch(Msg::WindowMoveOver {
                    x: at.x,
                    y: at.y,
                    over: side.map(|d| DropAt::Side(id, d)),
                });
            },
            if let Some(class) = side {
                div { class }
            }
        }
    }
}

/// A border between windows, which a drag moves; `drawn` is how large the
/// content's windows are drawn, all of them.
#[component]
pub(super) fn WindowBorder(border: Border, drawn: ReadSignal<(f64, f64)>) -> Element {
    let app = use_context::<AppCtx>();
    let b = border;
    let (x, y) = match b.axis {
        Axis::Row => (b.within.left + b.at * b.within.width, b.within.top),
        Axis::Column => (b.within.left, b.within.top + b.at * b.within.height),
    };
    let (class, style) = match b.axis {
        Axis::Row => (
            "win-border row",
            format!(
                "left:{}%;top:{}%;height:{}%",
                x * 100.0,
                y * 100.0,
                b.within.height * 100.0
            ),
        ),
        Axis::Column => (
            "win-border column",
            format!(
                "left:{}%;top:{}%;width:{}%",
                x * 100.0,
                y * 100.0,
                b.within.width * 100.0
            ),
        ),
    };
    rsx! {
        div {
            class: "{class}",
            style: "{style}",
            title: "Drag to resize the windows beside it",
            onmousedown: move |e: Event<MouseData>| {
                e.stop_propagation();
                e.prevent_default();
                let at = e.client_coordinates();
                let (w, h) = *drawn.peek();
                let (from, px) = match b.axis {
                    Axis::Row => (at.x, b.within.width * w),
                    Axis::Column => (at.y, b.within.height * h),
                };
                app.dispatch(Msg::WindowDragStart { border: b.clone(), from, px });
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::testing::{session, tree};
    use tsumugi_model::{Agent, EnvironmentId};

    #[test]
    fn a_session_s_strip_keeps_its_agent_for_the_icon_and_what_its_tip_calls_it() {
        let tree = tree()
            .sessions([session("s").agent(Agent::Codex).cwd("/r")])
            .build();
        let shows = Tab::Session(EnvironmentId::unbound(), "s".into());
        let settings = tsumugi_core::settings::Settings::default();
        let strip = window_strip(&tree, &[], None, &settings, &shows, None);
        let agent = strip.agent.unwrap();
        assert_eq!((agent.agent, agent.name.as_str()), (Agent::Codex, "Codex"));
    }
}
