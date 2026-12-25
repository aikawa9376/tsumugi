//! What the proxy needs to answer a connector's approval itself, with
//! Google Workspace's form elicitation as the model: the call declares that
//! the client can answer a form; a call that needs the user's approval then
//! returns `resultType: "input_required"` with the form and an opaque
//! `requestState`; the call is sent again with the state and the answer.
//!
//! This module holds the messages and how they are read. Who asks the user is
//! an [`Approver`], and the proxy runs the exchange.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tsumugi_protocol::{ChoiceOption, ChoiceQuestion};

/// The protocol version the service's elicitation is declared under.
const VERSION: &str = "2026-07-28";
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const INFO_KEY: &str = "io.modelcontextprotocol/clientInfo";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";

/// How many choices a question can draw: a window numbers them 1 to 9.
const MOST_CHOICES: usize = 9;

/// Say in a `tools/call` that the client answers a form the service asks it.
pub(super) fn declare(call: &mut Value) {
    let Some(params) = call.get_mut("params").and_then(Value::as_object_mut) else {
        return;
    };
    let meta = params.entry("_meta").or_insert_with(|| json!({}));
    if !meta.is_object() {
        *meta = json!({});
    }
    let meta = meta.as_object_mut().expect("an object");
    meta.insert(VERSION_KEY.into(), json!(VERSION));
    meta.insert(
        INFO_KEY.into(),
        json!({"name": "tsumugi", "version": env!("CARGO_PKG_VERSION")}),
    );
    meta.insert(
        CAPABILITIES_KEY.into(),
        json!({"elicitation": {"form": {}}}),
    );
}

/// A form of one field whose value is one of a listed few, which a choice
/// question can ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Form {
    /// The key of the request the answer goes under.
    pub key: String,
    /// The one field of the form, whose value the answer carries.
    field: String,
    title: String,
    message: String,
    values: Vec<String>,
    labels: Vec<String>,
}

/// What a result that asks for input asks.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Needed {
    /// A form a choice question can ask.
    Form(Form),
    /// Anything else, which is declined: the keys of its requests.
    Other(Vec<String>),
}

/// What a result asks of the client, if it asks for input at all.
pub(super) fn needed(result: &Value) -> Option<Needed> {
    if result["resultType"] != "input_required" {
        return None;
    }
    let requests = result["inputRequests"].as_object();
    let keys = || requests.into_iter().flatten().map(|(key, _)| key.clone());
    let mut found = requests.into_iter().flatten();
    Some(match (found.next(), found.next()) {
        (Some((key, request)), None) => {
            form(key, request).map_or_else(|| Needed::Other(keys().collect()), Needed::Form)
        }
        _ => Needed::Other(keys().collect()),
    })
}

