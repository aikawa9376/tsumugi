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
            Ask::SetTerminalFloating { .. } => "Move a shell".into(),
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
        Request::RenameTerminal { .. } => "Rename terminal".into(),
        Request::SetTerminalFloating { .. } => "Move a shell".into(),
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tsumugi_connect::environments::Environment;

    use super::*;

    #[test]
    fn only_a_connection_being_reached_or_stopped_has_a_dot() {
        assert_eq!(Mark::Connected.class(), None);
        assert_eq!(Mark::Reaching.class(), Some("busy"));
        assert_eq!(Mark::Stopped.class(), Some("fail"));
    }

    #[test]
    fn what_a_heading_says_is_drawn_in_the_tone_of_its_state() {
        assert_eq!(Note::Connecting.class(), "run");
        assert_eq!(Note::Reconnecting.class(), "run");
        assert_eq!(Note::Offline { age_ms: None }.class(), "fail");
        assert_eq!(Note::Incompatible.class(), "fail");
        assert_eq!(Note::SendUnconfirmed.class(), "wait");
        assert_eq!(Note::ReadOnly.class(), "idle");
    }

    #[test]
    fn only_an_environment_kept_on_a_work_machine_has_one_with_an_address_and_a_key() {
        let machine = Environment::new(
            "Box",
            Target::Native {
                address: "box.local:47130".into(),
                server: "ab".repeat(32),
            },
        );
        let here = Environment::new("Here", Target::Local);
        let catalog = Catalog {
            environments: vec![machine.clone(), here.clone()],
            ..Catalog::default()
        };
        let kept = |e: &Environment| machine_in(&catalog, &EnvironmentId::new(&e.id));
        assert_eq!(
            kept(&machine),
            Some(Machine {
                address: "box.local:47130".into(),
                server: "ab".repeat(32),
            })
        );
        assert_eq!(kept(&here), None);
        assert_eq!(machine_in(&catalog, &EnvironmentId::new("gone")), None);
    }

    #[test]
    fn only_an_environment_made_through_ssh_has_a_destination_to_open_an_editor_on() {
        let target = Target::Native {
            address: "127.0.0.1:47201".into(),
            server: "ab".repeat(32),
        };
        let mut through = Environment::new("Box (ssh)", target.clone());
        through.ssh = Some("me@ai-box".into());
        let plain = Environment::new("Box", target);
        let catalog = Catalog {
            environments: vec![through.clone(), plain.clone()],
            ..Catalog::default()
        };
        let of = |e: &Environment| ssh_destination_in(&catalog, &EnvironmentId::new(&e.id));
        assert_eq!(of(&through).as_deref(), Some("me@ai-box"));
        assert_eq!(of(&plain), None);
    }

    fn remote(edit: impl FnOnce(&mut RemoteStatus)) -> RemoteStatus {
        let mut status = RemoteStatus::connected("box");
        edit(&mut status);
        status
    }

    /// A change sent to the work machine whose outcome is not known.
    fn sent() -> tsumugi_connect::journal::Record {
        use tsumugi_connect::journal::{Intent, Record};
        use tsumugi_protocol::{MutationStamp, Request};
        Record {
            intent: Intent {
                stamp: MutationStamp {
                    instance: "i".into(),
                    work: "w".into(),
                    terminal: "t".into(),
                    epoch: 1,
                    id: "1".into(),
                },
                request: Request::Snapshot,
                prompt: None,
            },
            outcome: None,
        }
    }

    fn ready() -> Link {
        Link::Ready {
            version: tsumugi_protocol::SPOKEN[0],
        }
    }

    fn refused() -> Link {
        Link::Refused {
            versions: Vec::new(),
        }
    }

    #[test]
    fn an_environment_on_this_computer_stands_as_its_host_link_does() {
        // (host link, mark, note)
        let cases = [
            (Link::Opening, Mark::Reaching, Some(Note::Connecting)),
            (ready(), Mark::Connected, None),
            (refused(), Mark::Stopped, Some(Note::Incompatible)),
        ];
        for (link, mark, note) in cases {
            let got = standing(&link, None, 0);
            assert_eq!(
                got,
                Standing {
                    kind: Kind::Local,
                    mark,
                    note
                },
                "{link:?}"
            );
        }
    }

    #[test]
    fn an_environment_on_a_work_machine_is_noted_only_while_something_needs_saying() {
        let pending = Arc::new(vec![sent()]);
        // (how the work machine's link stands, mark, note)
        let cases = [
            (remote(|_| {}), Mark::Connected, None),
            (
                remote(|s| s.phase = RemotePhase::Connecting),
                Mark::Reaching,
                Some(Note::Connecting),
            ),
            (
                remote(|s| s.phase = RemotePhase::Reconnecting),
                Mark::Reaching,
                Some(Note::Reconnecting),
            ),
            (
                remote(|s| s.writable = false),
                Mark::Connected,
                Some(Note::ReadOnly),
            ),
            (
                remote(|s| {
                    s.writable = false;
                    s.pending = pending.clone();
                }),
                Mark::Connected,
                Some(Note::SendUnconfirmed),
            ),
            (
                remote(|s| s.phase = RemotePhase::Error),
                Mark::Stopped,
                Some(Note::Offline { age_ms: None }),
            ),
            (
                remote(|s| {
                    s.phase = RemotePhase::Error;
                    s.last_work_ms = Some(4_000);
                }),
                Mark::Stopped,
                Some(Note::Offline {
                    age_ms: Some(12_000),
                }),
            ),
        ];
        for (status, mark, note) in cases {
            let got = standing(&ready(), Some(&status), 16_000);
            assert_eq!(
                got,
                Standing {
                    kind: Kind::Remote,
                    mark,
                    note
                },
                "{status:?}"
            );
        }
    }

    #[test]
    fn a_work_machine_connected_whose_host_speaks_no_version_of_the_window_s_is_incompatible() {
        let got = standing(&refused(), Some(&remote(|_| {})), 0);
        assert_eq!(got.mark, Mark::Stopped);
        assert_eq!(got.note, Some(Note::Incompatible));
    }

    #[test]
    fn how_long_offline_is_said_in_its_largest_whole_unit() {
        // (age in ms, the note)
        let cases = [
            (None, "Offline"),
            (Some(12_000), "Offline · 12s"),
            (Some(5 * 60_000 + 1), "Offline · 5m"),
            (Some(2 * 3_600_000), "Offline · 2h"),
            (Some(3 * 86_400_000), "Offline · 3d"),
        ];
        for (age_ms, want) in cases {
            assert_eq!(Note::Offline { age_ms }.text(), want, "{age_ms:?}");
        }
    }

    #[test]
    fn only_a_read_only_note_carries_a_lock() {
        assert_eq!(Note::ReadOnly.icon(), Some(Icon::Lock));
        for note in [
            Note::Connecting,
            Note::Reconnecting,
            Note::Offline { age_ms: None },
            Note::SendUnconfirmed,
            Note::Incompatible,
        ] {
            assert_eq!(note.icon(), None, "{note:?}");
        }
    }

    #[test]
    fn the_card_says_in_words_how_the_connection_stands() {
        let words = |note| {
            Standing {
                kind: Kind::Remote,
                mark: Mark::Connected,
                note,
            }
            .words()
        };
        assert_eq!(words(None), "Connected");
        assert_eq!(words(Some(Note::ReadOnly)), "Connected, read only");
        assert_eq!(
            words(Some(Note::Offline { age_ms: Some(1) })),
            "Connection stopped"
        );
    }

    #[test]
    fn a_heading_s_menu_retries_a_work_machine_only_while_the_window_waits_to_try_it_again() {
        assert_eq!(reach(None), Reach::Here);
        assert_eq!(
            reach(Some(&remote(|_| {}))),
            Reach::Machine { retryable: false }
        );
        let waiting = |phase, retryable| {
            reach(Some(&remote(|r| {
                r.phase = phase;
                r.retryable = retryable;
            })))
        };
        assert_eq!(
            waiting(RemotePhase::Error, true),
            Reach::Machine { retryable: true }
        );
        assert_eq!(
            waiting(RemotePhase::Reconnecting, true),
            Reach::Machine { retryable: true }
        );
        assert_eq!(
            waiting(RemotePhase::Error, false),
            Reach::Machine { retryable: false }
        );
    }
}
