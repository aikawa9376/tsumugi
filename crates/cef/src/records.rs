//! The log of a page: what the page, its frames and its workers wrote to the
//! console and asked of the network, and what Chromium itself said about them,
//! from the events of its tools for developers.
//!
//! It calls nothing: it gives the messages to send to Chromium, and is handed
//! those that come back.

use std::collections::{HashMap, VecDeque};

use serde::Deserialize;
use serde_json::{Value, json};
use tsumugi_cef::Log;

/// How many entries are kept, of the console and of the requests each.
const KEEP: usize = 500;
/// How many are given when nobody says.
const GIVEN: usize = 100;
/// How many characters an entry's text or address has.
const LONGEST: usize = 500;
/// The first number the log asks Chromium by. Those below are for others.
const FIRST: i32 = 1 << 30;

/// Gives what was written to the console as `browser-agent.js` does. Its name
/// tells what it makes a page write from what the page writes.
const SHOW: &str = "function tsumugiShow(...values) {
  const show = (value) => {
    if (typeof value === 'string') return value;
    try {
      const json = JSON.stringify(value);
      return json === undefined ? String(value) : json;
    } catch (error) {
      return String(value);
    }
  };
  return values.map(show).join(' ').slice(0, 2000);
}";

/// A line of the console.
struct Line {
    level: &'static str,
    text: String,
}

struct Request {
    /// Chromium's name for it, the same in every session that tells of it.
    id: String,
    /// The document that asked for it.
    loader: String,
    method: String,
    url: String,
    status: Option<u64>,
    mime: Option<String>,
}

struct Entry<T> {
    /// Names it among those of its kind.
    number: u64,
    /// In milliseconds since the epoch.
    at: f64,
    /// Whether what it is of outlives the page, as a service worker does.
    lasting: bool,
    what: T,
}

/// The latest entries of a kind.
struct Kept<T> {
    entries: VecDeque<Entry<T>>,
    total: u64,
    next: u64,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            total: 0,
            next: 0,
        }
    }
}

impl<T> Kept<T> {
    fn add(&mut self, at: f64, lasting: bool, what: T) -> u64 {
        let number = self.next;
        self.next += 1;
        self.total += 1;
        self.entries.push_back(Entry {
            number,
            at,
            lasting,
            what,
        });
        if self.entries.len() > KEEP {
            self.entries.pop_front();
        }
        number
    }

    fn retain(&mut self, keep: impl FnMut(&Entry<T>) -> bool) {
        self.entries.retain(keep);
        self.total = self.entries.len() as u64;
    }

    fn told(&self, limit: Option<usize>, tell: impl Fn(&T) -> Value) -> Value {
        let count = limit.unwrap_or(GIVEN).clamp(1, KEEP);
        let from = self.entries.len().saturating_sub(count);
        let entries: Vec<Value> = self.entries.range(from..).map(|e| tell(&e.what)).collect();
        json!({ "total": self.total, "entries": entries })
    }
}

/// What an answer of Chromium's is for.
enum Wanted {
    /// The text of the line `number` of the console, between two others, made
    /// of `objects`.
    Text {
        number: u64,
        before: String,
        after: String,
        session: Option<String>,
        objects: Vec<Value>,
    },
    /// Whatever the page did before it is known: `call` is to be answered,
    /// after as many such answers more.
    Caught { call: u64, more: u8 },
    /// The page is followed once it answers.
    Followed,
}

/// What came of a message.
#[derive(Default)]
pub struct Out {
    /// The messages to send to Chromium, in order.
    pub send: Vec<String>,
    /// The calls to answer, and the JSON to.
    pub answers: Vec<(u64, String)>,
    /// Whether the page is followed from now on, whatever it goes to.
    pub followed: bool,
}

pub struct Records {
    console: Kept<Line>,
    network: Kept<Request>,
    recording: bool,
    /// The document the page shows, by Chromium's name for its request.
    document: String,
    /// The documents asked for that are not in the log: it goes on with the
    /// one the page goes to.
    unseen: VecDeque<(f64, Request)>,
    /// When what is kept begins, in milliseconds since the epoch.
    since: f64,
    /// The frames and workers followed, and whether each outlives the page.
    sessions: HashMap<String, bool>,
    wanted: HashMap<i32, Wanted>,
    /// Whether the page is still where it was made, which is not where it was
    /// asked to go.
    unmoved: bool,
    /// The calls not answered yet.
    calls: HashMap<u64, Log>,
    next: i32,
}

/// What every message of Chromium's has, but for what it is about.
#[derive(Deserialize)]
struct Head<'a> {
    id: Option<i32>,
    method: Option<&'a str>,
    #[serde(rename = "sessionId")]
    session: Option<&'a str>,
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

