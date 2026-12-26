use dioxus::prelude::*;

/// Settings that belong together, under `title` when they have one.
#[component]
pub fn SettingGroup(#[props(default)] title: Option<String>, children: Element) -> Element {
    rsx! {
        section { class: "settings-section",
            if let Some(title) = title {
                h2 { class: "settings-section-title", "{title}" }
            }
            div { class: "settings-group", {children} }
        }
    }
}

/// Why something on the settings could not be done or read, in `children`.
#[component]
pub fn SettingsError(children: Element) -> Element {
    rsx! {
        div { class: "settings-error", {children} }
    }
}

/// One setting: what it is called and says on the left, its control on the
/// right.
#[component]
pub fn SettingRow(label: String, hint: String, children: Element) -> Element {
    rsx! {
        div { class: "settings-row",
            div { class: "settings-row-label",
                div { "{label}" }
                if !hint.is_empty() {
                    div { class: "settings-hint", "{hint}" }
                }
            }
            div { class: "settings-row-control", {children} }
        }
    }
}

/// A setting that is on or off, telling `onchange` which it became.
#[component]
pub fn Toggle(
    checked: bool,
    #[props(default)] disabled: bool,
    #[props(default)] label: Option<String>,
    onchange: EventHandler<bool>,
) -> Element {
    rsx! {
        input {
            class: "switch",
            r#type: "checkbox",
            role: "switch",
            aria_label: label,
            checked,
            disabled,
            onchange: move |e| onchange.call(e.checked()),
        }
    }
}

/// What a field is being typed into, which the settings must not take back
/// from it.
///
/// Dioxus writes an input's `value` again each time the field is drawn, so a
/// field that is drawn while it is typed into, as it is whenever the settings
/// or the window's state around it change, would show the stored value
/// instead of what was typed. While a field holds typed text it shows that
/// and ignores the stored value; leaving the field shows the stored value
/// again, which is what its `onchange` just made of the text.
#[derive(Clone, Copy)]
struct Typing(Signal<Option<String>>);

fn use_typing() -> Typing {
    Typing(use_signal(|| None))
}

impl Typing {
    /// What the field shows, given the `stored` value.
    fn shown(self, stored: String) -> String {
        self.0.read().clone().unwrap_or(stored)
    }

    fn typed(mut self, text: String) {
        self.0.set(Some(text));
    }

    fn left(mut self) {
        if self.0.peek().is_some() {
            self.0.set(None);
        }
    }
}

/// A line of text, telling `onchange` what it holds once it is left.
#[component]
pub fn TextField(
    value: String,
    #[props(default)] placeholder: Option<String>,
    /// The `datalist` offering what to type.
    #[props(default)]
    list: Option<String>,
    #[props(default)] aria_label: Option<String>,
    onchange: EventHandler<String>,
) -> Element {
    let typing = use_typing();
    rsx! {
        input {
            class: "settings-command",
            r#type: "text",
            list,
            aria_label,
            value: typing.shown(value),
            placeholder,
            oninput: move |e| typing.typed(e.value()),
            onchange: move |e| {
                onchange.call(e.value());
                typing.left();
            },
            onblur: move |_| typing.left(),
        }
    }
}

/// Lines of text, telling `onchange` what they hold once they are left.
#[component]
pub fn TextArea(
    value: String,
    #[props(default)] placeholder: Option<String>,
    onchange: EventHandler<String>,
) -> Element {
    let typing = use_typing();
    rsx! {
        textarea {
            class: "settings-env",
            value: typing.shown(value),
            placeholder,
            oninput: move |e| typing.typed(e.value()),
            onchange: move |e| {
                onchange.call(e.value());
                typing.left();
            },
            onblur: move |_| typing.left(),
        }
    }
}

/// A number from `min` to `max`, telling `onchange` what was typed.
#[component]
pub fn NumberField(
    value: String,
    min: String,
    max: String,
    #[props(default)] step: Option<String>,
    #[props(default)] placeholder: Option<String>,
    onchange: EventHandler<String>,
) -> Element {
    let typing = use_typing();
    rsx! {
        input {
            r#type: "number",
            min,
            max,
            step,
            placeholder,
            value: typing.shown(value),
            oninput: move |e| typing.typed(e.value()),
            onchange: move |e| {
                onchange.call(e.value());
                typing.left();
            },
            onblur: move |_| typing.left(),
        }
    }
}

/// A value and what it is called, one of a [`Select`]'s choices.
pub type Choice = (String, String);

/// `items`, each a value and what it is called, as a [`Select`]'s choices.
pub fn choices_of<V: ToString, N: ToString>(
    items: impl IntoIterator<Item = (V, N)>,
) -> Vec<Choice> {
    items
        .into_iter()
        .map(|(value, name)| (value.to_string(), name.to_string()))
        .collect()
}

/// Whether `value` is one of `choices` or of the choices of `groups`.
fn offers(value: &str, choices: &[Choice], groups: &[(String, Vec<Choice>)]) -> bool {
    choices
        .iter()
        .chain(groups.iter().flat_map(|(_, g)| g))
        .any(|(key, _)| key == value)
}

