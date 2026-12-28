//! The window's body between the header and the status bar: the tree, the
//! content and the details panel side by side, with the edges between them
//! and the drags across them.

use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::content::{Area, Axis};
use tsumugi_core::keymap::Context;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::confirm::Ask;
use tsumugi_core::overlay::context_menu::{Reach, Target};
use tsumugi_model::{Process, Session};

use super::Ui;
use super::panels::{self, Splitter};
use crate::content::ContentPanel;
use crate::details::{self, Entry};
use crate::layout::Side;
use crate::nav::Item;
use crate::tree::{RowContext, RowEvents, TreePanel};

fn use_row_events(dispatch: impl Fn(Msg) + Copy + 'static) -> RowEvents {
    RowEvents {
        onopen: use_callback(move |item| {
            dispatch(Msg::SidebarPanel(tsumugi_core::sidebar::Panel::Tree));
            dispatch(Msg::RowClicked(item));
        }),
        onclose: use_callback(move |item: Item| {
            let action = match item {
                Item::Worktree(..) => Action::WorktreeClose,
                Item::Pending(..) => Action::CursorClose,
                _ => Action::WorkspaceRemove,
            };
            dispatch(Msg::MenuRun {
                target: Target::Row(item),
                action,
            });
        }),
    }
}

#[component]
pub(crate) fn Body() -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    let local = ui.local;
    // The finished sessions the user has seen, and the tabs with something
    // written for them kept aside.
    let completions = use_memo(move || app.tree.read().completions.clone());
    let structure = crate::tree::use_structure(app.tree);
    let drafted = use_memo(move || app.prompt.read().drafted.clone());
    let events = use_row_events(move |msg| app.dispatch(msg));
    let frame = use_memo(move || {
        let area = app.content.read().focus;
        let layout = app.chrome.read().panels.layout;
        let (waiting_prev, waiting_next) = {
            let chrome = app.chrome.read();
            let km = &chrome.keymap;
            (
                km.keys_for(Context::Tree, &Action::WaitingPrev),
                km.keys_for(Context::Tree, &Action::WaitingNext),
            )
        };

        let class = match (
            app.chrome.read().panels.drag.is_some(),
            app.content.read().drag.as_ref().map(|d| d.border.axis),
        ) {
            (_, Some(Axis::Column)) => "app-body dragging rows",
            (true, _) | (_, Some(Axis::Row)) => "app-body dragging",
            _ if app
                .content
                .read()
                .moving
                .as_ref()
                .is_some_and(|m| m.dragging) =>
            {
                "app-body moving"
            }
            _ => "app-body",
        };
        (area, layout, waiting_prev, waiting_next, class)
    });
    let (area, layout, waiting_prev, waiting_next, class) = frame();
    let background = ui.hub.palette.read().background.hex();
    rsx! {
        div { class,
            onresize: move |e: Event<ResizeData>| {
                if let Ok(sz) = e.data().get_border_box_size() {
                    app.dispatch(Msg::BodyResized(sz.width));
                }
            },
            onmousemove: move |e: Event<MouseData>| {
                let dragging = app.content.peek().drag.as_ref().map(|d| d.border.axis);
                if let Some(axis) = dragging {
                    let at = e.client_coordinates();
                    let pos = if axis == Axis::Row { at.x } else { at.y };
                    app.dispatch(Msg::WindowDragMove(pos));
                }
                // Over nothing a dragged window drops onto: what does stops
                // the event first.
                if app.content.peek().moving.is_some() {
                    let at = e.client_coordinates();
                    app.dispatch(Msg::WindowMoveOver { x: at.x, y: at.y, over: None });
                }
                panels::pointer_moved(app, e.client_coordinates().x);
            },
            onmouseup: move |_| {
                if app.content.peek().drag.is_some() {
                    app.dispatch(Msg::WindowDragEnd);
                }
                if app.content.peek().moving.is_some() {
                    app.dispatch(Msg::WindowMoveEnd);
                }
                panels::pointer_released(app);
            },
            onmouseleave: move |_| {
                if app.content.peek().drag.is_some() {
                    app.dispatch(Msg::WindowDragEnd);
                }
                if app.content.peek().moving.is_some() {
                    app.dispatch(Msg::WindowMoveEnd);
                }
                panels::pointer_released(app);
            },
            crate::sidebar::SidebarPanel {
                focused: area == Area::Sidebar,
              TreePanel {
                context: RowContext {
                    structure: structure.into(),
                    completions: completions.into(),
                    drafted: drafted.into(),
                },
                on: events,
                waiting_keys: (waiting_prev, waiting_next),
              }
            }
            if layout.show_sidebar {
                Splitter { side: Side::Sidebar }
            }
            ContentPanel {
                focused: matches!(area, Area::Console | Area::Prompt),
                viewer_command: local.viewer_command,
                gallery: local.gallery,
                completions,
                drafted,
                boxes: local.win_boxes,
                frame: local.frame,
                cell_width: (local.cell_width)(),
                background,
                ontabclose: move |target| app.dispatch(Msg::MenuRun { target, action: Action::TabClose }),
            }
            if layout.show_details {
                Splitter { side: Side::Details }
            }
            DetailsSide { focused: area == Area::Details, shown: layout.show_details }
        }
    }
}

