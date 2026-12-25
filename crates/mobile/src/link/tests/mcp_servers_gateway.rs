use super::images::through_gateway_reads_at;
use super::*;
use crate::link::manage::Sent;
use tsumugi_model::mcp::{McpOrigin, McpServer, McpTransport};
use tsumugi_protocol::{
    CATCH_UP, MCP_SERVERS, McpSecretInput, McpServerEdit, McpServerList, SKILLS, Secret,
    TASK_OVERLAPS,
};

fn hello(speaks: Vec<Version>) -> Hello {
    Hello {
        speaks,
        build: "test".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    }
}

fn empty_list() -> Answer {
    Answer::McpServers(Box::new(McpServerList {
        revision: "r1".into(),
        servers: Vec::new(),
        reserved: Vec::new(),
        agents: Vec::new(),
    }))
}

async fn send_at(version: Version, asks: Vec<(Ask, Answer)>, ask: Ask, still: bool) -> Sent {
    through_gateway_reads_at(version, asks, move |remote, identity| async move {
        mcp_servers::send(&remote, &identity, ask, || still).await
    })
    .await
}

fn save() -> Ask {
    Ask::SaveMcpServers {
        expected_revision: "r1".into(),
        servers: vec![McpServerEdit {
            server: McpServer {
                id: "a".into(),
                name: "files".into(),
                enabled: false,
                agents: Vec::new(),
                scope: None,
                transport: McpTransport::Remote {
                    url: "https://example.com/mcp".into(),
                    headers: Vec::new(),
                },
                origin: McpOrigin::Custom,
                reviewed: None,
            },
            secrets: vec![McpSecretInput {
                name: "Authorization".into(),
                value: Secret::new("typed-on-the-phone"),
            }],
        }],
        reviewed: Vec::new(),
    }
}

#[test]
fn the_mcp_asks_need_version_64_advertised_and_not_only_negotiated() {
    let mut host = hello(vec![CATCH_UP, TASK_OVERLAPS, SKILLS]);
    // 62 is spoken and advertised, which is not 64.
    assert!(!mcp_servers::supported(&host, MCP_SERVERS));
    assert!(!mcp_servers::supported(&host, SKILLS));
    host.speaks.push(MCP_SERVERS);
    assert!(mcp_servers::supported(&host, MCP_SERVERS));
    assert!(!mcp_servers::supported(&host, SKILLS));
}

#[tokio::test]
async fn hosts_at_61_and_62_are_sent_no_mcp_ask_and_the_secret_goes_nowhere() {
    for version in [Version(SKILLS.0 - 1), SKILLS] {
        for ask in [Ask::ReadMcpServers, save(), Ask::DiscoverMcpServers] {
            assert!(matches!(
                send_at(version, Vec::new(), ask, true).await,
                Sent::Unsupported
            ));
        }
    }
}

#[tokio::test]
async fn a_host_at_64_answers_the_reads_and_a_save_which_is_not_a_mutation() {
    assert!(!save().mutates());
    let Sent::Answer(answer) = send_at(
        MCP_SERVERS,
        vec![(Ask::ReadMcpServers, empty_list())],
        Ask::ReadMcpServers,
        true,
    )
    .await
    else {
        panic!("not answered")
    };
    assert_eq!(answer, empty_list());
    // The host is shown the save exactly as it was made, secret and all, and
    // not wrapped in a stamped request that a journal would keep.
    let Sent::Answer(answer) = send_at(
        MCP_SERVERS,
        vec![(save(), Answer::Failed { text: "no".into() })],
        save(),
        true,
    )
    .await
    else {
        panic!("not answered")
    };
    assert_eq!(answer, Answer::Failed { text: "no".into() });
}

#[tokio::test]
async fn a_connection_that_changed_before_the_save_sends_nothing() {
    assert!(matches!(
        send_at(MCP_SERVERS, Vec::new(), save(), false).await,
        Sent::Unsent(_)
    ));
}

#[tokio::test]
async fn oauth_uses_the_advertised_plain_route() {
    let ask = Ask::McpOAuth {
        id: "server".into(),
        action: Box::new(tsumugi_protocol::McpOAuthAction::Status),
    };
    assert!(!ask.mutates());
    assert!(matches!(
        send_at(MCP_SERVERS, vec![], ask.clone(), true).await,
        Sent::Unsupported
    ));
    assert!(matches!(
        send_at(
            tsumugi_protocol::MCP_OAUTH,
            vec![(ask.clone(), Answer::McpOAuth(Box::default()))],
            ask,
            true
        )
        .await,
        Sent::Answer(Answer::McpOAuth(_))
    ));
}
