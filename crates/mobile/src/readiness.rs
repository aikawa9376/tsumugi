//! Merge readiness as the phone shows it: the work host's judgement told as
//! flat records, and the rules of when a reading may be called current.
//!
//! Nothing here judges a check. The rows, tones and counts are the host's;
//! what is decided here is only whether a reading may be presented as the
//! state of the work now, so that Kotlin never derives a verdict.

use std::sync::Mutex;

use tsumugi_model::repository::Rev;
use tsumugi_protocol::{
    MobileCheck, MobileCheckKind, MobileLink, MobileReadiness, MobileReadinessTarget, MobileSource,
    MobileTaskWorktree, MobileTone,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessTone {
    Blocker,
    Warning,
    /// Still running or queued: not ready, with nothing to do. The app draws
    /// it as work in progress.
    Pending,
    Okay,
}

impl ReadinessTone {
    /// The tone of a check or a summary the host told: a pending one arrives
    /// as a warning with `pending` set, for apps that do not know the field.
    fn told(tone: MobileTone, pending: bool) -> Self {
        match tone {
            MobileTone::Blocker => Self::Blocker,
            MobileTone::Warning if pending => Self::Pending,
            MobileTone::Warning => Self::Warning,
            MobileTone::Okay => Self::Okay,
        }
    }
}

/// What a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessTarget {
    Worktree,
    TaskFolder,
}

/// What a check is about, the same on every client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessKind {
    WorkingCopy,
    Conflicts,
    Base,
    Gate,
    GithubChecks,
    LocalReview,
    GithubReview,
    TaskWorktrees,
    Overlap,
}

/// What the work host could read of a check's facts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessSource {
    Read,
    /// The repository does not use it, as one with no gate.
    NotConfigured,
    /// It does not apply to this path.
    NotApplicable,
    Unavailable {
        reason: String,
    },
}

/// A change of the local review, as the work host names it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessRev {
    WorkingCopy,
    Commit { id: String },
    Branch { base: String },
    Base { base: String },
    Range { from: String, to: String },
}

impl From<Rev> for ReadinessRev {
    fn from(rev: Rev) -> Self {
        match rev {
            Rev::WorkingCopy => Self::WorkingCopy,
            Rev::Commit(id) => Self::Commit { id },
            Rev::Branch(base) => Self::Branch { base },
            Rev::Base(base) => Self::Base { base },
            Rev::Range(from, to) => Self::Range { from, to },
        }
    }
}

/// Where a check can be opened.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessLink {
    PullRequest {
        url: String,
    },
    CheckLog {
        name: String,
        url: String,
    },
    ReviewThreads {
        url: String,
    },
    /// The change to open in the phone's Review; none names the working copy.
    LocalReview {
        rev: Option<ReadinessRev>,
    },
    /// A worktree of the task, whose readiness is asked for by its path.
    TaskWorktree {
        path: String,
    },
}

