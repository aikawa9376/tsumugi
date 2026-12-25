//! What the page does with the list and what the work host answers: the
//! edits a save carries, what an answer to a save comes to, and the texts the
//! page shows.

use std::collections::BTreeMap;

use tsumugi_model::Agent;
use tsumugi_model::mcp::{McpOrigin, McpTransport, command_line};
use tsumugi_protocol::{
    Answer, Ask, BOT_MCP_SERVERS, MCP_SERVERS, McpEntryKind, McpProbeFailure, McpProbeStatus,
    McpProblem, McpProvider, McpRefusal, McpRegistryError, McpReview, McpReviewed, McpServerEdit,
    McpServerList, McpServerView, McpTarget,
};

use tsumugi_core::host::Link;

pub(crate) fn oauth(link: Option<&Link>) -> bool {
    matches!(link,Some(Link::Ready{version}) if *version>=tsumugi_protocol::MCP_OAUTH)
}

/// Whether the work host keeps MCP servers: it speaks protocol 64.
pub(super) fn speaks(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= MCP_SERVERS)
}

/// Whether the work host keeps a server's scope; an older one drops it.
pub(crate) fn scopes_supported(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_MCP_SERVERS)
}

/// Whether the page can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gate {
    Ready,
    /// The work machine cannot be reached now.
    Offline,
    /// The work host has not said yet which version it speaks.
    Waiting,
    /// The work host does not keep MCP servers.
    TooOld,
}

pub(crate) fn gate(link: Option<&Link>, online: bool) -> Gate {
    if !online {
        Gate::Offline
    } else if speaks(link) {
        Gate::Ready
    } else if matches!(link, Some(Link::Ready { .. } | Link::Refused { .. })) {
        Gate::TooOld
    } else {
        Gate::Waiting
    }
}

/// A change to the list, each one a save of the whole list.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Op {
    /// Add the entry, or replace the one of its id, with its secrets.
    Upsert(Box<McpServerEdit>),
    Switch {
        id: String,
        enabled: bool,
    },
    Delete {
        id: String,
    },
    /// Save the list as it is, to be asked to confirm what is not.
    Confirm,
}

/// The edit that keeps `view` as it is: no secret is sent, so each one held
/// stays.
fn keep(view: &McpServerView) -> McpServerEdit {
    let mut server = view.server.clone();
    server.reviewed = None;
    McpServerEdit {
        server,
        secrets: Vec::new(),
    }
}

/// The whole list as it is after `op`, to save.
pub(super) fn edits_after(list: &McpServerList, op: &Op) -> Vec<McpServerEdit> {
    let mut edits: Vec<McpServerEdit> = list.servers.iter().map(keep).collect();
    match op {
        Op::Upsert(edit) => match edits.iter().position(|e| e.server.id == edit.server.id) {
            Some(at) => edits[at] = (**edit).clone(),
            None => edits.push((**edit).clone()),
        },
        Op::Switch { id, enabled } => {
            for edit in edits.iter_mut().filter(|e| e.server.id == *id) {
                edit.server.enabled = *enabled;
            }
        }
        Op::Delete { id } => edits.retain(|e| e.server.id != *id),
        Op::Confirm => {}
    }
    edits
}

/// The ask that saves `op` on `list`, with what the user confirmed.
pub(super) fn save_ask(list: &McpServerList, op: &Op, reviewed: Vec<McpReviewed>) -> Ask {
    Ask::SaveMcpServers {
        expected_revision: list.revision.clone(),
        servers: edits_after(list, op),
        reviewed,
    }
}

/// What the user confirmed by seeing `reviews`: each fingerprint, by id.
pub(super) fn reviewed_by(reviews: &[McpReview]) -> Vec<McpReviewed> {
    reviews
        .iter()
        .map(|review| McpReviewed {
            id: review.id.clone(),
            fingerprint: review.fingerprint.clone(),
        })
        .collect()
}

/// What an answer to a save comes to.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Saved {
    /// Kept; the list is as it stands now.
    Done(McpServerList),
    /// Not sent again until the user has seen these and said yes.
    Review {
        reviews: Vec<McpReview>,
        current: McpServerList,
    },
    /// The list had changed since it was read; this is it now.
    Stale(McpServerList),
    /// What is wrong, by entry id.
    Invalid {
        problems: BTreeMap<String, Vec<String>>,
        about_list: Vec<String>,
        current: McpServerList,
    },
    /// The work host did not answer a save, with what it said.
    Failed(String),
}

