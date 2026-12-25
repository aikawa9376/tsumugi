//! The MCP servers page of the phone's Settings: what the work host keeps,
//! made into records the screen draws, and the saves the page makes. The
//! screen sends one small change; the core makes the whole next list from the
//! list it last read, so a stale list is the work host's to refuse and no
//! verdict (what is allowed, what a confirmation says, what is wrong with an
//! entry) is the screen's.
//!
//! A secret value typed on the phone is write-only: it is in the request of
//! the save that carries it and nowhere else. The core holds no definition
//! with a value in it, no answer, record or error shows one, and the types
//! that hold one print `<secret>` in their place.

use std::collections::BTreeMap;

use tsumugi_model::Agent;
use tsumugi_model::mcp::{
    self, McpEntry, McpOrigin, McpScope, McpServer, McpTransport, McpValue, command_line,
    split_command_line,
};
use tsumugi_protocol::{
    Answer, Ask, DiscoveredMcpServer, MCP_SEARCH_MIN, McpCandidate, McpDiscoveryProblem, McpDraft,
    McpEntryKind, McpField, McpOption, McpOptionSource, McpProbeFailure, McpProbeStatus,
    McpProvider, McpRefusal, McpRegistryError, McpReview, McpReviewed, McpSecretInput,
    McpServerEdit, McpServerList, McpServerView, McpSource, McpTarget, Secret,
};

use crate::manage::Reached;

/// What the page says when the work host does not speak the MCP servers asks.
pub(crate) const TOO_OLD: &str =
    "The work machine does not speak MCP server management (protocol 64); update Tsumugi there.";

/// How many servers a page of the registry asks for.
const PAGE: u32 = 20;

// ---------------------------------------------------------------- records

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpEntryHow {
    /// A value kept in the definition, which every client sees.
    Plain,
    /// A value only the work host holds.
    Secret,
    /// Taken from the work host's environment by the entry's name.
    Inherit,
}

impl From<McpEntryKind> for McpEntryHow {
    fn from(kind: McpEntryKind) -> Self {
        match kind {
            McpEntryKind::Plain => Self::Plain,
            McpEntryKind::Secret => Self::Secret,
            McpEntryKind::Inherit => Self::Inherit,
        }
    }
}

/// A header or an environment variable of a definition being typed. For a
/// secret, `value` is what was typed now, or empty to keep the one held.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpEntryInput {
    pub name: String,
    pub how: McpEntryHow,
    pub value: String,
}

impl std::fmt::Debug for McpEntryInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("McpEntryInput");
        shown.field("name", &self.name).field("how", &self.how);
        match self.how {
            McpEntryHow::Secret => shown.field("value", &"<secret>"),
            _ => shown.field("value", &self.value),
        };
        shown.finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpTransportInput {
    Remote {
        url: String,
        headers: Vec<McpEntryInput>,
    },
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<McpEntryInput>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpOriginInput {
    Custom,
    Registry {
        name: String,
        version: String,
        repository: Option<String>,
    },
}

/// A definition as the form has it, or a template to start one from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpDefinitionInput {
    /// Empty for a new one.
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Agent keys; none is every agent that takes servers.
    pub agents: Vec<String>,
    pub origin: McpOriginInput,
    pub transport: McpTransportInput,
    /// Whether only the bots it is turned on for are given it; nothing where
    /// the form does not offer the choice, so that the kept one stays.
    #[uniffi(default = None)]
    pub bots_only: Option<bool>,
}

/// The one change a save makes to the list the page last read.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpChange {
    Switch {
        id: String,
        enabled: bool,
    },
    Delete {
        id: String,
    },
    /// Add the definition, or replace the one of its id.
    Save {
        definition: McpDefinitionInput,
    },
    /// Save the list as it is, to be asked to confirm what is not.
    Confirm,
}