fn form(key: &str, request: &Value) -> Option<Form> {
    if request["method"] != "elicitation/create" {
        return None;
    }
    let params = &request["params"];
    if params["mode"].as_str().is_some_and(|mode| mode != "form") {
        return None;
    }
    let properties = params["requestedSchema"]["properties"].as_object()?;
    let mut fields = properties.iter();
    let (field, schema) = fields.next()?;
    if fields.next().is_some() || schema["type"] != "string" {
        return None;
    }
    let (values, labels) = choices(schema)?;
    (1..=MOST_CHOICES).contains(&values.len()).then(|| Form {
        key: key.to_owned(),
        field: field.clone(),
        title: schema["title"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned(),
        message: params["message"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned(),
        values,
        labels,
    })
}

/// The values a field takes and what each is called: `enum` with its parallel
/// `enumNames`, or `oneOf` of constants with titles.
fn choices(schema: &Value) -> Option<(Vec<String>, Vec<String>)> {
    if let Some(listed) = schema["enum"].as_array() {
        let values: Vec<String> = listed
            .iter()
            .map(|value| value.as_str().map(str::to_owned))
            .collect::<Option<_>>()?;
        let names = schema["enumNames"].as_array();
        let labels = values
            .iter()
            .enumerate()
            .map(|(at, value)| {
                names
                    .and_then(|names| names.get(at))
                    .and_then(Value::as_str)
                    .unwrap_or(value)
                    .to_owned()
            })
            .collect();
        return Some((values, labels));
    }
    let listed = schema["oneOf"].as_array()?;
    let mut values = Vec::new();
    let mut labels = Vec::new();
    for option in listed {
        let value = option["const"].as_str()?;
        values.push(value.to_owned());
        labels.push(option["title"].as_str().unwrap_or(value).to_owned());
    }
    Some((values, labels))
}

impl Form {
    /// The question the user is asked, from `source`, the service it is
    /// asked for.
    pub(super) fn question(&self, source: &str) -> ChoiceQuestion {
        let text = match (self.title.is_empty(), self.message.is_empty()) {
            (false, false) => format!("{}\n\n{}", self.title, self.message),
            (false, true) => self.title.clone(),
            (true, _) => self.message.clone(),
        };
        ChoiceQuestion {
            header: source.to_owned(),
            text,
            options: self
                .labels
                .iter()
                .map(|label| ChoiceOption {
                    label: label.clone(),
                    about: String::new(),
                })
                .collect(),
            multiple: false,
            allows_own: false,
        }
    }

    /// The answer that picks the choice at `index`.
    pub(super) fn accept(&self, index: usize) -> Option<Value> {
        let value = self.values.get(index)?;
        Some(json!({
            self.key.clone(): {"action": "accept", "content": {self.field.clone(): value}}
        }))
    }
}

/// The answer that turns every request in `keys` down.
pub(super) fn decline(keys: &[String]) -> Value {
    Value::Object(
        keys.iter()
            .map(|key| (key.clone(), json!({"action": "decline"})))
            .collect::<Map<_, _>>(),
    )
}

/// The call `call` sent again as the service asked: under `id`, with the
/// `state` it gave and the `responses` to what it asked.
pub(super) fn retry(call: &Value, id: Value, state: Option<&Value>, responses: Value) -> Value {
    let mut again = call.clone();
    again["id"] = id;
    if let Some(params) = again.get_mut("params").and_then(Value::as_object_mut) {
        match state {
            Some(state) => params.insert("requestState".into(), state.clone()),
            None => params.remove("requestState"),
        };
        params.insert("inputResponses".into(), responses);
    }
    again
}

/// The result of a call that did not go on: said as the service says that
/// the user turned an action down, so an agent reads it as any such result.
pub(super) fn cancelled(id: &Value, why: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "resultType": "complete",
            "isError": true,
            "content": [{"type": "text", "text": format!("Action canceled. {why}")}],
        },
    })
}

/// What asking the user came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The choice at this index, counted from 0.
    Picked(usize),
    /// The call or the agent ended while the question was open.
    Withdrawn,
    /// Nobody answered in time.
    TimedOut,
    /// The user cannot be asked.
    Unavailable(String),
}

/// A call or an agent that ended, which withdraws the question being asked
/// for it.
#[derive(Default)]
pub(crate) struct Cancel {
    set: AtomicBool,
    wake: tokio::sync::Notify,
}

impl Cancel {
    pub(crate) fn cancel(&self) {
        self.set.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.set.load(Ordering::SeqCst)
    }

    /// Returns once cancelled, at once when it already was.
    pub(crate) async fn cancelled(&self) {
        if !self.is_cancelled() {
            self.wake.notified().await;
        }
    }
}

/// Whoever asks the user for the proxy.
pub(crate) trait Approver: Sync {
    /// Ask `question`, returning when it is answered, when `cancel` is set,
    /// or once `patience` has passed.
    fn ask(&self, question: &ChoiceQuestion, patience: Duration, cancel: &Cancel) -> Answer;
}

/// The work host, asked through the credential of the session the proxy
/// runs in: the request is held open until the user answers, and the host
/// withdraws the question when this end of it closes, so nothing is polled.
pub(crate) struct Host {
    root: std::path::PathBuf,
    credential: String,
}

/// How much longer than the host's own limit the proxy waits for its answer.
const GRACE: Duration = Duration::from_secs(2);

impl Host {
    /// The work host of the session this process runs in; none outside a
    /// session Tsumugi started.
    pub(crate) fn of_session() -> Option<Self> {
        use crate::delegation::launch::{ROOT_ENV, TOKEN_ENV};
        Some(Self {
            credential: std::env::var(TOKEN_ENV).ok()?,
            root: std::env::var_os(ROOT_ENV)?.into(),
        })
    }

    /// What the work host says of the connectors of this session.
    pub(crate) fn scope(&self) -> Result<crate::delegation::protocol::Scope, String> {
        crate::cli::block_on(self.connector_scope())
            .map_err(|error| error.to_string())?
            .map_err(|error| error.message)
    }

    /// A server launch must not wait for a replacement host.
    pub(crate) fn mcp_scope(
        &self,
    ) -> Option<crate::delegation::Result<crate::delegation::protocol::Scope>> {
        crate::cli::block_on(async {
            tokio::time::timeout(Duration::from_millis(300), self.connector_scope())
                .await
                .ok()
        })
        .ok()
        .flatten()
    }

