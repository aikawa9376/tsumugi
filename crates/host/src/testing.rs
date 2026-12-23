//! What the work host's tests start from on top of the shared builders:
//! tsumugi's records of the sessions it runs and of the messages between
//! them.
//!
//! Each builder starts from the plainest record and names only what a test
//! sets, so a field added to a record changes this file alone.

use tsumugi_model::Agent;
use tsumugi_model::profile::ProfileId;

use crate::delegation::{Message, MessageId, Readiness, Session, SessionId};

/// Run the native socket binder apart from the tests: its umask is process-wide.
#[cfg(unix)]
pub fn serve_terminal(socket: std::path::PathBuf) {
    tokio::spawn(async move {
        let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "testing::terminal_fixture", "--ignored"])
            .env("TSUMUGI_TEST_TERMINAL_SOCKET", socket)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        assert!(child.wait().await.unwrap().success());
    });
}

#[cfg(not(unix))]
pub fn serve_terminal(socket: std::path::PathBuf) {
    tokio::spawn(async move {
        tsumugi_term::Daemon::serve(&socket, std::time::Duration::from_millis(20), |_| {})
            .await
            .unwrap();
    });
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "started in a subprocess to isolate the socket binder's umask"]
async fn terminal_fixture() {
    let socket = std::env::var_os("TSUMUGI_TEST_TERMINAL_SOCKET").unwrap();
    tsumugi_term::Daemon::serve(
        std::path::Path::new(&socket),
        std::time::Duration::from_millis(20),
        |_| {},
    )
    .await
    .unwrap();
}

/// Tsumugi's record of a running Claude Code session called `name` in
/// `/repo`, which the user started and which is ready.
pub fn record(name: &str) -> RecordBuilder {
    RecordBuilder(Session {
        id: SessionId::new(),
        parent: None,
        agent: Agent::Claude,
        profile: ProfileId::builtin(Agent::Claude),
        home: None,
        home_chat: None,
        started_as: None,
        effort: None,
        name: name.into(),
        cwd: "/repo".into(),
        terminal: None,
        conversation: None,
        readiness: Readiness::Ready,
        started_ms: 0,
        ended: false,
        model: None,
        permissions: Default::default(),
        generation: None,
        interrupted: false,
        brought_back_by: None,
        started_in: None,
        name_given: false,
        code: tsumugi_model::SessionCode::random(),
        rest: None,
        exit: None,
    })
}

/// A [`Session`] record being built; see [`record`].
#[derive(Debug, Clone)]
#[must_use]
pub struct RecordBuilder(Session);

impl RecordBuilder {
    pub fn agent(mut self, agent: Agent) -> Self {
        self.0.agent = agent;
        self
    }

    /// The conversation the session holds.
    pub fn conversation(mut self, id: impl Into<String>) -> Self {
        self.0.conversation = Some(id.into());
        self
    }

    /// Opened by the session recorded as `parent`.
    pub fn parent(mut self, parent: SessionId) -> Self {
        self.0.parent = Some(parent);
        self
    }

    /// Running in the terminal `terminal`.
    pub fn terminal(mut self, terminal: u128) -> Self {
        self.0.terminal = Some(terminal);
        self
    }

    pub fn ended(mut self) -> Self {
        self.0.ended = true;
        self
    }

    /// Started in `cwd`, and working there.
    pub fn cwd(mut self, cwd: impl Into<std::path::PathBuf>) -> Self {
        self.0.cwd = cwd.into();
        self
    }

    pub fn started_ms(mut self, started_ms: u64) -> Self {
        self.0.started_ms = started_ms;
        self
    }

    pub fn build(self) -> Session {
        self.0
    }
}

/// A message without words `sender` sent `recipient`, not delivered yet.
pub fn message(sender: SessionId, recipient: SessionId) -> MessageBuilder {
    MessageBuilder(Message {
        id: MessageId::new(),
        sender: Some(sender),
        recipient,
        body: String::new(),
        sent_ms: 0,
        delivered: false,
    })
}

/// A [`Message`] being built; see [`message`].
#[derive(Debug, Clone)]
#[must_use]
pub struct MessageBuilder(Message);

impl MessageBuilder {
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.0.body = body.into();
        self
    }

    pub fn delivered(mut self) -> Self {
        self.0.delivered = true;
        self
    }

    pub fn build(self) -> Message {
        self.0
    }
}

/// A git repository at `dir/api` with one commit, made without the user's
/// own git configuration signing it.
pub(crate) fn repository(dir: &std::path::Path) -> std::path::PathBuf {
    let source = dir.join("api");
    std::fs::create_dir(&source).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["commit", "-q", "--allow-empty", "-m", "first"],
    ] {
        let status = std::process::Command::new("git")
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&source)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .status()
            .unwrap();
        assert!(status.success());
    }
    source
}