/// `value` on one line, cut where it gets too long.
fn text(value: &str) -> String {
    let flat = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= LONGEST {
        return flat;
    }
    flat.chars().take(LONGEST - 1).chain(['…']).collect()
}

fn said<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Whether only the page can say what `value` holds.
fn is_opaque(value: &Value) -> bool {
    value["type"] == "object"
        && value["objectId"].is_string()
        && (value["subtype"].is_null() || value["subtype"] == "array")
}

fn objects(values: &[Value]) -> Vec<Value> {
    values
        .iter()
        .filter_map(|value| value.get("objectId").filter(|id| id.is_string()).cloned())
        .collect()
}

/// What `value` is, as far as Chromium says so unasked.
fn shown(value: &Value) -> String {
    match &value["value"] {
        Value::String(text) => text.clone(),
        Value::Null => ["unserializableValue", "description", "subtype", "type"]
            .iter()
            .find_map(|key| value[*key].as_str())
            .unwrap_or_default()
            .into(),
        plain => plain.to_string(),
    }
}

/// Where in the source something is, when Chromium says: it counts lines from
/// none.
fn place(value: &Value) -> Option<String> {
    let url = Some(said(value, "url")).filter(|url| !url.is_empty())?;
    Some(match value["lineNumber"].as_u64() {
        Some(line) => format!("{url}:{}", line + 1),
        None => url.into(),
    })
}

impl Default for Records {
    fn default() -> Self {
        Self {
            console: Kept::default(),
            network: Kept::default(),
            recording: true,
            document: String::new(),
            unseen: VecDeque::new(),
            since: now(),
            sessions: HashMap::new(),
            wanted: HashMap::new(),
            unmoved: false,
            calls: HashMap::new(),
            next: FIRST,
        }
    }
}

impl Records {
    /// What to send so that the page is followed from here on.
    pub fn start(&mut self) -> Out {
        let mut out = Out::default();
        self.send(&mut out, None, "Page.enable", json!({}));
        self.follow(&mut out, None);
        // Answered in order.
        let id = self.send(&mut out, None, "Runtime.getHeapUsage", json!({}));
        self.wanted.insert(id, Wanted::Followed);
        out
    }

    /// The page has gone somewhere. The first time that leaves the place it was
    /// made at, which is taken out of its history.
    pub fn moved(&mut self) -> Out {
        let mut out = Out::default();
        if std::mem::take(&mut self.unmoved) {
            self.send(&mut out, None, "Page.resetNavigationHistory", json!({}));
        }
        out
    }