    async fn connector_scope(
        &self,
    ) -> crate::delegation::Result<crate::delegation::protocol::Scope> {
        crate::delegation::protocol::ask_for(
            &self.root,
            &self.credential,
            crate::delegation::protocol::Command::ConnectorScope,
            None,
        )
        .await
    }
}

impl Approver for Host {
    fn ask(&self, question: &ChoiceQuestion, patience: Duration, cancel: &Cancel) -> Answer {
        use crate::delegation::protocol::{Approved, Command, ConnectorApproval, ask_for};
        let command = Command::ConnectorApproval(ConnectorApproval {
            question: question.clone(),
            timeout_seconds: patience.as_secs(),
        });
        let asked = crate::cli::block_on(async {
            tokio::select! {
                biased;
                () = cancel.cancelled() => Answer::Withdrawn,
                () = tokio::time::sleep(patience + GRACE) => Answer::TimedOut,
                answered = ask_for::<Approved>(&self.root, &self.credential, command, None) => {
                    match answered {
                        Ok(Approved { picked: Some(number) }) if number >= 1 => {
                            Answer::Picked(usize::from(number) - 1)
                        }
                        Ok(_) => Answer::TimedOut,
                        Err(error) => Answer::Unavailable(error.message),
                    }
                }
            }
        });
        asked.unwrap_or_else(|error| Answer::Unavailable(error.to_string()))
    }
}

/// Nobody to ask, as in a proxy run outside a session of Tsumugi.
pub(crate) struct Nobody;

