//! How a window stands with each environment it shows, and what local effects
//! it refuses on a remote machine.

use tsumugi_connect::Target;
use tsumugi_connect::environments::Catalog;
use tsumugi_core::effect::Effect;
use tsumugi_core::host::Link;
use tsumugi_core::icons::Icon;
use tsumugi_core::overlay::context_menu::Reach;
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Ask, Request};

use crate::link::{RemotePhase, RemoteStatus};

/// Where an environment works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// On this computer.
    Local,
    /// On a work machine.
    Remote,
}

impl Kind {
    pub fn icon(self) -> Icon {
        match self {
            Kind::Local => Icon::DeviceDesktop,
            Kind::Remote => Icon::Server,
        }
    }
}

/// How an environment's connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The window and the environment's host work together.
    Connected,
    /// The host is being reached.
    Reaching,
    /// The host cannot be worked with.
    Stopped,
}

impl Mark {
    pub fn class(self) -> Option<&'static str> {
        match self {
            Mark::Connected => None,
            Mark::Reaching => Some("busy"),
            Mark::Stopped => Some("fail"),
        }
    }
}

/// What an environment's heading says beside its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    Connecting,
    Reconnecting,
    /// The work machine cannot be reached; its work was last received this
    /// many milliseconds ago, if ever.
    Offline {
        age_ms: Option<u64>,
    },
    ReadOnly,
    /// A change sent there has an outcome the user has to look at.
    SendUnconfirmed,
    /// The host speaks no version this window speaks.
    Incompatible,
}

impl Note {
    pub fn text(self) -> String {
        match self {
            Note::Connecting => "Connecting".into(),
            Note::Reconnecting => "Reconnecting".into(),
            Note::Offline { age_ms: None } => "Offline".into(),
            Note::Offline {
                age_ms: Some(age_ms),
            } => format!("Offline · {}", short_age(age_ms)),
            Note::ReadOnly => "Read only".into(),
            Note::SendUnconfirmed => "Send unconfirmed".into(),
            Note::Incompatible => "Incompatible".into(),
        }
    }

    pub fn class(self) -> &'static str {
        match self {
            Note::Connecting | Note::Reconnecting => "run",
            Note::Offline { .. } | Note::Incompatible => "fail",
            Note::ReadOnly => "idle",
            Note::SendUnconfirmed => "wait",
        }
    }

    pub fn icon(self) -> Option<Icon> {
        (self == Note::ReadOnly).then_some(Icon::Lock)
    }
}

/// How an environment's connection stands, as its heading and its card
/// say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub kind: Kind,
    pub mark: Mark,
    /// Nothing while it is connected and nothing waits on the user.
    pub note: Option<Note>,
}

impl Standing {
    /// How it stands, said in a few words.
    pub fn words(self) -> &'static str {
        match self.note {
            None => "Connected",
            Some(Note::ReadOnly) => "Connected, read only",
            Some(Note::SendUnconfirmed) => "Connected; a change sent there needs you",
            Some(Note::Connecting) => "Connecting",
            Some(Note::Reconnecting) => "Reconnecting",
            Some(Note::Offline { .. }) => "Connection stopped",
            Some(Note::Incompatible) => "The host speaks no version this window speaks",
        }
    }
}

/// How the window stands with an environment whose host link is `link`,
/// and whose work machine link is `remote` for one on a work machine, at
/// `now_ms`.
pub fn standing(link: &Link, remote: Option<&RemoteStatus>, now_ms: u64) -> Standing {
    let refused = matches!(link, Link::Refused { .. });
    let Some(remote) = remote else {
        let (mark, note) = match link {
            Link::Opening => (Mark::Reaching, Some(Note::Connecting)),
            Link::Ready { .. } => (Mark::Connected, None),
            Link::Refused { .. } => (Mark::Stopped, Some(Note::Incompatible)),
        };
        return Standing {
            kind: Kind::Local,
            mark,
            note,
        };
    };
    let (mark, note) = match remote.phase {
        RemotePhase::Connecting => (Mark::Reaching, Some(Note::Connecting)),
        RemotePhase::Reconnecting => (Mark::Reaching, Some(Note::Reconnecting)),
        RemotePhase::Error => {
            let age_ms = remote.last_work_ms.map(|at| now_ms.saturating_sub(at));
            (Mark::Stopped, Some(Note::Offline { age_ms }))
        }
        RemotePhase::Connected if refused => (Mark::Stopped, Some(Note::Incompatible)),
        RemotePhase::Connected if !remote.pending.is_empty() => {
            (Mark::Connected, Some(Note::SendUnconfirmed))
        }
        RemotePhase::Connected if !remote.writable => (Mark::Connected, Some(Note::ReadOnly)),
        RemotePhase::Connected => (Mark::Connected, None),
    };
    Standing {
        kind: Kind::Remote,
        mark,
        note,
    }
}

/// `ms` in the largest whole unit, as short as a heading has room for.
fn short_age(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// Where an environment whose work machine link is `remote` works, none
/// for one on this computer: one the window waits to try again can be
/// retried at once, as its card offers.
pub fn reach(remote: Option<&RemoteStatus>) -> Reach {
    match remote {
        None => Reach::Here,
        Some(r) => Reach::Machine {
            retryable: r.retryable
                && matches!(r.phase, RemotePhase::Reconnecting | RemotePhase::Error),
        },
    }
}

/// The work machine an environment works on: where it is reached, and the
/// fingerprint of the key it proves itself by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub address: String,
    pub server: String,
}

/// The work machine `environment` works on, as the catalog keeps it now.
pub fn work_machine(environment: &EnvironmentId) -> Option<Machine> {
    machine_in(&Catalog::load(&Catalog::path()).ok()?, environment)
}

