//! The form an MCP server is added and edited in: what the user typed, and
//! what it makes of a definition and the secret values given with it.
//!
//! A stored secret value is never here: the form knows only that one is set.

use tsumugi_model::Agent;
use tsumugi_model::mcp::{
    self, McpEntry, McpOrigin, McpScope, McpServer, McpTransport, McpValue, NAME_MAX, command_line,
    split_command_line,
};
use tsumugi_protocol::{
    DiscoveredMcpServer, McpDraft, McpSecretInput, McpServerEdit, McpServerList, McpServerView,
    McpTarget, Secret,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Remote,
    Stdio,
}

/// How a header or an environment variable is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    Plain,
    Secret,
    Inherit,
}

/// A header or an environment variable being edited. For a secret, `value`
/// is only what is being given now: empty keeps the one held.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub name: String,
    pub how: How,
    pub value: String,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = if self.how == How::Secret {
            "<secret>"
        } else {
            &self.value
        };
        write!(f, "Line({:?}, {:?}, {value:?})", self.name, self.how)
    }
}

impl Line {
    pub fn new(name: &str, how: How, value: &str) -> Self {
        Self {
            name: name.into(),
            how,
            value: value.into(),
        }
    }

    /// A line nothing was typed in.
    fn is_blank(&self) -> bool {
        self.name.trim().is_empty() && self.value.is_empty()
    }
}

/// Whether the value of a secret line is given now, held, or missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SecretState {
    /// A value is typed and is sent with the save.
    Given,
    /// None is typed and the work host holds one, which stays.
    Kept,
    /// None is typed and none is held.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Form {
    pub id: String,
    /// No entry of this id is kept yet.
    pub is_new: bool,
    pub name: String,
    pub enabled: bool,
    /// The agents it is limited to; none is every agent that takes servers.
    pub agents: Vec<Agent>,
    pub scope: McpScope,
    pub kind: Kind,
    pub url: String,
    pub headers: Vec<Line>,
    pub command: String,
    /// One argument a line.
    pub args: String,
    pub env: Vec<Line>,
    pub origin: McpOrigin,
    /// The names of the secrets the work host holds a value for.
    pub stored: Vec<String>,
}

impl Form {
    pub fn blank() -> Self {
        Self {
            id: mcp::new_id(),
            is_new: true,
            name: String::new(),
            enabled: true,
            agents: Vec::new(),
            scope: McpScope::All,
            kind: Kind::Remote,
            url: String::new(),
            headers: Vec::new(),
            command: String::new(),
            args: String::new(),
            env: Vec::new(),
            origin: McpOrigin::Custom,
            stored: Vec::new(),
        }
    }

    /// The form of a server the work host keeps.
    pub fn of(view: &McpServerView) -> Self {
        let mut form = Self::blank();
        form.id = view.server.id.clone();
        form.is_new = false;
        form.name = view.server.name.clone();
        form.enabled = view.server.enabled;
        form.agents = view.server.agents.clone();
        form.scope = view.server.scope();
        form.origin = view.server.origin.clone();
        form.stored = view.secrets_set.clone();
        form.set_transport(&view.server.transport);
        form
    }

    /// A new entry started from a registry option's draft.
    pub fn from_draft(draft: &McpDraft) -> Self {
        let mut form = Self::blank();
        form.name = draft.name.clone();
        form.origin = draft.origin.clone();
        form.set_transport(&draft.transport);
        form
    }

    /// A new entry started from a server another tool has: its names, and no
    /// value, every one of them a secret to be given.
    pub fn from_found(found: &DiscoveredMcpServer) -> Self {
        let mut form = Self::blank();
        form.name = template_name(&found.name);
        let lines = found
            .entries
            .iter()
            .map(|name| Line::new(name, How::Secret, ""))
            .collect();
        match &found.target {
            McpTarget::Remote { url } => {
                form.kind = Kind::Remote;
                form.url = url.clone();
                form.headers = lines;
            }
            McpTarget::Stdio { command_line: text } => {
                form.kind = Kind::Stdio;
                let (command, args) =
                    split_command_line(text).unwrap_or_else(|| (text.clone(), Vec::new()));
                form.command = command;
                form.args = args.join("\n");
                form.env = lines;
            }
        }
        form
    }

