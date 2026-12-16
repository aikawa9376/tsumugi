//! The connectors Tsumugi offers a bot: an outside service and the official
//! remote MCP servers its tools are reached through. The catalog is data, so
//! another service is a row here and nothing else.

/// A remote MCP server of a connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Server {
    /// What the agent calls it, so its tools are `mcp__<name>__…`.
    pub name: &'static str,
    /// The Streamable HTTP endpoint the service publishes.
    pub url: &'static str,
}

/// How a user of the service signs in: OAuth 2.0 with a client the user
/// registered, as the official servers take no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OAuth {
    pub authorize_url: &'static str,
    pub token_url: &'static str,
    /// The parameter of the authorization request that names the scopes.
    pub scope_param: &'static str,
    pub scopes: &'static [&'static str],
    /// Parameters the authorization request carries besides the usual ones.
    pub extra: &'static [(&'static str, &'static str)],
}

/// One outside service a bot can work in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connector {
    pub id: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
    pub servers: &'static [Server],
    pub oauth: OAuth,
    /// Where the user registers the OAuth client the sign-in needs.
    pub registration: &'static str,
}

/// Whether a session of `agent` is given the servers of a bot's connectors:
/// those whose MCP clients take a local server, Tsumugi's proxy, which asks
/// for the token as the service needs it and answers its approvals.
pub fn taken_by(agent: crate::Agent) -> bool {
    matches!(
        agent,
        crate::Agent::Claude
            | crate::Agent::Codex
            | crate::Agent::OpenCode
            | crate::Agent::Antigravity
    )
}

/// Where the sign-in's browser ends. The work host listens nowhere: the
/// window catches the redirect on its loopback port, or the user copies the
/// address the browser stopped at, so no browser is needed on the work
/// machine.
pub const REDIRECT_URI: &str = "http://localhost:47293/callback";

const GOOGLE: &str = "https://www.googleapis.com/auth/";

/// The connectors Tsumugi offers, in the order they are listed.
pub const CATALOG: &[Connector] = &[
    Connector {
        id: "slack",
        label: "Slack",
        summary: "Search, read and post in the user's Slack workspace.",
        servers: &[Server {
            name: "slack",
            url: "https://mcp.slack.com/mcp",
        }],
        oauth: OAuth {
            authorize_url: "https://slack.com/oauth/v2_user/authorize",
            token_url: "https://slack.com/api/oauth.v2.user.access",
            scope_param: "scope",
            scopes: &[
                "search:read.public",
                "search:read.private",
                "search:read.mpim",
                "search:read.im",
                "search:read.files",
                "search:read.users",
                "channels:history",
                "groups:history",
                "mpim:history",
                "im:history",
                "channels:read",
                "groups:read",
                "im:read",
                "mpim:read",
                "users:read",
                "chat:write",
                "reactions:read",
                "reactions:write",
                "files:read",
                "canvases:read",
                "canvases:write",
            ],
            extra: &[],
        },
        registration: "https://docs.slack.dev/ai/slack-mcp-server/",
    },
    Connector {
        id: "google",
        label: "Google Workspace",
        summary: "Work with the user's Gmail, Calendar, Drive, Docs and Sheets.",
        servers: &[
            Server {
                name: "google_gmail",
                url: "https://gmailmcp.googleapis.com/mcp/v1",
            },
            Server {
                name: "google_calendar",
                url: "https://calendarmcp.googleapis.com/mcp/v1",
            },
            Server {
                name: "google_drive",
                url: "https://drivemcp.googleapis.com/mcp/v1",
            },
            Server {
                name: "google_docs",
                url: "https://docsmcp.googleapis.com/mcp/v1",
            },
            Server {
                name: "google_sheets",
                url: "https://sheetsmcp.googleapis.com/mcp/v1",
            },
        ],
        oauth: OAuth {
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            scope_param: "scope",
            scopes: &[
                "gmail.readonly",
                "gmail.compose",
                "gmail.modify",
                "calendar.calendarlist.readonly",
                "calendar.events",
                "drive.readonly",
                "drive.file",
                "documents",
                "spreadsheets",
            ],
            extra: &[("access_type", "offline"), ("prompt", "consent")],
        },
        registration: "https://developers.google.com/workspace/guides/configure-mcp-servers",
    },
];

/// The connector of `id`.
pub fn find(id: &str) -> Option<&'static Connector> {
    CATALOG.iter().find(|connector| connector.id == id)
}

impl Connector {
    /// The scopes as the authorization request lists them: Google's are
    /// named by their address.
    pub fn scope(&self) -> String {
        let prefix = if self.id == "google" { GOOGLE } else { "" };
        self.oauth
            .scopes
            .iter()
            .map(|scope| format!("{prefix}{scope}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connector_is_data_of_a_catalog_and_names_the_servers_it_is_reached_through() {
        assert_eq!(
            CATALOG.iter().map(|c| c.id).collect::<Vec<_>>(),
            ["slack", "google"]
        );
        let mut names = std::collections::BTreeSet::new();
        for connector in CATALOG {
            assert!(!connector.servers.is_empty(), "{}", connector.id);
            for server in connector.servers {
                assert!(server.url.starts_with("https://"), "{}", server.url);
                assert!(names.insert(server.name), "{} is not unique", server.name);
                assert!(
                    server
                        .name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_'),
                    "{} would not stay one tool prefix",
                    server.name
                );
            }
            assert!(connector.oauth.authorize_url.starts_with("https://"));
            assert!(connector.oauth.token_url.starts_with("https://"));
        }
    }

    #[test]
    fn only_agents_that_can_take_a_local_server_are_given_connectors() {
        use crate::Agent;
        for agent in [
            Agent::Claude,
            Agent::Codex,
            Agent::OpenCode,
            Agent::Antigravity,
        ] {
            assert!(taken_by(agent), "{agent:?}");
        }
        for agent in [Agent::Pi, Agent::Cursor, Agent::Generic] {
            assert!(!taken_by(agent), "{agent:?}");
        }
    }

    #[test]
    fn a_connector_is_found_by_its_id_alone() {
        assert_eq!(find("slack").map(|c| c.label), Some("Slack"));
        assert_eq!(find("google").map(|c| c.servers.len()), Some(5));
        assert!(find("Slack").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn google_names_its_scopes_by_address_and_slack_by_name() {
        assert!(
            find("google")
                .unwrap()
                .scope()
                .contains("https://www.googleapis.com/auth/gmail.readonly")
        );
        assert!(
            find("slack")
                .unwrap()
                .scope()
                .starts_with("search:read.public ")
        );
    }
}
