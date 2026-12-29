use dioxus::prelude::*;
use tsumugi_model::ProviderModel;

use super::InlineField;
pub use tsumugi_window_shared::model_pick::{PickRow, first_at, rows, step};

/// What the field says while closed about the model `value`: the name the
/// provider gives it, else `value` itself.
fn shown(models: &[ProviderModel], value: &str) -> String {
    models
        .iter()
        .find(|model| model.id == value)
        .map_or_else(|| value.to_owned(), |model| model.name.clone())
}

/// The model of a session, chosen from the list of the provider by typing
/// part of what it is called, telling `onchange` the model's id, or empty for
/// Default.
///
/// - `models` is what the provider lists; empty until it answers, when the
///   text typed is the model.
/// - `onescape` is given an Escape pressed while the list is closed; with the
///   list open it only closes the list.
#[component]
pub fn ModelPicker(
    value: String,
    models: Vec<ProviderModel>,
    #[props(default)] class: String,
    #[props(default)] id: Option<String>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] disabled: bool,
    /// Whether text the provider does not list may be chosen, listed or not.
    #[props(default)]
    anything: bool,
    #[props(default)] default_label: Option<String>,
    #[props(default)] onescape: Option<EventHandler<()>>,
    onchange: EventHandler<String>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut open = use_signal(|| false);
    let mut at = use_signal(|| 0usize);
    let listed = rows(&models, &query(), &value, anything);
    let default_label = default_label.unwrap_or_else(|| "Default".into());
    let choose = {
        let value = value.clone();
        move |row: &PickRow| {
            if row.value() != value {
                onchange.call(row.value().to_owned());
            }
            open.set(false);
            query.set(String::new());
        }
    };
    let field = if open() {
        query()
    } else {
        shown(&models, &value)
    };
    rsx! {
        div { class: "model-picker",
            InlineField {
                class,
                id,
                value: field,
                aria_label,
                disabled,
                contained: true,
                placeholder: default_label.clone(),
                onfocus: {
                    let (models, value) = (models.clone(), value.clone());
                    move |_| {
                        query.set(String::new());
                        at.set(first_at(&rows(&models, "", &value, anything), "", &value));
                        open.set(true);
                    }
                },
                // Pressed again after a choice, which left the focus here.
                onpress: move |_| open.set(true),
                onblur: move |_| {
                    open.set(false);
                    query.set(String::new());
                },
                oninput: {
                    let (models, value) = (models.clone(), value.clone());
                    move |text: String| {
                        at.set(first_at(&rows(&models, &text, &value, anything), &text, &value));
                        query.set(text);
                        open.set(true);
                    }
                },
                onkey: {
                    let len = listed.len();
                    move |key: tsumugi_model::Key| match key.key.as_str() {
                        "ArrowDown" | "ArrowUp" => {
                            open.set(true);
                            at.set(step(at(), len, key.key == "ArrowDown"));
                        }
                        _ => {}
                    }
                },
                onenter: {
                    let (listed, mut choose) = (listed.clone(), choose.clone());
                    move |_| {
                        if open()
                            && let Some(row) = listed.get(at())
                        {
                            choose(row);
                        } else {
                            open.set(true);
                        }
                    }
                },
                onescape: move |_| {
                    if open() {
                        open.set(false);
                        query.set(String::new());
                    } else if let Some(escape) = onescape {
                        escape.call(());
                    }
                },
            }
            if open() && !disabled {
                div { class: "model-picker-list", role: "listbox",
                    for (n , row) in listed.iter().cloned().enumerate() {
                        div {
                            key: "{row.value()}",
                            class: if n == at() { "model-picker-row on" } else { "model-picker-row" },
                            role: "option",
                            aria_selected: row.value() == value.trim(),
                            // The field keeps the focus, which a click would
                            // take away before the row is chosen.
                            onmousedown: {
                                let (row, mut choose) = (row.clone(), choose.clone());
                                move |e: Event<MouseData>| {
                                    e.prevent_default();
                                    e.stop_propagation();
                                    choose(&row);
                                }
                            },
                            onmouseenter: move |_| at.set(n),
                            match &row {
                                PickRow::Default => rsx! {
                                    span { class: "model-picker-name", "{default_label}" }
                                },
                                PickRow::Listed { id, name, description } => rsx! {
                                    span { class: "model-picker-name", "{name}" }
                                    if name != id {
                                        span { class: "model-picker-id", "{id}" }
                                    }
                                    if !description.is_empty() {
                                        span { class: "model-picker-description", "{description}" }
                                    }
                                },
                                PickRow::Typed(text) => rsx! {
                                    span { class: "model-picker-name", "Use {text}" }
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}
