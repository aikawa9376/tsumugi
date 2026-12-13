//! The picker drawn over the window, whichever is open. It only draws: the
//! view state holds it, and its keys go there.

use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::hints;
use tsumugi_core::picker::Picking;

use crate::bridge::AppCtx;
use crate::components::{InlineField, KeyHint};

mod catch_up;
mod commands;
mod go;
mod interrupted;
mod notices;
mod resume;

#[component]
pub(crate) fn Picker() -> Element {
    let app = use_context::<AppCtx>();
    let open = app.picker.read().open.clone();
    // Keep the selected row and scope in view after they are drawn.
    let cursor = use_memo(move || app.picker.read().open.clone());
    use_effect(move || {
        let _ = cursor();
        document::eval(include_str!("../assets/js/picker-scroll.js"));
    });
    rsx! {
        if let Some(open) = open {
            match open {
                Picking::Go(picker) => rsx! { go::Go { picker: *picker } },
                Picking::Resume(list) => rsx! { resume::Resume { list } },
                Picking::Interrupted(list) => rsx! { interrupted::Interrupted { list } },
                Picking::Commands(list) => rsx! { commands::Commands { list } },
                Picking::Notices(list) => rsx! { notices::Notices { list } },
                Picking::CatchUp(list) => rsx! { catch_up::CatchUp { key: "{list.view}", list } },
            }
        }
    }
}

/// The picker's query field, which takes the keys while it is open: what it
/// does not type with goes to the picker.
#[component]
fn QueryField(query: String, #[props(default)] placeholder: String) -> Element {
    let app = use_context::<AppCtx>();
    rsx! {
        InlineField {
            class: "filter-field-input",
            value: query,
            placeholder,
            focus: true,
            oninput: move |text| app.dispatch(Msg::PickerQuery(text)),
            onkey: move |k| app.dispatch(Msg::PickerKey(k)),
        }
    }
}

/// The keys the picker open takes, each with what it does, along its foot.
#[component]
fn PickerKeys() -> Element {
    let app = use_context::<AppCtx>();
    let hints = match &app.picker.read().open {
        Some(open) => hints::picker(&app.chrome.read().keymap, open),
        None => Vec::new(),
    };
    rsx! {
        div { class: "picker-keys",
            for hint in hints {
                KeyHint { key: "{hint.keys}", keys: hint.keys.clone(), does: hint.does }
            }
        }
    }
}
