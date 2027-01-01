//! What the details panel shows of the work: what the host reads while a
//! window shows it, kept by the session or worktree it was read for, and
//! the changes that bring a window's copy up to date.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tsumugi_model::links::Links;
use tsumugi_model::repository::{Listing, Revision, Spot};
use tsumugi_model::usage::Limit;
use tsumugi_model::{Agent, ConversationStats, Note, Port, Process, TaskUsage};

use crate::work::set;
use crate::{CommandsSight, HostPath, PastSight, PickSight, TreeSight};

/// What a window shows that the host keeps read while it is shown. The host
/// reads nothing for a window that shows nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sight {
    /// Whether this connection can carry out window commands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carries: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ports: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_ports: bool,
    /// The session shown, by its id, whose conversation and processes the
    /// details read.
    pub session: Option<String>,
    /// Whether the details panel is open.
    pub details: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_processes: bool,
    /// Whether the subagents of the session it names are shown without its
    /// overview, whose links then carry nothing else.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subagents: bool,
    /// Whether the panel is showing turn snapshots for the session it names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_snapshots: bool,
    /// The sessions whose conversation is read in the content's windows.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub conversations: BTreeSet<String>,
    /// How many of its last messages are wanted at least of a conversation
    /// named here, by its session; of any other all are. A client that wants
    /// more of one names a larger number. An older host sends all of each.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tails: BTreeMap<String, usize>,
    /// The sessions shown in a console, not as a conversation, whose
    /// questions and permission requests are read for the card above their
    /// prompt; their transcript is not sent.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub questions: BTreeSet<String>,
    /// Whether the details panel is on a sheet that lists the shown
    /// session's entries: its overview, agents or resources. Named for the
    /// overview the sheets were split from, as the wire still calls it.
    pub overview: bool,
    /// The sessions whose suggested prompts the window offers, which the host
    /// reads and makes only for these.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub suggestions: BTreeSet<String>,
    /// The worktree shown and each spot of its repository the panel lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<RepositorySight>,
    /// Linked pull requests in sight and demand from the phone's Overview.
    #[serde(default, skip_serializing_if = "LinkedPullSight::is_empty")]
    pub linked_pulls: LinkedPullSight,
    /// The task whose recorded consumption its details show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_usage: Option<String>,
    /// The account whose usage the panel shows.
    pub usage: Option<Account>,
    /// Whether the details list the environment's agents, with the usage of
    /// every login its profiles keep. Left off the wire when not, so a
    /// sight reads the same to a host that knows nothing of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents: bool,
    /// The machine's resources the window shows while the details are
    /// open, which the host samples; the host's own settings name them for
    /// a window that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<tsumugi_model::config::UsageSettings>,
    /// What the tree lists.
    pub tree: TreeSight,
    /// The conversations the agents kept that are listed, while they are.
    pub past: Option<PastSight>,
    /// What the picker lists, while it is open.
    pub pick: Option<PickSight>,
    /// The worktree in the middle, whose files `@` in the prompt offers.
    pub place: Option<HostPath>,
    /// The agent and the directory whose commands `/` in the prompt offers.
    pub commands: Option<CommandsSight>,
    /// The terminals the window's tabs show, in any of their windows.
    #[serde(with = "crate::wire::wide_set")]
    pub terminals: BTreeSet<u128>,
}

impl Sight {
    /// Every directory whose entries are listed, for the tree or the
    /// picker.
    pub fn listed_dirs(&self) -> BTreeSet<PathBuf> {
        let picked = self.pick.iter().flat_map(|p| p.listed.iter());
        self.tree.listed.iter().chain(picked).cloned().collect()
    }
}

/// Refresh demand from one view for pull requests already linked on this host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPullSight {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pulls: BTreeSet<tsumugi_model::github::PullKey>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overview: bool,
}

impl LinkedPullSight {
    pub fn is_empty(&self) -> bool {
        !self.overview && self.pulls.is_empty()
    }
}

/// An agent's account: the one it is logged in as in a login, the agent's
/// own environment or a folder of a profile's own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Account {
    pub agent: Agent,
    /// The folder of a profile's own the login is kept in; none for the
    /// agent's own environment.
    pub home: Option<PathBuf>,
}

/// A profile whose agent has usage limits, with the account they are of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageProfile {
    pub id: tsumugi_model::profile::ProfileId,
    pub name: String,
    /// The profile a new session starts from when it names none.
    pub default: bool,
    /// The login its limits are of, which `DetailsWork::usage` keeps them by.
    pub account: Account,
    /// Whether its limits are asked of the agent at all.
    pub poll_usage: bool,
    #[serde(default)]
    pub usage_limits: tsumugi_model::usage::ShownLimits,
    /// How its login stands; unknown where it was not probed.
    pub standing: tsumugi_model::profile::LoginStanding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositorySight {
    pub worktree: PathBuf,
    pub spot: Spot,
}