pub(super) fn saved(answer: Answer) -> Saved {
    match answer {
        Answer::McpServersSaved(list) => Saved::Done(*list),
        Answer::McpServersRefused(refused) => {
            let current = refused.current;
            match refused.reason {
                McpRefusal::Stale => Saved::Stale(current),
                McpRefusal::NeedsReview { reviews } => Saved::Review { reviews, current },
                McpRefusal::Invalid { problems } => {
                    let (mut by_id, mut about_list) = (BTreeMap::new(), Vec::new());
                    for McpProblem { id, message } in problems {
                        if id.is_empty() {
                            about_list.push(message);
                        } else {
                            by_id.entry(id).or_insert_with(Vec::new).push(message);
                        }
                    }
                    Saved::Invalid {
                        problems: by_id,
                        about_list,
                        current,
                    }
                }
            }
        }
        other => Saved::Failed(crate::link::refusal(other)),
    }
}

/// What a row says of how its server stands, which the switch and the
/// Confirm button follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Standing {
    Off,
    /// On, and confirmed as it is: it is started.
    On,
    /// On but not confirmed as it is, so it is not started.
    Waiting,
}

pub(super) fn standing(view: &McpServerView) -> Standing {
    if !view.server.enabled {
        Standing::Off
    } else if view.server.reviewed.as_deref() == Some(view.fingerprint.as_str()) {
        Standing::On
    } else {
        Standing::Waiting
    }
}

impl Standing {
    pub fn text(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::On => "On",
            Self::Waiting => "Needs confirmation — not started",
        }
    }
}

/// Where a server goes and how, as a row says it.
pub(super) fn summary(transport: &McpTransport) -> String {
    match transport {
        McpTransport::Remote { url, .. } => url.clone(),
        McpTransport::Stdio { command, args, .. } => command_line(command, args),
    }
}

pub(super) fn origin_text(origin: &McpOrigin) -> String {
    match origin {
        McpOrigin::Custom => "Custom".into(),
        McpOrigin::Registry { name, version, .. } => format!("Registry · {name} {version}"),
    }
}

/// What the page says of who is given the servers: the `given` agents, and
/// the others that are not.
pub(super) fn agents_note(given: &[Agent]) -> String {
    let join = |agents: Vec<&str>| match agents.as_slice() {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    let names = |wanted: bool| {
        join(
            Agent::ALL
                .into_iter()
                .filter(|agent| given.contains(agent) == wanted)
                .map(Agent::label)
                .collect(),
        )
    };
    let (yes, no) = (names(true), names(false));
    match (yes.is_empty(), no.is_empty()) {
        (true, _) => "No agent is given these servers yet.".to_owned(),
        (false, true) => format!("New sessions of {yes} are given these servers."),
        (false, false) => format!(
            "New sessions of {yes} are given these servers; {no} are not, as they take servers only from files that Tsumugi never writes. A change applies to sessions started afterwards."
        ),
    }
}

/// How a probe's answer is shown: its text, and whether it is good news.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Good,
    Warn,
    Bad,
}

pub(super) fn probe_text(status: &McpProbeStatus) -> (Tone, String) {
    match status {
        McpProbeStatus::Reachable {
            server_name,
            server_version,
            tools,
        } => {
            let who = match (server_name, server_version) {
                (Some(name), Some(version)) => format!(" · {name} {version}"),
                (Some(name), None) => format!(" · {name}"),
                _ => String::new(),
            };
            let n = if *tools == 1 {
                "1 tool".to_owned()
            } else {
                format!("{tools} tools")
            };
            (Tone::Good, format!("Reachable ({n}){who}"))
        }
        McpProbeStatus::NeedsAuth {
            status,
            auth_header_set,
        } => {
            let header = if *auth_header_set {
                "a header that could carry a sign-in is set, but was not accepted"
            } else {
                "no header that could carry a sign-in is set"
            };
            (
                Tone::Warn,
                format!("Needs authentication (HTTP {status}): {header}"),
            )
        }
        McpProbeStatus::Failed { reason, detail } => {
            let kind = match reason {
                McpProbeFailure::NotFound => "not found",
                McpProbeFailure::NotEnabled => "not enabled",
                McpProbeFailure::NotReviewed => "not confirmed",
                McpProbeFailure::Invalid => "not valid",
                McpProbeFailure::MissingSecret => "a secret has no value",
                McpProbeFailure::Unreachable => "unreachable",
                McpProbeFailure::Timeout => "no answer in time",
                McpProbeFailure::ProtocolError => "not an MCP server",
                McpProbeFailure::StartFailed => "would not start",
                McpProbeFailure::TooLarge => "answered too much",
            };
            let tone = match reason {
                McpProbeFailure::NotEnabled | McpProbeFailure::NotReviewed => Tone::Warn,
                _ => Tone::Bad,
            };
            let text = if detail.is_empty() {
                format!("Failed: {kind}")
            } else {
                format!("Failed: {kind} — {detail}")
            };
            (tone, text)
        }
    }
}