    fn set_transport(&mut self, transport: &McpTransport) {
        let lines = |entries: &[McpEntry]| {
            entries
                .iter()
                .map(|entry| match &entry.value {
                    McpValue::Plain { value } => Line::new(&entry.name, How::Plain, value),
                    McpValue::Secret => Line::new(&entry.name, How::Secret, ""),
                    McpValue::Inherit => Line::new(&entry.name, How::Inherit, ""),
                })
                .collect()
        };
        match transport {
            McpTransport::Remote { url, headers } => {
                self.kind = Kind::Remote;
                self.url = url.clone();
                self.headers = lines(headers);
            }
            McpTransport::Stdio { command, args, env } => {
                self.kind = Kind::Stdio;
                self.command = command.clone();
                self.args = args.join("\n");
                self.env = lines(env);
            }
        }
    }

    /// The headers when the server is remote, the environment otherwise.
    pub fn lines(&self) -> &Vec<Line> {
        match self.kind {
            Kind::Remote => &self.headers,
            Kind::Stdio => &self.env,
        }
    }

    pub fn lines_mut(&mut self) -> &mut Vec<Line> {
        match self.kind {
            Kind::Remote => &mut self.headers,
            Kind::Stdio => &mut self.env,
        }
    }

    /// Whether the agent is given the server.
    pub fn gives_to(&self, agent: Agent) -> bool {
        self.agents.is_empty() || self.agents.contains(&agent)
    }

    /// Give the server to `agent` or not, among `all` the agents that take
    /// servers. Every agent is the same as none named, and the last one
    /// cannot be taken away, as none named would mean every one.
    pub fn set_agent(&mut self, agent: Agent, on: bool, all: &[Agent]) {
        let mut now: Vec<Agent> = all.iter().copied().filter(|a| self.gives_to(*a)).collect();
        if on {
            if !now.contains(&agent) {
                now.push(agent);
            }
        } else if now.len() > 1 {
            now.retain(|a| *a != agent);
        }
        self.agents = if all.iter().all(|a| now.contains(a)) {
            Vec::new()
        } else {
            all.iter().copied().filter(|a| now.contains(a)).collect()
        };
    }

    pub fn secret_state(&self, line: &Line) -> SecretState {
        if !line.value.is_empty() {
            SecretState::Given
        } else if self.stored.iter().any(|name| *name == line.name.trim()) {
            SecretState::Kept
        } else {
            SecretState::Missing
        }
    }