/// One of `choices`, each a value and what it is called, or of `groups`,
/// each choices under a title, telling `onchange` the value chosen. A
/// `value` none of them has is offered first, so what the settings hold
/// still shows.
#[component]
pub fn Select(
    #[props(default)] label: Option<String>,
    #[props(default)] class: Option<String>,
    #[props(default)] id: Option<String>,
    #[props(default)] disabled: bool,
    value: String,
    #[props(default)] choices: Vec<Choice>,
    #[props(default)] groups: Vec<(String, Vec<Choice>)>,
    onchange: EventHandler<String>,
) -> Element {
    let held = !offers(&value, &choices, &groups);
    rsx! {
        select {
            id,
            aria_label: label,
            class,
            disabled,
            onchange: move |e| onchange.call(e.value()),
            if held {
                option { value: value.clone(), selected: true, "{value}" }
            }
            for (key, name) in choices {
                option { key: "{key}", selected: value == key, value: key, "{name}" }
            }
            for (title, group) in groups {
                optgroup { key: "{title}", label: title,
                    for (key, name) in group {
                        option { key: "{key}", selected: value == key, value: key, "{name}" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use dioxus::core::{Mutation, Mutations};

    use super::*;

    #[derive(Clone, Default)]
    struct Probe {
        typing: Rc<Cell<Option<Typing>>>,
        stored: Rc<Cell<Option<Signal<String>>>>,
    }

    /// A field drawn as `TextField` draws it, whose parts a test can reach.
    #[component]
    fn Field() -> Element {
        let probe = use_context::<Probe>();
        let typing = use_typing();
        let stored = use_signal(|| "initial".to_string());
        probe.typing.set(Some(typing));
        probe.stored.set(Some(stored));
        rsx! { input { value: typing.shown(stored()) } }
    }

    /// The `value` the field is told to hold by what drawing it again did.
    async fn redrawn(dom: &mut VirtualDom) -> Option<String> {
        dom.wait_for_work().await;
        let mut edits = Mutations::default();
        dom.render_immediate(&mut edits);
        edits.edits.iter().rev().find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "value",
                value: dioxus::core::AttributeValue::Text(text),
                ..
            } => Some(text.clone()),
            _ => None,
        })
    }

    fn field() -> (VirtualDom, Probe) {
        let probe = Probe::default();
        let mut dom = VirtualDom::new(Field).with_root_context(probe.clone());
        dom.rebuild_in_place();
        (dom, probe)
    }

    #[tokio::test]
    async fn a_field_drawn_again_while_typed_into_keeps_what_was_typed() {
        let (mut dom, probe) = field();
        dom.in_runtime(|| probe.typing.get().unwrap().typed("my typ".into()));
        // The stored value comes again, as it does with each settings
        // update.
        dom.in_runtime(|| probe.stored.get().unwrap().set("initial".into()));
        assert_eq!(redrawn(&mut dom).await.as_deref(), Some("my typ"));
    }

    #[tokio::test]
    async fn a_field_typed_into_ignores_a_stored_value_that_changes() {
        let (mut dom, probe) = field();
        dom.in_runtime(|| probe.typing.get().unwrap().typed("my typ".into()));
        dom.in_runtime(|| probe.stored.get().unwrap().set("elsewhere".into()));
        assert_eq!(redrawn(&mut dom).await.as_deref(), Some("my typ"));
    }

    #[tokio::test]
    async fn a_field_left_shows_the_stored_value_again() {
        let (mut dom, probe) = field();
        dom.in_runtime(|| probe.typing.get().unwrap().typed("my typ".into()));
        dom.in_runtime(|| {
            probe.stored.get().unwrap().set("my typed".into());
            probe.typing.get().unwrap().left();
        });
        assert_eq!(redrawn(&mut dom).await.as_deref(), Some("my typed"));
    }

    #[test]
    fn a_value_among_the_choices_is_offered() {
        let choices = choices_of([("on", "On"), ("off", "Off")]);
        assert!(offers("off", &choices, &[]));
    }

    #[test]
    fn a_value_among_a_groups_choices_is_offered() {
        let groups = vec![("Cursor".to_string(), choices_of([("cursor.down", "Down")]))];
        assert!(offers("cursor.down", &[], &groups));
    }

    #[test]
    fn a_value_no_choice_has_is_not_offered() {
        let choices = choices_of([("on", "On")]);
        let groups = vec![("Cursor".to_string(), choices_of([("cursor.down", "Down")]))];
        assert!(!offers("sideways", &choices, &groups));
    }
}

/// Keep the value in the browser input until the form goes away.
#[component]
pub(crate) fn SecretInput(id: String, disabled: bool, oninput: EventHandler<String>) -> Element {
    rsx! {
        input { id, class: "form-field", r#type: "password", autocomplete: "off",
            spellcheck: false, disabled, oninput: move |e| oninput.call(e.value()) }
    }
}
