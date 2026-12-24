//! The card above a session's prompt that answers the question the session
//! waits on, as the work host read it: each question's options, ticked or
//! chosen, and words of one's own where it takes them.

use dioxus::prelude::*;
use tsumugi_core::content::{Area, Tab};
use tsumugi_core::question::{Draft, pending};
use tsumugi_core::tree as tree_view;
use tsumugi_model::{Agent, EnvironmentId};
use tsumugi_protocol::{Answer, Ask, HeldStart, QuestionRead};

use crate::bridge::AppCtx;
use crate::components::{Button, InlineField, Keys};
use crate::icons::{Icon, IconView};

/// The number a digit key picks, from 1 to 9.
fn digit(key: &Key) -> Option<u8> {
    match key {
        Key::Character(text) => text
            .parse::<u8>()
            .ok()
            .filter(|number| (1..=9).contains(number)),
        _ => None,
    }
}

/// What a card says around its questions.
struct Words {
    bar: String,
    head: String,
    open: &'static str,
    sent: &'static str,
    leave: &'static str,
}

struct Fields {
    values: Vec<String>,
}

impl Fields {
    fn new(read: &QuestionRead) -> Self {
        Self {
            values: vec![String::new(); read.secrets.len()],
        }
    }

    fn ready(&self) -> bool {
        !self.values.is_empty() && self.values.iter().all(|v| !v.is_empty())
    }

    fn clear(&mut self) {
        self.values.clear();
    }

    fn ask(
        &self,
        session: &str,
        agent: Agent,
        read: &QuestionRead,
        deny: bool,
    ) -> Result<Ask, String> {
        if deny {
            let mut draft = Draft::new(read);
            draft.pick(read, 0, 1);
            Ok(Ask::AnswerQuestions {
                session: session.into(),
                agent,
                wait: read.wait,
                replies: draft.replies(read)?,
            })
        } else {
            tsumugi_core::project_secrets::answer(session, read.wait, &read.secrets, &self.values)
        }
    }
}

fn secret_fields(
    names: &[String],
    mut fields: Signal<Fields>,
    busy: bool,
    mut submit: impl FnMut() + 'static,
) -> Element {
    rsx! {
        div { class:"question-options", onkeydown:move |e| {
            if e.key()==Key::Enter {
                e.stop_propagation();
                e.prevent_default();
                submit();
            }
        },
            for (i,name) in names.iter().enumerate() {
                label { key:"{name}", r#for:"question-secret-{i}", "{name}"
                    crate::components::SecretInput {id:"question-secret-{i}",disabled:busy,
                        oninput:move |value| fields.write().values[i]=value}
                }
            }
        }
    }
}

/// The card for the question the session `tab` shows waits on, while the work
/// host tells one; nothing for any other tab. It follows what the host reads
/// apart from the window around it, which is drawn again at each reading.
#[component]
pub(crate) fn QuestionSlot(tab: Tab) -> Element {
    let app = use_context::<AppCtx>();
    let asked = use_memo(move || {
        let Tab::Session(environment, id) = &tab else {
            return None;
        };
        let hosts = app.hosts.read();
        let readings = app.readings.read();
        let work = hosts.joined(environment, &readings);
        if let Some(read) = pending(work, id) {
            let read = read.clone();
            let (_, session) =
                tsumugi_core::tree::nav::find(tree_view::listed(hosts.work(environment)), id)?;
            return Some((
                environment.clone(),
                Asked::Session(id.clone(), session.agent, read),
            ));
        }
        // A start it asked for, the ones that ask before those that wait.
        let held = tsumugi_core::held::asked_by(hosts.work(environment), id)
            .min_by_key(|held| held.paused)?;
        Some((environment.clone(), Asked::Held(Box::new(held.clone()))))
    });
    let (environment, session, agent, read) = match asked() {
        None => return rsx! {},
        Some((environment, Asked::Held(held))) => {
            return rsx! { HeldCard { key: "{held.id}", environment, held: *held } };
        }
        Some((environment, Asked::Session(session, agent, read))) => {
            (environment, session, agent, read)
        }
    };
    // Digits typed into the prompt are its own: a card that appears while the
    // prompt has the keys waits to be clicked.
    let focus = app.content.peek().focus != Area::Prompt;
    rsx! {
        QuestionCard {
            key: "{session}/{read.wait}/{read.questions.len()}",
            environment,
            session,
            agent,
            read,
            focus,
        }
    }
}

/// What the slot above a session's prompt asks.
#[derive(Clone, PartialEq)]
enum Asked {
    Session(String, Agent, QuestionRead),
    Held(Box<HeldStart>),
}

/// The card that lets the start `held` of `environment` go on. One that waits
/// for its reset stands folded, as it asks nothing.
#[component]
pub(crate) fn HeldCard(environment: EnvironmentId, held: HeldStart) -> Element {
    let app = use_context::<AppCtx>();
    let about = tsumugi_core::held::about(&held, *app.clock.read());
    rsx! {
        QuestionCard {
            key: "{held.id}",
            environment,
            session: held.id,
            agent: held.agent,
            read: held.question,
            focus: false,
            held: Some((about, held.paused)),
        }
    }
}

