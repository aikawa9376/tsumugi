//! What a client and the work host say of the MCP servers the user keeps on
//! the work host. No secret value comes back: a client sees names and whether
//! a value is set, and sends a value once, in [`McpSecretInput`].

use serde::{Deserialize, Serialize};
use tsumugi_model::Agent;
use tsumugi_model::mcp::{McpOrigin, McpServer, McpTransport};

use crate::Secret;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum McpOAuthAction {
    Status,
    Review {
        config: McpOAuthConfig,
    },
    Start {
        review: McpOAuthReview,
        client_secret: Option<Secret>,
    },
    Finish {
        redirected: Secret,
    },
    SignOut,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOAuthConfig {
    pub issuer: String,
    pub authorize: String,
    pub token: String,
    pub registration: String,
    pub client_id: String,
    pub scopes: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOAuthReview {
    pub config: McpOAuthConfig,
    pub resource: String,
    pub fingerprint: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOAuthStatus {
    pub review: McpOAuthReview,
    pub secret_set: bool,
    pub signed_in: bool,
    pub needs_login: bool,
}

/// A definition as a client saves it, with the secret values it is giving.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerEdit {
    pub server: McpServer,
    /// Values for entries of the definition that are secrets. An entry with
    /// none keeps the value already held.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<McpSecretInput>,
}

/// A secret value, sent once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpSecretInput {
    /// The name of the header or environment entry.
    pub name: String,
    pub value: Secret,
}

/// The fingerprint of a definition the user has confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpReviewed {
    pub id: String,
    pub fingerprint: String,
}

/// A definition as the work host keeps it, with what a client may know of its
/// secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerView {
    pub server: McpServer,
    /// What a confirmation names; changes when what runs changes.
    pub fingerprint: String,
    /// The secret entries a value is held for.
    pub secrets_set: Vec<String>,
}

/// Why a kept server would not be given to a session now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpHold {
    Disabled,
    NotConfirmed,
    SecretMissing,
    /// It is not for the agent asked about.
    OtherAgent,
}

impl McpHold {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NotConfirmed => "not confirmed",
            Self::SecretMissing => "secret not set",
            Self::OtherAgent => "not for this agent",
        }
    }
}

impl McpServerView {
    /// What keeps it from a session of `agent`; none of the agent's when it is
    /// not known.
    pub fn holds(&self, agent: Option<Agent>) -> Vec<McpHold> {
        let server = &self.server;
        let other = agent.is_some_and(|agent| {
            !tsumugi_model::mcp::taken_by(agent)
                || (!server.agents.is_empty() && !server.agents.contains(&agent))
        });
        [
            (!server.enabled, McpHold::Disabled),
            (
                server.enabled && server.reviewed.as_deref() != Some(&self.fingerprint),
                McpHold::NotConfirmed,
            ),
            (
                server
                    .transport
                    .secret_names()
                    .any(|name| !self.secrets_set.iter().any(|set| set == name)),
                McpHold::SecretMissing,
            ),
            (other, McpHold::OtherAgent),
        ]
        .into_iter()
        .filter_map(|(holds, why)| holds.then_some(why))
        .collect()
    }
}

/// The servers the work host keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerList {
    /// Changes whenever a definition or whether a secret is set changes; a
    /// save names the one it was made from.
    pub revision: String,
    pub servers: Vec<McpServerView>,
    /// The names no definition may take.
    pub reserved: Vec<String>,
    /// The agents the servers can be given to.
    pub agents: Vec<Agent>,
}

