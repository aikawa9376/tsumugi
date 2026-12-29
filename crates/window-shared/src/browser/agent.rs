//! What the browser pages an agent drives go by, apart from how either
//! window reaches them. A command arrives from the work host for the worktree
//! its session works in, acts on a page of that worktree and of no other, and
//! goes back to the host as its answer. What a page says in the answer is the
//! page's own words: the script that reads it runs in the page and answers
//! through the result of its evaluation, never through the channel the page
//! itself can call.

use std::time::Duration;

use serde_json::{Value, json};
use tsumugi_core::content::BrowserId;
use tsumugi_protocol::BrowserCommand;

pub mod wait;

/// How long a script that reads or acts on a page may take.
pub const SCRIPT: Duration = Duration::from_secs(10);
/// How long a command that points a page at an address waits for it to load.
pub const LOAD: Duration = Duration::from_secs(20);

/// What an agent does with the log of a page's console and requests. Each
/// gives JSON of the form the script `browser-agent.js` answers in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Log {
    /// The latest entries of the console, so many at most.
    Console(Option<usize>),
    /// The latest requests, so many at most.
    Network(Option<usize>),
    /// Empty the log and go on with it, or stop it.
    Capture(bool),
}

/// The page commands act on: the one chosen, while it is still open; else the
/// one shown; else the first.
pub fn current(
    pages: &[BrowserId],
    chosen: Option<BrowserId>,
    shown: impl Fn(BrowserId) -> bool,
) -> Option<BrowserId> {
    chosen
        .filter(|chosen| pages.contains(chosen))
        .or_else(|| pages.iter().copied().find(|page| shown(*page)))
        .or_else(|| pages.first().copied())
}

/// What a page that is blank or still loading is told.
pub const NOT_READY: &str =
    "This page cannot be read yet: it is blank or still loading. Use goto, then try again";

/// What is told of a page that went on to another before it answered.
pub const WENT_ON: &str = "The page went away before it answered; try again";

/// Whether `failure` is a page that is not ready yet, which a wait goes on
/// through.
pub fn not_ready(failure: &str) -> bool {
    failure == NOT_READY || failure == WENT_ON
}

/// The width and height, in CSS pixels, a page gave for its document, when
/// they are a size that can be pictured.
pub fn document_size(said: &Value) -> Result<[f64; 2], String> {
    const MOST: f64 = 16_384.0;
    let side = |key: &str| {
        said[key]
            .as_f64()
            .filter(|side| side.is_finite() && *side >= 1.0 && *side <= MOST)
    };
    match (side("width"), side("height")) {
        (Some(width), Some(height)) => Ok([width, height]),
        _ => Err(format!(
            "The page's size cannot be pictured: it must be at most {MOST} pixels each way"
        )),
    }
}

/// What a script that answered `raw`, the JSON of its result, says: its
/// answer, or why it could not give one.
pub fn answer_of(raw: &str) -> Result<Value, String> {
    // A script that answers nothing, as the one that is not there yet does.
    let raw = match raw.trim() {
        "" | "undefined" => "null",
        raw => raw,
    };
    let outer: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let value = match &outer {
        Value::String(inner) => serde_json::from_str(inner).map_err(|e| e.to_string())?,
        other => other.clone(),
    };
    match value {
        Value::Null => Err(NOT_READY.into()),
        Value::Object(map) if map.contains_key("error") => Err(map["error"]
            .as_str()
            .unwrap_or("the page refused")
            .to_string()),
        value => Ok(value),
    }
}

/// `element` as a reference a snapshot gives.
pub fn reference(element: &str) -> Result<&str, String> {
    let digits = element.strip_prefix("@e").unwrap_or_default();
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        Ok(element)
    } else {
        Err(format!(
            "{element:?} is not an element reference: use one a snapshot gave, such as @e3"
        ))
    }
}

/// The script that carries out `command` on a page that is read or acted on
/// in place; none for the commands that open, point or photograph a page.
pub fn script(command: &BrowserCommand) -> Result<Option<String>, String> {
    let call = |name: &str, arguments: Vec<Value>| {
        let arguments = arguments
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(",");
        Some(format!("window.tsumugiAgent?.{name}({arguments})"))
    };
    Ok(match command {
        BrowserCommand::Snapshot {
            interactive,
            delta,
            selector,
            depth,
        } => call(
            "snapshot",
            vec![
                json!({"interactive": interactive, "delta": delta, "selector": selector, "depth": depth}),
            ],
        ),
        BrowserCommand::Console { limit } => call("console", vec![json!(limit)]),
        BrowserCommand::Network { limit } => call("network", vec![json!(limit)]),
        BrowserCommand::CaptureStart => call("capture", vec![json!(true)]),
        BrowserCommand::CaptureStop => call("capture", vec![json!(false)]),
        BrowserCommand::Click { element } => call("click", vec![json!(reference(element)?)]),
        BrowserCommand::Fill { element, value } => {
            call("fill", vec![json!(reference(element)?), json!(value)])
        }
        _ => None,
    })
}

