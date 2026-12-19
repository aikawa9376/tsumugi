//! The MCP server asks over the paired route, strictly gated on the host
//! explicitly advertising protocol version 64 (`MCP_SERVERS`). None of them is
//! a mutation: a journal would keep the secrets a save carries.

use super::manage::{self, Sent};
use super::*;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_mcp_servers(version)
}

pub(crate) async fn send(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Sent {
    if matches!(ask, Ask::McpOAuth { .. }) {
        return manage::plain(
            remote,
            identity,
            ask,
            Hello::supports_mcp_oauth,
            still_current,
        )
        .await;
    }
    manage::plain(remote, identity, ask, supported, still_current).await
}
