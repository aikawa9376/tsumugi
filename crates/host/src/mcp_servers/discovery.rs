//! Placeholder, replaced by the discovery of other tools' servers.

use tsumugi_protocol::Answer;

use crate::watch::Watched;

pub(crate) async fn answer(_watched: &Watched) -> Result<Answer, String> {
    Ok(Answer::McpDiscovered {
        found: Vec::new(),
        problems: Vec::new(),
        truncated: false,
    })
}