impl Approver for Nobody {
    fn ask(&self, _: &ChoiceQuestion, _: Duration, _: &Cancel) -> Answer {
        Answer::Unavailable("outside a session of Tsumugi".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_mcp_access_does_not_wait_for_a_replacement_host() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host {
            root: dir.path().into(),
            credential: "test".into(),
        };
        let start = std::time::Instant::now();
        assert!(host.mcp_scope().is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    fn required(properties: Value, message: &str) -> Value {
        json!({
            "resultType": "input_required",
            "inputRequests": {"approval_choice": {
                "method": "elicitation/create",
                "params": {
                    "mode": "form",
                    "message": message,
                    "requestedSchema": {
                        "type": "object",
                        "properties": properties,
                        "required": ["approval_choice"],
                    },
                },
            }},
            "requestState": "opaque",
        })
    }

    fn trash() -> Value {
        required(
            json!({"approval_choice": {
                "type": "string",
                "title": "Allow claude-code to use trash_file?",
                "enum": ["ALLOW_ONCE", "ALLOW_TOOL_ALWAYS", "DENY_ONCE"],
                "enumNames": ["Allow once", "Always allow this tool", "Don't allow"],
            }}),
            "**trash_file** moves `report.docx` to the trash.",
        )
    }

    #[test]
    fn a_call_says_the_proxy_answers_a_form_and_keeps_what_else_it_carried() {
        let mut call = json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {"name": "trash_file", "arguments": {"id": "x"},
                "_meta": {"progressToken": 9}}});
        declare(&mut call);
        let meta = &call["params"]["_meta"];
        assert_eq!(meta["progressToken"], 9);
        assert_eq!(meta[VERSION_KEY], "2026-07-28");
        assert_eq!(meta[CAPABILITIES_KEY], json!({"elicitation": {"form": {}}}));
        assert_eq!(meta[INFO_KEY]["name"], "tsumugi");
        assert_eq!(call["params"]["arguments"], json!({"id": "x"}));
        let mut without = json!({"method": "tools/call", "params": {"name": "t"}});
        declare(&mut without);
        assert_eq!(
            without["params"]["_meta"][CAPABILITIES_KEY]["elicitation"]["form"],
            json!({})
        );
    }

    #[test]
    fn a_result_that_needs_no_input_asks_nothing() {
        assert!(needed(&json!({"resultType": "complete", "content": []})).is_none());
        assert!(needed(&json!({"content": []})).is_none());
    }

    #[test]
    fn a_form_of_one_listed_field_is_asked_as_a_question_with_the_titles_the_service_gave() {
        let Some(Needed::Form(form)) = needed(&trash()) else {
            panic!("not a form");
        };
        let question = form.question("Google Drive");
        assert_eq!(question.header, "Google Drive");
        assert!(
            question
                .text
                .starts_with("Allow claude-code to use trash_file?\n\n")
        );
        assert!(question.text.contains("`report.docx`"));
        assert_eq!(
            question
                .options
                .iter()
                .map(|o| o.label.as_str())
                .collect::<Vec<_>>(),
            ["Allow once", "Always allow this tool", "Don't allow"]
        );
        assert!(!question.multiple && !question.allows_own);
        // The answer names the request, the field and the value the service listed.
        assert_eq!(
            form.accept(2).unwrap(),
            json!({"approval_choice": {"action": "accept",
                "content": {"approval_choice": "DENY_ONCE"}}})
        );
        assert!(form.accept(3).is_none());
    }

    #[test]
    fn a_field_listed_as_constants_with_titles_is_asked_the_same() {
        let one_of = required(
            json!({"choice": {"type": "string", "oneOf": [
                {"const": "YES", "title": "Yes, send it"},
                {"const": "NO"},
            ]}}),
            "Send?",
        );
        let Some(Needed::Form(form)) = needed(&one_of) else {
            panic!("not a form");
        };
        let labels: Vec<_> = form
            .question("Gmail")
            .options
            .into_iter()
            .map(|o| o.label)
            .collect();
        assert_eq!(labels, ["Yes, send it", "NO"]);
        assert_eq!(
            form.accept(0).unwrap()["approval_choice"]["content"],
            json!({"choice": "YES"})
        );
    }

    #[test]
    fn a_form_that_a_choice_cannot_answer_is_declined_whatever_it_asks() {
        let several = required(
            json!({"a": {"type": "string", "enum": ["X"]}, "b": {"type": "string", "enum": ["Y"]}}),
            "m",
        );
        let free = required(json!({"why": {"type": "string"}}), "Why?");
        let number = required(json!({"n": {"type": "number", "enum": [1]}}), "n");
        let many = required(
            json!({"c": {"type": "string",
                "enum": ["1","2","3","4","5","6","7","8","9","10"]}}),
            "m",
        );
        let none = required(json!({"c": {"type": "string", "enum": []}}), "m");
        for result in [several, free, number, many, none] {
            assert_eq!(
                needed(&result),
                Some(Needed::Other(vec!["approval_choice".into()])),
                "{result}"
            );
        }
        let mut other = trash();
        other["inputRequests"]["approval_choice"]["method"] = json!("sampling/createMessage");
        assert!(matches!(needed(&other), Some(Needed::Other(_))));
        let mut url = trash();
        url["inputRequests"]["approval_choice"]["params"]["mode"] = json!("url");
        assert!(matches!(needed(&url), Some(Needed::Other(_))));
        let mut two = trash();
        two["inputRequests"]["second"] = two["inputRequests"]["approval_choice"].clone();
        assert!(matches!(needed(&two), Some(Needed::Other(keys)) if keys.len() == 2));
        assert_eq!(
            decline(&["a".into(), "b".into()]),
            json!({"a": {"action": "decline"}, "b": {"action": "decline"}})
        );
    }

    #[test]
    fn the_call_is_sent_again_under_a_new_id_with_the_state_and_the_answer_and_nothing_else_changed()
     {
        let call = json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {"name": "trash_file", "arguments": {"id": "x"}, "_meta": {"k": 1}}});
        let again = retry(&call, json!("r-1"), Some(&json!("opaque")), json!({"a": 1}));
        assert_eq!(again["id"], "r-1");
        assert_eq!(again["params"]["requestState"], "opaque");
        assert_eq!(again["params"]["inputResponses"], json!({"a": 1}));
        assert_eq!(again["params"]["arguments"], call["params"]["arguments"]);
        assert_eq!(again["params"]["_meta"], call["params"]["_meta"]);
        assert_eq!(call["id"], 4, "the call itself is left as it was");
        let stateless = retry(&call, json!(2), None, json!({}));
        assert!(stateless["params"].get("requestState").is_none());
    }

    #[test]
    fn a_call_that_did_not_go_on_ends_as_an_action_the_user_turned_down() {
        let result = cancelled(&json!(7), "No answer was given in time.");
        assert_eq!(result["id"], 7);
        assert_eq!(result["result"]["isError"], true);
        assert_eq!(
            result["result"]["content"][0]["text"],
            "Action canceled. No answer was given in time."
        );
    }

    #[test]
    fn a_cancellation_is_seen_by_one_that_waits_for_it_and_by_one_that_comes_after() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let early = Cancel::default();
        early.cancel();
        runtime.block_on(early.cancelled());
        let late = std::sync::Arc::new(Cancel::default());
        let waiting = late.clone();
        let thread = std::thread::spawn(move || runtime.block_on(waiting.cancelled()));
        std::thread::sleep(Duration::from_millis(50));
        late.cancel();
        thread.join().unwrap();
        assert!(late.is_cancelled());
    }
}
