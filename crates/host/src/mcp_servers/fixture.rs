//! What the tests of the MCP servers share: a folder to keep them in and
//! definitions to save into it.

use tsumugi_protocol::Secret;
use tsumugi_protocol::{McpSecretInput, McpServerList};

use super::*;

/// A folder to keep the servers in, below a temporary one: the host makes it
/// private itself.
pub(crate) struct Dir {
    _temporary: tempfile::TempDir,
    path: PathBuf,
}

impl Dir {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

pub(crate) fn new_dir() -> Dir {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("mcp");
    Dir {
        _temporary: temporary,
        path,
    }
}

pub(crate) const SENTINEL: &str = "SENTINEL-s3cr3t-VALUE";

pub(crate) fn entry(name: &str, value: McpValue) -> McpEntry {
    McpEntry {
        name: name.into(),
        value,
    }
}

pub(crate) fn stdio(id: &str, name: &str, enabled: bool) -> McpServer {
    McpServer {
        id: id.into(),
        name: name.into(),
        enabled,
        agents: vec![],
        scope: None,
        transport: McpTransport::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "pkg@1".into()],
            env: vec![entry("API_KEY", McpValue::Secret)],
        },
        origin: McpOrigin::Custom,
        reviewed: None,
    }
}

pub(crate) fn remote(id: &str, name: &str, enabled: bool) -> McpServer {
    McpServer {
        transport: McpTransport::Remote {
            url: "https://example.com/mcp".into(),
            headers: vec![entry("Authorization", McpValue::Secret)],
        },
        ..stdio(id, name, enabled)
    }
}

pub(crate) fn edit(server: McpServer, secret: Option<&str>) -> McpServerEdit {
    let name = server.transport.secret_names().next().map(str::to_owned);
    McpServerEdit {
        server,
        secrets: secret
            .zip(name)
            .map(|(value, name)| McpSecretInput {
                name,
                value: Secret::new(value),
            })
            .into_iter()
            .collect(),
    }
}

pub(crate) fn current(dir: &Path) -> McpServerList {
    match read(dir).unwrap() {
        Answer::McpServers(list) => *list,
        other => panic!("{other:?}"),
    }
}

pub(crate) fn saved(answer: Answer) -> McpServerList {
    match answer {
        Answer::McpServersSaved(list) => *list,
        other => panic!("not saved: {other:?}"),
    }
}

pub(crate) fn refusal(answer: Answer) -> McpRefused {
    match answer {
        Answer::McpServersRefused(refused) => *refused,
        other => panic!("not refused: {other:?}"),
    }
}

/// Save `edits`, confirming whatever is asked.
pub(crate) fn save_confirmed(dir: &Path, edits: Vec<McpServerEdit>) -> McpServerList {
    let revision = current(dir).revision;
    match save(dir, &revision, edits.clone(), &[]).unwrap() {
        Answer::McpServersSaved(list) => *list,
        Answer::McpServersRefused(refused) => match refused.reason {
            McpRefusal::NeedsReview { reviews } => {
                let all: Vec<_> = reviews
                    .iter()
                    .map(|r| McpReviewed {
                        id: r.id.clone(),
                        fingerprint: r.fingerprint.clone(),
                    })
                    .collect();
                saved(save(dir, &revision, edits, &all).unwrap())
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

pub(crate) fn save(
    dir: &Path,
    expected: &str,
    edits: Vec<McpServerEdit>,
    reviewed: &[McpReviewed],
) -> Result<Answer, String> {
    let db = tempfile::tempdir().unwrap();
    let mut store =
        crate::delegation::store::Store::open(&db.path().join("state.sqlite3")).unwrap();
    save_in(&mut store, dir, expected, edits, reviewed)
}