    /// Have `session`, or the page itself, tell what it writes and asks for.
    fn follow(&mut self, out: &mut Out, session: Option<&str>) {
        self.send(out, session, "Runtime.enable", json!({}));
        self.send(out, session, "Log.enable", json!({}));
        // Chromium would hold on to the bodies.
        let none = json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0 });
        self.send(out, session, "Network.enable", none);
        // Each waits until it is followed, so that nothing of it is missed. A
        // popup is no part of the page.
        let attach = json!({
            "autoAttach": true,
            "waitForDebuggerOnStart": true,
            "flatten": true,
            "filter": [
                { "type": "page", "exclude": true },
                { "type": "tab", "exclude": true },
                {},
            ],
        });
        self.send(out, session, "Target.setAutoAttach", attach);
    }

    fn send(&mut self, out: &mut Out, session: Option<&str>, method: &str, params: Value) -> i32 {
        let id = self.next;
        self.next = id.checked_add(1).unwrap_or(FIRST);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        out.send.push(message.to_string());
        id
    }

    /// Carry out `log` for `call`, once what the page did before is known.
    pub fn ask(&mut self, call: u64, log: Log) -> Out {
        let mut out = Out::default();
        self.calls.insert(call, log);
        // What an object holds is asked for when its line comes, so it is
        // known one answer later than the line.
        self.catch_up(&mut out, call, 1);
        out
    }

    /// The page answers in order, so its answer to anything comes after what
    /// it did before.
    fn catch_up(&mut self, out: &mut Out, call: u64, more: u8) {
        let id = self.send(out, None, "Runtime.getHeapUsage", json!({}));
        self.wanted.insert(id, Wanted::Caught { call, more });
    }

    /// What `call` gives, when it is not answered yet.
    pub fn answer(&mut self, call: u64) -> Option<String> {
        let log = self.calls.remove(&call)?;
        // A timeout can settle the call before Chromium answers either probe.
        self.wanted.retain(|_, wanted| {
            !matches!(wanted, Wanted::Caught { call: pending, .. } if *pending == call)
        });
        let gives = match log {
            Log::Console { limit } => self.console.told(
                limit,
                |line| json!({ "level": line.level, "text": line.text }),
            ),
            Log::Network { limit } => self.network.told(limit, |request| {
                let mut told = json!({ "method": request.method, "url": request.url });
                if let Some(status) = request.status {
                    told["status"] = status.into();
                }
                if let Some(mime) = &request.mime {
                    told["mimeType"] = mime.as_str().into();
                }
                told
            }),
            Log::Capture { on } => {
                if on {
                    self.console.retain(|_| false);
                    self.network.retain(|_| false);
                    self.since = now();
                }
                self.recording = on;
                json!({ "capturing": on })
            }
        };
        Some(gives.to_string())
    }

    /// Take in a message of Chromium's; none when it answers someone else.
    pub fn hear(&mut self, message: &[u8]) -> Option<Out> {
        let mut out = Out::default();
        let Ok(head) = serde_json::from_slice::<Head>(message) else {
            return Some(out);
        };
        if let Some(id) = head.id {
            if id < FIRST {
                return None;
            }
            if let Some(wanted) = self.wanted.remove(&id) {
                self.answered(&mut out, wanted, message);
            }
            return Some(out);
        }
        let heard = match head.method.unwrap_or_default() {
            "Runtime.consoleAPICalled" => Self::wrote,
            "Runtime.exceptionThrown" => Self::threw,
            "Log.entryAdded" => Self::noted,
            "Network.requestWillBeSent" => Self::asked,
            "Network.responseReceived" | "Network.webSocketHandshakeResponseReceived" => {
                Self::responded
            }
            "Network.webSocketCreated" => Self::connected,
            "Page.frameNavigated" => Self::navigated,
            "Target.attachedToTarget" => Self::attached,
            "Target.detachedFromTarget" => Self::detached,
            _ => return Some(out),
        };
        let mut message: Value = serde_json::from_slice(message).unwrap_or_default();
        heard(self, &mut out, head.session, &message["params"].take());
        Some(out)
    }

    fn answered(&mut self, out: &mut Out, wanted: Wanted, message: &[u8]) {
        match wanted {
            Wanted::Text {
                number,
                before,
                after,
                session,
                objects,
            } => {
                self.release(out, session.as_deref(), objects);
                let message: Value = serde_json::from_slice(message).unwrap_or_default();
                // One that has gone meanwhile keeps what was known of it.
                let line = self.console.entries.iter_mut().rev();
                if let Some(shown) = message["result"]["result"]["value"].as_str()
                    && let Some(line) = line.into_iter().find(|line| line.number == number)
                {
                    line.what.text = text(&format!("{before}{shown}{after}"));
                }
            }
            Wanted::Followed => {
                out.followed = true;
                self.unmoved = true;
            }
            Wanted::Caught { call, more: 0 } => {
                let answer = self.answer(call);
                out.answers.extend(answer.map(|answer| (call, answer)));
            }
            Wanted::Caught { call, more } => {
                if self.calls.contains_key(&call) {
                    self.catch_up(out, call, more - 1);
                }
            }
        }
    }

    /// Whether what `session` tells outlives the page.
    fn lasting(&self, session: Option<&str>) -> bool {
        session.is_some_and(|session| self.sessions.get(session) == Some(&true))
    }

    /// Whether something of `at` is kept. A worker that ran already tells
    /// what it wrote before.
    fn keeps(&self, at: f64, lasting: bool) -> bool {
        self.recording && !(lasting && at < self.since)
    }

    fn write(&mut self, session: Option<&str>, at: f64, level: &'static str, said: &str) {
        let lasting = self.lasting(session);
        if self.keeps(at, lasting) {
            let text = text(said);
            self.console.add(at, lasting, Line { level, text });
        }
    }

    /// Write `values` between `before` and `after`, and ask the page for what
    /// only it can say.
    fn write_values(
        &mut self,
        out: &mut Out,
        session: Option<&str>,
        (at, level): (f64, &'static str),
        values: &[Value],
        [before, after]: [String; 2],
    ) {
        // One that writes faster than it answers is not asked for more.
        let asks = self.wanted.len() < KEEP;
        let opaque = values.iter().find(|value| asks && is_opaque(value));
        let objects = objects(values);
        let lasting = self.lasting(session);
        if !self.keeps(at, lasting) {
            return self.release(out, session, objects);
        }
        let known = values.iter().map(shown).collect::<Vec<_>>().join(" ");
        let text = text(&format!("{before}{known}{after}"));
        let number = self.console.add(at, lasting, Line { level, text });
        let Some(opaque) = opaque else {
            return self.release(out, session, objects);
        };
        let argument = |value| match is_opaque(value) {
            true => json!({ "objectId": value["objectId"] }),
            false => json!({ "value": shown(value) }),
        };
        let call = json!({
            "objectId": opaque["objectId"],
            "functionDeclaration": SHOW,
            "arguments": values.iter().map(argument).collect::<Vec<_>>(),
            "returnByValue": true,
            "silent": true,
        });
        let id = self.send(out, session, "Runtime.callFunctionOn", call);
        let wanted = Wanted::Text {
            number,
            before,
            after,
            session: session.map(Into::into),
            objects,
        };
        self.wanted.insert(id, wanted);
    }

    /// Let `objects` go, which the page would keep for as long as they are
    /// told of. A worker can do so before it answers what was asked earlier.
    fn release(&mut self, out: &mut Out, session: Option<&str>, objects: Vec<Value>) {
        for object in objects {
            let object = json!({ "objectId": object });
            self.send(out, session, "Runtime.releaseObject", object);
        }
    }

    fn wrote(&mut self, out: &mut Out, session: Option<&str>, event: &Value) {
        let values = event["args"].as_array().map_or(&[][..], Vec::as_slice);
        let level = match said(event, "type") {
            "clear" | "endGroup" | "profile" | "profileEnd" => {
                return self.release(out, session, objects(values));
            }
            "error" | "assert" => "error",
            "warning" => "warning",
            "info" => "info",
            "debug" => "debug",
            _ => "log",
        };
        let frames = event["stackTrace"]["callFrames"].as_array();
        if frames.is_some_and(|frames| frames.iter().any(|f| f["functionName"] == "tsumugiShow")) {
            return self.release(out, session, objects(values));
        }
        let at = event["timestamp"].as_f64().unwrap_or_default();
        self.write_values(out, session, (at, level), values, Default::default());
    }

    fn threw(&mut self, out: &mut Out, session: Option<&str>, event: &Value) {
        let details = &event["exceptionDetails"];
        let at = event["timestamp"].as_f64().unwrap_or_default();
        let mut value = details["exception"].clone();
        // An error is described with its stack.
        if value["subtype"] == "error"
            && let Some((message, _)) = said(&value, "description").split_once("\n    at ")
        {
            value["description"] = message.to_owned().into();
        }
        let before = said(details, "text");
        let space = if value.is_null() { "" } else { " " };
        let around = [
            format!("{before}{space}"),
            place(details).map_or_else(String::new, |place| format!(" ({place})")),
        ];
        let values = if value.is_null() { vec![] } else { vec![value] };
        self.write_values(out, session, (at, "error"), &values, around);
    }

    /// Chromium itself says something.
    fn noted(&mut self, _: &mut Out, session: Option<&str>, event: &Value) {
        let entry = &event["entry"];
        // The worker says so itself.
        if entry["source"] == "worker" {
            return;
        }
        let level = match said(entry, "level") {
            "error" => "error",
            "warning" => "warning",
            "verbose" => "debug",
            _ => "info",
        };
        let at = entry["timestamp"].as_f64().unwrap_or_default();
        let text = said(entry, "text");
        match place(entry) {
            Some(place) => self.write(session, at, level, &format!("{text} ({place})")),
            None => self.write(session, at, level, text),
        }
    }

    /// The latest request Chromium calls `id`: one sent elsewhere goes on
    /// under its name.
    fn request(&mut self, id: &str) -> Option<&mut Request> {
        let unseen = self.unseen.iter_mut().rev().map(|(_, request)| request);
        let kept = self.network.entries.iter_mut().rev();
        kept.map(|entry| &mut entry.what)
            .chain(unseen)
            .find(|request| request.id == id)
    }

    fn asked(&mut self, _: &mut Out, session: Option<&str>, event: &Value) {
        let id = said(event, "requestId");
        let url = said(&event["request"], "url");
        // It holds what it asks for.
        if url.starts_with("data:") {
            return;
        }
        let sent_on = &event["redirectResponse"];
        if let Some(known) = self.request(id) {
            // The first request of a frame or a worker is told of by whoever
            // opened it, and by itself.
            if sent_on.is_null() {
                return;
            }
            known.response(sent_on);
        }
        let request = Request {
            id: id.into(),
            loader: said(event, "loaderId").into(),
            method: said(&event["request"], "method").into(),
            url: text(url),
            status: None,
            mime: None,
        };
        let at = event["wallTime"].as_f64().unwrap_or_default() * 1000.0;
        let lasting = self.lasting(session);
        if self.keeps(at, lasting) {
            self.network.add(at, lasting, request);
        } else if request.is_document() {
            self.unseen.push_back((at, request));
        }
        while self.unseen.len() > KEEP {
            self.unseen.pop_front();
        }
    }

    /// A socket is asked for as a page is.
    fn connected(&mut self, out: &mut Out, session: Option<&str>, event: &Value) {
        let asked = json!({
            "requestId": event["requestId"],
            "request": { "url": event["url"], "method": "GET" },
            "wallTime": now() / 1000.0,
        });
        self.asked(out, session, &asked);
    }

    fn responded(&mut self, _: &mut Out, _: Option<&str>, event: &Value) {
        if let Some(request) = self.request(said(event, "requestId")) {
            request.response(&event["response"]);
        }
    }

    /// A frame has its document. That of the page begins the log anew, with
    /// what was asked for it already.
    fn navigated(&mut self, _: &mut Out, session: Option<&str>, event: &Value) {
        let frame = &event["frame"];
        if session.is_some() || !frame["parentId"].is_null() {
            return;
        }
        let loader = said(frame, "loaderId");
        let left = std::mem::replace(&mut self.document, loader.into());
        let own = |request: &Request| request.loader == loader;
        let unseen = std::mem::take(&mut self.unseen).into_iter();
        let (begun, mut unseen): (VecDeque<_>, _) = unseen.partition(|(_, request)| own(request));
        for (at, request) in begun {
            self.network.add(at, false, request);
        }
        let begun = self.network.entries.iter().find(|entry| own(&entry.what));
        let known = begun.is_some();
        let since = begun.map_or_else(now, |entry| entry.at);
        self.since = since;
        self.recording = true;
        self.console
            .retain(|entry| entry.lasting && entry.at >= since);
        // The page can be on its way to yet another document.
        let entries = std::mem::take(&mut self.network.entries).into_iter();
        let (kept, others): (VecDeque<_>, VecDeque<_>) =
            entries.partition(|entry| own(&entry.what) || entry.lasting && entry.at >= since);
        let others = others.into_iter().map(|entry| (entry.at, entry.what));
        unseen.extend(others.filter(|(_, other)| other.is_document() && other.loader != left));
        self.unseen = unseen;
        self.network.total = kept.len() as u64;
        self.network.entries = kept;
        if !known {
            let mime = Some(said(frame, "mimeType")).filter(|mime| !mime.is_empty());
            let request = Request {
                id: loader.into(),
                loader: loader.into(),
                method: "GET".into(),
                url: text(said(frame, "url")),
                status: None,
                mime: mime.map(Into::into),
            };
            self.network.add(since, false, request);
        }
    }

    fn attached(&mut self, out: &mut Out, _: Option<&str>, event: &Value) {
        let session = said(event, "sessionId");
        let kind = said(&event["targetInfo"], "type");
        self.sessions
            .insert(session.into(), kind == "service_worker");
        self.follow(out, Some(session));
        let go = "Runtime.runIfWaitingForDebugger";
        self.send(out, Some(session), go, json!({}));
    }

    fn detached(&mut self, _: &mut Out, _: Option<&str>, event: &Value) {
        let gone = said(event, "sessionId");
        self.sessions.remove(gone);
        // It answers no more.
        self.wanted.retain(|_, wanted| {
            !matches!(wanted, Wanted::Text { session: Some(session), .. } if session == gone)
        });
    }
}

