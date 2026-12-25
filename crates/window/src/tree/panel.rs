//! The Tree section's rows, adding an environment and the sessions waiting
//! on the user. Its Find field belongs to the shared sidebar frame.

use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::tree;

use super::naming_field::NamingField;
use super::row::{RowContext, RowEvents, TreeRow, WaitingRow};
use crate::bridge::AppCtx;
use crate::components::{Hint, Keys, ListRow, RowSlot, SlotMark};
use crate::icons::Icon;
use crate::nav::Item;

/// `waiting_keys` go to the previous and the next session waiting.
#[component]
pub(crate) fn TreePanel(
    context: RowContext,
    on: RowEvents,
    waiting_keys: (Option<String>, Option<String>),
) -> Element {
    let app = use_context::<AppCtx>();
    let (rows, waiting, bulk) = {
        let view = context.structure.read();
        (
            view.rows().to_vec(),
            view.narrowed_waiting().to_vec(),
            crate::bulk_issues::tree_rows(&view, &app.hosts.read(), app.bulk_tree.read().group()),
        )
    };
    // A new entry's name is typed first among the entries of its directory.
    let naming = use_memo(move || app.overlays.read().naming.clone());
    let naming = naming().map(|naming| {
        let under = naming.under();
        let depth = context.structure.read().depth(&under) + 1;
        (under, naming, depth)
    });
    let empty = {
        let hosts = app.hosts.read();
        hosts
            .each()
            .all(|(_, host)| tree::listed(host.work.as_ref()).workspaces.is_empty())
    };
    let idle = !empty && {
        let view = context.structure.read();
        view.active_only()
            && view
                .rows()
                .iter()
                .all(|row| matches!(row, Item::Waiting(..)))
    };
    let (waiting_prev, waiting_next) = waiting_keys;
    rsx! {
        div { class: "sidebar-tree-body",
            div { class: "list-rows", style: "flex:1",
                if empty {
                    ListRow { kind: "dim", "No sessions yet" }
                }
                if idle {
                    ListRow { kind: "dim", "Nothing is working or waiting" }
                }
                for item in rows.into_iter().filter(|i| !matches!(i, Item::Waiting(_, _))) {
                    TreeRow { key: "{item:?}", bulk: bulk.items.get(&item).cloned(), item: item.clone(), context, on }
                    if let Some((under, naming, depth)) = naming.clone().filter(|(under, ..)| *under == item) {
                        NamingField { key: "naming-{under:?}", naming, depth }
                    }
                }
                button {
                    r#type: "button",
                    class: "list-row add-project",
                    title: "Make a new project of repositories on this computer or any work machine",
                    onclick: move |_| app.perform(Action::ProjectNew, None),
                    RowSlot { mark: SlotMark::Place { icon: Icon::Plus, hue: None } }
                    span { class: "list-row-name", "Add project…" }
                }
            }
            if !waiting.is_empty() {
                div { class: "sidebar-divider" }
                div { class: "sidebar-title",
                    span { "Waiting on you" }
                    Hint {
                        if let Some(k) = waiting_prev { Keys { keys: k } }
                        if let Some(k) = waiting_next { Keys { keys: k } }
                    }
                }
                div { class: "list-rows sidebar-inbox",
                    for (environment, it) in waiting {
                        WaitingRow { key: "w-{environment}-{it.session.id}", environment, waiting: it, on }
                    }
                }
            }
        }
    }
}