/// The card for the `read` question of `session`, on `agent`, of
/// `environment`'s work host.
///
/// It is drawn anew for each wait, so what was chosen for one is not carried
/// to the next. It holds the keys while it is focused: the number keys pick,
/// Enter answers, and Escape gives them back to the window.
#[component]
pub(crate) fn QuestionCard(
    environment: EnvironmentId,
    session: String,
    agent: Agent,
    read: QuestionRead,
    /// Whether the card takes the keys as it appears.
    focus: bool,
    /// For a start the usage guard holds, in place of a session: what it is
    /// held for, and whether it waits for the reset.
    #[props(default)]
    held: Option<(String, bool)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let words = match &held {
        None => Words {
            bar: "The session asks a question".into(),
            head: "The session asks".into(),
            open: "Answer here",
            sent: "Sent. Waiting for the session…",
            leave: "Leave it to the session's own screen",
        },
        Some((about, paused)) => Words {
            bar: if *paused {
                format!("A start waits for usage: {about}")
            } else {
                format!("A start waits for your choice: {about}")
            },
            head: about.clone(),
            open: if *paused {
                "Start it now"
            } else {
                "Choose here"
            },
            sent: "Sent.",
            leave: "Leave it held",
        },
    };
    let waits = held.is_some_and(|(_, paused)| paused);
    let mut draft = use_signal({
        let read = read.clone();
        move || Draft::new(&read)
    });
    let mut folded = use_signal(|| waits);
    let mut sending = use_signal(|| false);
    let mut sent = use_signal(|| false);
    let mut refusal = use_signal(|| Option::<String>::None);

    let secrets = !read.secrets.is_empty();
    let mut fields = use_signal(|| Fields::new(&read));
    let answer = {
        let read = read.clone();
        move |deny: bool| {
            if sending() || sent() {
                return;
            }
            let ask = if secrets {
                fields.peek().ask(&session, agent, &read, deny)
            } else {
                draft
                    .peek()
                    .replies(&read)
                    .map(|replies| Ask::AnswerQuestions {
                        session: session.clone(),
                        agent,
                        wait: read.wait,
                        replies,
                    })
            };
            let ask = match ask {
                Ok(ask) => ask,
                Err(why) => {
                    refusal.set(Some(why));
                    return;
                }
            };
            sending.set(true);
            refusal.set(None);
            let asked = app.ask_in(&environment, ask);
            spawn(async move {
                match asked.await {
                    Answer::Done => {
                        fields.write().clear();
                        sent.set(true);
                    }
                    Answer::Failed { text } | Answer::Unconfirmed { text } => {
                        refusal.set(Some(text));
                    }
                    _ => refusal.set(Some("The work host did not answer".into())),
                }
                sending.set(false);
            });
        }
    };

    if folded() {
        return rsx! {
            div { class: "question-bar", role: "status",
                IconView { icon: Icon::MessageQuestion, size: 14 }
                span { class: "question-bar-text", "{words.bar}" }
                Button { kind: "primary", onclick: move |_| folded.set(false), "{words.open}" }
            }
        };
    }

    let current = draft.read().current(&read);
    let ready = if secrets {
        fields.read().ready()
    } else {
        draft.read().ready(&read)
    };
    let busy = sending() || sent();
    let on_keys = {
        let (read, mut answer) = (read.clone(), answer.clone());
        move |e: KeyboardEvent| {
            if e.modifiers().ctrl() || e.modifiers().alt() || e.modifiers().meta() {
                return;
            }
            match e.key() {
                Key::Escape => {
                    e.prevent_default();
                    e.stop_propagation();
                    // The window's keys are on its own text area.
                    document::eval("document.getElementById('tsumugi-keys')?.focus()");
                }
                Key::Enter if !secrets => {
                    e.prevent_default();
                    e.stop_propagation();
                    answer(false);
                }
                key => {
                    if !secrets && let Some(number) = digit(&key) {
                        e.prevent_default();
                        e.stop_propagation();
                        if !busy {
                            let at = draft.peek().current(&read);
                            draft.write().pick(&read, at, number);
                        }
                    }
                }
            }
        }
    };
    let mut deny = answer.clone();
    let count = read.questions.len();
    rsx! {
        div {
            class: "question-card",
            role: "dialog",
            aria_label: "{words.head}",
            tabindex: "-1",
            onmounted: move |e: MountedEvent| async move {
                if focus {
                    let _ = e.data().set_focus(true).await;
                }
            },
            onkeydown: on_keys,
            onmousedown: move |e| e.stop_propagation(),
            div { class: "question-head",
                IconView { icon: Icon::MessageQuestion, size: 14 }
                span { class: "question-head-text", "{words.head}" }
                span { class: "question-keys",
                    if !secrets { Keys { keys: "1-9" } " pick, " }
                    Keys { keys: "Enter" }
                    " answer, "
                    Keys { keys: "Esc" }
                    " keys back"
                }
            }
            div { class: "question-list",
                for (at , question) in read.questions.iter().enumerate() {
                    fieldset { key: "{at}", class: if at == current && count > 1 { "question current" } else { "question" },
                        if !question.header.is_empty() {
                            legend { class: "question-header", "{question.header}" }
                        }
                        p { class: "question-text", "{question.text}" }
                        if secrets {
                            if !sent() {
                                {
                                    let mut save = answer.clone();
                                    secret_fields(&read.secrets, fields, busy, move || save(false))
                                }
                            }
                        } else {
                            div { class: "question-options", role: if question.multiple { "group" } else { "radiogroup" },
                                for (index , option) in question.options.iter().enumerate() {
                                    {
                                        let number = u8::try_from(index + 1).unwrap_or(u8::MAX);
                                        let checked = draft.read().choices.get(at).is_some_and(|c| c.picked.contains(&number));
                                        let read = read.clone();
                                        rsx! {
                                            label { key: "{index}", class: if checked { "question-option checked" } else { "question-option" },
                                                input {
                                                    r#type: if question.multiple { "checkbox" } else { "radio" },
                                                    name: "question-{at}",
                                                    checked,
                                                    disabled: busy,
                                                    onchange: move |_| draft.write().pick(&read, at, number),
                                                }
                                                span { class: "question-number", "{number}" }
                                                span { class: "question-option-text",
                                                    span { class: "question-label", "{option.label}" }
                                                    if !option.about.is_empty() {
                                                        span { class: "question-about", "{option.about}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                if question.allows_own {
                                    {
                                        let read = read.clone();
                                        let words = draft.read().choices.get(at).map(|c| c.own.clone()).unwrap_or_default();
                                        rsx! {
                                            InlineField {
                                                class: "question-own",
                                                value: words,
                                                aria_label: "Your own answer",
                                                placeholder: "Or write your own answer…",
                                                contained: true,
                                                onenter: {
                                                    let mut answer = answer.clone();
                                                    move |_| answer(false)
                                                },
                                                onescape: move |_| {
                                                    document::eval("document.getElementById('tsumugi-keys')?.focus()");
                                                },
                                                oninput: move |text: String| draft.write().write(&read, at, &text),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(why) = refusal() {
                p { class: "question-refusal", role: "alert", "{why}" }
            }
            if sent() {
                p { class: "question-sent", role: "status", "{words.sent}" }
            }
            div { class: "question-actions",
                Button { kind: "primary", disabled: busy || !ready, onclick: {
                    let mut save = answer.clone();
                    move |_| save(false)
                }, if sending() { "Answering…" } else if secrets { "Save and run" } else { "Answer" } }
                if secrets {
                    Button { disabled: busy, onclick: move |_| deny(true), "Deny" }
                }
                Button { disabled: busy, title: words.leave.to_string(), onclick: move |_| { fields.set(Fields::new(&read)); folded.set(true) }, "Leave it" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secret_card() {
        let read = QuestionRead {
            wait: 7,
            secrets: vec!["TOKEN".into(), "OTHER".into()],
            questions: vec![tsumugi_protocol::ChoiceQuestion {
                header: String::new(),
                text: "run\nthis".into(),
                multiple: false,
                allows_own: false,
                options: vec![tsumugi_protocol::ChoiceOption {
                    label: "Deny".into(),
                    about: String::new(),
                }],
            }],
        };
        let mut fields = Fields::new(&read);
        assert!(!fields.ready());
        fields.values = vec!["1234".into(), "5678".into()];
        assert!(fields.ready());
        assert!(
            matches!(fields.ask("id",Agent::Generic,&read,false),Ok(Ask::AnswerSecrets{wait:7,values,..}) if values["TOKEN"].expose()=="1234" && values["OTHER"].expose()=="5678")
        );
        assert!(
            matches!(fields.ask("id",Agent::Generic,&read,true),Ok(Ask::AnswerQuestions{replies,..}) if replies[0].picked==[1])
        );
        fields.clear();
        assert!(fields.values.is_empty());
        let mut dom = VirtualDom::new(|| {
            let fields = use_signal(|| Fields {
                values: vec![String::new(); 2],
            });
            secret_fields(&["TOKEN".into(), "OTHER".into()], fields, false, || {})
        });
        let mut edits = dioxus::core::Mutations::default();
        dom.rebuild(&mut edits);
        let rendered = format!("{:?}", edits.edits);
        assert!(rendered.contains("TOKEN") && rendered.contains("OTHER"));
        assert!(rendered.contains("question-secret-0") && rendered.contains("question-secret-1"));
        assert!(!rendered.contains("radio"));
    }
}