    /// The arguments, one for each line that has any text.
    pub fn arg_list(&self) -> Vec<String> {
        self.args
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// The command line it would run, for the review it will be shown in.
    pub fn command_line(&self) -> String {
        command_line(self.command.trim(), &self.arg_list())
    }

    fn entries(&self) -> Vec<McpEntry> {
        self.lines()
            .iter()
            .filter(|line| !line.is_blank())
            .map(|line| McpEntry {
                name: line.name.trim().to_owned(),
                value: match line.how {
                    How::Plain => McpValue::Plain {
                        value: line.value.clone(),
                    },
                    How::Secret => McpValue::Secret,
                    How::Inherit => McpValue::Inherit,
                },
            })
            .collect()
    }

    /// The definition the form says, with nothing of a confirmation: the work
    /// host keeps what was confirmed.
    pub fn server(&self) -> McpServer {
        let transport = match self.kind {
            Kind::Remote => McpTransport::Remote {
                url: self.url.trim().to_owned(),
                headers: self.entries(),
            },
            Kind::Stdio => McpTransport::Stdio {
                command: self.command.trim().to_owned(),
                args: self.arg_list(),
                env: self.entries(),
            },
        };
        McpServer {
            id: self.id.clone(),
            name: self.name.trim().to_owned(),
            enabled: self.enabled,
            agents: self.agents.clone(),
            // Always said, so that a change back to all sessions reaches the host.
            scope: Some(self.scope),
            transport,
            origin: self.origin.clone(),
            reviewed: None,
        }
    }

    /// What a save carries: the definition, and the value of each secret
    /// that was typed. A secret left empty is not sent, so the one held
    /// stays.
    pub fn edit(&self) -> McpServerEdit {
        let secrets = self
            .lines()
            .iter()
            .filter(|line| !line.is_blank() && line.how == How::Secret && !line.value.is_empty())
            .map(|line| McpSecretInput {
                name: line.name.trim().to_owned(),
                value: Secret::new(line.value.clone()),
            })
            .collect();
        McpServerEdit {
            server: self.server(),
            secrets,
        }
    }

    /// What stops the form from being saved: what the model says is wrong
    /// with the definition, a name another entry has, and a name the work
    /// host reserves.
    pub fn problems(&self, list: &McpServerList) -> Vec<String> {
        let server = self.server();
        let mut found = mcp::problems(&server);
        if mcp::name_problem(&server.name).is_none() {
            if list.reserved.contains(&server.name) {
                found.push(format!("{} is a name Tsumugi uses itself", server.name));
            } else if list
                .servers
                .iter()
                .any(|other| other.server.id != self.id && other.server.name == server.name)
            {
                found.push(format!("Another server is already called {}", server.name));
            }
        }
        found
    }

    /// What is worth saying before saving, though it does not stop it: a
    /// secret that will have no value.
    pub fn warnings(&self) -> Vec<String> {
        self.lines()
            .iter()
            .filter(|line| !line.is_blank() && line.how == How::Secret)
            .filter(|line| self.secret_state(line) == SecretState::Missing)
            .map(|line| format!("{} is a secret with no value yet", line.name.trim()))
            .collect()
    }

    /// The form as `current` has its entry: whether it is kept at all and
    /// which secrets are held now, with everything typed left as it was.
    pub fn rebased(mut self, current: &McpServerList) -> Self {
        let kept = current.servers.iter().find(|v| v.server.id == self.id);
        self.is_new = kept.is_none();
        self.stored = kept.map(|v| v.secrets_set.clone()).unwrap_or_default();
        self
    }
}

/// `name` as a name a server may have, as far as it can be made one.
pub(super) fn template_name(name: &str) -> String {
    let mapped: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    mapped
        .trim_matches('-')
        .chars()
        .take(NAME_MAX)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::McpSource;

    const ALL: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::OpenCode];

    fn list(servers: Vec<McpServerView>) -> McpServerList {
        McpServerList {
            revision: "r".into(),
            servers,
            reserved: vec!["tsumugi".into(), "slack".into(), "extra".into()],
            agents: ALL.to_vec(),
        }
    }