/// What a probe's answer comes to, or why it was not one.
pub(super) fn probed(answer: Answer) -> Result<McpProbeStatus, String> {
    match answer {
        Answer::McpProbed { status, .. } => Ok(status),
        other => Err(crate::link::refusal(other)),
    }
}

pub(super) fn registry_error_text(error: &McpRegistryError) -> String {
    match error {
        McpRegistryError::QueryTooShort { min } => {
            format!("Type at least {min} characters to search")
        }
        McpRegistryError::Timeout => "The registry did not answer in time. Try again.".into(),
        McpRegistryError::Offline => {
            "The registry could not be reached from the work machine. Check its connection.".into()
        }
        McpRegistryError::Status { code } => {
            format!("The registry answered with an error (HTTP {code}).")
        }
        McpRegistryError::BadResponse => "The registry answered with something unexpected.".into(),
        McpRegistryError::TooLarge => "The registry answered with too much.".into(),
    }
}

/// A confirmation as the dialog shows it, in lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReviewText {
    pub name: String,
    pub is_new: bool,
    pub provider: String,
    /// What it connects to or the command line, with which of the two.
    pub target_label: &'static str,
    pub target: String,
    /// Each header or variable, how it is given.
    pub entries: Vec<String>,
    /// The secrets held that are sent to the changed target, if any.
    pub kept: Option<String>,
}