/// The details panel at the window's right, for what the focused window
/// shows, or for the environment's heading or the pull request's or issue's
/// row selected in the tree.
#[component]
fn DetailsSide(focused: bool, shown: bool) -> Element {
    let ui = use_context::<Ui>();
    let app = ui.app;
    // Keep the mounted children, including open folds and snapshot selections.
    let last = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<Element>)));
    let panel = if shown {
        // Read, so the last input shown follows a pane started.
        let _ = (ui.local.attached)();
        let current = app.details.read().shown.worktree.clone();
        let environment = app.shown_environment();
        let active = app
            .content
            .read()
            .active()
            .filter(|tab| tab.environment() == &environment)
            .cloned();
        let outside_git = {
            let hosts = app.hosts.read();
            let tree = tsumugi_core::tree::listed(hosts.work(&environment));
            let workspace = current.as_ref().and_then(|p| tree.workspace_of(p));
            workspace.is_some_and(|w| !w.git)
        };
        let live_input_ms = active.as_ref().and_then(|tab| {
            ui.hub
                .panes
                .borrow()
                .get(tab)
                .and_then(|pane| pane.last_input_ms())
        });
        let agent = app.agent_of(active.as_ref());
        let (tab_keys, back_keys) = {
            let chrome = app.chrome.read();
            let km = &chrome.keymap;
            let tab_keys = (0..9)
                .map(|at| {
                    km.keys_in(
                        &[Context::Details, Context::Global],
                        &details::tab_action(at),
                    )
                    .unwrap_or_default()
                })
                .collect::<Vec<_>>();
            let back_keys = km
                .keys_in(&[Context::Details, Context::Tree], &Action::CursorFold)
                .unwrap_or_default();
            (tab_keys, back_keys)
        };
        let kill_in = environment.clone();
        let panel = rsx! {
                details::DetailsPanel {
                        key: "{environment:?}",
                        worktree: current,
                        kind: if outside_git { details::Worktree::OutsideGit } else { details::Worktree::Repository },
                        live_input_ms,
                        agent,
                        tab_keys,
                        back_keys,
                        on_kill: move |(session, process): (Session, Process)| {
                            if let Some(ask) = Ask::kill_process(&kill_in, Some(&session), Some(&Entry::Process(process))) {
                                app.dispatch(Msg::Confirm(Box::new(ask)));
                            }
                        },
                        on_menu: move |m: details::LinkMenu| {
                            let target = if m.pinned {
                                Target::Pinned { at: m.at, file: m.file }
                            } else {
                                Target::Link { at: m.at, file: m.file }
                            };
                            app.dispatch(Msg::MenuOpen { x: m.x, y: m.y, target, reach: Reach::Here });
                        },
                    }
        };
        *last.borrow_mut() = Some(panel.clone());
        Some(panel)
    } else {
        last.borrow().clone()
    };
    let width = use_memo(move || app.chrome.read().panels.drawn().1)();
    rsx! {
        div { class: if focused { "app-panel details focused" } else { "app-panel details" },
            hidden: !shown,
            style: "width:{width}px",
            onmousedown: move |_| app.dispatch(Msg::Focus(Area::Details)),
            {panel}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    #[tokio::test]
    async fn row_events_survive_parent_redraws() {
        #[derive(Default)]
        struct Parent {
            redraw: Cell<Option<Signal<bool>>>,
            events: Cell<Option<RowEvents>>,
            compared: Cell<bool>,
        }
        #[component]
        fn Frame() -> Element {
            let parent = use_context::<Rc<Parent>>();
            let redraw = use_signal(|| false);
            parent.redraw.set(Some(redraw));
            let events = use_row_events(|_| {});
            if let Some(before) = parent.events.replace(Some(events)) {
                assert!(before == events);
                parent.compared.set(true);
            }
            rsx! {div {"{redraw()}"}}
        }
        let parent = Rc::new(Parent::default());
        let mut dom = VirtualDom::new(Frame).with_root_context(parent.clone());
        dom.rebuild_in_place();
        dom.in_runtime(|| parent.redraw.get().unwrap().set(true));
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        assert!(parent.compared.get());
    }
}