/// What the host read for the details, by what it was read for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DetailsWork {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub estimates: BTreeMap<String, UsageEstimate>,
    /// By the session's id.
    pub sessions: BTreeMap<String, SessionRead>,
    /// By the worktree, one for each spot read.
    pub repositories: BTreeMap<PathBuf, Vec<RepositoryRead>>,
    /// Recorded consumption, by task id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub task_usage: BTreeMap<String, TaskUsage>,
    /// Each account's usage limits.
    #[serde(with = "crate::wire::pairs")]
    pub usage: BTreeMap<Account, Vec<Limit>>,
    /// The accounts whose last ask for their limits failed, so that no
    /// answer is told apart from limits of none.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unavailable: BTreeSet<Account>,
    /// The whole machine's usage.
    pub system: Option<SystemUsage>,
}

/// What was read of one session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRead {
    pub conversation: Option<ConversationRead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<TranscriptRead>,
    /// How full the conversation's context is, as the agent was asked,
    /// for an agent whose transcript does not say.
    pub context: Option<ContextRead>,
    pub links: Option<Links>,
    /// Small copies of the image files among its links, by path; `None`
    /// for a file that cannot be made small here.
    pub thumbs: BTreeMap<String, Option<Arc<str>>>,
    /// What it sent and received through Tsumugi.
    pub notes: Option<Vec<Note>>,
    pub processes: Option<Vec<Process>>,
    /// The TCP ports its processes listen on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<Vec<Port>>,
    /// The journal of what its agent recorded of its work, oldest first.
    pub timeline: Option<Vec<tsumugi_model::timeline::Entry>>,
    /// What the sessions it opened and the tasks it queued come to; none for
    /// a session with nothing below it, and from a host that does not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollup: Option<tsumugi_model::timeline::rollup::Rollup>,
    /// What the permission dialog it waits on asks about; none while it waits
    /// on none, and from a host that does not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<crate::PermissionRequest>,
    /// What the active question asks, while the host can identify it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<crate::QuestionRead>,
    /// The prompts suggested for what the user says next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<SuggestionsRead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_snapshots: Option<TurnSnapshotsRead>,
    /// The ended sessions a client may link, by the codes its conversation
    /// quotes; empty from a host that does not tell.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ended_codes: BTreeSet<tsumugi_model::SessionCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnSnapshotsRead {
    pub worktree: PathBuf,
    pub snapshots: Vec<TurnSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnSnapshot {
    pub number: u64,
    pub kind: TurnSnapshotKind,
    pub commit: String,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnSnapshotKind {
    Start,
    Turn,
    BeforeRewind,
}

/// The prompts suggested for the turn of a conversation that last ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionsRead {
    /// The conversation they are of.
    pub conversation: String,
    /// How many messages the conversation held when the turn ended, which
    /// tells the turn they are of.
    pub turn: usize,
    /// The prompt the agent itself suggests, as it shows it in its input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
    /// The prompts a model made, best first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<String>,
}

/// What a conversation says of itself, with the conversation's id, which
/// changes when the session goes on in another conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationRead {
    pub id: String,
    pub stats: ConversationStats,
    /// What waits for the session to take it in, as in
    /// [`TranscriptRead::queued`], for a window that reads no transcript.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<String>,
    /// Parallel to queued. Only prompts held by the host have an id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued_ids: Vec<Option<u64>>,
}

/// The human conversation, kept with the provider's id so a resumed or
/// cleared conversation cannot show the one it replaced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptRead {
    pub id: String,
    /// How many messages come before the first of `messages` and were left
    /// out, for a client that wants only the last ones
    /// ([`crate::Sight::tails`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub before: usize,
    pub messages: Vec<tsumugi_model::conversation::Message>,
    /// User attachments and local images in replies on the work host.
    /// Left out when there are none, which is all an older
    /// reader knows of a conversation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<MessagePictures>,
    /// What the user typed that waits in the agent's queue, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<String>,
    /// Parallel to queued. Only prompts held by the host have an id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued_ids: Vec<Option<u64>>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl TranscriptRead {
    /// How many messages the conversation has, the ones left out counted.
    pub fn total(&self) -> usize {
        self.before + self.messages.len()
    }

    /// The place to cut a conversation at to keep about its last `tail`
    /// messages: where a turn begins, when one begins not far before.
    pub fn tail_from(&self, tail: usize) -> usize {
        let from = self.messages.len().saturating_sub(tail);
        let starts = |m: &tsumugi_model::conversation::Message| {
            m.role == tsumugi_model::conversation::Role::User && m.tool.is_none()
        };
        let turn = (from.saturating_sub(tail)..=from)
            .rev()
            .find(|&at| self.messages.get(at).is_some_and(starts));
        self.before + turn.unwrap_or(from)
    }

    /// The conversation with what comes before the place `from` left out.
    pub fn since(&self, from: usize) -> Self {
        let from = from.clamp(self.before, self.total());
        let cut = from - self.before;
        let pictures = self
            .pictures
            .iter()
            .filter(|p| p.message >= cut)
            .map(|p| MessagePictures {
                message: p.message - cut,
                ..p.clone()
            })
            .collect();
        Self {
            id: self.id.clone(),
            before: from,
            messages: self.messages[cut..].to_vec(),
            pictures,
            queued: self.queued.clone(),
            queued_ids: self.queued_ids.clone(),
        }
    }
}