pub(super) fn review_text(review: &McpReview) -> ReviewText {
    let provider = match &review.provider {
        McpProvider::Custom => "Custom: written by you, not from the registry".to_owned(),
        McpProvider::Registry {
            name,
            publisher,
            version,
            repository,
        } => {
            let mut text = format!("Registry: {name} {version}, publisher {publisher}");
            if let Some(repository) = repository {
                text.push_str(&format!(", repository {repository}"));
            }
            text.push_str(" (not verified by Tsumugi)");
            text
        }
    };
    let (target_label, target) = match &review.target {
        McpTarget::Remote { url } => ("Connects to", url.clone()),
        McpTarget::Stdio { command_line } => ("Runs", command_line.clone()),
    };
    let entries = review
        .entries
        .iter()
        .map(|entry| match (entry.how, &entry.value) {
            (McpEntryKind::Plain, Some(value)) => format!("{} = {value}", entry.name),
            (McpEntryKind::Plain, None) => format!("{} (plain value)", entry.name),
            (McpEntryKind::Secret, _) => format!("{} — secret, hidden", entry.name),
            (McpEntryKind::Inherit, _) => {
                format!("{} — taken from the work host's environment", entry.name)
            }
        })
        .collect();
    let kept = (!review.secrets_kept.is_empty()).then(|| {
        format!(
            "Secrets already held stay and will be sent to this new target: {}",
            review.secrets_kept.join(", ")
        )
    });
    ReviewText {
        name: review.name.clone(),
        is_new: review.is_new,
        provider,
        target_label,
        target,
        entries,
        kept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::mcp::{McpEntry, McpServer, McpValue};
    use tsumugi_protocol::{McpRefused, McpReviewEntry, Version};

    fn server(id: &str, name: &str, enabled: bool) -> McpServer {
        McpServer {
            id: id.into(),
            name: name.into(),
            enabled,
            agents: vec![],
            scope: None,
            transport: McpTransport::Remote {
                url: format!("https://{name}.example/mcp"),
                headers: vec![McpEntry {
                    name: "Authorization".into(),
                    value: McpValue::Secret,
                }],
            },
            origin: McpOrigin::Custom,
            reviewed: Some("kept-by-host".into()),
        }
    }

    fn view(id: &str, name: &str, enabled: bool) -> McpServerView {
        McpServerView {
            server: server(id, name, enabled),
            fingerprint: "fp".into(),
            secrets_set: vec!["Authorization".into()],
        }
    }

    fn list() -> McpServerList {
        McpServerList {
            revision: "rev-1".into(),
            servers: vec![view("a", "alpha", true), view("b", "beta", false)],
            reserved: vec![],
            agents: vec![],
        }
    }

    fn edit(id: &str, name: &str) -> McpServerEdit {
        McpServerEdit {
            server: server(id, name, true),
            secrets: vec![],
        }
    }

    fn ids(edits: &[McpServerEdit]) -> Vec<&str> {
        edits.iter().map(|e| e.server.id.as_str()).collect()
    }

    fn review() -> McpReview {
        McpReview {
            id: "a".into(),
            name: "alpha".into(),
            fingerprint: "fp-a".into(),
            provider: McpProvider::Custom,
            target: McpTarget::Stdio {
                command_line: "npx -y pkg@1".into(),
            },
            entries: vec![
                McpReviewEntry {
                    name: "MODE".into(),
                    how: McpEntryKind::Plain,
                    value: Some("fast".into()),
                },
                McpReviewEntry {
                    name: "TOKEN".into(),
                    how: McpEntryKind::Secret,
                    value: None,
                },
                McpReviewEntry {
                    name: "HOME".into(),
                    how: McpEntryKind::Inherit,
                    value: None,
                },
            ],
            secrets_kept: vec!["TOKEN".into()],
            is_new: false,
        }
    }

    fn refused(reason: McpRefusal) -> Answer {
        Answer::McpServersRefused(Box::new(McpRefused {
            reason,
            current: list(),
        }))
    }

    #[test]
    fn only_a_host_speaking_version_91_is_asked_to_keep_a_scope() {
        let ready = |version| Link::Ready { version };
        assert!(scopes_supported(Some(&ready(BOT_MCP_SERVERS))));
        assert!(!scopes_supported(Some(&ready(Version(
            BOT_MCP_SERVERS.0 - 1
        )))));
        assert!(!scopes_supported(None));
    }

    #[test]
    fn the_host_must_speak_version_64() {
        let ready = |version| Link::Ready { version };
        assert!(speaks(Some(&ready(MCP_SERVERS))));
        assert!(!speaks(Some(&ready(Version(MCP_SERVERS.0 - 1)))));
        assert!(!speaks(Some(&Link::Opening)));
        assert!(!speaks(Some(&Link::Refused { versions: vec![] })));
        assert!(!speaks(None));
    }

    #[test]
    fn the_page_waits_for_the_host_explains_an_old_one_and_shows_offline_as_the_other_pages_do() {
        let ready = |version| Link::Ready { version };
        assert_eq!(gate(Some(&ready(MCP_SERVERS)), true), Gate::Ready);
        assert_eq!(
            gate(Some(&ready(Version(MCP_SERVERS.0 - 1))), true),
            Gate::TooOld
        );
        assert_eq!(
            gate(Some(&Link::Refused { versions: vec![] }), true),
            Gate::TooOld
        );
        assert_eq!(gate(Some(&Link::Opening), true), Gate::Waiting);
        assert_eq!(gate(None, true), Gate::Waiting);
        assert_eq!(gate(Some(&ready(MCP_SERVERS)), false), Gate::Offline);
        assert_eq!(gate(None, false), Gate::Offline);
    }

    #[test]
    fn the_page_names_the_agents_that_are_given_the_servers_and_those_that_are_not() {
        let note = agents_note(&[
            Agent::Claude,
            Agent::Codex,
            Agent::Pi,
            Agent::OpenCode,
            Agent::Antigravity,
        ]);
        assert!(
            note.starts_with(
                "New sessions of Claude Code, Codex, Pi, OpenCode and Antigravity are given"
            ),
            "{note}"
        );
        for left in ["Cursor CLI", "Command"] {
            assert!(note.contains(left), "{left}");
        }
        assert!(note.contains("only from files that Tsumugi never writes"));
        assert!(note.contains("sessions started afterwards"));
        assert!(agents_note(&Agent::ALL).contains("are given these servers."));
        assert!(agents_note(&[]).contains("No agent"));
    }

    #[test]
    fn each_change_saves_the_whole_list_from_the_revision_read() {
        let list = list();
        let kept = edits_after(&list, &Op::Confirm);
        assert_eq!(ids(&kept), ["a", "b"]);
        assert!(kept.iter().all(|e| e.secrets.is_empty()));
        assert!(kept.iter().all(|e| e.server.reviewed.is_none()));
        let Ask::SaveMcpServers {
            expected_revision,
            servers,
            reviewed,
        } = save_ask(&list, &Op::Confirm, vec![])
        else {
            panic!("a save")
        };
        assert_eq!(expected_revision, "rev-1");
        assert_eq!(servers.len(), 2);
        assert!(reviewed.is_empty());
    }

    #[test]
    fn switching_deleting_and_saving_change_one_entry() {
        let list = list();
        let on = edits_after(
            &list,
            &Op::Switch {
                id: "b".into(),
                enabled: true,
            },
        );
        assert_eq!(
            on.iter().map(|e| e.server.enabled).collect::<Vec<_>>(),
            [true, true]
        );
        assert_eq!(
            ids(&edits_after(&list, &Op::Delete { id: "a".into() })),
            ["b"]
        );
        let renamed = edits_after(&list, &Op::Upsert(Box::new(edit("a", "renamed"))));
        assert_eq!(ids(&renamed), ["a", "b"]);
        assert_eq!(renamed[0].server.name, "renamed");
        let added = edits_after(&list, &Op::Upsert(Box::new(edit("c", "gamma"))));
        assert_eq!(ids(&added), ["a", "b", "c"]);
    }

    #[test]
    fn what_the_user_confirmed_names_each_fingerprint_shown() {
        assert_eq!(
            reviewed_by(&[review()]),
            [McpReviewed {
                id: "a".into(),
                fingerprint: "fp-a".into()
            }]
        );
    }

    #[test]
    fn each_answer_to_a_save_comes_to_one_thing() {
        assert_eq!(
            saved(Answer::McpServersSaved(Box::new(list()))),
            Saved::Done(list())
        );
        assert_eq!(saved(refused(McpRefusal::Stale)), Saved::Stale(list()));
        assert_eq!(
            saved(refused(McpRefusal::NeedsReview {
                reviews: vec![review()]
            })),
            Saved::Review {
                reviews: vec![review()],
                current: list()
            }
        );
        assert!(matches!(
            saved(Answer::Failed { text: "no".into() }),
            Saved::Failed(text) if text == "no"
        ));
    }

    #[test]
    fn what_is_invalid_is_told_by_entry_and_for_the_list() {
        let problem = |id: &str, message: &str| McpProblem {
            id: id.into(),
            message: message.into(),
        };
        let Saved::Invalid {
            problems,
            about_list,
            ..
        } = saved(refused(McpRefusal::Invalid {
            problems: vec![
                problem("a", "one"),
                problem("a", "two"),
                problem("", "too many"),
            ],
        }))
        else {
            panic!("invalid")
        };
        assert_eq!(problems["a"], ["one", "two"]);
        assert_eq!(about_list, ["too many"]);
    }

    #[test]
    fn a_row_says_whether_its_server_is_off_on_or_waiting_for_confirmation() {
        let mut on = view("a", "alpha", true);
        on.server.reviewed = Some("fp".into());
        assert_eq!(standing(&on), Standing::On);
        on.server.reviewed = Some("old".into());
        assert_eq!(standing(&on), Standing::Waiting);
        on.server.reviewed = None;
        assert_eq!(standing(&on), Standing::Waiting);
        on.server.enabled = false;
        assert_eq!(standing(&on), Standing::Off);
    }

    #[test]
    fn a_row_shows_where_it_goes_and_where_it_came_from() {
        assert_eq!(
            summary(&server("a", "alpha", true).transport),
            "https://alpha.example/mcp"
        );
        assert_eq!(
            summary(&McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "a b".into()],
                env: vec![]
            }),
            "npx -y 'a b'"
        );
        assert_eq!(origin_text(&McpOrigin::Custom), "Custom");
        assert_eq!(
            origin_text(&McpOrigin::Registry {
                name: "io.github.a/b".into(),
                version: "1.2.0".into(),
                repository: None
            }),
            "Registry · io.github.a/b 1.2.0"
        );
    }

    #[test]
    fn each_probe_answer_has_its_own_text() {
        let (tone, text) = probe_text(&McpProbeStatus::Reachable {
            server_name: Some("gh".into()),
            server_version: Some("2".into()),
            tools: 12,
        });
        assert_eq!(
            (tone, text.as_str()),
            (Tone::Good, "Reachable (12 tools) · gh 2")
        );
        assert_eq!(
            probe_text(&McpProbeStatus::Reachable {
                server_name: None,
                server_version: None,
                tools: 1
            })
            .1,
            "Reachable (1 tool)"
        );
        let auth = |set| {
            probe_text(&McpProbeStatus::NeedsAuth {
                status: 401,
                auth_header_set: set,
            })
        };
        assert_eq!(auth(true).0, Tone::Warn);
        assert!(auth(true).1.contains("HTTP 401"));
        assert!(auth(true).1.contains("is set"));
        assert!(auth(false).1.contains("no header"));
        let failed = probe_text(&McpProbeStatus::Failed {
            reason: McpProbeFailure::StartFailed,
            detail: "no such file".into(),
        });
        assert_eq!(
            failed,
            (Tone::Bad, "Failed: would not start — no such file".into())
        );
        assert_eq!(
            probe_text(&McpProbeStatus::Failed {
                reason: McpProbeFailure::NotReviewed,
                detail: String::new()
            }),
            (Tone::Warn, "Failed: not confirmed".into())
        );
    }

    #[test]
    fn a_probe_that_was_not_answered_says_what_the_host_said() {
        assert_eq!(
            probed(Answer::Failed {
                text: "gone".into()
            }),
            Err("gone".into())
        );
        assert!(
            probed(Answer::McpProbed {
                id: "a".into(),
                status: McpProbeStatus::NeedsAuth {
                    status: 403,
                    auth_header_set: false
                }
            })
            .is_ok()
        );
    }

    #[test]
    fn each_registry_failure_says_what_went_wrong() {
        let texts: Vec<String> = [
            McpRegistryError::QueryTooShort { min: 3 },
            McpRegistryError::Timeout,
            McpRegistryError::Offline,
            McpRegistryError::Status { code: 503 },
            McpRegistryError::BadResponse,
            McpRegistryError::TooLarge,
        ]
        .iter()
        .map(registry_error_text)
        .collect();
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len());
        assert!(texts[3].contains("503"));
        assert!(texts[0].contains('3'));
    }

    #[test]
    fn a_confirmation_shows_who_provides_it_where_it_goes_and_how_each_entry_is_given() {
        let text = review_text(&review());
        assert!(text.provider.starts_with("Custom"));
        assert_eq!(
            (text.target_label, text.target.as_str()),
            ("Runs", "npx -y pkg@1")
        );
        assert_eq!(text.entries[0], "MODE = fast");
        assert!(text.entries[1].contains("TOKEN") && text.entries[1].contains("hidden"));
        assert!(text.entries[2].contains("environment"));
        assert!(text.kept.as_deref().is_some_and(|k| k.contains("TOKEN")));
        let mut registry = review();
        registry.provider = McpProvider::Registry {
            name: "io.github.a/b".into(),
            publisher: "io.github.a".into(),
            version: "1.0.0".into(),
            repository: Some("https://github.com/a/b".into()),
        };
        registry.target = McpTarget::Remote {
            url: "https://x.example/mcp".into(),
        };
        registry.secrets_kept.clear();
        let text = review_text(&registry);
        assert!(text.provider.contains("io.github.a/b"));
        assert!(
            text.provider.contains("io.github.a,")
                || text.provider.contains("publisher io.github.a")
        );
        assert!(text.provider.contains("https://github.com/a/b"));
        assert_eq!(text.target_label, "Connects to");
        assert_eq!(text.kept, None);
    }
}

#[test]
fn signing_in_needs_a_newer_host_than_editing_headers() {
    use tsumugi_protocol::{MCP_OAUTH, REVIEW_SCOPE};
    assert!(!oauth(None));
    assert!(!oauth(Some(&Link::Ready {
        version: REVIEW_SCOPE
    })));
    assert!(oauth(Some(&Link::Ready { version: MCP_OAUTH })));
}