/// What a confirmation shows of a server: who provides it and exactly what it
/// connects to or runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpReview {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub provider: McpProvider,
    pub target: McpTarget,
    /// The headers or environment, by name, and what each is.
    pub entries: Vec<McpReviewEntry>,
    /// The secrets held for the entry that stay, though the address or the
    /// command changed: they will be sent to the new one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets_kept: Vec<String>,
    /// Whether no entry of this id was kept before.
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpProvider {
    /// Written by the user, or by whoever sent the definition.
    Custom,
    /// Said to come from the registry, which the work host does not verify.
    Registry {
        name: String,
        /// The part of the name before the slash.
        publisher: String,
        version: String,
        repository: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpTarget {
    Remote {
        url: String,
    },
    /// The whole command line, as it is run.
    Stdio {
        command_line: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpReviewEntry {
    pub name: String,
    pub how: McpEntryKind,
    /// A plain value, which the confirmation shows since it changes what runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpEntryKind {
    Plain,
    Secret,
    Inherit,
}

/// Why a save changed nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpRefusal {
    /// The list changed since the revision the save was made from.
    Stale,
    /// These are enabled but not confirmed: send each fingerprint back in
    /// `reviewed` once the user has seen the review.
    NeedsReview {
        reviews: Vec<McpReview>,
    },
    Invalid {
        problems: Vec<McpProblem>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpProblem {
    /// The entry it is about; empty when it is about the list.
    pub id: String,
    pub message: String,
}

/// A save that was refused, with the list as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRefused {
    pub reason: McpRefusal,
    pub current: McpServerList,
}

/// What probing a kept server found. It holds no secret value and says
/// nothing of what the tools do, only how many there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpProbeStatus {
    /// The server answered an initialization and listed its tools.
    Reachable {
        /// What the server calls itself, as far as it said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_version: Option<String>,
        tools: u32,
    },
    /// A remote server refused the headers it was sent.
    NeedsAuth {
        /// The HTTP status: 401 or 403.
        status: u16,
        /// Whether the entry has a header that could carry a sign-in.
        auth_header_set: bool,
    },
    Failed {
        reason: McpProbeFailure,
        /// A short text for the user, without any value of the entry.
        detail: String,
    },
}

/// Why a probe found no server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpProbeFailure {
    /// No server of the id is kept.
    NotFound,
    /// The entry is disabled: only an enabled one is started.
    NotEnabled,
    /// The entry is not confirmed as it is.
    NotReviewed,
    /// The entry is not valid.
    Invalid,
    /// A secret of the entry has no value.
    MissingSecret,
    /// A remote server could not be reached.
    Unreachable,
    /// It did not answer in time.
    Timeout,
    /// It answered, but not as an MCP server does.
    ProtocolError,
    /// The command could not be started, or ended before it answered.
    StartFailed,
    /// It answered more than a probe reads.
    TooLarge,
}

/// Where a server found in another tool's files was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpSource {
    /// The user's own servers in Claude Code's settings file.
    ClaudeUser,
    /// The servers Claude Code keeps for a project directory, in the same file.
    ClaudeProject { project: String },
    /// The `.mcp.json` of a repository.
    ClaudeRepo { project: String },
    /// A `[mcp_servers]` table of Codex's `config.toml`.
    Codex,
    /// Cursor's `mcp.json` of the user.
    CursorUser,
    /// The `.cursor/mcp.json` of a repository.
    CursorRepo { project: String },
    /// The `mcp` of OpenCode's configuration of the user.
    OpenCodeUser,
    /// The `mcp` of the `opencode.json` of a repository.
    OpenCodeRepo { project: String },
    /// Antigravity's global `mcp_config.json`.
    Antigravity,
}

/// A server another tool has, which Tsumugi may be asked to keep. It holds
/// names only: never the value of a header or an environment variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredMcpServer {
    pub name: String,
    pub target: McpTarget,
    /// The names of its headers or environment variables.
    pub entries: Vec<String>,
    pub source: McpSource,
    /// The file it was found in.
    pub path: String,
    /// Whether the file says it is on; none when the file has no such thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Whether Tsumugi keeps a server of this name.
    pub kept: bool,
}

/// A file that was looked at and could not be read as a list of servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpDiscoveryProblem {
    pub source: McpSource,
    pub path: String,
    /// What is wrong, without anything the file holds.
    pub problem: String,
}

/// The fewest characters a registry search is made of.
pub const MCP_SEARCH_MIN: u32 = 3;