    fn view(form: &Form, stored: &[&str]) -> McpServerView {
        McpServerView {
            server: form.server(),
            fingerprint: "f".into(),
            secrets_set: stored.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn remote() -> Form {
        let mut form = Form::blank();
        form.name = " files ".into();
        form.url = " https://example.com/mcp ".into();
        form.headers = vec![
            Line::new("Authorization", How::Secret, ""),
            Line::new("X-Team", How::Plain, "blue"),
        ];
        form
    }

    #[test]
    fn a_remote_form_makes_a_trimmed_definition_without_confirmation() {
        let server = remote().server();
        assert_eq!(server.name, "files");
        assert_eq!(server.reviewed, None);
        assert!(server.enabled && server.agents.is_empty());
        assert_eq!(
            server.transport,
            McpTransport::Remote {
                url: "https://example.com/mcp".into(),
                headers: vec![
                    McpEntry {
                        name: "Authorization".into(),
                        value: McpValue::Secret
                    },
                    McpEntry {
                        name: "X-Team".into(),
                        value: McpValue::Plain {
                            value: "blue".into()
                        }
                    },
                ],
            }
        );
    }

    #[test]
    fn a_command_form_keeps_one_argument_to_a_line_and_the_environments_three_ways() {
        let mut form = Form::blank();
        form.name = "files".into();
        form.kind = Kind::Stdio;
        form.command = " npx ".into();
        form.args = "-y\r\n\n@scope/pkg@1\n--dir=/a b\n".into();
        form.env = vec![
            Line::new("HOME", How::Inherit, ""),
            Line::new("TOKEN", How::Secret, "t"),
            Line::new("MODE", How::Plain, "x"),
            Line::new("", How::Plain, ""),
        ];
        let McpTransport::Stdio { command, args, env } = form.server().transport else {
            panic!("a command")
        };
        assert_eq!(command, "npx");
        assert_eq!(args, ["-y", "@scope/pkg@1", "--dir=/a b"]);
        assert_eq!(env.len(), 3, "the line nothing was typed in is dropped");
        assert_eq!(env[0].value, McpValue::Inherit);
        assert_eq!(form.command_line(), "npx -y @scope/pkg@1 '--dir=/a b'");
    }

    #[test]
    fn the_scope_is_read_from_the_entry_and_always_said_when_saved() {
        let mut form = remote();
        assert_eq!(form.server().scope, Some(McpScope::All));
        form.scope = McpScope::Bots;
        let kept = Form::of(&view(&form, &[]));
        assert_eq!(kept.scope, McpScope::Bots);
        let mut none = view(&form, &[]);
        none.server.scope = None;
        assert_eq!(Form::of(&none).scope, McpScope::All);
    }

    #[test]
    fn only_a_secret_that_was_typed_is_sent_and_the_others_keep_what_is_held() {
        let mut form = remote();
        form.headers.push(Line::new("X-Key", How::Secret, "k-1"));
        let edit = form.edit();
        assert_eq!(edit.secrets.len(), 1);
        assert_eq!(edit.secrets[0].name, "X-Key");
        assert_eq!(edit.secrets[0].value.expose(), "k-1");
        // The definition says only that the entries are secrets.
        let json = serde_json::to_string(&edit.server).unwrap();
        assert!(!json.contains("k-1"), "{json}");
    }

    #[test]
    fn an_entry_shows_its_secrets_as_set_without_their_value() {
        let stored = remote();
        let kept = Form::of(&view(&stored, &["Authorization"]));
        assert!(!kept.is_new);
        let line = &kept.headers[0];
        assert_eq!(line.value, "");
        assert_eq!(kept.secret_state(line), SecretState::Kept);
        let mut again = kept.clone();
        again.headers[0].value = "new".into();
        assert_eq!(again.secret_state(&again.headers[0]), SecretState::Given);
        let unset = Form::of(&view(&stored, &[]));
        assert_eq!(unset.secret_state(&unset.headers[0]), SecretState::Missing);
        assert_eq!(
            unset.warnings(),
            ["Authorization is a secret with no value yet"]
        );
        assert!(kept.warnings().is_empty());
    }

    #[test]
    fn the_debug_print_of_a_typed_secret_hides_it() {
        let line = Line::new("T", How::Secret, "hunter2");
        assert!(!format!("{line:?}").contains("hunter2"));
        let plain = Line::new("T", How::Plain, "shown");
        assert!(format!("{plain:?}").contains("shown"));
    }

    #[test]
    fn the_hints_are_the_models_problems_and_the_lists_names() {
        let mut form = remote();
        assert_eq!(form.problems(&list(vec![])), Vec::<String>::new());
        form.name = "Bad Name".into();
        form.url = "http://example.com".into();
        assert_eq!(form.problems(&list(vec![])).len(), 2);
        form.name = "extra".into();
        form.url = "https://example.com".into();
        assert_eq!(
            form.problems(&list(vec![])),
            ["extra is a name Tsumugi uses itself"]
        );
        form.name = "slack".into();
        assert_eq!(form.problems(&list(vec![])).len(), 1);
        form.name = "files".into();
        let other = Form::blank();
        let mut taken = remote();
        taken.id = other.id.clone();
        let existing = vec![view(&taken, &[])];
        assert_eq!(
            form.problems(&list(existing.clone())),
            ["Another server is already called files"]
        );
        // The entry itself is not another.
        form.id = other.id;
        assert!(form.problems(&list(existing)).is_empty());
    }

    #[test]
    fn a_name_url_and_command_are_needed_to_save() {
        let blank = Form::blank();
        assert!(blank.problems(&list(vec![])).len() >= 2);
        let mut command = Form::blank();
        command.kind = Kind::Stdio;
        command.name = "x".into();
        assert_eq!(command.problems(&list(vec![])), ["A command is needed"]);
    }

    #[test]
    fn every_agent_is_the_same_as_none_and_the_last_one_stays() {
        let mut form = Form::blank();
        assert!(ALL.iter().all(|a| form.gives_to(*a)));
        form.set_agent(Agent::Codex, false, &ALL);
        assert_eq!(form.agents, [Agent::Claude, Agent::OpenCode]);
        assert!(!form.gives_to(Agent::Codex));
        form.set_agent(Agent::OpenCode, false, &ALL);
        form.set_agent(Agent::Claude, false, &ALL);
        assert_eq!(
            form.agents,
            [Agent::Claude],
            "the last cannot be taken away"
        );
        form.set_agent(Agent::Codex, true, &ALL);
        form.set_agent(Agent::OpenCode, true, &ALL);
        assert!(form.agents.is_empty());
    }

    #[test]
    fn a_draft_starts_a_new_entry_with_its_origin_and_secrets_to_give() {
        let draft = McpDraft {
            name: "gh".into(),
            transport: McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "pkg@1".into()],
                env: vec![
                    McpEntry {
                        name: "TOKEN".into(),
                        value: McpValue::Secret,
                    },
                    McpEntry {
                        name: "MODE".into(),
                        value: McpValue::Plain { value: "x".into() },
                    },
                ],
            },
            origin: McpOrigin::Registry {
                name: "io.github.a/gh".into(),
                version: "1.0.0".into(),
                repository: None,
            },
        };
        let form = Form::from_draft(&draft);
        assert!(form.is_new);
        assert_eq!(form.kind, Kind::Stdio);
        assert_eq!(form.args, "-y\npkg@1");
        assert_eq!(form.env[0], Line::new("TOKEN", How::Secret, ""));
        assert_eq!(form.secret_state(&form.env[0]), SecretState::Missing);
        assert_eq!(form.server().origin, draft.origin);
        assert_eq!(form.server().transport, draft.transport);
    }