impl McpChange {
    /// The change with no typed secret in it, to tell it from another.
    fn without_secrets(&self) -> Self {
        let mut change = self.clone();
        if let Self::Save { definition } = &mut change {
            match &mut definition.transport {
                McpTransportInput::Remote { headers: lines, .. }
                | McpTransportInput::Stdio { env: lines, .. } => {
                    for line in lines.iter_mut().filter(|l| l.how == McpEntryHow::Secret) {
                        line.value.clear();
                    }
                }
            }
        }
        change
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpStanding {
    Off,
    /// On and confirmed as it is: it is started.
    On,
    /// On but not confirmed as it is, so it is not started.
    Waiting,
}

/// A header or variable of a kept server: its name, how it is given, and
/// whether a secret has its value. Never a value that is not plain.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpEntryView {
    pub name: String,
    pub how: McpEntryHow,
    pub plain_value: Option<String>,
    /// For a secret: whether the work host holds a value.
    pub secret_set: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpTransportView {
    Remote {
        url: String,
        headers: Vec<McpEntryView>,
    },
    Stdio {
        command: String,
        args: Vec<String>,
        command_line: String,
        env: Vec<McpEntryView>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpServerRow {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub standing: McpStanding,
    pub standing_label: String,
    /// Agent keys; none is every agent that takes servers.
    pub agents: Vec<String>,
    pub origin_label: String,
    pub transport: McpTransportView,
    /// Where it connects, or the command it runs, as one line.
    pub summary: String,
    /// The secrets that have no value yet.
    pub secrets_missing: Vec<String>,
    /// Whether a check can be asked: only an enabled, confirmed server is
    /// started.
    pub can_check: bool,
    /// Whether only the bots it is turned on for are given it.
    #[uniffi(default = false)]
    pub bots_only: bool,
    /// The form of this server, with no secret value.
    pub form: McpDefinitionInput,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpAgentView {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpListPage {
    pub revision: String,
    pub servers: Vec<McpServerRow>,
    /// The names no definition may take.
    pub reserved: Vec<String>,
    /// The agents the servers can be given to.
    pub agents: Vec<McpAgentView>,
    /// Who is given the servers, and that a change applies afterwards.
    pub agents_note: String,
    /// Whether the work host keeps a server's scope, so the form offers it.
    #[uniffi(default = false)]
    pub scopes_supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpReadOutcome {
    Loaded { page: McpListPage },
    Unsupported { why: String },
    Failed { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpReviewEntryView {
    pub name: String,
    pub how: McpEntryHow,
    pub value: Option<String>,
    pub line: String,
}

/// What the work host asks the user to confirm of one server, as it puts it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpReviewView {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub is_new: bool,
    /// Who provides the server.
    pub provider: String,
    /// `Connects to` or `Runs`.
    pub target_label: String,
    /// The address or the whole command line.
    pub target: String,
    /// Each header or variable, how it is given.
    pub entries: Vec<McpReviewEntryView>,
    /// The secrets held that are sent to a changed target, if any.
    pub secrets_kept: Option<String>,
}

/// What the user saw of a review, which a confirmation carries back.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpReviewRef {
    pub id: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpConfirmation {
    pub question: String,
    pub reviews: Vec<McpReviewView>,
    /// What `confirm_mcp_save` is given once the user has said yes.
    pub refs: Vec<McpReviewRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpProblemView {
    /// The entry it is about; empty when it is about the list.
    pub id: String,
    pub messages: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpSaveOutcome {
    Saved {
        page: McpListPage,
    },
    NeedsConfirmation {
        confirmation: McpConfirmation,
        page: McpListPage,
    },
    /// The list changed since it was read; nothing was written.
    Conflict {
        why: String,
        page: McpListPage,
    },
    Invalid {
        problems: Vec<McpProblemView>,
        page: McpListPage,
    },
    Unsupported {
        why: String,
    },
    /// Nothing was changed, and why.
    Failed {
        why: String,
    },
    /// The save may have reached the work machine; read the list again.
    Unknown {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpTone {
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpProbeOutcome {
    Done { tone: McpTone, text: String },
    Unsupported { why: String },
    Failed { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpFieldView {
    pub name: String,
    pub description: String,
    pub required: bool,
    pub secret: bool,
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpOptionView {
    pub label: String,
    pub target: String,
    pub fields: Vec<McpFieldView>,
    pub fields_line: Option<String>,
    /// The form to start from; none when it cannot be added.
    pub template: Option<McpDefinitionInput>,
    /// Why there is none.
    pub unsupported: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpCandidateView {
    pub name: String,
    pub title: String,
    pub description: String,
    pub version: String,
    /// Only an https address.
    pub repository: Option<String>,
    pub options: Vec<McpOptionView>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpRegistryOutcome {
    /// Every server found for the query so far, in order.
    Found {
        query: String,
        candidates: Vec<McpCandidateView>,
        next_cursor: Option<String>,
    },
    /// Nothing was asked.
    TooShort {
        min: u32,
        hint: String,
    },
    /// The registry gave no page.
    RegistryFailed {
        why: String,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpFoundServer {
    pub name: String,
    pub target: String,
    pub entry_names: Vec<String>,
    /// `on there` or `off there`.
    pub enabled_note: Option<String>,
    /// Whether a server of this name is kept here.
    pub kept: bool,
    /// The form to start from, with its names and no values.
    pub template: McpDefinitionInput,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpFoundGroup {
    pub label: String,
    pub path: String,
    pub servers: Vec<McpFoundServer>,
    /// Why the file could not be read.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum McpDiscoverOutcome {
    Found {
        groups: Vec<McpFoundGroup>,
        /// Not every place was looked in.
        truncated_note: Option<String>,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
}

// ------------------------------------------------------------------ state

/// What the page holds of a save that is waiting for the user's yes.
struct Pending {
    revision: String,
    change: McpChange,
    reviews: Vec<McpReview>,
}

/// What the page holds between asks: the list last read, which holds no
/// secret value, the save waiting to be confirmed, with no secret in it, and
/// the registry results shown so far.
#[derive(Default)]
pub(crate) struct McpState {
    /// Whether the work host read from keeps a server's scope.
    scopes_supported: bool,
    list: Option<McpServerList>,
    pending: Option<Pending>,
    search: Option<(String, Vec<McpCandidate>)>,
}

fn unexpected(answer: Answer) -> String {
    match answer {
        Answer::Failed { text } => text,
        _ => "The work machine did not answer as expected".into(),
    }
}

pub(crate) fn unsupported<T>(make: impl FnOnce(String) -> T) -> T {
    make(TOO_OLD.into())
}

// ------------------------------------------------------------ conversion

fn plain_input(name: &str, how: McpEntryHow, value: &str) -> McpEntryInput {
    McpEntryInput {
        name: name.to_owned(),
        how,
        value: value.to_owned(),
    }
}

/// The lines of a form for the entries of a definition: no secret has a
/// value.
fn inputs(entries: &[McpEntry]) -> Vec<McpEntryInput> {
    entries
        .iter()
        .map(|entry| match &entry.value {
            McpValue::Plain { value } => plain_input(&entry.name, McpEntryHow::Plain, value),
            McpValue::Secret => plain_input(&entry.name, McpEntryHow::Secret, ""),
            McpValue::Inherit => plain_input(&entry.name, McpEntryHow::Inherit, ""),
        })
        .collect()
}

fn transport_input(transport: &McpTransport) -> McpTransportInput {
    match transport {
        McpTransport::Remote { url, headers } => McpTransportInput::Remote {
            url: url.clone(),
            headers: inputs(headers),
        },
        McpTransport::Stdio { command, args, env } => McpTransportInput::Stdio {
            command: command.clone(),
            args: args.clone(),
            env: inputs(env),
        },
    }
}

fn origin_input(origin: &McpOrigin) -> McpOriginInput {
    match origin {
        McpOrigin::Custom => McpOriginInput::Custom,
        McpOrigin::Registry {
            name,
            version,
            repository,
        } => McpOriginInput::Registry {
            name: name.clone(),
            version: version.clone(),
            repository: repository.clone(),
        },
    }
}

fn origin_label(origin: &McpOrigin) -> String {
    match origin {
        McpOrigin::Custom => "Custom".into(),
        McpOrigin::Registry { name, version, .. } => format!("Registry · {name} {version}"),
    }
}

fn definition_of(server: &McpServer) -> McpDefinitionInput {
    McpDefinitionInput {
        id: server.id.clone(),
        name: server.name.clone(),
        enabled: server.enabled,
        agents: server.agents.iter().map(|a| a.key().to_owned()).collect(),
        origin: origin_input(&server.origin),
        transport: transport_input(&server.transport),
        bots_only: Some(server.scope() == McpScope::Bots),
    }
}

/// A new entry started from a registry option's draft.
fn definition_of_draft(draft: &McpDraft) -> McpDefinitionInput {
    McpDefinitionInput {
        id: String::new(),
        name: draft.name.clone(),
        enabled: true,
        agents: Vec::new(),
        origin: origin_input(&draft.origin),
        transport: transport_input(&draft.transport),
        bots_only: Some(false),
    }
}

/// A name another tool gave, as a name a server may have, as far as it can be.
fn template_name(name: &str) -> String {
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
        .take(mcp::NAME_MAX)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

/// A new entry started from a server another tool has: its names, and no
/// value, every one of them a secret to be given.
fn definition_of_found(found: &DiscoveredMcpServer) -> McpDefinitionInput {
    let lines: Vec<McpEntryInput> = found
        .entries
        .iter()
        .map(|name| plain_input(name, McpEntryHow::Secret, ""))
        .collect();
    let transport = match &found.target {
        McpTarget::Remote { url } => McpTransportInput::Remote {
            url: url.clone(),
            headers: lines,
        },
        McpTarget::Stdio { command_line: text } => {
            let (command, args) =
                split_command_line(text).unwrap_or_else(|| (text.clone(), Vec::new()));
            McpTransportInput::Stdio {
                command,
                args,
                env: lines,
            }
        }
    };
    McpDefinitionInput {
        id: String::new(),
        name: template_name(&found.name),
        enabled: true,
        agents: Vec::new(),
        origin: McpOriginInput::Custom,
        transport,
        bots_only: Some(false),
    }
}

fn entries_of(lines: &[McpEntryInput]) -> Vec<McpEntry> {
    lines
        .iter()
        .filter(|line| !(line.name.trim().is_empty() && line.value.is_empty()))
        .map(|line| McpEntry {
            name: line.name.trim().to_owned(),
            value: match line.how {
                McpEntryHow::Plain => McpValue::Plain {
                    value: line.value.clone(),
                },
                McpEntryHow::Secret => McpValue::Secret,
                McpEntryHow::Inherit => McpValue::Inherit,
            },
        })
        .collect()
}

/// The definition a form says, with the secrets that were typed. A secret
/// left empty is not sent, so the one held stays.
fn edit_of(input: &McpDefinitionInput) -> Result<McpServerEdit, String> {
    let mut agents = Vec::new();
    for key in &input.agents {
        agents.push(Agent::parse(key).ok_or_else(|| format!("{key} is not an agent"))?);
    }
    let (transport, lines) = match &input.transport {
        McpTransportInput::Remote { url, headers } => (
            McpTransport::Remote {
                url: url.trim().to_owned(),
                headers: entries_of(headers),
            },
            headers,
        ),
        McpTransportInput::Stdio { command, args, env } => (
            McpTransport::Stdio {
                command: command.trim().to_owned(),
                args: args.iter().filter(|a| !a.is_empty()).cloned().collect(),
                env: entries_of(env),
            },
            env,
        ),
    };
    let secrets = lines
        .iter()
        .filter(|line| {
            line.how == McpEntryHow::Secret
                && !line.value.is_empty()
                && !line.name.trim().is_empty()
        })
        .map(|line| McpSecretInput {
            name: line.name.trim().to_owned(),
            value: Secret::new(line.value.clone()),
        })
        .collect();
    let origin = match &input.origin {
        McpOriginInput::Custom => McpOrigin::Custom,
        McpOriginInput::Registry {
            name,
            version,
            repository,
        } => McpOrigin::Registry {
            name: name.clone(),
            version: version.clone(),
            repository: repository.clone(),
        },
    };
    Ok(McpServerEdit {
        server: McpServer {
            id: if input.id.is_empty() {
                mcp::new_id()
            } else {
                input.id.clone()
            },
            name: input.name.trim().to_owned(),
            enabled: input.enabled,
            agents,
            scope: input
                .bots_only
                .map(|bots| if bots { McpScope::Bots } else { McpScope::All }),
            transport,
            origin,
            reviewed: None,
        },
        secrets,
    })
}

fn standing(view: &McpServerView) -> McpStanding {
    if !view.server.enabled {
        McpStanding::Off
    } else if view.server.reviewed.as_deref() == Some(view.fingerprint.as_str()) {
        McpStanding::On
    } else {
        McpStanding::Waiting
    }
}

fn standing_label(standing: McpStanding) -> &'static str {
    match standing {
        McpStanding::Off => "Off",
        McpStanding::On => "On",
        McpStanding::Waiting => "Needs confirmation — not started",
    }
}

fn entry_views(entries: &[McpEntry], secrets_set: &[String]) -> Vec<McpEntryView> {
    entries
        .iter()
        .map(|entry| match &entry.value {
            McpValue::Plain { value } => McpEntryView {
                name: entry.name.clone(),
                how: McpEntryHow::Plain,
                plain_value: Some(value.clone()),
                secret_set: false,
            },
            McpValue::Secret => McpEntryView {
                name: entry.name.clone(),
                how: McpEntryHow::Secret,
                plain_value: None,
                secret_set: secrets_set.contains(&entry.name),
            },
            McpValue::Inherit => McpEntryView {
                name: entry.name.clone(),
                how: McpEntryHow::Inherit,
                plain_value: None,
                secret_set: false,
            },
        })
        .collect()
}

fn row_of(view: &McpServerView) -> McpServerRow {
    let standing = standing(view);
    let server = &view.server;
    let (transport, summary) = match &server.transport {
        McpTransport::Remote { url, headers } => (
            McpTransportView::Remote {
                url: url.clone(),
                headers: entry_views(headers, &view.secrets_set),
            },
            url.clone(),
        ),
        McpTransport::Stdio { command, args, env } => {
            let line = command_line(command, args);
            (
                McpTransportView::Stdio {
                    command: command.clone(),
                    args: args.clone(),
                    command_line: line.clone(),
                    env: entry_views(env, &view.secrets_set),
                },
                line,
            )
        }
    };
    McpServerRow {
        id: server.id.clone(),
        name: server.name.clone(),
        enabled: server.enabled,
        standing,
        standing_label: standing_label(standing).into(),
        agents: server.agents.iter().map(|a| a.key().to_owned()).collect(),
        origin_label: origin_label(&server.origin),
        transport,
        summary,
        secrets_missing: server
            .transport
            .secret_names()
            .filter(|name| !view.secrets_set.iter().any(|set| set == name))
            .map(str::to_owned)
            .collect(),
        can_check: standing == McpStanding::On,
        bots_only: server.scope() == McpScope::Bots,
        form: definition_of(server),
    }
}

/// What the page says of who is given the servers: the `given` agents, and
/// the others that are not.
fn agents_note(given: &[Agent]) -> String {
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

fn page_of(list: &McpServerList, scopes_supported: bool) -> McpListPage {
    McpListPage {
        scopes_supported,
        revision: list.revision.clone(),
        servers: list.servers.iter().map(row_of).collect(),
        reserved: list.reserved.clone(),
        agents: list
            .agents
            .iter()
            .map(|agent| McpAgentView {
                key: agent.key().to_owned(),
                label: agent.label().to_owned(),
            })
            .collect(),
        agents_note: agents_note(&list.agents),
    }
}

fn review_view(review: &McpReview) -> McpReviewView {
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
        .map(|entry| McpReviewEntryView {
            name: entry.name.clone(),
            how: entry.how.into(),
            value: entry.value.clone(),
            line: match (entry.how, &entry.value) {
                (McpEntryKind::Plain, Some(value)) => format!("{} = {value}", entry.name),
                (McpEntryKind::Plain, None) => format!("{} (plain value)", entry.name),
                (McpEntryKind::Secret, _) => format!("{} — secret, hidden", entry.name),
                (McpEntryKind::Inherit, _) => {
                    format!("{} — taken from the work host's environment", entry.name)
                }
            },
        })
        .collect();
    McpReviewView {
        id: review.id.clone(),
        name: review.name.clone(),
        fingerprint: review.fingerprint.clone(),
        is_new: review.is_new,
        provider,
        target_label: target_label.into(),
        target,
        entries,
        secrets_kept: (!review.secrets_kept.is_empty()).then(|| {
            format!(
                "Secrets already held stay and will be sent to this new target: {}",
                review.secrets_kept.join(", ")
            )
        }),
    }
}

fn probe_text(status: &McpProbeStatus) -> (McpTone, String) {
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
            (McpTone::Good, format!("Reachable ({n}){who}"))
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
                McpTone::Warn,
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
                McpProbeFailure::NotEnabled | McpProbeFailure::NotReviewed => McpTone::Warn,
                _ => McpTone::Bad,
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

fn registry_error_text(error: &McpRegistryError) -> String {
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

fn field_view(field: &McpField) -> McpFieldView {
    let mut notes = Vec::new();
    if field.required {
        notes.push("required");
    }
    if field.secret {
        notes.push("secret");
    }
    McpFieldView {
        name: field.name.clone(),
        description: field.description.clone(),
        required: field.required,
        secret: field.secret,
        line: if notes.is_empty() {
            field.name.clone()
        } else {
            format!("{} ({})", field.name, notes.join(", "))
        },
    }
}

fn option_view(option: &McpOption) -> McpOptionView {
    let fields: Vec<McpFieldView> = option.fields.iter().map(field_view).collect();
    McpOptionView {
        label: match &option.source {
            McpOptionSource::Remote { transport } => format!("Remote server ({transport})"),
            McpOptionSource::Package { registry_type } => format!("Package ({registry_type})"),
        },
        target: option.target.clone(),
        fields_line: (!fields.is_empty()).then(|| {
            format!(
                "Takes {}",
                fields
                    .iter()
                    .map(|f| f.line.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }),
        fields,
        template: option.draft.as_ref().map(definition_of_draft),
        unsupported: option
            .unsupported
            .clone()
            .or_else(|| option.draft.is_none().then(|| "It cannot be added".into())),
    }
}

fn candidate_view(candidate: &McpCandidate) -> McpCandidateView {
    McpCandidateView {
        name: candidate.name.clone(),
        title: candidate
            .title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| candidate.name.clone()),
        description: candidate.description.clone(),
        version: candidate.version.clone(),
        repository: candidate
            .repository
            .clone()
            .filter(|url| url.starts_with("https://")),
        options: candidate.options.iter().map(option_view).collect(),
    }
}

fn source_label(source: &McpSource) -> String {
    match source {
        McpSource::ClaudeUser => "Claude Code · user".into(),
        McpSource::ClaudeProject { project } => format!("Claude Code · project {project}"),
        McpSource::ClaudeRepo { project } => format!("Repository .mcp.json · {project}"),
        McpSource::Codex => "Codex".into(),
        McpSource::CursorUser => "Cursor · user".into(),
        McpSource::CursorRepo { project } => format!("Cursor · repository {project}"),
        McpSource::OpenCodeUser => "OpenCode · user".into(),
        McpSource::OpenCodeRepo { project } => format!("OpenCode · repository {project}"),
        McpSource::Antigravity => "Antigravity".into(),
    }
}

/// Where a source is listed among the others.
fn rank(source: &McpSource) -> u8 {
    match source {
        McpSource::ClaudeUser => 0,
        McpSource::ClaudeProject { .. } => 1,
        McpSource::ClaudeRepo { .. } => 2,
        McpSource::Codex => 3,
        McpSource::CursorUser => 4,
        McpSource::CursorRepo { .. } => 5,
        McpSource::OpenCodeUser => 6,
        McpSource::OpenCodeRepo { .. } => 7,
        McpSource::Antigravity => 8,
    }
}

/// The finds, a group to each file in the order of the tools, and with them
/// the files that could not be read.
fn found_groups(
    found: &[DiscoveredMcpServer],
    problems: &[McpDiscoveryProblem],
) -> Vec<McpFoundGroup> {
    type Key = (u8, String, String);
    fn group<'a>(
        by_file: &'a mut BTreeMap<Key, McpFoundGroup>,
        source: &McpSource,
        path: &str,
    ) -> &'a mut McpFoundGroup {
        by_file
            .entry((rank(source), source_label(source), path.to_owned()))
            .or_insert_with(|| McpFoundGroup {
                label: source_label(source),
                path: path.to_owned(),
                servers: Vec::new(),
                problem: None,
            })
    }
    let mut by_file: BTreeMap<Key, McpFoundGroup> = BTreeMap::new();
    for server in found {
        group(&mut by_file, &server.source, &server.path)
            .servers
            .push(McpFoundServer {
                name: server.name.clone(),
                target: match &server.target {
                    McpTarget::Remote { url } => url.clone(),
                    McpTarget::Stdio { command_line } => command_line.clone(),
                },
                entry_names: server.entries.clone(),
                enabled_note: server
                    .enabled
                    .map(|on| if on { "on there" } else { "off there" }.to_owned()),
                kept: server.kept,
                template: definition_of_found(server),
            });
    }
    for problem in problems {
        group(&mut by_file, &problem.source, &problem.path).problem = Some(problem.problem.clone());
    }
    by_file.into_values().collect()
}

// ------------------------------------------------------------ the asks

fn problem_views(problems: impl IntoIterator<Item = (String, String)>) -> Vec<McpProblemView> {
    let mut by_id: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, message) in problems {
        by_id.entry(id).or_default().push(message);
    }
    by_id
        .into_iter()
        .map(|(id, messages)| McpProblemView { id, messages })
        .collect()
}

pub(crate) fn read_ask() -> Ask {
    Ask::ReadMcpServers
}

pub(crate) fn discover_ask() -> Ask {
    Ask::DiscoverMcpServers
}

/// The edits that keep `view` as it is: no secret is sent, so each one held
/// stays.
fn keep(view: &McpServerView) -> McpServerEdit {
    let mut server = view.server.clone();
    server.reviewed = None;
    McpServerEdit {
        server,
        secrets: Vec::new(),
    }
}

impl McpState {
    fn held(&self) -> Result<&McpServerList, String> {
        self.list
            .as_ref()
            .ok_or_else(|| "Read the servers first".to_owned())
    }

    fn current_page(&self) -> Option<McpListPage> {
        self.list
            .as_ref()
            .map(|list| page_of(list, self.scopes_supported))
    }

    pub(crate) fn offer_scopes(&mut self, supported: bool) {
        self.scopes_supported = supported;
    }

    pub(crate) fn finish_read(&mut self, reached: Reached) -> McpReadOutcome {
        match reached {
            Reached::Unsupported => unsupported(|why| McpReadOutcome::Unsupported { why }),
            Reached::Failed(why) | Reached::Lost(why) => McpReadOutcome::Failed { why },
            Reached::Answer(Answer::McpServers(list)) => {
                let page = page_of(&list, self.scopes_supported);
                self.list = Some(*list);
                // What waited for the user's yes was made of the list before.
                self.pending = None;
                McpReadOutcome::Loaded { page }
            }
            Reached::Answer(other) => McpReadOutcome::Failed {
                why: unexpected(other),
            },
        }
    }

    /// The whole list as it is after `change`, from the list last read.
    fn edits_after(&self, change: &McpChange) -> Result<Vec<McpServerEdit>, Box<McpSaveOutcome>> {
        let list = self
            .held()
            .map_err(|why| Box::new(McpSaveOutcome::Failed { why }))?;
        let mut edits: Vec<McpServerEdit> = list.servers.iter().map(keep).collect();
        let missing = || {
            Box::new(McpSaveOutcome::Failed {
                why: "That server is not in the list; read it again".into(),
            })
        };
        match change {
            McpChange::Switch { id, enabled } => {
                let edit = edits
                    .iter_mut()
                    .find(|e| e.server.id == *id)
                    .ok_or_else(missing)?;
                edit.server.enabled = *enabled;
            }
            McpChange::Delete { id } => {
                let before = edits.len();
                edits.retain(|e| e.server.id != *id);
                if edits.len() == before {
                    return Err(missing());
                }
            }
            McpChange::Save { definition } => {
                let edit =
                    edit_of(definition).map_err(|why| Box::new(McpSaveOutcome::Failed { why }))?;
                if let Some(problems) = self.problems_of(&edit.server) {
                    return Err(Box::new(McpSaveOutcome::Invalid {
                        problems,
                        page: page_of(list, self.scopes_supported),
                    }));
                }
                match edits.iter().position(|e| e.server.id == edit.server.id) {
                    Some(at) => edits[at] = edit,
                    None => edits.push(edit),
                }
            }
            McpChange::Confirm => {}
        }
        Ok(edits)
    }

    /// What is wrong with the definition without asking: what the model says,
    /// a name another entry has, and a name the work host reserves.
    fn problems_of(&self, server: &McpServer) -> Option<Vec<McpProblemView>> {
        let list = self.list.as_ref()?;
        let mut found = mcp::problems(server);
        if mcp::name_problem(&server.name).is_none() {
            if list.reserved.contains(&server.name) {
                found.push(format!("{} is a name Tsumugi uses itself", server.name));
            } else if list
                .servers
                .iter()
                .any(|other| other.server.id != server.id && other.server.name == server.name)
            {
                found.push(format!("Another server is already called {}", server.name));
            }
        }
        (!found.is_empty())
            .then(|| problem_views(found.into_iter().map(|m| (server.id.clone(), m))))
    }

    /// The ask that saves `change`, which the user has not confirmed: the work
    /// host says what it asks to be confirmed.
    pub(crate) fn save_ask(&self, change: &McpChange) -> Result<Ask, Box<McpSaveOutcome>> {
        let servers = self.edits_after(change)?;
        Ok(Ask::SaveMcpServers {
            expected_revision: self
                .held()
                .map_err(|why| Box::new(McpSaveOutcome::Failed { why }))?
                .revision
                .clone(),
            servers,
            reviewed: Vec::new(),
        })
    }

    /// The ask that saves `change` again, with what the user saw of the
    /// review the work host asked for it. Only the very change that was
    /// reviewed, and only what was shown, is confirmed.
    pub(crate) fn confirm_ask(
        &self,
        change: &McpChange,
        shown: &[McpReviewRef],
    ) -> Result<Ask, Box<McpSaveOutcome>> {
        let failed = |why: &str| Box::new(McpSaveOutcome::Failed { why: why.into() });
        let Some(pending) = &self.pending else {
            return Err(failed("Nothing is waiting for confirmation"));
        };
        let list = self
            .held()
            .map_err(|why| Box::new(McpSaveOutcome::Failed { why }))?;
        if pending.revision != list.revision {
            return Err(failed("The list changed since it was reviewed; save again"));
        }
        if pending.change != change.without_secrets() {
            return Err(failed("The form changed since it was reviewed; save again"));
        }
        let mut wanted: Vec<(&str, &str)> = pending
            .reviews
            .iter()
            .map(|r| (r.id.as_str(), r.fingerprint.as_str()))
            .collect();
        let mut seen: Vec<(&str, &str)> = shown
            .iter()
            .map(|r| (r.id.as_str(), r.fingerprint.as_str()))
            .collect();
        wanted.sort_unstable();
        seen.sort_unstable();
        if wanted != seen {
            return Err(failed(
                "Confirm what the work machine asked to be confirmed",
            ));
        }
        let servers = self.edits_after(change)?;
        Ok(Ask::SaveMcpServers {
            expected_revision: list.revision.clone(),
            servers,
            reviewed: pending
                .reviews
                .iter()
                .map(|r| McpReviewed {
                    id: r.id.clone(),
                    fingerprint: r.fingerprint.clone(),
                })
                .collect(),
        })
    }

    /// What a save came to. `change` is what was saved, which a review it
    /// brings is held for.
    pub(crate) fn finish_save(&mut self, change: &McpChange, reached: Reached) -> McpSaveOutcome {
        self.pending = None;
        match reached {
            Reached::Unsupported => unsupported(|why| McpSaveOutcome::Unsupported { why }),
            Reached::Failed(why) => McpSaveOutcome::Failed { why },
            Reached::Lost(why) => McpSaveOutcome::Unknown {
                why: format!("{why}. Read the list again to see whether it was saved."),
            },
            Reached::Answer(Answer::McpServersSaved(list)) => {
                let page = page_of(&list, self.scopes_supported);
                self.list = Some(*list);
                McpSaveOutcome::Saved { page }
            }
            Reached::Answer(Answer::McpServersRefused(refused)) => {
                let refused = *refused;
                let page = page_of(&refused.current, self.scopes_supported);
                let revision = refused.current.revision.clone();
                self.list = Some(refused.current);
                match refused.reason {
                    McpRefusal::Stale => McpSaveOutcome::Conflict {
                        why: "The servers changed elsewhere; nothing was saved".into(),
                        page,
                    },
                    McpRefusal::NeedsReview { reviews } => {
                        let confirmation = McpConfirmation {
                            question: if reviews.len() == 1 {
                                "Confirm what this server runs?".into()
                            } else {
                                format!("Confirm what these {} servers run?", reviews.len())
                            },
                            reviews: reviews.iter().map(review_view).collect(),
                            refs: reviews
                                .iter()
                                .map(|r| McpReviewRef {
                                    id: r.id.clone(),
                                    fingerprint: r.fingerprint.clone(),
                                })
                                .collect(),
                        };
                        self.pending = Some(Pending {
                            revision,
                            change: change.without_secrets(),
                            reviews,
                        });
                        McpSaveOutcome::NeedsConfirmation { confirmation, page }
                    }
                    McpRefusal::Invalid { problems } => McpSaveOutcome::Invalid {
                        problems: problem_views(problems.into_iter().map(|p| (p.id, p.message))),
                        page,
                    },
                }
            }
            Reached::Answer(Answer::Unconfirmed { text }) => McpSaveOutcome::Unknown { why: text },
            Reached::Answer(Answer::Failed { text }) => McpSaveOutcome::Failed { why: text },
            Reached::Answer(_) => McpSaveOutcome::Unknown {
                why: "The work machine did not confirm whether the servers were saved".into(),
            },
        }
    }

    /// The page as it is held, to show again after an outcome that carries
    /// none.
    pub(crate) fn page(&self) -> Option<McpListPage> {
        self.current_page()
    }

    /// The ask for a page of the registry, or why none is asked: a query of
    /// fewer than three characters asks nothing. A page after the first is
    /// asked by the cursor of the one before.
    pub(crate) fn search_ask(
        &mut self,
        query: &str,
        cursor: Option<String>,
    ) -> Result<Ask, McpRegistryOutcome> {
        let text = query.trim();
        if text.chars().count() < MCP_SEARCH_MIN as usize {
            self.search = None;
            return Err(McpRegistryOutcome::TooShort {
                min: MCP_SEARCH_MIN,
                hint: format!(
                    "Type at least {MCP_SEARCH_MIN} characters to search the official registry"
                ),
            });
        }
        // Only a later page of the query shown is a continuation.
        let continues = cursor.is_some() && self.search.as_ref().is_some_and(|(q, _)| q == text);
        if !continues {
            if cursor.is_some() {
                return Err(McpRegistryOutcome::Failed {
                    why: "That search is not the one shown; search again".into(),
                });
            }
            self.search = Some((text.to_owned(), Vec::new()));
        }
        Ok(Ask::SearchMcpRegistry {
            query: text.to_owned(),
            cursor,
            limit: Some(PAGE),
        })
    }

    pub(crate) fn finish_search(&mut self, query: &str, reached: Reached) -> McpRegistryOutcome {
        let query = query.trim();
        match reached {
            Reached::Unsupported => unsupported(|why| McpRegistryOutcome::Unsupported { why }),
            Reached::Failed(why) | Reached::Lost(why) => McpRegistryOutcome::Failed { why },
            Reached::Answer(Answer::McpRegistry(page)) => {
                let Some((held, seen)) = self.search.as_mut().filter(|(q, _)| q == query) else {
                    return McpRegistryOutcome::Failed {
                        why: "The search was typed over".into(),
                    };
                };
                let page = *page;
                for candidate in page.candidates {
                    if !seen
                        .iter()
                        .any(|c| c.name == candidate.name && c.version == candidate.version)
                    {
                        seen.push(candidate);
                    }
                }
                McpRegistryOutcome::Found {
                    query: held.clone(),
                    candidates: seen.iter().map(candidate_view).collect(),
                    next_cursor: page.next_cursor,
                }
            }
            Reached::Answer(Answer::McpRegistryFailed { error }) => {
                McpRegistryOutcome::RegistryFailed {
                    why: registry_error_text(&error),
                }
            }
            Reached::Answer(other) => McpRegistryOutcome::Failed {
                why: unexpected(other),
            },
        }
    }

    /// The ask that checks a kept server.
    pub(crate) fn probe_ask(&self, id: &str) -> Result<Ask, String> {
        let list = self.held()?;
        if !list.servers.iter().any(|v| v.server.id == id) {
            return Err("That server is not in the list; read it again".into());
        }
        Ok(Ask::ProbeMcpServer { id: id.to_owned() })
    }
}

pub(crate) fn finish_probe(reached: Reached) -> McpProbeOutcome {
    match reached {
        Reached::Unsupported => unsupported(|why| McpProbeOutcome::Unsupported { why }),
        Reached::Failed(why) | Reached::Lost(why) => McpProbeOutcome::Failed { why },
        Reached::Answer(Answer::McpProbed { status, .. }) => {
            let (tone, text) = probe_text(&status);
            McpProbeOutcome::Done { tone, text }
        }
        Reached::Answer(other) => McpProbeOutcome::Failed {
            why: unexpected(other),
        },
    }
}

pub(crate) fn finish_discover(reached: Reached) -> McpDiscoverOutcome {
    match reached {
        Reached::Unsupported => unsupported(|why| McpDiscoverOutcome::Unsupported { why }),
        Reached::Failed(why) | Reached::Lost(why) => McpDiscoverOutcome::Failed { why },
        Reached::Answer(Answer::McpDiscovered {
            found,
            problems,
            truncated,
        }) => McpDiscoverOutcome::Found {
            groups: found_groups(&found, &problems),
            truncated_note: truncated
                .then(|| "Not every place was looked in; only the first were.".to_owned()),
        },
        Reached::Answer(other) => McpDiscoverOutcome::Failed {
            why: unexpected(other),
        },
    }
}

#[cfg(test)]
mod tests;

#[derive(Clone, uniffi::Record)]
pub struct RemoteAuthConfig {
    pub issuer: String,
    pub authorize: String,
    pub token: String,
    pub registration: String,
    pub client_id: String,
    pub scopes: String,
}
#[derive(uniffi::Enum)]
pub enum RemoteAuthRequest {
    Status,
    Review { config: RemoteAuthConfig },
    Start { review: String, secret: String },
    Finish { redirected: String },
    SignOut,
}
#[derive(uniffi::Enum)]
pub enum RemoteAuthResult {
    Status {
        label: String,
        can_sign_out: bool,
        config: RemoteAuthConfig,
        resource: String,
        review: String,
        secret_set: bool,
    },
    Login {
        url: String,
        state: Option<String>,
    },
    Failed {
        why: String,
    },
}
impl RemoteAuthRequest {
    pub(crate) fn ask(self, id: String) -> Option<Ask> {
        use tsumugi_protocol::McpOAuthAction as A;
        let action = match self {
            Self::Status => A::Status,
            Self::SignOut => A::SignOut,
            Self::Review { config: c } => A::Review {
                config: tsumugi_protocol::McpOAuthConfig {
                    issuer: c.issuer,
                    authorize: c.authorize,
                    token: c.token,
                    registration: c.registration,
                    client_id: c.client_id,
                    scopes: c.scopes,
                },
            },
            Self::Start { review, secret } => A::Start {
                review: serde_json::from_str(&review).ok()?,
                client_secret: (!secret.is_empty()).then(|| Secret::new(secret)),
            },
            Self::Finish { redirected } => A::Finish {
                redirected: Secret::new(redirected),
            },
        };
        Some(Ask::McpOAuth {
            id,
            action: Box::new(action),
        })
    }
}
pub(crate) fn auth_result(reached: Reached) -> RemoteAuthResult {
    use RemoteAuthResult::*;
    match reached {
        Reached::Answer(Answer::McpOAuth(s)) => {
            let review =
                serde_json::to_string(&s.review).expect("OAuth review contains only strings");
            let c = s.review.config;
            Status {
                label: if s.needs_login {
                    "Sign in again"
                } else if s.signed_in {
                    "Signed in"
                } else {
                    "Not signed in"
                }
                .into(),
                can_sign_out: s.signed_in || s.needs_login,
                resource: s.review.resource,
                secret_set: s.secret_set,
                review,
                config: RemoteAuthConfig {
                    issuer: c.issuer,
                    authorize: c.authorize,
                    token: c.token,
                    registration: c.registration,
                    client_id: c.client_id,
                    scopes: c.scopes,
                },
            }
        }
        Reached::Answer(Answer::McpOAuthLogin { authorize_url, .. }) => Login {
            state: crate::connector_login::state_of(&authorize_url),
            url: authorize_url,
        },
        Reached::Unsupported => Failed {
            why: "Update the work host for OAuth (protocol 71).".into(),
        },
        _ => Failed {
            why: "OAuth was not confirmed. Check the connection and client settings.".into(),
        },
    }
}