impl Request {
    /// Whether it is for the document it is made for: that of a frame.
    fn is_document(&self) -> bool {
        !self.id.is_empty() && self.id == self.loader
    }

    fn response(&mut self, response: &Value) {
        self.status = response["status"].as_u64().filter(|status| *status > 0);
        let mime = Some(said(response, "mimeType")).filter(|mime| !mime.is_empty());
        self.mime = mime.map(Into::into);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page's log, the calls it was asked and Chromium in one.
    #[derive(Default)]
    struct Page(Records);

    impl Page {
        fn hear(&mut self, session: &str, method: &str, params: Value) -> Vec<Value> {
            let mut event = json!({ "method": method, "params": params });
            if !session.is_empty() {
                event["sessionId"] = session.into();
            }
            sent(&self.0.hear(event.to_string().as_bytes()).unwrap())
        }

        fn log(&mut self, session: &str, at: f64, values: Value) -> Vec<Value> {
            let event = json!({ "type": "log", "args": values, "timestamp": at });
            self.hear(session, "Runtime.consoleAPICalled", event)
        }

        fn ask(&mut self, session: &str, at: f64, id: &str, more: Value) {
            let mut event = json!({
                "requestId": id,
                "loaderId": "first",
                "type": "Fetch",
                "wallTime": at / 1000.0,
                "request": { "url": format!("http://a.test/{id}"), "method": "GET" },
            });
            for (key, value) in more.as_object().unwrap() {
                event[key] = value.clone();
            }
            self.hear(session, "Network.requestWillBeSent", event);
        }

        fn go(&mut self, loader: &str) {
            let frame = json!({
                "id": "main", "loaderId": loader,
                "url": format!("http://a.test/{loader}"), "mimeType": "text/html",
            });
            self.hear("", "Page.frameNavigated", json!({ "frame": frame }));
        }

        fn attach(&mut self, session: &str, kind: &str) -> Vec<Value> {
            let target = json!({ "sessionId": session, "targetInfo": { "type": kind } });
            self.hear("", "Target.attachedToTarget", target)
        }

        fn say(&mut self, log: Log) -> Value {
            self.0.calls.insert(0, log);
            serde_json::from_str(&self.0.answer(0).unwrap()).unwrap()
        }

        fn lines(&mut self) -> Vec<String> {
            let console = self.say(Log::Console { limit: None });
            let entries = console["entries"].as_array().unwrap().iter();
            entries
                .map(|e| format!("{}: {}", said(e, "level"), said(e, "text")))
                .collect()
        }

        fn requests(&mut self) -> Vec<String> {
            let network = self.say(Log::Network { limit: None });
            let entries = network["entries"].as_array().unwrap().iter();
            entries
                .map(|e| format!("{} {}", said(e, "url"), e["status"]))
                .collect()
        }
    }

    fn sent(out: &Out) -> Vec<Value> {
        let parse = |message: &String| serde_json::from_str(message).unwrap();
        out.send.iter().map(parse).collect()
    }

    fn methods(sent: &[Value]) -> Vec<&str> {
        sent.iter().map(|message| said(message, "method")).collect()
    }

    fn string(text: &str) -> Value {
        json!({ "type": "string", "value": text })
    }

    fn object(id: &str) -> Value {
        json!({ "type": "object", "objectId": id, "description": "Object" })
    }

    const LATER: f64 = 9e15;

    #[test]
    fn what_is_written_is_kept_with_its_level_on_one_line() {
        let mut page = Page::default();
        for (kind, args) in [
            (
                "log",
                json!([string("a\n  b"), { "type": "number", "value": 1.5, "description": "1.5" }]),
            ),
            (
                "warning",
                json!([{ "type": "undefined" }, { "type": "object", "subtype": "null", "value": null }]),
            ),
            (
                "assert",
                json!([{ "type": "bigint", "unserializableValue": "3n", "description": "3n" }]),
            ),
            ("table", json!([{ "type": "boolean", "value": true }])),
            ("clear", json!([string("console.clear")])),
            ("endGroup", json!([string("console.groupEnd")])),
        ] {
            let event = json!({ "type": kind, "args": args, "timestamp": LATER });
            page.hear("", "Runtime.consoleAPICalled", event);
        }
        page.log("", LATER, json!([string(&"x".repeat(501))]));
        let long = format!("log: {}…", "x".repeat(499));
        assert_eq!(
            page.lines(),
            [
                "log: a b 1.5",
                "warning: undefined null",
                "error: 3n",
                "log: true",
                &long
            ]
        );
    }

    #[test]
    fn only_what_chromium_does_not_describe_is_asked_of_the_page_and_all_is_let_go() {
        let mut page = Page::default();
        let error = json!({ "type": "object", "subtype": "error", "objectId": "2", "description": "Error: no\n    at a.js:1" });
        let asked = page.log("w", LATER, json!([string("got"), object("1"), error]));
        assert_eq!(methods(&asked), ["Runtime.callFunctionOn"]);
        assert!(asked.iter().all(|message| message["sessionId"] == "w"));
        assert_eq!(
            asked[0]["params"]["arguments"],
            json!([{ "value": "got" }, { "objectId": "1" }, { "value": "Error: no\n    at a.js:1" }])
        );
        // It is told of all the same while the page has not answered.
        assert_eq!(page.lines(), ["log: got Object Error: no at a.js:1"]);
        let answer = json!({ "id": asked[0]["id"], "result": { "result": { "value": "got {\"a\":1} no" } } });
        let out = page.0.hear(answer.to_string().as_bytes()).unwrap();
        assert_eq!(page.lines(), ["log: got {\"a\":1} no"]);
        let released = sent(&out);
        assert_eq!(methods(&released), ["Runtime.releaseObject"; 2]);
        assert!(released.iter().all(|message| message["sessionId"] == "w"));
        // What the page writes as it is asked is not its own doing.
        let event = json!({
            "type": "log", "args": [object("nested")], "timestamp": LATER,
            "stackTrace": { "callFrames": [{ "functionName": "toJSON" }, { "functionName": "tsumugiShow" }] },
        });
        let released = page.hear("w", "Runtime.consoleAPICalled", event);
        assert_eq!(methods(&released), ["Runtime.releaseObject"]);
        assert_eq!(released[0]["sessionId"], "w");
        assert_eq!(released[0]["params"]["objectId"], "nested");
        assert_eq!(page.lines().len(), 1);
    }

    #[test]
    fn a_failure_is_told_with_its_place_and_without_its_stack() {
        let mut page = Page::default();
        let threw = |text: &str, exception: Value| {
            json!({ "timestamp": LATER, "exceptionDetails": {
                "text": text, "exception": exception, "url": "http://a.test/a.js", "lineNumber": 4,
            }})
        };
        let error = json!({ "type": "object", "subtype": "error", "objectId": "1", "description": "Error: no\nway\n    at b (http://a.test/a.js:5:1)" });
        page.hear("", "Runtime.exceptionThrown", threw("Uncaught", error));
        page.hear(
            "",
            "Runtime.exceptionThrown",
            threw("Uncaught (in promise)", string("late")),
        );
        for entry in [
            json!({ "level": "error", "text": "Failed to load", "url": "http://a.test/x", "timestamp": LATER }),
            json!({ "level": "verbose", "text": "Slow", "timestamp": LATER }),
            json!({ "level": "info", "text": "as told by it", "timestamp": LATER, "source": "worker" }),
        ] {
            page.hear("", "Log.entryAdded", json!({ "entry": entry }));
        }
        assert_eq!(
            page.lines(),
            [
                "error: Uncaught Error: no way (http://a.test/a.js:5)",
                "error: Uncaught (in promise) late (http://a.test/a.js:5)",
                "error: Failed to load (http://a.test/x)",
                "debug: Slow",
            ]
        );
    }

    #[test]
    fn a_request_is_kept_once_whoever_tells_of_it_and_each_place_it_is_sent_on_to() {
        let mut page = Page::default();
        page.ask("", LATER, "1", json!({}));
        page.ask("w", LATER, "1", json!({}));
        page.ask(
            "",
            LATER,
            "2",
            json!({ "request": { "url": "data:text/plain,a", "method": "GET" } }),
        );
        let on = json!({ "request": { "url": "http://a.test/on", "method": "GET" }, "redirectResponse": { "status": 302, "mimeType": "" } });
        page.ask("", LATER, "1", on);
        let response =
            json!({ "requestId": "1", "response": { "status": 200, "mimeType": "text/css" } });
        page.hear("w", "Network.responseReceived", response);
        page.hear(
            "",
            "Network.webSocketCreated",
            json!({ "requestId": "3", "url": "ws://a.test/s" }),
        );
        assert_eq!(
            page.requests(),
            [
                "http://a.test/1 302",
                "http://a.test/on 200",
                "ws://a.test/s null"
            ]
        );
        let network = page.say(Log::Network { limit: Some(2) });
        assert_eq!(network["total"], 3);
        assert_eq!(network["entries"][0]["mimeType"], "text/css");
        assert_eq!(network["entries"][1].get("status"), None);
    }

    #[test]
    fn a_new_document_begins_the_log_anew_with_what_was_asked_for_it() {
        let mut page = Page::default();
        page.attach("w", "worker");
        page.attach("s", "service_worker");
        page.log("", 1.0, json!([string("before")]));
        page.ask("", 1.0, "1", json!({}));
        let document = json!({ "loaderId": "second", "type": "Document" });
        page.ask("", LATER, "second", document);
        page.log("", LATER, json!([string("leaving")]));
        page.log("s", LATER, json!([string("asked for the page")]));
        // Frames go on without it.
        let frame = json!({ "frame": { "id": "f", "parentId": "main", "loaderId": "third" } });
        page.hear("", "Page.frameNavigated", frame);
        assert_eq!(page.lines().len(), 3);
        page.go("second");
        assert_eq!(page.lines(), ["log: asked for the page"]);
        assert_eq!(page.requests(), ["http://a.test/second null"]);
        // A service worker followed anew says again what it wrote long ago.
        page.log("s", LATER - 1.0, json!([string("long ago")]));
        assert_eq!(page.lines().len(), 1);
        // The page is sent elsewhere before it gets to where it was going.
        for next in ["third", "fourth"] {
            page.ask(
                "",
                LATER,
                next,
                json!({ "loaderId": next, "type": "Document" }),
            );
        }
        page.go("third");
        let response = json!({ "requestId": "fourth", "response": { "status": 200 } });
        page.hear("", "Network.responseReceived", response);
        assert_eq!(page.requests(), ["http://a.test/third null"]);
        page.go("fourth");
        assert_eq!(page.requests(), ["http://a.test/fourth 200"]);
        // One gone back to is not asked for again.
        page.go("first");
        assert_eq!(page.requests(), ["http://a.test/first null"]);
        assert_eq!(page.say(Log::Network { limit: None })["total"], 1);
    }

    #[test]
    fn a_stopped_log_keeps_what_it_has_until_it_starts_afresh_or_the_page_goes_on() {
        let mut page = Page::default();
        page.log("", LATER, json!([string("one")]));
        page.ask("", LATER, "1", json!({}));
        assert_eq!(page.say(Log::Capture { on: false })["capturing"], false);
        page.log("", LATER, json!([string("two")]));
        page.ask("", LATER, "2", json!({}));
        let response = json!({ "requestId": "1", "response": { "status": 204 } });
        page.hear("", "Network.responseReceived", response);
        assert_eq!(page.lines(), ["log: one"]);
        assert_eq!(page.requests(), ["http://a.test/1 204"]);
        page.ask(
            "",
            LATER,
            "next",
            json!({ "loaderId": "next", "type": "Document" }),
        );
        let response = json!({ "requestId": "next", "response": { "status": 404 } });
        page.hear("", "Network.responseReceived", response);
        page.go("next");
        assert_eq!(page.requests(), ["http://a.test/next 404"]);
        page.log("", LATER, json!([string("three")]));
        assert_eq!(page.lines(), ["log: three"]);
        assert_eq!(page.say(Log::Capture { on: true })["capturing"], true);
        assert_eq!(
            page.say(Log::Console { limit: None }),
            json!({ "total": 0, "entries": [] })
        );
    }

    #[test]
    fn only_the_latest_entries_are_kept_and_all_are_counted() {
        let mut page = Page::default();
        for n in 0..=KEEP {
            page.log("", LATER, json!([string(&n.to_string())]));
        }
        let console = page.say(Log::Console { limit: Some(1000) });
        assert_eq!(console["total"], KEEP + 1);
        let entries = console["entries"].as_array().unwrap();
        assert_eq!((entries.len(), &entries[0]["text"]), (KEEP, &json!("1")));
        assert_eq!(page.lines().len(), GIVEN);
    }

    #[test]
    fn a_frame_or_a_worker_goes_on_once_it_and_what_it_opens_are_followed() {
        let mut page = Page::default();
        let asked = page.attach("w", "worker");
        assert!(asked.iter().all(|message| message["sessionId"] == "w"));
        let asked = methods(&asked);
        assert!(asked.contains(&"Target.setAutoAttach"));
        assert_eq!(asked.last(), Some(&"Runtime.runIfWaitingForDebugger"));
    }

    #[test]
    fn a_page_owes_only_so_many_answers_and_a_worker_that_is_gone_none() {
        let mut page = Page::default();
        page.attach("w", "worker");
        for _ in 0..KEEP {
            let asked = page.log("w", LATER, json!([object("1")]));
            assert_eq!(methods(&asked), ["Runtime.callFunctionOn"]);
        }
        let asked = page.log("w", LATER, json!([object("1")]));
        assert_eq!(methods(&asked), ["Runtime.releaseObject"]);
        page.hear("", "Target.detachedFromTarget", json!({ "sessionId": "w" }));
        assert!(page.0.wanted.is_empty());
    }

    #[test]
    fn expired_log_reads_do_not_crowd_out_console_objects() {
        let mut page = Page::default();
        for call in 0..KEEP as u64 {
            page.0.ask(call, Log::Console { limit: None });
            assert!(page.0.answer(call).is_some());
        }
        let asked = page.log("", LATER, json!([object("1")]));
        assert_eq!(methods(&asked), ["Runtime.callFunctionOn"]);
    }

    #[test]
    fn a_call_is_answered_once_what_the_page_did_before_it_is_known() {
        let mut page = Page::default();
        let first = sent(&page.0.ask(7, Log::Console { limit: None }));
        // Told of before the page answers, and asked about.
        let asked = page.log("", LATER, json!([object("1")]));
        let answer = |id: &Value, value: &str| {
            let answer = json!({ "id": id, "result": { "result": { "value": value } } });
            answer.to_string().into_bytes()
        };
        let out = page.0.hear(&answer(&first[0]["id"], "")).unwrap();
        assert_eq!(out.answers, []);
        let second = sent(&out);
        page.0.hear(&answer(&asked[0]["id"], "{}")).unwrap();
        let out = page.0.hear(&answer(&second[0]["id"], "")).unwrap();
        let told = json!({ "total": 1, "entries": [{ "level": "log", "text": "{}" }] });
        assert_eq!(out.answers, [(7, told.to_string())]);
        assert_eq!(page.0.answer(7), None);
        // Pictures and PDFs are asked for by lower numbers.
        assert!(page.0.hear(b"{\"id\":1,\"result\":{}}").is_none());
    }
    #[test]
    fn the_place_a_page_was_made_at_is_no_part_of_its_history() {
        let mut page = Page::default();
        let started = sent(&page.0.start());
        assert_eq!(methods(&sent(&page.0.moved())), [""; 0]);
        // Followed once it has answered all that it was asked to.
        for (n, message) in started.iter().enumerate() {
            let answer = json!({ "id": message["id"], "result": {} }).to_string();
            let out = page.0.hear(answer.as_bytes()).unwrap();
            assert_eq!(out.followed, n + 1 == started.len());
        }
        let moved = sent(&page.0.moved());
        assert_eq!(methods(&moved), ["Page.resetNavigationHistory"]);
        assert_eq!(methods(&sent(&page.0.moved())), [""; 0]);
    }
}