    #[test]
    fn a_found_server_is_a_template_with_its_names_and_no_values() {
        let found = DiscoveredMcpServer {
            name: "My Server.v2".into(),
            target: McpTarget::Stdio {
                command_line: "npx -y 'a b'".into(),
            },
            entries: vec!["API_KEY".into()],
            source: McpSource::Codex,
            path: "/home/u/.codex/config.toml".into(),
            enabled: Some(true),
            kept: false,
        };
        let form = Form::from_found(&found);
        assert!(form.is_new);
        assert_eq!(form.name, "my-server-v2");
        assert_eq!(
            (form.command.as_str(), form.args.as_str()),
            ("npx", "-y\na b")
        );
        assert_eq!(form.env, vec![Line::new("API_KEY", How::Secret, "")]);
        let remote = Form::from_found(&DiscoveredMcpServer {
            target: McpTarget::Remote {
                url: "https://x.example/mcp".into(),
            },
            entries: vec!["Authorization".into()],
            ..found
        });
        assert_eq!(remote.kind, Kind::Remote);
        assert_eq!(remote.headers[0].name, "Authorization");
        assert!(remote.edit().secrets.is_empty());
    }

    #[test]
    fn a_template_name_is_made_into_one_as_far_as_it_can() {
        assert_eq!(template_name("Foo_Bar"), "foo_bar");
        assert_eq!(template_name("--a b--"), "a-b");
        assert_eq!(template_name("日本"), "");
        assert!(template_name(&"x".repeat(50)).chars().count() <= NAME_MAX);
    }

    #[test]
    fn a_form_read_again_after_a_change_elsewhere_keeps_what_was_typed() {
        let base = view(&remote(), &[]);
        let mut typed = Form::of(&base);
        typed.name = "renamed".into();
        typed.headers[0].value = "typed-secret".into();
        // Its entry is gone: saving it adds it again.
        let gone = typed.clone().rebased(&list(vec![]));
        assert!(gone.is_new);
        assert_eq!(gone.name, "renamed");
        assert_eq!(gone.headers[0].value, "typed-secret");
        // Its secret was set elsewhere meanwhile.
        let now = list(vec![McpServerView {
            secrets_set: vec!["Authorization".into()],
            ..base
        }]);
        let set = typed.clone().rebased(&now);
        assert!(!set.is_new);
        assert_eq!(set.stored, ["Authorization"]);
        assert_eq!(set.name, "renamed");
    }
}
