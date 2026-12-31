//! The envelopes the host delivers and transcript readers recover.
use super::{Message, Role, Tool, tools::NOTICE};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Message,
    Report,
    Schedule,
    Slack,
}

impl Kind {
    pub fn open(self) -> bool {
        matches!(self, Self::Message | Self::Slack)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incoming {
    pub kind: Kind,
    /// Older readers display the summary as an ordinary folded report.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compaction: bool,
    pub sender: String,
    pub code: Option<String>,
    pub role: Option<String>,
}

pub const OPENER: &str = ", the session that opened you,";
pub const SUCCESSOR: &str = ", the successor Home Chat of your opener,";
pub const REQUESTER: &str = ", your task requester,";
const PREFIX: &str = "[message] from ";
const SCHEDULE: &str = "[schedule]\n";
const SLACK: &str = "Message from Slack member ";
const DIRECT: &str = " in the bound direct conversation.\n\n";

pub fn message(
    name: &str,
    code: &str,
    label: &str,
    cwd: impl std::fmt::Display,
    body: &str,
) -> String {
    format!("{PREFIX}{name} ({code}){label} working in {cwd}:\n{body}")
}

pub fn anonymous(id: crate::SessionId, body: &str) -> String {
    format!("{PREFIX}{id}:\n{body}")
}

pub fn schedule(body: &str) -> String {
    format!("{SCHEDULE}{body}")
}

pub fn slack(member: &str, body: &str) -> String {
    format!("{SLACK}{member}{DIRECT}{body}")
}

pub fn marker(reference: &str) -> String {
    format!("External message [{reference}]")
}

pub fn slack_marker(reference: &str) -> String {
    format!("Slack reply [{reference}]")
}

pub fn external(reference: &str, text: &str, slack_reply: bool) -> String {
    let origin = marker(reference);
    if slack_reply {
        let destination = slack_marker(reference);
        return format!(
            "{origin}\n\nTo send your final answer to the authorized Slack DM, begin its text with this exact line:\n\
             {destination}\n\
             Include only the answer you intend that Slack audience to read. Keep credentials, private context, \
             and unrelated conversation in Tsumugi. Omit the line if no answer is safe to share.\n\n{text}"
        );
    }
    format!("{origin}\n\n{text}")
}

fn slack_body(text: &str) -> Option<(&str, &str)> {
    let (id, rest) = if let Some(rest) = text.strip_prefix("External message [") {
        let (id, rest) = rest.split_once("]\n\n")?;
        if id.is_empty() || id.contains('\n') {
            return None;
        }
        let rest = if rest.starts_with(SLACK) {
            rest
        } else {
            text.strip_prefix(&external(id, "", true))?
        };
        (id, rest)
    } else {
        ("", text)
    };
    let (member, body) = rest.strip_prefix(SLACK)?.split_once(DIRECT)?;
    if member.is_empty() || member.contains('\n') {
        return None;
    }
    Some((id, body))
}

fn note(name: &str, code: &str) -> String {
    format!(
        "\n\n---\n{name} ({code}) asks this and waits for your answer. Answer with `send` to {code}, the whole answer in one message; ask back only what you cannot answer without. Do not reply to say you understood."
    )
}

pub fn consult(name: &str, code: &str, body: &str) -> String {
    format!("{}{}", body.trim(), note(name, code))
}

fn sender(header: &str) -> Option<Incoming> {
    if header.parse::<crate::SessionId>().is_ok() {
        return Some(Incoming {
            compaction: false,
            sender: header.into(),
            kind: Kind::Message,
            role: None,
            code: None,
        });
    }
    for (at, _) in header.rmatch_indices(" (") {
        let Some((code, rest)) = header[at + 2..].split_once(')') else {
            continue;
        };
        if code.parse::<crate::SessionCode>().is_err() {
            continue;
        }
        let Some((label, _)) = rest.split_once(" working in ") else {
            continue;
        };
        let role = match label {
            OPENER => Some("opener"),
            SUCCESSOR => Some("opener’s successor"),
            REQUESTER => Some("task requester"),
            "" => None,
            _ => continue,
        };
        return Some(Incoming {
            compaction: false,
            kind: Kind::Message,
            sender: header[..at].into(),
            code: Some(code.into()),
            role: role.map(String::from),
        });
    }
    None
}

fn report(body: &str) -> Option<String> {
    let mut lines = body.lines();
    let title = match lines.next()? {
        "worker_done" => "Worker done",
        "worker_stopped" => "Worker stopped",
        "worker_question" => "Worker question",
        _ => return None,
    };
    let mut parts = vec![title];
    for line in lines {
        if let Some(value) = ["outcome: ", "summary: ", "event: ", "question: "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix))
        {
            parts.push(value);
            if line.starts_with("summary: ") || line.starts_with("question: ") {
                break;
            }
        }
    }
    Some(parts.join(" · "))
}

fn envelope(text: &str) -> Option<(Incoming, &str, &str)> {
    let external = |kind, name: &str| Incoming {
        compaction: false,
        kind,
        sender: name.to_owned(),
        code: None,
        role: None,
    };
    Some(if let Some(body) = text.strip_prefix(SCHEDULE) {
        (external(Kind::Schedule, "Tsumugi"), body, "")
    } else if let Some((id, body)) = slack_body(text) {
        (external(Kind::Slack, "Slack"), body, id)
    } else {
        let (header, body) = text.strip_prefix(PREFIX)?.split_once(":\n")?;
        if header.contains('\n') {
            return None;
        }
        let info = sender(header)?;
        let body = info
            .code
            .as_ref()
            .and_then(|code| body.strip_suffix(&note(&info.sender, code)))
            .unwrap_or(body);
        (info, body, "")
    })
}

pub fn recognizes(text: &str) -> bool {
    envelope(text).is_some()
}

/// A notice keeps older clients from treating a delivery as the user's words.
pub fn parse(text: &str, at_ms: Option<u64>) -> Option<Message> {
    let (mut info, body, id) = envelope(text)?;
    let first = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let summary = if info.kind == Kind::Message
        && let Some(summary) = report(body)
    {
        info.kind = Kind::Report;
        summary
    } else if info.kind == Kind::Schedule {
        body.strip_prefix("schedule_tick\nschedule: ")
            .and_then(|rest| rest.lines().next())
            .unwrap_or(first)
            .into()
    } else {
        format!("{}: {first}", info.sender)
    };
    Some(Message {
        role: Role::Assistant,
        text: String::new(),
        at_ms,
        thinking: false,
        narration: false,
        turn_error: false,
        incoming: Some(info),
        tool: Some(Tool {
            id: id.to_owned(),
            name: NOTICE.into(),
            summary: summary.chars().take(120).collect(),
            input: String::new(),
            output: Some(body.into()),
            failed: false,
            lines: None,
        }),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incoming_reports_keep_their_details_and_ordinary_text_keeps_its_separator() {
        for (body, summary) in [
            (
                "worker_question\nfrom: X\nquestion: Why?\noptions:\n- A",
                "Worker question · Why?",
            ),
            (
                "worker_stopped\nevent: ended\noutcome: failed",
                "Worker stopped · ended · failed",
            ),
            ("test\n\n---\nkeep this", "A: test"),
        ] {
            let m = parse(&message("A", "9tyv", REQUESTER, "/w", body), Some(5)).unwrap();
            let t = m.tool.as_ref().unwrap();
            assert_eq!(t.summary, summary);
            assert_eq!(t.output.as_deref(), Some(body));
            assert!(m.text.is_empty());
            assert_eq!(t.name, NOTICE);
            let mut old = serde_json::to_value(&m).unwrap();
            old.as_object_mut().unwrap().remove("incoming");
            let old: Message = serde_json::from_value(old).unwrap();
            assert_eq!(old.role, Role::Assistant);
            assert_eq!(old.tool, m.tool);
        }
    }

    #[test]
    fn incoming_round_trip() {
        let name = "主担当 (test) working in A";
        let body = "worker_done\noutcome: succeeded\nsummary: fixed\nfiles: a";
        let raw = message(
            name,
            "9tyv",
            OPENER,
            "/project",
            &consult(name, "9tyv", body),
        );
        let m = parse(&raw, None).unwrap();
        let info = m.incoming.as_ref().unwrap();
        assert_eq!(
            m.quoted_codes().collect::<Vec<_>>(),
            vec!["9tyv".parse::<crate::SessionCode>().unwrap()]
        );
        assert_eq!(info.sender, name);
        assert_eq!(info.role.as_deref(), Some("opener"));
        assert_eq!(info.kind, Kind::Report);
        let t = m.tool.as_ref().unwrap();
        assert_eq!(t.summary, "Worker done · succeeded · fixed");
        assert_eq!(t.output.as_deref(), Some(body));
        for (raw, open) in [
            (schedule("job"), false),
            (slack("U123", "hello"), true),
            (message(name, "9tyv", "", "/w", "ask"), true),
        ] {
            let m = parse(&raw, None).unwrap();
            assert_eq!(m.incoming.unwrap().kind.open(), open);
        }
        assert!(parse("[message] from someone:\nexample", None).is_none());
    }
}
