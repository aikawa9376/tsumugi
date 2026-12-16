use dioxus::prelude::*;
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{Agent, ProfileModels, ProviderModel};

use super::InlineField;

/// The models the provider of `profile` lists, when `agent` is the agent the
/// profile is now; none until it has answered.
pub fn models_of<'a>(
    catalog: &'a [ProfileModels],
    profile: &ProfileId,
    agent: Option<Agent>,
) -> &'a [ProviderModel] {
    catalog
        .iter()
        .find(|entry| &entry.profile == profile && agent.is_none_or(|agent| entry.agent == agent))
        .and_then(|entry| entry.models.as_deref())
        .unwrap_or_default()
}

/// One row of the model list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickRow {
    /// The choice left to the agent: no model.
    Default,
    /// A model the provider lists.
    Listed {
        id: String,
        name: String,
        description: String,
    },
    /// Text the provider does not list, used as it is: what is typed, or
    /// the model already chosen.
    Typed(String),
}

impl PickRow {
    /// The model the row chooses; empty for Default.
    pub fn value(&self) -> &str {
        match self {
            Self::Default => "",
            Self::Listed { id, .. } | Self::Typed(id) => id,
        }
    }
}

/// Whether `model` has every word of `query` in its id, name or description.
fn matches(model: &ProviderModel, query: &str) -> bool {
    let haystack = [
        &model.id,
        &model.name,
        &model.description,
        model.resolved.as_deref().unwrap_or_default(),
    ]
    .map(|text| text.to_lowercase())
    .join("\n");
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

/// The rows to list for `models` while `query` is typed and `kept` is the
/// model chosen: Default, the models that match, and last the text that is
/// not one of them, which is `query` where text outside the list may be
/// chosen, and else `kept`, so a model outside the list stays choosable and
/// stays chosen. That text may be chosen with `anything`, and while the
/// provider has listed no model, since then nothing says it is wrong.
pub fn rows(models: &[ProviderModel], query: &str, kept: &str, anything: bool) -> Vec<PickRow> {
    let (query, kept) = (query.trim(), kept.trim());
    let mut rows = vec![PickRow::Default];
    rows.extend(
        models
            .iter()
            .filter(|model| matches(model, query))
            .map(|model| PickRow::Listed {
                id: model.id.clone(),
                name: model.name.clone(),
                description: model.description.clone(),
            }),
    );
    let text = if query.is_empty() || !(anything || models.is_empty()) {
        kept
    } else {
        query
    };
    if !text.is_empty() && !models.iter().any(|model| model.id == text) {
        rows.push(PickRow::Typed(text.to_owned()));
    }
    rows
}

/// The row to mark when the list opens or `query` changes: the model chosen
/// while nothing is typed, else the first row that is not Default, which is
/// what Enter takes.
pub fn first_at(rows: &[PickRow], query: &str, kept: &str) -> usize {
    if query.trim().is_empty() {
        rows.iter()
            .position(|row| row.value() == kept.trim())
            .unwrap_or(0)
    } else {
        usize::from(rows.len() > 1)
    }
}

/// The row after moving from `at` through `len` rows, down or up; the first
/// and last stop it.
pub fn step(at: usize, len: usize, down: bool) -> usize {
    if down {
        (at + 1).min(len.saturating_sub(1))
    } else {
        at.saturating_sub(1)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, name: &str, description: &str) -> ProviderModel {
        ProviderModel {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            ..Default::default()
        }
    }

    fn catalog() -> Vec<ProviderModel> {
        vec![
            model("opus", "Opus 4.7", "Most capable for complex work"),
            model("sonnet", "Sonnet 4.6", "Best for everyday tasks"),
            model("haiku", "Haiku 4.5", "Fastest for quick answers"),
        ]
    }

    fn values(rows: &[PickRow]) -> Vec<&str> {
        rows.iter().map(PickRow::value).collect()
    }

    #[test]
    fn a_model_is_found_by_any_part_of_its_id_name_or_description_in_any_order() {
        let models = catalog();
        assert_eq!(
            values(&rows(&models, "", "", false)),
            ["", "opus", "sonnet", "haiku"]
        );
        assert_eq!(values(&rows(&models, "SON", "", false))[1], "sonnet");
        assert_eq!(
            values(&rows(&models, "4.6 sonnet", "", true)),
            ["", "sonnet", "4.6 sonnet"]
        );
        assert_eq!(values(&rows(&models, "everyday", "", false))[1], "sonnet");
        assert_eq!(
            values(&rows(&models, "capable complex", "", false))[1],
            "opus"
        );
    }

    #[test]
    fn the_list_offers_default_first_and_text_it_does_not_list_as_typed() {
        let models = catalog();
        let found = rows(&models, "gpt-9", "", true);
        assert_eq!(found.first(), Some(&PickRow::Default));
        assert_eq!(found.last(), Some(&PickRow::Typed("gpt-9".into())));
        // A model typed in full is the listed one, not a second row.
        assert_eq!(values(&rows(&models, "opus", "", false)), ["", "opus"]);
        // Where the provider has listed, text it does not list is not offered
        // unless anything goes; the model kept still is.
        assert_eq!(values(&rows(&models, "gpt-9", "", false)), [""]);
        assert_eq!(
            values(&rows(&models, "gpt-9", "custom", false)),
            ["", "custom"]
        );
        // Before the provider answers, the text typed is the choice.
        assert_eq!(
            rows(&[], " my-model ", "", false),
            [PickRow::Default, PickRow::Typed("my-model".into())]
        );
    }

    #[test]
    fn a_model_outside_the_list_stays_offered_while_nothing_is_typed() {
        let models = catalog();
        assert_eq!(
            rows(&models, "", "custom", false).last(),
            Some(&PickRow::Typed("custom".into()))
        );
        assert_eq!(
            values(&rows(&models, "", "sonnet", false)),
            ["", "opus", "sonnet", "haiku"]
        );
    }

    #[test]
    fn the_arrow_keys_stay_inside_the_list() {
        assert_eq!(step(0, 3, false), 0);
        assert_eq!(step(0, 3, true), 1);
        assert_eq!(step(2, 3, true), 2);
        assert_eq!(step(0, 0, true), 0);
    }

    #[test]
    fn opening_marks_the_model_chosen_and_typing_marks_the_best_match() {
        let models = catalog();
        let all = rows(&models, "", "sonnet", false);
        assert_eq!(first_at(&all, "", "sonnet"), 2);
        assert_eq!(first_at(&all, "", ""), 0);
        let found = rows(&models, "haiku", "sonnet", false);
        assert_eq!(first_at(&found, "haiku", "sonnet"), 1);
        assert_eq!(first_at(&rows(&[], "", "", false), "x", ""), 0);
    }
}
