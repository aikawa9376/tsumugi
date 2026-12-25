//! The MCP servers for selected bots, each with a switch for this bot.

use dioxus::prelude::*;
use tsumugi_core::host::Link;
use tsumugi_model::mcp::McpScope;
use tsumugi_model::{Agent, EnvironmentId};
use tsumugi_protocol::{Answer, Ask, BOT_MCP_SERVERS, McpServerList, McpServerView};

use crate::bridge::AppCtx;

/// Whether the work host keeps which bot has which server.
pub(super) fn speaks(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= BOT_MCP_SERVERS)
}

fn selected_bots(list: McpServerList) -> Vec<McpServerView> {
    list.servers
        .into_iter()
        .filter(|view| view.server.scope() == McpScope::Bots)
        .collect()
}

/// The ids in `on` are the servers the bot has; `reload` reads the list again.
#[component]
pub(super) fn Servers(
    environment: EnvironmentId,
    agent: Agent,
    on: Vec<String>,
    disabled: bool,
    reload: ReadSignal<u32>,
    onset: EventHandler<(String, bool)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let listed = use_resource({
        let environment = environment.clone();
        move || {
            reload();
            let environment = environment.clone();
            async move {
                match app.ask_in(&environment, Ask::ReadMcpServers).await {
                    Answer::McpServers(list) => Ok(selected_bots(*list)),
                    other => Err(crate::link::refusal(other)),
                }
            }
        }
    });
    let listed = listed.read();
    rsx! {
        section { class: "sheet-part",
            h3 { class: "sheet-heading", "MCP servers" }
            match listed.as_ref() {
                None => rsx! { p { class: "adding-note", "Reading the servers…" } },
                Some(Err(text)) => rsx! { p { class: "adding-error", role: "alert", "{text}" } },
                Some(Ok(servers)) if servers.is_empty() => rsx! {
                    p { class: "adding-note", "Servers set to Selected bots only in Settings → MCP servers show here." }
                },
                Some(Ok(servers)) => rsx! {
                    for view in servers.iter() {
                        div { key: "{view.server.id}", class: "connector-row",
                            label { class: "form-check",
                                input { r#type: "checkbox", disabled,
                                    checked: on.contains(&view.server.id),
                                    onchange: {
                                        let id = view.server.id.clone();
                                        move |event: Event<FormData>| onset.call((id.clone(), event.checked()))
                                    } }
                                "{view.server.name}"
                            }
                            for hold in view.holds(Some(agent)) {
                                span { class: "connector-state wait", "{hold.label()}" }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tsumugi_model::mcp::{McpOrigin, McpServer, McpTransport};
    use tsumugi_protocol::Version;

    use super::*;

    #[test]
    fn only_a_host_speaking_version_91_is_asked() {
        let ready = |version| Link::Ready { version };
        assert!(speaks(Some(&ready(BOT_MCP_SERVERS))));
        assert!(!speaks(Some(&ready(Version(BOT_MCP_SERVERS.0 - 1)))));
        assert!(!speaks(None));
    }

    #[test]
    fn only_the_servers_for_selected_bots_are_offered() {
        let view = |id: &str, scope| McpServerView {
            server: McpServer {
                id: id.into(),
                name: id.into(),
                enabled: true,
                agents: vec![],
                scope,
                transport: McpTransport::Remote {
                    url: "https://example.com".into(),
                    headers: vec![],
                },
                origin: McpOrigin::Custom,
                reviewed: None,
            },
            fingerprint: "f".into(),
            secrets_set: vec![],
        };
        let offered = selected_bots(McpServerList {
            revision: "r".into(),
            servers: vec![
                view("a", None),
                view("b", Some(McpScope::Bots)),
                view("c", Some(McpScope::All)),
            ],
            reserved: vec![],
            agents: vec![],
        });
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].server.id, "b");
    }
}