/// What `ssh` takes for the destination of the work machine `environment`
/// was made to reach by `tsumugi connect ssh`, as the catalog keeps it now.
pub fn ssh_destination(environment: &EnvironmentId) -> Option<String> {
    ssh_destination_in(&Catalog::load(&Catalog::path()).ok()?, environment)
}

pub fn ssh_destination_in(catalog: &Catalog, environment: &EnvironmentId) -> Option<String> {
    catalog
        .environments
        .iter()
        .find(|e| EnvironmentId::new(&e.id) == *environment)?
        .ssh
        .clone()
}

/// The work machine `environment` works on in `catalog`, none for one on
/// this computer or one not kept.
pub fn machine_in(catalog: &Catalog, environment: &EnvironmentId) -> Option<Machine> {
    let kept = catalog
        .environments
        .iter()
        .find(|e| EnvironmentId::new(&e.id) == *environment)?;
    match &kept.target {
        Target::Native { address, server } => Some(Machine {
            address: address.clone(),
            server: server.clone(),
        }),
        Target::Local => None,
    }
}

/// What a pending remote request is called in words.
pub fn label(request: &Request) -> String {
    match request {
        Request::Ask { ask, .. } => match ask.as_ref() {
            Ask::StartSession(start) => format!("Start session: {}", start.name),
            Ask::SubmitPrompt { .. } => "Send prompt".into(),
            Ask::StartBotSideChat { .. } | Ask::StartBotSideChatFromQueued { .. } => {
                "Start side chat".into()
            }
            Ask::HoldQueued { .. } | Ask::EditQueued { .. } | Ask::ReleaseQueued { .. } => {
                "Edit queued message".into()
            }
            Ask::TakeQueued { .. } => "Remove queued message".into(),
            Ask::SendQueuedNow { .. } => "Send queued messages now".into(),
            Ask::AnswerQuestion { .. } | Ask::AnswerQuestions { .. } => "Answer a question".into(),
            Ask::StartTerminal(start) => format!("Open terminal: {}", start.name),
            Ask::KeepDrafts(_) => "Save drafts".into(),
            Ask::ConsumeDraft { .. } => "Finish a sent draft".into(),
            Ask::KeepImage { .. } => "Upload an image".into(),
            Ask::KeepAttachment { .. } => "Keep an attachment".into(),
            Ask::KeepFile { .. } => "Uploading file…".into(),
            Ask::MakeEntry { path, dir: true } => format!("Make directory: {}", path.display()),
            Ask::MakeEntry { path, .. } => format!("Make file: {}", path.display()),
            Ask::KeepResource { target, .. } => format!("Keep resource: {target}"),
            Ask::KeepMemo { title, .. } => format!("Make memo: {title}"),
            Ask::CreateBot { name, .. } => format!("Make bot: {name}"),
            Ask::SetBotPicture { .. } => "Change a bot's picture".into(),
            Ask::SetBotConnector { .. } => "Change a bot's connectors".into(),
            Ask::SetBotMcpServer { .. } => "Change a bot's MCP servers".into(),
            Ask::SetBotCrossProjectRead { .. } => {
                "Change whether a bot reads all projects' progress".into()
            }
            Ask::SetTrigger { .. } => "Change what an event starts".into(),
            Ask::OpenBotChat { .. } => "Open a bot's Home Chat".into(),
            Ask::TidyBot { .. } => "Tidy a bot's memory".into(),
            Ask::SetBotTidy { .. } => "Change a bot's nightly tidy".into(),
            Ask::SetBotNewChat { .. } => "Change a bot's new Home Chat after a tidy".into(),
            Ask::KeepScreenshot { .. } => "Keep a screenshot".into(),
            Ask::DescribeResource { .. } => "Describe a resource".into(),
            Ask::DropResource { .. } => "Keep a resource no more".into(),
            Ask::SaveSettings { .. } | Ask::SaveKeys { .. } => "Save settings".into(),
            Ask::Run { .. } => "Run a command on the work machine".into(),
            Ask::Clone { typed, .. } => format!("Clone: {typed}"),
            _ => "Change the remote work".into(),
        },
        Request::Stop { .. } | Request::Kill { .. } => "Stop a remote program".into(),
        Request::Rename { name, .. } => format!("Rename session: {name}"),
        Request::EndTerminal { .. } => "Close a terminal".into(),
        Request::KeepWorkspace { dir, .. } => format!("Add to the tree: {}", dir.display()),
        Request::DropWorkspace { root, .. } => format!("Remove from the tree: {}", root.display()),
        Request::Release { .. } => "Release a held program".into(),
        _ => "Change the remote work".into(),
    }
}

/// Why the window does not carry out `effect` itself, where `remote` says
/// which environments are on a work machine: a path of such an environment
/// is not on this computer for a local application, the Finder or a viewer
/// to open, while an address opens from anywhere and a path of an
/// environment on this computer still opens.
pub fn refused(effect: &Effect, remote: impl Fn(&EnvironmentId) -> bool) -> Option<&'static str> {
    match effect {
        Effect::Open {
            environment,
            target,
        } if remote(environment)
            && !target.starts_with("https://")
            && !target.starts_with("http://") =>
        {
            Some("Opening a remote path in a local application is unavailable")
        }
        Effect::Reveal { environment, .. } if remote(environment) => {
            Some("This path is on the work machine and cannot be revealed here")
        }
        Effect::Viewer { environment, .. } if remote(environment) => {
            Some("Remote file previews are unavailable")
        }
        _ => None,
    }
}