impl From<MobileLink> for ReadinessLink {
    fn from(link: MobileLink) -> Self {
        match link {
            MobileLink::PullRequest { url } => Self::PullRequest { url },
            MobileLink::CheckLog { name, url } => Self::CheckLog { name, url },
            MobileLink::ReviewThreads { url } => Self::ReviewThreads { url },
            MobileLink::LocalReview { rev } => Self::LocalReview {
                rev: rev.map(Into::into),
            },
            MobileLink::TaskWorktree { path } => Self::TaskWorktree {
                path: path.to_string_lossy().into_owned(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadinessCheck {
    pub kind: ReadinessKind,
    pub label: String,
    pub text: String,
    /// None unless the check was read: a check that was not is not a passed
    /// one. In a reading that is not current, no check is `Okay` either.
    pub tone: Option<ReadinessTone>,
    pub source: ReadinessSource,
    pub links: Vec<ReadinessLink>,
    /// Why the addresses of this check could not be read, when they could not.
    pub links_unreadable: Option<String>,
    /// The run's output is kept in a terminal of the desktop.
    pub log_on_desktop: bool,
}

impl From<MobileCheck> for ReadinessCheck {
    fn from(check: MobileCheck) -> Self {
        let read = check.source == MobileSource::Read;
        Self {
            kind: match check.kind {
                MobileCheckKind::WorkingCopy => ReadinessKind::WorkingCopy,
                MobileCheckKind::Conflicts => ReadinessKind::Conflicts,
                MobileCheckKind::Base => ReadinessKind::Base,
                MobileCheckKind::Gate => ReadinessKind::Gate,
                MobileCheckKind::GithubChecks => ReadinessKind::GithubChecks,
                MobileCheckKind::LocalReview => ReadinessKind::LocalReview,
                MobileCheckKind::GithubReview => ReadinessKind::GithubReview,
                MobileCheckKind::TaskWorktrees => ReadinessKind::TaskWorktrees,
                MobileCheckKind::Overlap => ReadinessKind::Overlap,
            },
            label: check.label,
            text: check.text,
            // Only a read check passes or fails; the host says so too, and a
            // tone it should not have sent is not trusted.
            tone: check
                .tone
                .filter(|_| read)
                .map(|tone| ReadinessTone::told(tone, check.pending)),
            source: match check.source {
                MobileSource::Read => ReadinessSource::Read,
                MobileSource::NotConfigured => ReadinessSource::NotConfigured,
                MobileSource::NotApplicable => ReadinessSource::NotApplicable,
                MobileSource::Unavailable { reason } => ReadinessSource::Unavailable { reason },
            },
            links: check.links.into_iter().map(Into::into).collect(),
            links_unreadable: check.links_unreadable,
            log_on_desktop: check.log_on_desktop,
        }
    }
}

/// A worktree of a task, whether or not it has commits to merge.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadinessWorktree {
    pub path: String,
    pub repository: String,
    pub repository_name: String,
    pub branch: Option<String>,
    /// Commits ahead of its base; none when it could not be compared.
    pub ahead: Option<u32>,
    pub unmerged: bool,
}

impl From<MobileTaskWorktree> for ReadinessWorktree {
    fn from(worktree: MobileTaskWorktree) -> Self {
        Self {
            path: worktree.path.to_string_lossy().into_owned(),
            repository: worktree.repository.to_string_lossy().into_owned(),
            repository_name: worktree.repository_name,
            branch: worktree.branch,
            ahead: worktree.ahead.map(count),
            unmerged: worktree.unmerged,
        }
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The readiness of a path, judged by the work host for the commit it names.
/// It holds no verdict wording: [`readiness_line`] says what it comes to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadinessSnapshot {
    pub path: String,
    pub target: ReadinessTarget,
    /// The commit the checks were judged for; none when it could not be read.
    pub head: Option<String>,
    /// When the work host read, in milliseconds since the Unix epoch.
    pub read_at_ms: u64,
    pub blockers: u32,
    pub warnings: u32,
    /// What the host says the blockers and warnings come to ("2 blockers, 1
    /// warning"); none when there are none, so that "ready" is never a word
    /// a reading carries.
    pub attention: Option<String>,
    /// Only pending checks are left in `attention`: not a warning, but work
    /// in progress.
    pub attention_pending: bool,
    pub checks: Vec<ReadinessCheck>,
    /// Of a task folder, each worktree the task manages.
    pub worktrees: Vec<ReadinessWorktree>,
}

impl From<MobileReadiness> for ReadinessSnapshot {
    fn from(read: MobileReadiness) -> Self {
        let summary = read
            .summary
            .filter(|summary| summary.tone != MobileTone::Okay);
        let attention_pending = summary.as_ref().is_some_and(|summary| summary.pending);
        let attention = summary.map(|summary| summary.text);
        Self {
            path: read.path.to_string_lossy().into_owned(),
            target: match read.target {
                MobileReadinessTarget::Worktree => ReadinessTarget::Worktree,
                MobileReadinessTarget::TaskFolder => ReadinessTarget::TaskFolder,
            },
            head: read.head,
            read_at_ms: read.read_at_ms,
            blockers: count(read.counts.blockers),
            warnings: count(read.counts.warnings),
            attention,
            attention_pending,
            checks: read.checks.into_iter().map(Into::into).collect(),
            worktrees: read.worktrees.into_iter().map(Into::into).collect(),
        }
    }
}

impl ReadinessSnapshot {
    /// Whether some check was read: without one there is nothing to say.
    fn any_read(&self) -> bool {
        self.checks
            .iter()
            .any(|check| check.source == ReadinessSource::Read)
    }

    /// Whether a check that applies could not be read.
    fn any_unavailable(&self) -> bool {
        self.checks
            .iter()
            .any(|check| matches!(check.source, ReadinessSource::Unavailable { .. }))
    }

    /// The reading as something no longer current: what was read stays, but no
    /// check keeps a passing tone, which only a current reading may show.
    fn unconfirmed(&self) -> Self {
        let mut shown = self.clone();
        for check in &mut shown.checks {
            if check.tone == Some(ReadinessTone::Okay) {
                check.tone = None;
            }
        }
        shown
    }
}

/// How an attempt to read ended.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessOutcome {
    Read {
        snapshot: ReadinessSnapshot,
    },
    /// The work host does not speak the ask: it needs an update.
    Unsupported,
    Failed {
        why: String,
    },
}

/// Why the last data on screen is not current.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LastKnownWhy {
    /// There is no live connection to the work machine.
    Disconnected,
    /// The app was out of the foreground since it was read.
    Away,
    /// It was read over an earlier connection, and none has read since.
    Reconnected,
    /// The latest read failed.
    ReadFailed { why: String },
    /// The work machine no longer speaks the ask.
    HostUnsupported,
}

/// What the screen shows of a path's readiness.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReadinessView {
    /// Read over the live connection of this foreground view.
    Current {
        snapshot: ReadinessSnapshot,
        /// Another read is on its way.
        refreshing: bool,
    },
    /// The last data, read at `read_at_ms`; no check of it is `Okay` and the
    /// line says no verdict.
    LastKnown {
        snapshot: ReadinessSnapshot,
        read_at_ms: u64,
        why: LastKnownWhy,
        refreshing: bool,
    },
    Loading,
    /// The work host needs an update to tell readiness.
    Unsupported,
    Failed {
        why: String,
    },
}

/// The words over the rows, with the tone they may be painted in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadinessLine {
    pub text: String,
    /// None says no verdict: not green, not red.
    pub tone: Option<ReadinessTone>,
    /// Whether it is of a reading that is current.
    pub confirmed: bool,
}

pub const DISCONNECTED: &str = "The work machine is disconnected";
pub const UPDATE_HOST: &str = "Update Tsumugi on the work machine";

/// The line over the rows: the counts of a current reading, "Ready to merge"
/// only of a current reading with nothing to attend to and every check that
/// applies read, and nothing like a verdict of anything else.
#[uniffi::export]
pub fn readiness_line(view: ReadinessView) -> ReadinessLine {
    let plain = |text: &str, confirmed| ReadinessLine {
        text: text.into(),
        tone: None,
        confirmed,
    };
    match view {
        ReadinessView::Loading => plain("Reading merge readiness…", false),
        ReadinessView::Unsupported => plain(UPDATE_HOST, false),
        ReadinessView::Failed { why } => plain(&why, false),
        ReadinessView::Current { snapshot, .. } => {
            if let Some(attention) = attention(&snapshot) {
                ReadinessLine {
                    text: attention,
                    tone: Some(attention_tone(&snapshot)),
                    confirmed: true,
                }
            } else if !snapshot.any_read() {
                plain("No check could be read", true)
            } else if snapshot.any_unavailable() {
                plain("Some checks could not be read", true)
            } else {
                ReadinessLine {
                    text: "Ready to merge".into(),
                    tone: Some(ReadinessTone::Okay),
                    confirmed: true,
                }
            }
        }
        ReadinessView::LastKnown { snapshot, .. } => match attention(&snapshot) {
            Some(attention) => ReadinessLine {
                text: format!("{attention} when last read"),
                tone: Some(attention_tone(&snapshot)),
                confirmed: false,
            },
            None if snapshot.any_read() => plain("Nothing to attend to when last read", false),
            None => plain("No check could be read when last read", false),
        },
    }
}

/// The counts as words, from the host's own where it said them.
fn attention(snapshot: &ReadinessSnapshot) -> Option<String> {
    if snapshot.blockers == 0 && snapshot.warnings == 0 {
        return None;
    }
    Some(snapshot.attention.clone().unwrap_or_else(|| {
        let quantity = |n: u32, noun: &str| format!("{n} {noun}{}", if n == 1 { "" } else { "s" });
        match (snapshot.blockers, snapshot.warnings) {
            (0, w) => quantity(w, "warning"),
            (b, 0) => quantity(b, "blocker"),
            (b, w) => format!("{}, {}", quantity(b, "blocker"), quantity(w, "warning")),
        }
    }))
}

fn attention_tone(snapshot: &ReadinessSnapshot) -> ReadinessTone {
    if snapshot.blockers > 0 {
        ReadinessTone::Blocker
    } else if snapshot.attention_pending {
        ReadinessTone::Pending
    } else {
        ReadinessTone::Warning
    }
}

/// What the latest attempt came to, and over which connection.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Attempt {
    Idle,
    Loading,
    Unsupported { generation: String },
    Failed { generation: String, why: String },
}

