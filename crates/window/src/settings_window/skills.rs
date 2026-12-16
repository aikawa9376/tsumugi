//! The skills on the work machine: which there are and where they came
//! from, what one says, the ones tsumugi ships put in or brought up to date,
//! and skills other people published added after the user confirmed what
//! they are. What the page decides is in `tsumugi_core::skills_page`; this
//! draws it and sends its asks.

use dioxus::prelude::*;
use tsumugi_core::skills_page::{self as page, Add, Filter, OriginFilter};
use tsumugi_model::skills::{
    ShippedOutcome, SkillEntry, SkillInventory, SkillPreview, SkillProposal,
};
use tsumugi_protocol::{Answer, Ask};

use crate::components::{Button, ConfirmInline, Select, SettingGroup, SettingsError, choices_of};
use crate::icons::{Icon, IconView};
use crate::link::{Link, refusal};

/// What a change came to, told above the page until the next one.
#[derive(Debug, Clone, PartialEq)]
enum Notice {
    Done(String),
    Failed(String),
}

/// What the work host last listed: nothing before it answers.
type Inventory = Option<Result<SkillInventory, String>>;

/// What the page holds, all of it signals, so a handler takes it by copy.
#[derive(Clone, Copy, PartialEq)]
struct State {
    link: Signal<Link>,
    inventory: Signal<Inventory>,
    filter: Signal<Filter>,
    /// The place and the name of the skill whose details are open.
    selected: Signal<Option<(String, String)>>,
    preview: Signal<Option<Result<SkillPreview, String>>>,
    deleting: Signal<bool>,
    notice: Signal<Option<Notice>>,
    /// What the last run of shipped skills came to.
    report: Signal<Vec<ShippedOutcome>>,
    forcing: Signal<bool>,
    /// The shipped skill being installed, and the places chosen for it.
    installing: Signal<Option<String>>,
    chosen: Signal<Vec<String>>,
    adding: Signal<Option<Add>>,
    /// A change is under way.
    busy: Signal<bool>,
}

impl State {
    /// Send `ask` and give `then` the answer, whenever it comes.
    fn ask(self, ask: Ask, then: impl FnOnce(Answer) + 'static) {
        let answer = self.link.peek().ask(ask);
        spawn(async move { then(answer.await) });
    }

    /// List the skills again.
    fn reload(mut self) {
        self.ask(Ask::ListSkills, move |answer| match answer {
            Answer::Skills(found) => {
                let open = self.selected.peek().clone();
                if open.is_some_and(|(place, name)| {
                    !found
                        .entries
                        .iter()
                        .any(|e| e.place == place && e.name == name)
                }) {
                    self.selected.set(None);
                }
                self.inventory.set(Some(Ok(found)));
            }
            other => {
                let text = refusal(other);
                if matches!(*self.inventory.peek(), Some(Ok(_))) {
                    self.notice.set(Some(Notice::Failed(text)));
                } else {
                    self.inventory.set(Some(Err(text)));
                }
            }
        });
    }

    /// Open the details of a skill, or close them when they are open.
    fn select(mut self, place: String, name: String) {
        self.deleting.set(false);
        if self.selected.peek().as_ref() == Some(&(place.clone(), name.clone())) {
            self.selected.set(None);
            return;
        }
        self.selected.set(Some((place.clone(), name.clone())));
        self.preview.set(None);
        let ask = Ask::PreviewSkill {
            place: place.clone(),
            name: name.clone(),
        };
        self.ask(ask, move |answer| {
            // Another skill was opened meanwhile.
            if self.selected.peek().as_ref() != Some(&(place, name)) {
                return;
            }
            self.preview.set(Some(match answer {
                Answer::SkillPreview(preview) => Ok(preview),
                other => Err(refusal(other)),
            }));
        });
    }