/// A page of the registry's servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistryPage {
    pub candidates: Vec<McpCandidate>,
    /// What to send back for the next page; none at the end.
    pub next_cursor: Option<String>,
}

/// A server the registry lists. Nothing is added by finding it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpCandidate {
    /// The registry's name, like `io.github.owner/server`.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    pub options: Vec<McpOption>,
}

/// One way to run a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOption {
    pub source: McpOptionSource,
    /// The address, or the package's identifier.
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The headers or environment variables it takes.
    pub fields: Vec<McpField>,
    /// What to add to the list, for the user to review; none when it cannot
    /// be added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<McpDraft>,
    /// Why there is no draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpOptionSource {
    /// A server that listens, by the transport the registry names.
    Remote { transport: String },
    /// A package of a registry of packages, such as npm.
    Package { registry_type: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpField {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub required: bool,
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

/// A definition to start the form from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpDraft {
    pub name: String,
    pub transport: McpTransport,
    pub origin: McpOrigin,
}

/// Why a registry search gave no page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpRegistryError {
    /// The query is shorter than `min` characters; nothing was asked.
    QueryTooShort {
        min: u32,
    },
    Timeout,
    /// The registry could not be reached.
    Offline,
    Status {
        code: u16,
    },
    /// The reply is not what the registry answers.
    BadResponse,
    TooLarge,
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::mcp::{McpEntry, McpValue};

    fn server() -> McpServer {
        McpServer {
            id: "a".into(),
            name: "files".into(),
            enabled: true,
            agents: vec![Agent::Codex],
            scope: None,
            transport: McpTransport::Remote {
                url: "https://example.com/mcp".into(),
                headers: vec![McpEntry {
                    name: "Authorization".into(),
                    value: McpValue::Secret,
                }],
            },
            origin: McpOrigin::Custom,
            reviewed: None,
        }
    }

    #[test]
    fn a_server_says_what_keeps_it_from_a_session() {
        let mut view = McpServerView {
            server: server(),
            fingerprint: "f".into(),
            secrets_set: vec!["Authorization".into()],
        };
        view.server.reviewed = Some("f".into());
        assert_eq!(view.holds(Some(Agent::Codex)), []);
        assert_eq!(view.holds(None), []);
        assert_eq!(view.holds(Some(Agent::Claude)), [McpHold::OtherAgent]);
        assert_eq!(view.holds(Some(Agent::Cursor)), [McpHold::OtherAgent]);
        view.secrets_set.clear();
        view.server.reviewed = None;
        assert_eq!(
            view.holds(None),
            [McpHold::NotConfirmed, McpHold::SecretMissing]
        );
        view.server.enabled = false;
        assert_eq!(
            view.holds(None),
            [McpHold::Disabled, McpHold::SecretMissing]
        );
    }

    fn list() -> McpServerList {
        McpServerList {
            revision: "r".into(),
            servers: vec![McpServerView {
                server: server(),
                fingerprint: "f".into(),
                secrets_set: vec!["Authorization".into()],
            }],
            reserved: vec!["tsumugi".into()],
            agents: vec![Agent::Claude],
        }
    }

    fn round<T>(value: T)
    where
        T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let text = crate::encode(&value);
        assert_eq!(crate::decode::<T>(&text).unwrap(), value, "{text}");
    }

    #[test]
    fn every_wire_type_of_the_servers_round_trips() {
        round(McpServerEdit {
            server: server(),
            secrets: vec![McpSecretInput {
                name: "Authorization".into(),
                value: Secret::new("v"),
            }],
        });
        round(McpReviewed {
            id: "a".into(),
            fingerprint: "f".into(),
        });
        round(list());
        let review = McpReview {
            id: "a".into(),
            name: "files".into(),
            fingerprint: "f".into(),
            provider: McpProvider::Registry {
                name: "io.github.a/b".into(),
                publisher: "io.github.a".into(),
                version: "1".into(),
                repository: None,
            },
            target: McpTarget::Stdio {
                command_line: "npx -y x@1".into(),
            },
            entries: vec![McpReviewEntry {
                name: "K".into(),
                how: McpEntryKind::Plain,
                value: Some("v".into()),
            }],
            secrets_kept: vec!["T".into()],
            is_new: false,
        };
        round(review.clone());
        round(McpProvider::Custom);
        round(McpTarget::Remote { url: "u".into() });
        for how in [
            McpEntryKind::Plain,
            McpEntryKind::Secret,
            McpEntryKind::Inherit,
        ] {
            round(how);
        }
        for reason in [
            McpRefusal::Stale,
            McpRefusal::NeedsReview {
                reviews: vec![review],
            },
            McpRefusal::Invalid {
                problems: vec![McpProblem {
                    id: "a".into(),
                    message: "m".into(),
                }],
            },
        ] {
            round(McpRefused {
                reason,
                current: list(),
            });
        }
    }

    #[test]
    fn every_wire_type_of_the_registry_round_trips() {
        let option = McpOption {
            source: McpOptionSource::Package {
                registry_type: "npm".into(),
            },
            target: "@a/b".into(),
            version: Some("1".into()),
            fields: vec![McpField {
                name: "KEY".into(),
                description: "d".into(),
                required: true,
                secret: true,
                default: None,
            }],
            draft: Some(McpDraft {
                name: "b".into(),
                transport: McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec![],
                    env: vec![],
                },
                origin: McpOrigin::Custom,
            }),
            unsupported: None,
        };
        let remote = McpOption {
            source: McpOptionSource::Remote {
                transport: "sse".into(),
            },
            target: "https://x".into(),
            version: None,
            fields: vec![],
            draft: None,
            unsupported: Some("why".into()),
        };
        round(McpRegistryPage {
            candidates: vec![McpCandidate {
                name: "n".into(),
                title: Some("t".into()),
                description: "d".into(),
                version: "1".into(),
                repository: Some("r".into()),
                website: None,
                options: vec![option, remote],
            }],
            next_cursor: Some("c".into()),
        });
        for error in [
            McpRegistryError::QueryTooShort { min: 3 },
            McpRegistryError::Timeout,
            McpRegistryError::Offline,
            McpRegistryError::Status { code: 503 },
            McpRegistryError::BadResponse,
            McpRegistryError::TooLarge,
        ] {
            round(error);
        }
    }

    #[test]
    fn the_asks_and_answers_round_trip_and_none_is_a_mutation() {
        use crate::{Answer, Ask};
        let asks = [
            Ask::ReadMcpServers,
            Ask::SaveMcpServers {
                expected_revision: "r".into(),
                servers: vec![McpServerEdit {
                    server: server(),
                    secrets: vec![],
                }],
                reviewed: vec![McpReviewed {
                    id: "a".into(),
                    fingerprint: "f".into(),
                }],
            },
            Ask::SearchMcpRegistry {
                query: "files".into(),
                cursor: Some("c".into()),
                limit: Some(10),
            },
            Ask::ProbeMcpServer { id: "a".into() },
            Ask::DiscoverMcpServers,
        ];
        for ask in asks {
            assert!(
                !ask.mutates(),
                "{ask:?} would be journaled with its secrets"
            );
            round(ask);
        }
        let lone: Ask = crate::decode(r#"{"type":"search_mcp_registry","query":"abc"}"#).unwrap();
        assert!(matches!(
            lone,
            Ask::SearchMcpRegistry {
                cursor: None,
                limit: None,
                ..
            }
        ));
        for answer in [
            Answer::McpServers(Box::new(list())),
            Answer::McpServersSaved(Box::new(list())),
            Answer::McpServersRefused(Box::new(McpRefused {
                reason: McpRefusal::Stale,
                current: list(),
            })),
            Answer::McpRegistry(Box::new(McpRegistryPage {
                candidates: vec![],
                next_cursor: None,
            })),
            Answer::McpRegistryFailed {
                error: McpRegistryError::Offline,
            },
            Answer::McpProbed {
                id: "a".into(),
                status: McpProbeStatus::Reachable {
                    server_name: Some("files".into()),
                    server_version: None,
                    tools: 3,
                },
            },
            Answer::McpDiscovered {
                found: vec![discovered()],
                problems: vec![McpDiscoveryProblem {
                    source: McpSource::Codex,
                    path: "/h/.codex/config.toml".into(),
                    problem: "Not valid TOML".into(),
                }],
                truncated: true,
            },
        ] {
            round(answer);
        }
    }

    fn discovered() -> DiscoveredMcpServer {
        DiscoveredMcpServer {
            name: "files".into(),
            target: McpTarget::Stdio {
                command_line: "npx -y pkg".into(),
            },
            entries: vec!["API_KEY".into()],
            source: McpSource::ClaudeProject {
                project: "/repo".into(),
            },
            path: "/h/.claude.json".into(),
            enabled: Some(false),
            kept: true,
        }
    }

    #[test]
    fn every_status_of_a_probe_and_every_source_of_a_find_round_trips() {
        for status in [
            McpProbeStatus::Reachable {
                server_name: None,
                server_version: None,
                tools: 0,
            },
            McpProbeStatus::NeedsAuth {
                status: 401,
                auth_header_set: true,
            },
            McpProbeStatus::Failed {
                reason: McpProbeFailure::Timeout,
                detail: "No answer in 10 s".into(),
            },
        ] {
            round(status);
        }
        for reason in [
            McpProbeFailure::NotFound,
            McpProbeFailure::NotEnabled,
            McpProbeFailure::NotReviewed,
            McpProbeFailure::Invalid,
            McpProbeFailure::MissingSecret,
            McpProbeFailure::Unreachable,
            McpProbeFailure::Timeout,
            McpProbeFailure::ProtocolError,
            McpProbeFailure::StartFailed,
            McpProbeFailure::TooLarge,
        ] {
            round(reason);
        }
        let project = || "/repo".to_owned();
        for source in [
            McpSource::ClaudeUser,
            McpSource::ClaudeProject { project: project() },
            McpSource::ClaudeRepo { project: project() },
            McpSource::Codex,
            McpSource::CursorUser,
            McpSource::CursorRepo { project: project() },
            McpSource::OpenCodeUser,
            McpSource::OpenCodeRepo { project: project() },
            McpSource::Antigravity,
        ] {
            round(source);
        }
        round(discovered());
        let bare = DiscoveredMcpServer {
            enabled: None,
            ..discovered()
        };
        assert!(!crate::encode(&bare).contains("enabled"));
    }

    #[test]
    fn a_secret_sent_in_a_save_is_never_printed() {
        let ask = crate::Ask::SaveMcpServers {
            expected_revision: "r".into(),
            servers: vec![McpServerEdit {
                server: server(),
                secrets: vec![McpSecretInput {
                    name: "Authorization".into(),
                    value: Secret::new("SENTINEL-VALUE"),
                }],
            }],
            reviewed: vec![],
        };
        assert!(!format!("{ask:?}").contains("SENTINEL"));
        assert!(
            crate::encode(&ask).contains("SENTINEL"),
            "the wire carries it once"
        );
    }
}

#[test]
fn oauth_is_unjournaled_and_only_the_request_carries_the_secret() {
    use crate::*;
    assert!(SPOKEN.contains(&Version(71)));
    let ask = Ask::McpOAuth {
        id: "a".into(),
        action: Box::new(McpOAuthAction::Start {
            review: McpOAuthReview::default(),
            client_secret: Some(Secret::new("private-value")),
        }),
    };
    assert!(!ask.mutates());
    assert!(!format!("{ask:?}").contains("private-value"));
    assert_eq!(
        ask,
        serde_json::from_value(serde_json::to_value(&ask).unwrap()).unwrap()
    );
    let answer = Answer::McpOAuth(Box::default());
    assert_eq!(
        answer,
        serde_json::from_value(serde_json::to_value(&answer).unwrap()).unwrap()
    );
}