#[derive(Debug, Clone)]
struct Kept {
    snapshot: ReadinessSnapshot,
    /// The connection it was read over.
    generation: String,
    /// The app left the foreground after it was read.
    away: bool,
}

#[derive(Debug)]
struct State {
    path: String,
    kept: Option<Kept>,
    attempt: Attempt,
    /// The attempt a result may still settle.
    ticket: u64,
}

/// The readiness of one path across reads, connections and the app leaving
/// the foreground. One is made for a screen and asked [`view`] for what to
/// show; a read answering for another path, or one that is not the latest
/// attempt, is not taken in.
///
/// [`view`]: ReadinessModel::view
#[derive(uniffi::Object)]
pub struct ReadinessModel {
    state: Mutex<State>,
}

#[uniffi::export]
impl ReadinessModel {
    #[uniffi::constructor]
    pub fn new(path: String) -> Self {
        Self {
            state: Mutex::new(State {
                path,
                kept: None,
                attempt: Attempt::Idle,
                ticket: 0,
            }),
        }
    }

    pub fn path(&self) -> String {
        self.state.lock().unwrap().path.clone()
    }

    /// Starts a read, and names it: only its own result settles it.
    pub fn begin(&self) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.ticket += 1;
        state.attempt = Attempt::Loading;
        state.ticket
    }

    /// Takes in how read `ticket` ended, made over connection `generation`.
    /// Returns whether it was taken in.
    pub fn finish(&self, ticket: u64, generation: String, outcome: ReadinessOutcome) -> bool {
        let mut state = self.state.lock().unwrap();
        if ticket != state.ticket || state.attempt != Attempt::Loading {
            return false;
        }
        match outcome {
            ReadinessOutcome::Read { snapshot } => {
                if snapshot.path != state.path {
                    // Another path's reading is never this one's.
                    state.attempt = Attempt::Idle;
                    return false;
                }
                let older = state.kept.as_ref().is_some_and(|kept| {
                    kept.generation == generation
                        && !kept.away
                        && snapshot.read_at_ms < kept.snapshot.read_at_ms
                });
                state.attempt = Attempt::Idle;
                if older {
                    return false;
                }
                // Whole: nothing of an earlier head's reading is carried over.
                state.kept = Some(Kept {
                    snapshot,
                    generation,
                    away: false,
                });
            }
            ReadinessOutcome::Unsupported => {
                state.attempt = Attempt::Unsupported { generation };
            }
            ReadinessOutcome::Failed { why } => {
                state.attempt = Attempt::Failed { generation, why };
            }
        }
        true
    }

    /// The app left the foreground: what was read may be old on return.
    pub fn away(&self) {
        let mut state = self.state.lock().unwrap();
        if let Some(kept) = &mut state.kept {
            kept.away = true;
        }
    }

    /// Whether a read is due: there is a live connection, nothing is being
    /// read, and what was read over it is missing or was left in the
    /// background. A read that failed on this connection is not tried again
    /// until it is asked for.
    pub fn wants_read(&self, live_generation: Option<String>) -> bool {
        let state = self.state.lock().unwrap();
        let Some(live) = live_generation else {
            return false;
        };
        match &state.attempt {
            Attempt::Loading => return false,
            Attempt::Unsupported { generation } | Attempt::Failed { generation, .. }
                if *generation == live =>
            {
                return false;
            }
            _ => {}
        }
        !state
            .kept
            .as_ref()
            .is_some_and(|kept| kept.generation == live && !kept.away)
    }

    /// What to show, given the connection that is live and current for the
    /// foreground view; none when there is not one.
    pub fn view(&self, live_generation: Option<String>) -> ReadinessView {
        let state = self.state.lock().unwrap();
        let refreshing = state.attempt == Attempt::Loading;
        let settled = |live: &str| match &state.attempt {
            Attempt::Failed { generation, why } if generation == live => {
                Some(LastKnownWhy::ReadFailed { why: why.clone() })
            }
            Attempt::Unsupported { generation } if generation == live => {
                Some(LastKnownWhy::HostUnsupported)
            }
            _ => None,
        };
        let Some(kept) = &state.kept else {
            let Some(live) = live_generation else {
                return ReadinessView::Failed {
                    why: DISCONNECTED.into(),
                };
            };
            return match &state.attempt {
                Attempt::Unsupported { generation } if *generation == live => {
                    ReadinessView::Unsupported
                }
                Attempt::Failed { generation, why } if *generation == live => {
                    ReadinessView::Failed { why: why.clone() }
                }
                _ => ReadinessView::Loading,
            };
        };
        let why = match &live_generation {
            None => Some(LastKnownWhy::Disconnected),
            Some(live) => settled(live).or_else(|| {
                if kept.away {
                    Some(LastKnownWhy::Away)
                } else if kept.generation != *live {
                    Some(LastKnownWhy::Reconnected)
                } else {
                    None
                }
            }),
        };
        match why {
            None => ReadinessView::Current {
                snapshot: kept.snapshot.clone(),
                refreshing,
            },
            Some(why) => ReadinessView::LastKnown {
                snapshot: kept.snapshot.unconfirmed(),
                read_at_ms: kept.snapshot.read_at_ms,
                why,
                refreshing,
            },
        }
    }
}

#[cfg(test)]
mod tests;