    fn delete(mut self, place: String, name: String) {
        self.busy.set(true);
        self.ask(Ask::DeleteSkill { place, name }, move |answer| {
            self.busy.set(false);
            match answer {
                Answer::SkillDeleted(done) => {
                    self.selected.set(None);
                    self.deleting.set(false);
                    self.notice
                        .set(Some(Notice::Done(page::deleted_notice(&done))));
                    self.reload();
                }
                other => {
                    self.deleting.set(false);
                    self.notice.set(Some(Notice::Failed(refusal(other))));
                }
            }
        });
    }

    /// Send `asks` one after another, and report what came of each place.
    /// `replacing` is a run that replaces what an earlier one left alone,
    /// whose report it amends.
    fn change_shipped(mut self, asks: Vec<Ask>, replacing: bool) {
        self.busy.set(true);
        self.notice.set(None);
        let link = self.link.peek().clone();
        spawn(async move {
            let mut outcomes = Vec::new();
            let mut failed = None;
            for ask in asks {
                match link.ask(ask).await {
                    Answer::ShippedSkills { outcomes: o } => outcomes.extend(o),
                    other => {
                        failed = Some(refusal(other));
                        break;
                    }
                }
            }
            let report = if replacing {
                page::after_force(&self.report.peek(), outcomes)
            } else {
                outcomes
            };
            self.report.set(report);
            self.forcing.set(false);
            self.installing.set(None);
            if let Some(text) = failed {
                self.notice.set(Some(Notice::Failed(text)));
            }
            self.busy.set(false);
            self.reload();
        });
    }

    /// Take a step of adding a skill, and send the ask it makes.
    fn advance(mut self, step: impl FnOnce(Add) -> (Add, Option<Ask>)) {
        let Some(current) = self.adding.peek().clone() else {
            return;
        };
        let (next, ask) = step(current);
        self.adding.set(Some(next));
        let Some(ask) = ask else { return };
        let installing = matches!(ask, Ask::InstallExternalSkill { .. });
        self.ask(ask, move |answer| {
            let Some(flow) = self.adding.peek().clone() else {
                return;
            };
            if installing {
                let next = flow.installed(answer);
                let installed = matches!(next, Add::Installed(_));
                self.adding.set(Some(next));
                if installed {
                    self.reload();
                }
            } else {
                self.adding.set(Some(flow.resolved(answer)));
            }
        });
    }

    /// One step back in adding a skill, or out of it from the first.
    fn back(mut self) {
        let previous = self.adding.peek().clone().and_then(Add::back);
        self.adding.set(previous);
    }

    /// Change what is typed to name the skill to add.
    fn edit_form(mut self, edit: impl FnOnce(&mut tsumugi_core::skills_page::Form)) {
        self.adding.with_mut(|flow| {
            if let Some(Add::Naming { form, error }) = flow {
                edit(form);
                *error = None;
            }
        });
    }
}

/// The page: the skills there are, those tsumugi ships and adding more.
#[component]
pub(super) fn SkillsPane(supported: bool) -> Element {
    if !supported {
        return rsx! {
            SettingGroup {
                p { class: "settings-agent-note",
                    "This work host is too old to manage skills from here. Update the work host, then open this page again."
                }
            }
        };
    }
    rsx! { Skills {} }
}

#[component]
fn Skills() -> Element {
    let link = use_context::<Link>();
    let state = State {
        link: use_signal(|| link),
        inventory: use_signal(|| None),
        filter: use_signal(Filter::default),
        selected: use_signal(|| None),
        preview: use_signal(|| None),
        deleting: use_signal(|| false),
        notice: use_signal(|| None),
        report: use_signal(Vec::new),
        forcing: use_signal(|| false),
        installing: use_signal(|| None),
        chosen: use_signal(Vec::new),
        adding: use_signal(|| None),
        busy: use_signal(|| false),
    };
    // Listed when the page opens, and again after each change.
    use_effect(move || state.reload());
    rsx! {
        match (state.notice)() {
            Some(Notice::Done(text)) => rsx! { div { class: "settings-notice", role: "status", "{text}" } },
            Some(Notice::Failed(text)) => rsx! { SettingsError { "{text}" } },
            None => rsx! {},
        }
        Installed { state }
        Shipped { state }
        Adding { state }
    }
}