/// What `command` does with the log of a page's console and requests, if it is
/// about that.
pub fn of_log(command: &BrowserCommand) -> Option<Log> {
    match command {
        BrowserCommand::Console { limit } => Some(Log::Console(*limit)),
        BrowserCommand::Network { limit } => Some(Log::Network(*limit)),
        BrowserCommand::CaptureStart => Some(Log::Capture(true)),
        BrowserCommand::CaptureStop => Some(Log::Capture(false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(ids: &[BrowserId]) -> Vec<BrowserId> {
        ids.to_vec()
    }

    #[test]
    fn commands_act_on_the_page_chosen_else_the_one_shown_else_the_first() {
        let (a, b, c) = (BrowserId::new(), BrowserId::new(), BrowserId::new());
        let all = pages(&[a, b, c]);
        assert_eq!(current(&all, Some(c), |_| false), Some(c));
        assert_eq!(current(&all, None, |page| page == b), Some(b));
        assert_eq!(current(&all, None, |_| false), Some(a));
        // A page chosen and since closed is forgotten.
        assert_eq!(current(&all, Some(BrowserId::new()), |_| false), Some(a));
        assert_eq!(current(&[], Some(a), |_| true), None);
    }

    #[test]
    fn what_a_script_says_is_read_through_its_json_and_a_refusal_is_an_error() {
        // A script answers with the JSON text of its object, which the view
        // gives back as a JSON string.
        let wrapped = serde_json::to_string(r#"{"url":"http://x/","snapshot":"- link"}"#).unwrap();
        assert_eq!(
            answer_of(&wrapped).unwrap(),
            json!({"url": "http://x/", "snapshot": "- link"})
        );
        let refused = serde_json::to_string(r#"{"error":"@e3 is stale"}"#).unwrap();
        assert_eq!(answer_of(&refused).unwrap_err(), "@e3 is stale");
        assert!(
            answer_of("null")
                .unwrap_err()
                .contains("blank or still loading")
        );
        assert!(answer_of("not json").is_err());
    }

    #[test]
    fn the_logs_and_the_capture_are_asked_of_the_page_by_scripts_with_json_arguments() {
        let ask = |command| script(&command).unwrap().unwrap();
        assert_eq!(
            ask(BrowserCommand::Console { limit: Some(20) }),
            "window.tsumugiAgent?.console(20)"
        );
        assert_eq!(
            ask(BrowserCommand::Network { limit: None }),
            "window.tsumugiAgent?.network(null)"
        );
        assert_eq!(
            ask(BrowserCommand::CaptureStart),
            "window.tsumugiAgent?.capture(true)"
        );
        assert_eq!(
            ask(BrowserCommand::CaptureStop),
            "window.tsumugiAgent?.capture(false)"
        );
        // A picture, a pause and a device are not read off the page by a script.
        for command in [
            BrowserCommand::Pdf,
            BrowserCommand::SetDevice { name: "x".into() },
            BrowserCommand::FullScreenshot { format: None },
        ] {
            assert_eq!(script(&command), Ok(None));
        }
    }

    #[test]
    fn the_size_a_page_gives_for_its_document_is_taken_only_within_what_can_be_pictured() {
        assert_eq!(
            document_size(&json!({"width": 800, "height": 2400.5})),
            Ok([800.0, 2400.5])
        );
        for bad in [
            json!({}),
            json!({"width": 0, "height": 100}),
            json!({"width": -5, "height": 100}),
            json!({"width": "wide", "height": 100}),
            json!({"width": 100, "height": 1e12}),
            json!({"width": 40000, "height": 100}),
        ] {
            assert!(document_size(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_page_that_is_still_loading_is_not_yet_as_a_wait_asks_and_other_failures_end_it() {
        assert!(not_ready(
            "This page cannot be read yet: it is blank or still loading. Use goto, then try again"
        ));
        assert!(not_ready(WENT_ON));
        assert!(!not_ready(
            "The page did not answer; it may be busy or gone"
        ));
    }

    #[test]
    fn only_a_reference_a_snapshot_gives_names_an_element() {
        for good in ["@e1", "@e42"] {
            assert_eq!(reference(good), Ok(good));
        }
        for bad in [
            "",
            "e3",
            "@e",
            "@e3 ",
            "#save",
            "@e3'); alert(1); ('",
            "button",
        ] {
            assert!(reference(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_script_carries_its_arguments_as_json_so_a_value_cannot_become_code() {
        let fill = BrowserCommand::Fill {
            element: "@e1".into(),
            value: "'); fetch('http://evil'); ('".into(),
        };
        let script = script(&fill).unwrap().unwrap();
        assert_eq!(
            script,
            r#"window.tsumugiAgent?.fill("@e1","'); fetch('http://evil'); ('")"#
        );
        let snapshot = script_for_snapshot();
        assert!(snapshot.starts_with("window.tsumugiAgent?.snapshot({"));
        assert!(snapshot.contains(r#""selector":"main > form""#));
        assert!(
            self::script(&BrowserCommand::Click {
                element: "x".into()
            })
            .is_err()
        );
        assert_eq!(self::script(&BrowserCommand::TabList), Ok(None));
    }

    fn script_for_snapshot() -> String {
        script(&BrowserCommand::Snapshot {
            interactive: true,
            delta: false,
            selector: Some("main > form".into()),
            depth: Some(2),
        })
        .unwrap()
        .unwrap()
    }
}