/// The pictures one message carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePictures {
    /// The message's place among the messages.
    pub message: usize,
    /// The image files, on the work machine.
    pub paths: Vec<std::path::PathBuf>,
    /// Opaque file versions by path, absent on older hosts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stamps: BTreeMap<PathBuf, u64>,
}

impl MessagePictures {
    pub fn keys(&self) -> impl Iterator<Item = (&PathBuf, Option<u64>)> {
        self.paths
            .iter()
            .map(|path| (path, self.stamps.get(path).copied()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRead {
    /// The conversation it was asked of.
    pub conversation: String,
    /// The tokens it holds and the most it can.
    pub context: (u64, u64),
}

/// What was read of a repository for a spot of the panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryRead {
    pub spot: Spot,
    /// What the spot lists, or why it could not be read.
    pub listing: Result<Listing, String>,
    /// The revision whose files it lists.
    pub revision: Option<Revision>,
}

/// The whole machine's usage, each in percent with a note on what it is of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemUsage {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub memory: Option<f32>,
    pub storage: Option<f32>,
    pub cpu_note: String,
    pub gpu_note: String,
    pub memory_note: String,
    pub storage_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_processes: Option<HostProcessUsage>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HostProcessUsage {
    /// None while at least one session is active.
    pub idle_secs: Option<u64>,
    pub idle_warning: bool,
    /// All children reaped since startup, where the OS reports it.
    pub cpu_us: Option<u64>,
    pub counts: Vec<ProcessCount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessCount {
    pub kind: String,
    pub recent: u64,
    pub total: u64,
}

/// One change to what the host read for the details. Each names the session,
/// worktree or agent it was read for and carries only what changed of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DetailsChange {
    Transcript {
        session: String,
        transcript: TranscriptRead,
    },
    /// What was added to the transcript of `session`, which a window that
    /// holds the conversation `id` is sent in place of all of it: its first
    /// `keep` messages stand, `messages` come after them, and the pictures
    /// and the queue are as told. A window that holds another conversation,
    /// or fewer than `keep` messages, cannot take it in.
    TranscriptAppend {
        session: String,
        id: String,
        keep: usize,
        messages: Vec<tsumugi_model::conversation::Message>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<MessagePictures>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        queued: Vec<String>,
        /// Parallel to queued. Only prompts held by the host have an id.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        queued_ids: Vec<Option<u64>>,
    },
    Conversation {
        session: String,
        conversation: ConversationRead,
    },
    Context {
        session: String,
        context: ContextRead,
    },
    Links {
        session: String,
        links: Links,
    },
    Thumbs {
        session: String,
        thumbs: BTreeMap<String, Option<Arc<str>>>,
    },
    Notes {
        session: String,
        notes: Vec<Note>,
    },
    Processes {
        session: String,
        processes: Vec<Process>,
    },
    Ports {
        session: String,
        ports: Vec<Port>,
    },
    Timeline {
        session: String,
        entries: Vec<tsumugi_model::timeline::Entry>,
    },
    /// What is below `session` as its timeline rolls it up; none once
    /// nothing is. Told only to a window that speaks
    /// [`crate::TIMELINE_ROLLUP`].
    TimelineRollup {
        session: String,
        rollup: Option<tsumugi_model::timeline::rollup::Rollup>,
    },
    /// What the permission dialog `session` waits on asks about; none once it
    /// waits on none. Told only to a window that speaks
    /// [`crate::PERMISSION_ANSWER`].
    Permission {
        session: String,
        request: Option<crate::PermissionRequest>,
    },
    /// What `session` asks, told only to clients that speak
    /// [`crate::QUESTION_DETAILS`].
    Question {
        session: String,
        question: Option<crate::QuestionRead>,
    },
    /// What is suggested for `session`'s next prompt; none once it is not.
    Suggestions {
        session: String,
        suggestions: Option<SuggestionsRead>,
    },
    TurnSnapshots {
        session: String,
        read: Option<TurnSnapshotsRead>,
    },
    /// The ended sessions among those whose code the conversation of
    /// `session` quotes. Told only to a window that speaks
    /// [`crate::ENDED_SESSIONS`].
    EndedCodes {
        session: String,
        codes: BTreeSet<tsumugi_model::SessionCode>,
    },
    /// Recorded consumption of a task, or none when it leaves sight.
    TaskUsage {
        task: String,
        usage: Option<TaskUsage>,
    },
    /// The host no longer reads `session`; what it read is gone.
    SessionLeft {
        session: String,
    },
    Repository {
        worktree: PathBuf,
        read: RepositoryRead,
    },
    /// The host no longer reads `spot` of the repository at `worktree`.
    RepositoryLeft {
        worktree: PathBuf,
        spot: Spot,
    },
    UsageEstimate {
        profile: String,
        estimate: Option<UsageEstimate>,
    },
    Usage {
        account: Account,
        limits: Vec<Limit>,
    },
    /// The host asked for `account`'s limits and got no answer.
    UsageUnavailable {
        account: Account,
    },
    System {
        usage: SystemUsage,
    },
}

impl DetailsWork {
    /// The details with `change` made; whether that changed them.
    pub fn apply(&mut self, change: DetailsChange) -> bool {
        match change {
            DetailsChange::Transcript {
                session,
                transcript,
            } => set(&mut self.session(session).transcript, Some(transcript)),
            DetailsChange::TranscriptAppend {
                session,
                id,
                keep,
                messages,
                pictures,
                queued,
                queued_ids,
            } => {
                let Some(held) = self
                    .sessions
                    .get_mut(&session)
                    .and_then(|read| read.transcript.as_mut())
                    .filter(|held| held.id == id && held.messages.len() >= keep)
                else {
                    return false;
                };
                let changed = held.messages[keep..] != messages[..]
                    || held.pictures != pictures
                    || held.queued != queued
                    || held.queued_ids != queued_ids;
                held.messages.truncate(keep);
                held.messages.extend(messages);
                held.pictures = pictures;
                held.queued = queued;
                held.queued_ids = queued_ids;
                changed
            }
            DetailsChange::TaskUsage { task, usage } => match usage {
                Some(usage) if self.task_usage.get(&task) == Some(&usage) => false,
                Some(usage) => {
                    self.task_usage.insert(task, usage);
                    true
                }
                None => self.task_usage.remove(&task).is_some(),
            },
            DetailsChange::Conversation {
                session,
                conversation,
            } => set(&mut self.session(session).conversation, Some(conversation)),
            DetailsChange::Context { session, context } => {
                set(&mut self.session(session).context, Some(context))
            }
            DetailsChange::Links { session, links } => {
                set(&mut self.session(session).links, Some(links))
            }
            DetailsChange::Thumbs { session, thumbs } => {
                set(&mut self.session(session).thumbs, thumbs)
            }
            DetailsChange::Notes { session, notes } => {
                set(&mut self.session(session).notes, Some(notes))
            }
            DetailsChange::Processes { session, processes } => {
                set(&mut self.session(session).processes, Some(processes))
            }
            DetailsChange::Ports { session, ports } => {
                set(&mut self.session(session).ports, Some(ports))
            }
            DetailsChange::Timeline { session, entries } => {
                set(&mut self.session(session).timeline, Some(entries))
            }
            DetailsChange::TimelineRollup { session, rollup } => {
                set(&mut self.session(session).rollup, rollup)
            }
            DetailsChange::Question { session, question } => {
                set(&mut self.session(session).question, question)
            }
            DetailsChange::Permission { session, request } => {
                set(&mut self.session(session).permission, request)
            }
            DetailsChange::Suggestions {
                session,
                suggestions,
            } => set(&mut self.session(session).suggestions, suggestions),
            DetailsChange::TurnSnapshots { session, read } => set(
                &mut self.sessions.entry(session).or_default().turn_snapshots,
                read,
            ),
            DetailsChange::EndedCodes { session, codes } => {
                set(&mut self.session(session).ended_codes, codes)
            }
            DetailsChange::SessionLeft { session } => self.sessions.remove(&session).is_some(),
            DetailsChange::Repository { worktree, read } => {
                let reads = self.repositories.entry(worktree).or_default();
                match reads.iter_mut().find(|r| r.spot == read.spot) {
                    Some(had) => set(had, read),
                    None => {
                        reads.push(read);
                        true
                    }
                }
            }
            DetailsChange::RepositoryLeft { worktree, spot } => {
                let Some(reads) = self.repositories.get_mut(&worktree) else {
                    return false;
                };
                let had = reads.len();
                reads.retain(|r| r.spot != spot);
                let changed = reads.len() != had;
                if reads.is_empty() {
                    self.repositories.remove(&worktree);
                }
                changed
            }
            DetailsChange::UsageEstimate { profile, estimate } => match estimate {
                Some(e) => self.estimates.insert(profile, e.clone()) != Some(e),
                None => self.estimates.remove(&profile).is_some(),
            },
            DetailsChange::Usage { account, limits } => {
                let was_unavailable = self.unavailable.remove(&account);
                self.usage.insert(account, limits.clone()) != Some(limits) || was_unavailable
            }
            DetailsChange::UsageUnavailable { account } => self.unavailable.insert(account),
            DetailsChange::System { usage } => set(&mut self.system, Some(usage)),
        }
    }

    /// What was read of `spot` of the repository at `worktree`.
    pub fn repository(&self, worktree: &std::path::Path, spot: &Spot) -> Option<&RepositoryRead> {
        self.repositories
            .get(worktree)?
            .iter()
            .find(|r| r.spot == *spot)
    }

    fn session(&mut self, id: String) -> &mut SessionRead {
        self.sessions.entry(id).or_default()
    }
}

#[test]
fn a_usage_estimate_is_one_line_with_the_model_and_effort() {
    let estimate = UsageEstimate {
        model: "astra".into(),
        effort: Some("medium".into()),
        cost: 23.,
        left: 2,
        resets_ms: Some(100),
    };
    assert_eq!(
        estimate.line(99).as_deref(),
        Some("~23%/run · ~2 left (astra medium)")
    );
    assert_eq!(estimate.line(100), None);
}

/// A typical run of one profile, for the window and phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEstimate {
    pub model: String,
    pub effort: Option<String>,
    pub cost: f64,
    pub left: i64,
    pub resets_ms: Option<u64>,
}
impl UsageEstimate {
    pub fn line(&self, now_ms: u64) -> Option<String> {
        if self.resets_ms.is_some_and(|t| t <= now_ms) {
            return None;
        }
        let effort = self
            .effort
            .as_deref()
            .map(|e| format!(" {e}"))
            .unwrap_or_default();
        Some(format!(
            "~{:.0}%/run · ~{} left ({}{effort})",
            self.cost, self.left, self.model
        ))
    }
}

#[cfg(test)]
mod tests {
    use tsumugi_model::repository::Rev;

    use super::*;

    fn conversation(id: &str, turns: u64) -> ConversationRead {
        ConversationRead {
            id: id.into(),
            stats: ConversationStats {
                user_turns: turns,
                ..Default::default()
            },
            queued: Vec::new(),
            queued_ids: vec![],
        }
    }

    #[test]
    fn transcript_updates_replace_the_conversation_and_round_trip() {
        let mut work = DetailsWork::default();
        let read = TranscriptRead {
            id: "first".into(),
            messages: vec![tsumugi_model::conversation::Message {
                role: tsumugi_model::conversation::Role::User,
                text: "Hello".into(),
                at_ms: Some(1),
                thinking: false,
                incoming: None,
                turn_error: false,
                narration: false,
                tool: None,
            }],
            ..Default::default()
        };
        let change = DetailsChange::Transcript {
            session: "a".into(),
            transcript: read.clone(),
        };
        let decoded = serde_json::from_str(&serde_json::to_string(&change).unwrap()).unwrap();
        assert!(work.apply(decoded));
        assert_eq!(work.sessions["a"].transcript.as_ref(), Some(&read));
        assert!(!work.apply(change));
        work.apply(DetailsChange::Transcript {
            session: "a".into(),
            transcript: TranscriptRead {
                id: "second".into(),
                ..Default::default()
            },
        });
        assert!(
            work.sessions["a"]
                .transcript
                .as_ref()
                .unwrap()
                .messages
                .is_empty()
        );
    }

    fn said(text: &str) -> tsumugi_model::conversation::Message {
        tsumugi_model::conversation::Message {
            role: tsumugi_model::conversation::Role::Assistant,
            text: text.into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        }
    }

    fn append(id: &str, keep: usize, texts: &[&str]) -> DetailsChange {
        DetailsChange::TranscriptAppend {
            session: "a".into(),
            id: id.into(),
            keep,
            messages: texts.iter().map(|t| said(t)).collect(),
            pictures: Vec::new(),
            queued: Vec::new(),
            queued_ids: vec![],
        }
    }

    fn held(work: &DetailsWork) -> Vec<&str> {
        work.sessions["a"]
            .transcript
            .as_ref()
            .unwrap()
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect()
    }

    #[test]
    fn a_transcript_append_goes_on_from_the_messages_it_keeps() {
        let mut work = DetailsWork::default();
        work.apply(DetailsChange::Transcript {
            session: "a".into(),
            transcript: TranscriptRead {
                id: "c".into(),
                messages: vec![said("one"), said("two"), said("three")],
                ..Default::default()
            },
        });

        assert!(work.apply(append("c", 3, &["four"])));
        assert_eq!(held(&work), ["one", "two", "three", "four"]);

        // One of the messages kept was changed after it was sent: what
        // follows it is told again.
        assert!(work.apply(append("c", 2, &["THREE", "four"])));
        assert_eq!(held(&work), ["one", "two", "THREE", "four"]);

        assert!(!work.apply(append("c", 2, &["THREE", "four"])), "no change");
        assert!(work.apply(DetailsChange::TranscriptAppend {
            session: "a".into(),
            id: "c".into(),
            keep: 4,
            messages: vec![],
            pictures: vec![],
            queued: vec!["next".into()],
            queued_ids: vec![Some(1)],
        }));
        assert_eq!(
            work.sessions["a"].transcript.as_ref().unwrap().queued,
            ["next"]
        );
    }

    #[test]
    fn a_transcript_append_that_does_not_follow_on_from_what_is_held_is_not_taken_in() {
        let mut work = DetailsWork::default();
        assert!(!work.apply(append("c", 0, &["one"])), "nothing is held");
        work.apply(DetailsChange::Transcript {
            session: "a".into(),
            transcript: TranscriptRead {
                id: "c".into(),
                messages: vec![said("one")],
                ..Default::default()
            },
        });
        assert!(
            !work.apply(append("other", 1, &["two"])),
            "another conversation"
        );
        assert!(
            !work.apply(append("c", 2, &["three"])),
            "more kept than held"
        );
        assert_eq!(held(&work), ["one"]);
    }

    #[test]
    fn a_picture_stamp_alone_updates_the_transcript() {
        let mut picture: MessagePictures =
            serde_json::from_str(r#"{"message":0,"paths":["s.png"]}"#).unwrap();
        assert!(picture.stamps.is_empty());
        let mut work = DetailsWork::default();
        work.apply(DetailsChange::Transcript {
            session: "a".into(),
            transcript: TranscriptRead {
                id: "c".into(),
                messages: vec![said("one")],
                pictures: vec![picture.clone()],
                ..Default::default()
            },
        });
        picture.stamps.insert("s.png".into(), 42);
        let mut change = append("c", 1, &[]);
        if let DetailsChange::TranscriptAppend { pictures, .. } = &mut change {
            pictures.push(picture);
        }
        assert!(work.apply(change.clone()));
        assert!(!work.apply(change));
    }

    #[test]
    fn a_transcript_without_pictures_or_a_queue_is_written_as_an_older_reader_knows_it() {
        let plain = TranscriptRead {
            id: "first".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            serde_json::json!({"id": "first", "messages": []})
        );
        // And a transcript an older host wrote reads as one with neither.
        let read: TranscriptRead = serde_json::from_str(r#"{"id":"first","messages":[]}"#).unwrap();
        assert_eq!(read, plain);
        let with = TranscriptRead {
            pictures: vec![MessagePictures {
                stamps: Default::default(),
                message: 2,
                paths: vec!["/p/a.png".into()],
            }],
            queued: vec!["next".into()],
            queued_ids: vec![Some(1)],
            ..plain
        };
        let back: TranscriptRead =
            serde_json::from_str(&serde_json::to_string(&with).unwrap()).unwrap();
        assert_eq!(back, with);
    }

    #[test]
    fn side_chat_ids_round_trip_and_default_on_older_hosts() {
        let mut work = DetailsWork::default();
        for id in [1, 2] {
            let mut change = append("c", 0, &[]);
            if let DetailsChange::TranscriptAppend {
                queued, queued_ids, ..
            } = &mut change
            {
                *queued = vec!["same".into()];
                *queued_ids = vec![Some(id)];
            }
            let mut wire = serde_json::to_value(&change).unwrap();
            assert_eq!(
                serde_json::from_value::<DetailsChange>(wire.clone()).unwrap(),
                change
            );
            wire.as_object_mut().unwrap().remove("queued_ids");
            assert!(
                matches!(serde_json::from_value::<DetailsChange>(wire).unwrap(), DetailsChange::TranscriptAppend { queued_ids, .. } if queued_ids.is_empty())
            );
            if id == 1 {
                work.apply(DetailsChange::Transcript {
                    session: "a".into(),
                    transcript: TranscriptRead {
                        id: "c".into(),
                        ..Default::default()
                    },
                });
            }
            assert!(work.apply(change));
        }
        let mut read = conversation("c", 1);
        read.queued = vec!["native".into(), "host".into()];
        read.queued_ids = vec![None, Some(2)];
        let mut wire = serde_json::to_value(&read).unwrap();
        assert_eq!(
            serde_json::from_value::<ConversationRead>(wire.clone()).unwrap(),
            read
        );
        wire.as_object_mut().unwrap().remove("queued_ids");
        assert!(
            serde_json::from_value::<ConversationRead>(wire)
                .unwrap()
                .queued_ids
                .is_empty()
        );
    }

    #[test]
    fn a_change_replaces_what_it_names_and_leaves_the_rest() {
        let mut work = DetailsWork::default();
        work.apply(DetailsChange::Conversation {
            session: "a".into(),
            conversation: conversation("c1", 1),
        });
        work.apply(DetailsChange::Notes {
            session: "a".into(),
            notes: Vec::new(),
        });
        work.apply(DetailsChange::Conversation {
            session: "a".into(),
            conversation: conversation("c1", 2),
        });
        work.apply(DetailsChange::Processes {
            session: "b".into(),
            processes: Vec::new(),
        });
        work.apply(DetailsChange::Ports {
            session: "b".into(),
            ports: Vec::new(),
        });
        let a = &work.sessions["a"];
        assert_eq!(a.conversation, Some(conversation("c1", 2)));
        assert_eq!(a.notes, Some(Vec::new()));
        assert_eq!(a.links, None);
        assert_eq!(work.sessions["b"].processes, Some(Vec::new()));
        assert_eq!(work.sessions["b"].ports, Some(Vec::new()));
    }

    #[test]
    fn a_sight_that_lists_no_agents_reads_alike_on_either_side_of_the_field() {
        let without = serde_json::to_value(Sight::default()).unwrap();
        assert!(without.get("agents").is_none());
        let older: Sight = serde_json::from_value(without).unwrap();
        assert!(!older.agents);
        let listing = Sight {
            agents: true,
            ..Sight::default()
        };
        let sent = serde_json::to_value(&listing).unwrap();
        assert_eq!(sent["agents"], serde_json::Value::Bool(true));
        assert_eq!(serde_json::from_value::<Sight>(sent).unwrap(), listing);
    }

    #[test]
    fn a_change_says_whether_it_changed_anything() {
        let mut work = DetailsWork::default();
        let links = || DetailsChange::Links {
            session: "a".into(),
            links: Links::default(),
        };
        let left = || DetailsChange::SessionLeft {
            session: "a".into(),
        };
        assert!(work.apply(links()));
        assert!(!work.apply(links()));
        assert!(work.apply(left()));
        assert!(!work.apply(left()));
        let usage = || DetailsChange::Usage {
            account: Account {
                agent: Agent::Claude,
                home: None,
            },
            limits: Vec::new(),
        };
        assert!(work.apply(usage()));
        assert!(!work.apply(usage()));
    }

    #[test]
    fn an_account_whose_ask_failed_is_told_apart_until_its_limits_arrive() {
        let mut work = DetailsWork::default();
        let account = Account {
            agent: Agent::Claude,
            home: None,
        };
        let failed = || DetailsChange::UsageUnavailable {
            account: account.clone(),
        };
        assert!(work.apply(failed()));
        assert!(!work.apply(failed()));
        assert!(work.unavailable.contains(&account));
        assert!(work.apply(DetailsChange::Usage {
            account: account.clone(),
            limits: Vec::new(),
        }));
        assert!(!work.unavailable.contains(&account));
    }

    #[test]
    fn what_the_host_left_is_dropped_whole() {
        let mut work = DetailsWork::default();
        let read = |spot| RepositoryRead {
            spot,
            listing: Ok(Listing::Files(Vec::new())),
            revision: None,
        };
        let files = Spot::Files(Rev::WorkingCopy);
        work.apply(DetailsChange::Repository {
            worktree: "/w".into(),
            read: read(files.clone()),
        });
        work.apply(DetailsChange::Repository {
            worktree: "/v".into(),
            read: read(files.clone()),
        });
        work.apply(DetailsChange::Links {
            session: "a".into(),
            links: Links::default(),
        });
        work.apply(DetailsChange::RepositoryLeft {
            worktree: "/w".into(),
            spot: files.clone(),
        });
        work.apply(DetailsChange::SessionLeft {
            session: "a".into(),
        });
        assert_eq!(
            work.repositories.keys().collect::<Vec<_>>(),
            [&PathBuf::from("/v")]
        );
        assert!(work.sessions.is_empty());
    }

    #[test]
    fn each_spot_of_a_repository_is_kept_and_left_on_its_own() {
        let mut work = DetailsWork::default();
        let read = |spot, files: usize| RepositoryRead {
            spot,
            listing: Ok(Listing::Files(vec![
                tsumugi_model::repository::Change {
                    status: "M ".into(),
                    path: "a".into(),
                    from: None
                };
                files
            ])),
            revision: None,
        };
        let (files, log) = (Spot::Files(Rev::WorkingCopy), Spot::Log);
        let w = PathBuf::from("/w");
        let repository = |read| DetailsChange::Repository {
            worktree: w.clone(),
            read,
        };
        assert!(work.apply(repository(read(files.clone(), 1))));
        assert!(work.apply(repository(read(log.clone(), 0))));
        assert!(!work.apply(repository(read(log.clone(), 0))));
        assert!(work.apply(repository(read(files.clone(), 2))));
        assert_eq!(work.repository(&w, &files), Some(&read(files.clone(), 2)));
        assert!(work.apply(DetailsChange::RepositoryLeft {
            worktree: w.clone(),
            spot: log.clone(),
        }));
        assert_eq!(work.repository(&w, &log), None);
        assert!(work.repository(&w, &files).is_some());
    }

    #[test]
    fn suggestions_are_kept_by_session_and_replaced_or_cleared_as_they_change() {
        let mut work = DetailsWork::default();
        let read = |own: &str| SuggestionsRead {
            conversation: "c".into(),
            turn: 4,
            own: Some(own.into()),
            generated: vec!["Run the tests".into()],
        };
        let set = |suggestions| DetailsChange::Suggestions {
            session: "s".into(),
            suggestions,
        };
        assert!(work.apply(set(Some(read("Commit it")))));
        assert!(!work.apply(set(Some(read("Commit it")))));
        assert!(work.apply(set(Some(read("Push it")))));
        assert_eq!(
            work.sessions["s"]
                .suggestions
                .as_ref()
                .unwrap()
                .own
                .as_deref(),
            Some("Push it")
        );
        assert!(work.apply(set(None)));
        assert!(work.sessions["s"].suggestions.is_none());
    }

    #[test]
    fn a_rollup_is_kept_by_session_and_replaced_or_cleared_as_it_changes() {
        use tsumugi_model::timeline::rollup::{Kind, Node, Rollup, Standing, Summary};
        let mut work = DetailsWork::default();
        let node = |standing| Node {
            kind: Kind::Task,
            id: "i".into(),
            title: "t".into(),
            standing,
            progress: None,
            session: None,
            record: None,
            code: None,
            started_ms: None,
            ended_ms: None,
            entries: Vec::new(),
            children: Vec::new(),
            cut: 0,
        };
        let set = |standing: Option<Standing>| DetailsChange::TimelineRollup {
            session: "s".into(),
            rollup: standing.map(|standing| Rollup {
                summary: Summary::default(),
                nodes: vec![node(standing)],
                cut: 0,
            }),
        };
        assert!(work.apply(set(Some(Standing::Waiting))));
        assert!(!work.apply(set(Some(Standing::Waiting))));
        assert!(work.apply(set(Some(Standing::Running))));
        assert_eq!(
            work.sessions["s"].rollup.as_ref().unwrap().nodes[0].standing,
            Standing::Running
        );
        assert!(work.apply(set(None)));
        assert!(work.sessions["s"].rollup.is_none());
    }

    fn request(id: u64) -> crate::PermissionRequest {
        crate::PermissionRequest {
            id,
            tool: "Bash".into(),
            target: "ls".into(),
            text: String::new(),
            offers_session: true,
            dangerous: false,
        }
    }

    #[test]
    fn a_permission_request_is_kept_by_session_and_replaced_or_cleared_as_it_changes() {
        let mut work = DetailsWork::default();
        let set = |request| DetailsChange::Permission {
            session: "s".into(),
            request,
        };
        assert!(work.apply(set(Some(request(1)))));
        assert!(!work.apply(set(Some(request(1)))));
        assert!(work.apply(set(Some(request(2)))));
        assert_eq!(work.sessions["s"].permission.as_ref().unwrap().id, 2);
        assert!(work.apply(set(None)));
        assert!(work.sessions["s"].permission.is_none());
    }

    #[test]
    fn what_was_read_of_a_session_before_permission_requests_existed_still_reads_and_has_none() {
        let read: SessionRead = serde_json::from_str(r#"{"conversation":null,"context":null,"links":null,"thumbs":{},"notes":null,"processes":null,"timeline":[]}"#).unwrap();
        assert!(read.permission.is_none());
        assert!(!serde_json::to_string(&read).unwrap().contains("permission"));
    }

    #[test]
    fn what_was_read_of_a_session_before_the_rollup_existed_still_reads_and_has_none() {
        let read: SessionRead = serde_json::from_str(r#"{"conversation":null,"context":null,"links":null,"thumbs":{},"notes":null,"processes":null,"timeline":[]}"#).unwrap();
        assert!(read.rollup.is_none());
        assert!(!serde_json::to_string(&read).unwrap().contains("rollup"));
    }

    #[test]
    fn what_was_read_of_a_session_before_question_details_still_reads_and_has_none() {
        let read: SessionRead = serde_json::from_str(r#"{"conversation":null,"context":null,"links":null,"thumbs":{},"notes":null,"processes":null,"timeline":[]}"#).unwrap();
        assert!(read.question.is_none());
        assert!(!serde_json::to_string(&read).unwrap().contains("question"));
    }

    #[test]
    fn an_active_question_is_kept_by_session_and_replaced_or_cleared_as_it_changes() {
        use crate::{ChoiceOption, ChoiceQuestion, QuestionRead};
        let ask = |wait, label: &str| QuestionRead {
            wait,
            questions: vec![ChoiceQuestion {
                header: "Route".into(),
                text: "Which way?".into(),
                options: vec![ChoiceOption {
                    label: label.into(),
                    about: String::new(),
                }],
                multiple: false,
                allows_own: false,
            }],
            secrets: Vec::new(),
        };
        let mut work = DetailsWork::default();
        let set = |question| DetailsChange::Question {
            session: "s".into(),
            question,
        };
        assert!(work.apply(set(Some(ask(1, "Fast")))));
        assert!(!work.apply(set(Some(ask(1, "Fast")))));
        assert!(work.apply(set(Some(ask(2, "Fast")))));
        assert!(work.apply(set(Some(ask(2, "Slow")))));
        assert_eq!(work.sessions["s"].question.as_ref().unwrap().wait, 2);
        let json = serde_json::to_string(&work.sessions["s"]).unwrap();
        let back: SessionRead = serde_json::from_str(&json).unwrap();
        assert_eq!(back.question, work.sessions["s"].question);
        assert!(work.apply(set(None)));
        assert!(work.sessions["s"].question.is_none());
    }
}

#[test]
fn a_port_subscription_round_trips() {
    let mut wire = serde_json::to_value(Sight::default()).unwrap();
    assert!(wire.get("ports").is_none());
    assert!(wire.get("all_ports").is_none());
    wire["all_ports"] = true.into();
    wire["ports"] = true.into();
    let sight: Sight = serde_json::from_value(wire).unwrap();
    assert!(sight.ports && sight.all_ports);
    assert_eq!(serde_json::to_value(sight).unwrap()["ports"], true);
}