/// Every skill found, narrowed by what the user asks, with the details of
/// the one open.
#[component]
fn Installed(state: State) -> Element {
    let mut filter = state.filter;
    let shown = state.inventory.read().clone();
    let current = filter();
    rsx! {
        SettingGroup { title: "Installed skills",
            match shown {
                None => rsx! { p { class: "settings-agent-note", "Reading the skills on this machine…" } },
                Some(Err(text)) => rsx! {
                    div { class: "skills-pad",
                        SettingsError { "Could not list the skills: {text}" }
                        Button { onclick: move |_| state.reload(), "Try again" }
                    }
                },
                Some(Ok(found)) => {
                    let places = std::iter::once(("".to_string(), "All places".to_string()))
                        .chain(found.places.iter().map(|p| (p.id.clone(), page::place_label(p))))
                        .collect::<Vec<_>>();
                    let groups = page::grouped(&found, &current);
                    rsx! {
                        div { class: "skills-bar",
                            input {
                                class: "skills-words",
                                r#type: "search",
                                placeholder: "Search name or description",
                                aria_label: "Search skills",
                                value: "{current.words}",
                                oninput: move |e| filter.with_mut(|f| f.words = e.value()),
                            }
                            Select {
                                label: "Origin",
                                value: current.origin.key(),
                                choices: choices_of(OriginFilter::EVERY.map(|o| (o.key(), o.label()))),
                                onchange: move |key: String| filter.with_mut(|f| f.origin = OriginFilter::from_key(&key)),
                            }
                            Select {
                                label: "Place",
                                value: current.place.clone().unwrap_or_default(),
                                choices: places,
                                onchange: move |id: String| filter.with_mut(|f| f.place = (!id.is_empty()).then_some(id)),
                            }
                            Button { title: "List the skills again", onclick: move |_| state.reload(),
                                IconView { icon: Icon::Refresh, size: 14 }
                                "Refresh"
                            }
                        }
                        if groups.is_empty() {
                            p { class: "settings-agent-note skills-pad",
                                if current.narrows() { "No skill matches." } else { "No skills yet." }
                            }
                        }
                        for group in groups {
                            section { key: "{group.place.id}", class: "skills-place",
                                div { class: "skills-place-head",
                                    strong { "{group.place.label}" }
                                    span { class: "settings-mono", "{group.place.folder.display()}" }
                                    if !group.place.exists {
                                        span { "not made yet" }
                                    }
                                }
                                div { class: "skills-list",
                                    for entry in group.entries {
                                        SkillRow { key: "{entry.place}/{entry.name}", state, entry: entry.clone() }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One skill of the list, and its details while it is open.
#[component]
fn SkillRow(state: State, entry: SkillEntry) -> Element {
    let open = (state.selected)() == Some((entry.place.clone(), entry.name.clone()));
    let (place, name) = (entry.place.clone(), entry.name.clone());
    rsx! {
        button {
            r#type: "button",
            class: if open { "skills-row on" } else { "skills-row" },
            aria_expanded: "{open}",
            onclick: move |_| state.select(place.clone(), name.clone()),
            span { class: "skills-row-text",
                span { class: "skills-row-name", "{entry.name}" }
                span { class: "skills-row-desc", "{entry.description}" }
            }
            Badge { entry: entry.clone() }
        }
        if open {
            Details { state, entry }
        }
    }
}

#[component]
fn Badge(entry: SkillEntry) -> Element {
    rsx! {
        span {
            class: "skills-badge {page::origin_kind(&entry.origin)}",
            title: page::origin_detail(&entry.origin).unwrap_or_default(),
            "{page::origin_label(&entry.origin)}"
        }
    }
}

/// What one skill says and where it is, with what can be done to it.
#[component]
fn Details(state: State, entry: SkillEntry) -> Element {
    let preview = (state.preview)();
    let mut deleting = state.deleting;
    let busy = (state.busy)();
    let (place, name) = (entry.place.clone(), entry.name.clone());
    rsx! {
        div { class: "skills-detail",
            div { class: "skills-detail-facts",
                span { class: "settings-mono", "{entry.path.display()}" }
                if let Some(text) = page::origin_detail(&entry.origin) {
                    span { "{text}" }
                }
                if let Some(note) = &entry.note {
                    span { "{note}" }
                }
            }
            match preview {
                None => rsx! { p { class: "settings-agent-note", "Reading SKILL.md…" } },
                Some(Err(text)) => rsx! { SettingsError { "Could not read SKILL.md: {text}" } },
                Some(Ok(preview)) => rsx! {
                    pre { class: "skills-preview", tabindex: "0", "{preview.text}" }
                    if preview.truncated {
                        p { class: "settings-agent-note",
                            "Only the start is shown: SKILL.md is {page::size_label(preview.bytes)}."
                        }
                    }
                },
            }
            if deleting() {
                ConfirmInline {
                    question: "Delete {entry.name}?",
                    confirm: "Delete",
                    busy,
                    onconfirm: move |()| state.delete(place.clone(), name.clone()),
                    onkeep: move |()| deleting.set(false),
                    p { class: "settings-agent-note", "{page::delete_consequence(&entry)}" }
                }
            } else {
                div { class: "settings-page-actions",
                    Button { kind: "danger", disabled: busy, onclick: move |_| deleting.set(true),
                        IconView { icon: Icon::Trash, size: 14 }
                        "Delete…"
                    }
                }
            }
        }
    }
}

/// The skills tsumugi ships: how each stands in each place, put in places
/// or brought up to date, and what each place came to.
#[component]
fn Shipped(state: State) -> Element {
    let Some(Ok(found)) = state.inventory.read().clone() else {
        return rsx! {};
    };
    let (busy, report) = ((state.busy)(), state.report.read().clone());
    let mut forcing = state.forcing;
    let mut installing = state.installing;
    let mut chosen = state.chosen;
    let left = page::force_asks(&report);
    rsx! {
        SettingGroup { title: "Skills that come with tsumugi",
            div { class: "skills-pad",
                p { class: "settings-agent-note",
                    "Each is a short note telling an agent when to use it; the guide itself follows tsumugi. A copy you changed is never touched unless you ask."
                }
                div { class: "settings-page-actions",
                    Button { disabled: busy, onclick: move |_| state.change_shipped(vec![page::update_all_ask()], false),
                        IconView { icon: Icon::Refresh, size: 14 }
                        "Update all shipped skills"
                    }
                }
                for skill in found.shipped.clone() {
                    div { key: "{skill.name}", class: "skills-shipped",
                        div { class: "skills-shipped-head",
                            strong { "{skill.name}" }
                            span { class: "settings-hint", "{skill.description}" }
                        }
                        ul { class: "skills-standings",
                            for s in skill.places.clone() {
                                li { key: "{s.place}",
                                    span { "{page::place_of(&found, &s.place).map_or(s.place.clone(), page::place_label)}" }
                                    span { class: "login-standing", "{page::standing_label(s.standing)}" }
                                }
                            }
                        }
                        if installing().as_deref() == Some(skill.name.as_str()) {
                            div { class: "skills-picker",
                                for p in found.places.clone() {
                                    label { key: "{p.id}", class: "skills-pick",
                                        input {
                                            r#type: "checkbox",
                                            checked: chosen.read().contains(&p.id),
                                            onchange: {
                                                let id = p.id.clone();
                                                move |e| chosen.with_mut(|c| {
                                                    c.retain(|x| *x != id);
                                                    if e.checked() { c.push(id.clone()); }
                                                })
                                            },
                                        }
                                        "{page::place_label(&p)}"
                                    }
                                }
                                div { class: "settings-page-actions",
                                    Button {
                                        kind: "primary",
                                        disabled: busy || chosen.read().is_empty(),
                                        onclick: {
                                            let name = skill.name.clone();
                                            move |_| {
                                                if let Some(ask) = page::install_ask(&name, &chosen.peek()) {
                                                    state.change_shipped(vec![ask], false);
                                                }
                                            }
                                        },
                                        "Install"
                                    }
                                    Button { onclick: move |_| installing.set(None), "Cancel" }
                                }
                            }
                        } else {
                            div { class: "settings-page-actions",
                                Button {
                                    disabled: busy,
                                    onclick: {
                                        let name = skill.name.clone();
                                        move |_| {
                                            chosen.set(Vec::new());
                                            installing.set(Some(name.clone()));
                                        }
                                    },
                                    IconView { icon: Icon::Plus, size: 14 }
                                    "Install to…"
                                }
                            }
                        }
                    }
                }
                if !report.is_empty() {
                    ul { class: "skills-report", aria_label: "What came of each place",
                        for (i, outcome) in report.iter().enumerate() {
                            li { key: "{i}", class: if page::outcome_failed(outcome) { "fail" } else { "" },
                                "{page::outcome_line(outcome, &found)}"
                            }
                        }
                    }
                }
                if !left.is_empty() {
                    if forcing() {
                        ConfirmInline {
                            question: "Replace the copies that were left alone?",
                            confirm: "Replace",
                            busy,
                            onconfirm: {
                                let left = left.clone();
                                move |()| state.change_shipped(left.clone(), true)
                            },
                            onkeep: move |()| forcing.set(false),
                            p { class: "settings-agent-note",
                                "Each is moved whole to a backup first, and the result tells where, so what you changed is not lost."
                            }
                        }
                    } else {
                        div { class: "settings-page-actions",
                            Button { disabled: busy, onclick: move |_| forcing.set(true), "Replace the copies left alone…" }
                        }
                    }
                }
            }
        }
    }
}

/// Adding a skill other people published, step by step, up to the
/// confirmation that alone installs it.
#[component]
fn Adding(state: State) -> Element {
    let mut adding = state.adding;
    let Some(Ok(found)) = state.inventory.read().clone() else {
        return rsx! {};
    };
    let flow = adding();
    rsx! {
        SettingGroup { title: "Add a skill from a repository",
            div { class: "skills-pad",
                match flow {
                    None => rsx! {
                        p { class: "settings-agent-note",
                            "Skills other people published on GitHub, found here or by name. Nothing is written until you have read what it would do and confirmed."
                        }
                        div { class: "settings-page-actions",
                            Button {
                                disabled: found.places.is_empty(),
                                onclick: {
                                    let target = page::default_target(&found).map(|p| p.id.clone()).unwrap_or_default();
                                    move |_| adding.set(Some(Add::start(target.clone())))
                                },
                                IconView { icon: Icon::Plus, size: 14 }
                                "Add a skill…"
                            }
                        }
                    },
                    Some(Add::Naming { form, error }) => rsx! { Naming { state, found: found.clone(), form, error } },
                    Some(Add::Resolving { form }) => rsx! {
                        p { class: "settings-agent-note", role: "status", "Reading {form.source.trim()}…" }
                    },
                    Some(Add::Choosing { source, commit, candidates, .. }) => rsx! {
                        p { class: "settings-agent-note", "{source} holds several skills at {commit}. Which one?" }
                        div { class: "skills-list",
                            for c in candidates {
                                button {
                                    key: "{c.path}/{c.name}",
                                    r#type: "button",
                                    class: "skills-row",
                                    onclick: {
                                        let c = c.clone();
                                        move |_| state.advance(|flow| flow.choose(&c))
                                    },
                                    span { class: "skills-row-text",
                                        span { class: "skills-row-name", "{c.name}" }
                                        span { class: "skills-row-desc settings-mono", "{c.path}" }
                                    }
                                }
                            }
                        }
                        div { class: "settings-page-actions",
                            Button { onclick: move |_| state.back(), "Back" }
                        }
                    },
                    Some(Add::Reviewing { proposal, error, .. }) => rsx! {
                        Review { state, proposal, error, busy: false }
                    },
                    Some(Add::Installing { proposal, .. }) => rsx! {
                        Review { state, proposal, error: None, busy: true }
                    },
                    Some(Add::Installed(done)) => rsx! {
                        div { class: "settings-notice", role: "status",
                            "Installed {done.folder.display()}: {done.files} files, {page::size_label(done.bytes)}."
                        }
                        div { class: "settings-page-actions",
                            Button { onclick: move |_| adding.set(None), "Done" }
                        }
                    },
                }
            }
        }
    }
}

/// Naming the skill: typed, or found by searching skills.sh, and where it
/// goes.
#[component]
fn Naming(
    state: State,
    found: SkillInventory,
    form: tsumugi_core::skills_page::Form,
    error: Option<String>,
) -> Element {
    let mut adding = state.adding;
    let mut query = use_signal(String::new);
    let mut results =
        use_signal(|| None::<Result<Vec<tsumugi_model::skills::SkillSearchResult>, String>>);
    let mut searching = use_signal(|| false);
    let mut picked = use_signal(|| None::<String>);
    let mut search = move || {
        let text = query.peek().trim().to_string();
        if text.is_empty() {
            return;
        }
        searching.set(true);
        state.ask(Ask::SearchSkills { query: text }, move |answer| {
            searching.set(false);
            results.set(Some(match answer {
                Answer::SkillSearch { results } => Ok(results),
                other => Err(refusal(other)),
            }));
        });
    };
    let places = found
        .places
        .iter()
        .map(|p| (p.id.clone(), page::place_label(p)))
        .collect::<Vec<_>>();
    rsx! {
        if let Some(text) = error {
            SettingsError { "{text}" }
        }
        label { class: "skills-field",
            span { "Repository" }
            input {
                class: "settings-command skills-wide",
                r#type: "text",
                placeholder: "owner/repo, owner/repo/folder, or a GitHub address",
                value: "{form.source}",
                oninput: move |e| state.edit_form(|f| {
                    f.source = e.value();
                    f.skill = None;
                }),
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        state.advance(Add::resolve);
                    }
                },
            }
        }
        if let Some(skill) = &form.skill {
            p { class: "settings-agent-note", "Skill: {skill}" }
        }
        label { class: "skills-field",
            span { "Or search skills.sh" }
            span { class: "skills-search",
                input {
                    class: "settings-command skills-wide",
                    r#type: "search",
                    placeholder: "pdf, react, testing…",
                    value: "{query}",
                    oninput: move |e| query.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            search();
                        }
                    },
                }
                Button { disabled: searching() || query.read().trim().is_empty(), onclick: move |_| search(),
                    IconView { icon: Icon::Search, size: 14 }
                    "Search"
                }
            }
        }
        match results() {
            None => rsx! {},
            Some(Err(text)) => rsx! { SettingsError { "Could not search: {text}" } },
            Some(Ok(list)) if list.is_empty() => rsx! { p { class: "settings-agent-note", "Nothing found." } },
            Some(Ok(list)) => rsx! {
                div { class: "skills-list",
                    for r in list {
                        button {
                            key: "{r.source}/{r.name}",
                            r#type: "button",
                            class: "skills-row",
                            disabled: !r.fetchable,
                            title: if r.fetchable { "" } else { "Not on GitHub, so tsumugi cannot fetch it" },
                            onclick: {
                                let r = r.clone();
                                move |_| {
                                    let mut outcome = Ok(());
                                    state.edit_form(|f| outcome = f.pick(&r));
                                    picked.set(outcome.err());
                                }
                            },
                            span { class: "skills-row-text",
                                span { class: "skills-row-name", "{r.name}" }
                                span { class: "skills-row-desc", "{r.source}" }
                            }
                            if let Some(n) = r.installs {
                                span { class: "skills-badge", "{n} installs" }
                            }
                            if !r.fetchable {
                                span { class: "skills-badge broken", "not on GitHub" }
                            }
                        }
                    }
                }
            },
        }
        if let Some(text) = picked() {
            SettingsError { "{text}" }
        }
        label { class: "skills-field",
            span { "Place" }
            Select {
                label: "Place the skill goes to",
                value: form.target.clone(),
                choices: places,
                onchange: move |id: String| state.edit_form(|f| f.target = id),
            }
        }
        label { class: "skills-field",
            span { "Folder name" }
            input {
                class: "settings-command",
                r#type: "text",
                placeholder: "the skill's own, unless another is needed",
                value: "{form.name}",
                oninput: move |e| state.edit_form(|f| f.name = e.value()),
            }
        }
        div { class: "settings-page-actions",
            Button { kind: "primary", onclick: move |_| state.advance(Add::resolve), "Read the repository" }
            Button { onclick: move |_| adding.set(None), "Cancel" }
        }
    }
}

/// What installing would do, which only a click here sends: where it comes
/// from, what would be written and what stands in the way, and the skill
/// itself, which an agent will read as instructions.
#[component]
fn Review(
    state: State,
    proposal: Box<SkillProposal>,
    error: Option<String>,
    busy: bool,
) -> Element {
    let ok = page::can_confirm(&proposal);
    let token = &proposal.token;
    rsx! {
        if let Some(text) = error {
            SettingsError { "{text}" }
        }
        p { class: "settings-confirm-head", "Install {token.name}?" }
        dl { class: "skills-facts",
            dt { "Repository" }
            dd { "{token.source}" }
            dt { "Commit" }
            dd { class: "settings-mono", "{token.commit}" }
            if let Some(reference) = &proposal.reference {
                dt { "Branch or tag" }
                dd { "{reference}" }
            }
            dt { "Folder written" }
            dd { class: "settings-mono", "{proposal.folder.display()}" }
            if !proposal.description.is_empty() {
                dt { "Description" }
                dd { "{proposal.description}" }
            }
        }
        if !proposal.conflicts.is_empty() {
            ul { class: "skills-conflicts", aria_label: "What stands in the way",
                for (i, c) in proposal.conflicts.iter().enumerate() {
                    li { key: "{i}", class: if c.blocking { "fail" } else { "warn" },
                        strong { "{page::conflict_label(c.kind)}" }
                        if c.blocking { " — blocks the install. " } else { " — " }
                        "{c.message}"
                    }
                }
            }
        }
        p { class: "skills-subhead",
            "Files ({proposal.files.len()}, {page::size_label(proposal.total_bytes)})"
        }
        ul { class: "skills-files settings-mono",
            for f in proposal.files.iter() {
                li { key: "{f.path}", "{page::file_line(f)}" }
            }
        }
        p { class: "skills-subhead", "SKILL.md" }
        pre { class: "skills-preview", tabindex: "0", "{proposal.skill_md}" }
        div { class: "skills-warning", role: "note",
            IconView { icon: Icon::AlertTriangle, size: 14 }
            span {
                "A skill written by someone else is read by your agents as instructions, and can tell them to do things you did not ask for, such as run commands or send what they find. Read the whole of SKILL.md and the files above before you install it. It is never replaced later, and never updated by tsumugi."
            }
        }
        div { class: "settings-page-actions",
            Button {
                kind: "primary",
                disabled: !ok || busy,
                title: if ok { "" } else { "Something above stands in the way" },
                onclick: move |_| state.advance(Add::confirm),
                if busy { "Installing…" } else { "Install" }
            }
            Button { disabled: busy, onclick: move |_| state.back(), "Back" }
        }
    }
}
