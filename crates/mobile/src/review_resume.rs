//! Resuming a guided review on the phone: where the work host says the guide
//! was last read, what changed since the review point was confirmed and what
//! the comments' spots read like when they were made. The screen draws the
//! records here and sends the user's intent; every verdict (is the position
//! still good, which file is left out of the guide, which comment is worth
//! showing, whose revision a move is based on) is the core's.
//!
//! The core holds, per session, the outline of the guide the screen shows and
//! the position last read. A move is made from that position's revision, one
//! at a time; the latest navigation made meanwhile waits for the answer, and a
//! refusal adopts the position of the other device and drops what waited, so
//! the phone never writes over it. Reading writes nothing.

use std::collections::BTreeMap;

use tsumugi_model::conversation::tools::language;
use tsumugi_model::repository::{DiffKind as GitKind, DiffLine as GitLine};
use tsumugi_model::review::{self, Freshness};
use tsumugi_model::review_resume::{
    CommentHistory, GoneReason, GuideMention, ResumeState, ReviewPosition, ReviewResume,
    ReviewSince, SectionRef, SinceChange, SinceFile, SpotNow,
};
use tsumugi_protocol::{Answer, Ask, ReviewScope};

use crate::conversation::{DiffKind, DiffLine};
use crate::manage::Reached;
use crate::review::{ReviewGuide, ReviewHunk, ReviewLine, ReviewPatch, ReviewSide};

// ---------------------------------------------------------------- records

/// A place in the guide: a section, perhaps an item of it, and the file
/// opened there. Indexes count from zero.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewPlace {
    pub section: u32,
    pub title: String,
    pub item: Option<u32>,
    pub path: Option<String>,
}

impl From<ReviewPosition> for ReviewPlace {
    fn from(position: ReviewPosition) -> Self {
        Self {
            section: position.section,
            title: position.title,
            item: position.item,
            path: position.path,
        }
    }
}

/// A section of the guide as it was when the position was made, with the
/// files it names.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewSectionRef {
    pub index: u32,
    pub title: String,
    pub paths: Vec<String>,
}

impl From<SectionRef> for ReviewSectionRef {
    fn from(section: SectionRef) -> Self {
        Self {
            index: section.index,
            title: section.title,
            paths: section.paths,
        }
    }
}

/// Why a saved position no longer stands. The screen picks the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewGoneReason {
    GuideReplaced,
    GuideDeleted,
    FileRemoved,
}

impl From<GoneReason> for ReviewGoneReason {
    fn from(reason: GoneReason) -> Self {
        match reason {
            GoneReason::GuideReplaced => Self::GuideReplaced,
            GoneReason::GuideDeleted => Self::GuideDeleted,
            GoneReason::FileRemoved => Self::FileRemoved,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewResumeState {
    /// Nothing has been read in this guide yet.
    Unread,
    /// Offer to continue at `place`.
    Continue { place: ReviewPlace },
    /// The position no longer stands: `re_review` lists the sections from it
    /// on as the old guide had them, and `missing` the files they name that
    /// are not in the change any more.
    Gone {
        reason: ReviewGoneReason,
        previous: ReviewPlace,
        re_review: Vec<ReviewSectionRef>,
        missing: Vec<String>,
    },
}

impl From<ResumeState> for ReviewResumeState {
    fn from(state: ResumeState) -> Self {
        match state {
            ResumeState::Unread => Self::Unread,
            ResumeState::Continue { position } => Self::Continue {
                place: position.into(),
            },
            ResumeState::Gone {
                reason,
                previous,
                re_review,
                missing,
            } => Self::Gone {
                reason: reason.into(),
                previous: previous.into(),
                re_review: re_review.into_iter().map(Into::into).collect(),
                missing,
            },
        }
    }
}

/// Where the user went in the guide, as the screen knows it: a section by its
/// index in the guide the screen shows, and the item or file opened in it.
/// The core finds the titles and the item from the guide it holds.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewNavigation {
    pub section: u32,
    /// The item of the section, which names its file.
    pub item: Option<u32>,
    /// The file opened, when no item is named; the first item of the section
    /// that names it is the one.
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewResumeOutcome {
    Read {
        state: ReviewResumeState,
    },
    /// The work host does not advertise resuming a review (protocol 66); the
    /// review reads as before and nothing was sent.
    Unsupported,
    Failed {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewMoveOutcome {
    /// The move was written; `state` is the position now.
    Moved {
        state: ReviewResumeState,
    },
    /// Another device moved first. Nothing was written; `state` is where it
    /// is, and continuing there is the user's choice.
    Refused {
        state: ReviewResumeState,
    },
    /// The position was there already; nothing was sent.
    Skipped,
    /// A move is on its way; this navigation is sent after it, unless it is
    /// refused or replaced by a later one.
    Queued,
    Unsupported,
    /// Nothing was written. `why` is for the user.
    Failed {
        why: String,
    },
    /// The move may have been written; read the position again.
    Lost {
        why: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewSinceChange {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewGuideMention {
    /// The guide names it.
    Named,
    /// The guide leaves it out: it is still to be reviewed.
    LeftOut,
    /// There is no guide to name it.
    Unguided,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewSinceFile {
    pub path: String,
    pub change: ReviewSinceChange,
    pub mention: ReviewGuideMention,
    /// The host gave up the confirmed lines; `patch` is the diff now.
    pub history_expired: bool,
    /// Added: the diff now. Removed: the diff that was confirmed. Changed:
    /// the difference between the confirmed diff and the diff now.
    pub patch: ReviewPatch,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewSinceView {
    /// When the point was confirmed; none if nobody did, and then no file is
    /// listed.
    pub confirmed_at_ms: Option<u64>,
    /// Names the state of the change this lists. Confirming sends it back.
    pub token: String,
    pub files: Vec<ReviewSinceFile>,
    /// How many files read as they did when confirmed.
    pub unchanged: u32,
    pub added: u32,
    pub changed: u32,
    pub removed: u32,
    /// How many of the listed files the guide does not mention.
    pub left_out: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewSinceOutcome {
    Read { since: ReviewSinceView },
    Unsupported,
    Failed { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewConfirmOutcome {
    /// The point was set; `since` is the change as it stands after it.
    Confirmed {
        since: ReviewSinceView,
    },
    /// The change moved while it was shown, so nothing was set. `since` is
    /// the change as it stands, to be shown and confirmed again.
    Refused {
        since: ReviewSinceView,
    },
    Unsupported,
    Failed {
        why: String,
    },
    /// The point may have been set; read what changed again.
    Lost {
        why: String,
    },
}

/// The lines of a comment's spot, from the diff.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewSpot {
    /// The lines it was made on read as they did.
    Same {
        lines: ReviewPatch,
    },
    /// The same numbers on the same side read differently.
    Edited {
        lines: ReviewPatch,
    },
    /// The lines it quoted read so elsewhere. The comment stays where it was,
    /// outdated.
    Moved {
        lines: ReviewPatch,
    },
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewCommentHistory {
    pub id: u64,
    pub path: String,
    pub side: ReviewSide,
    pub start: u32,
    pub end: u32,
    /// What the comment says now.
    pub text: String,
    /// What it said when made.
    pub first_text: String,
    /// It was edited after it was made.
    pub edited: bool,
    pub resolved: bool,
    pub outdated: bool,
    /// The lines around it when it was made; none for a comment made before
    /// they were kept.
    pub before: Option<ReviewPatch>,
    pub now: ReviewSpot,
    /// Worth showing: outdated, read differently now, or edited.
    pub notable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewHistoryOutcome {
    Read { comments: Vec<ReviewCommentHistory> },
    Unsupported,
    Failed { why: String },
}

// ---------------------------------------------------------------- lines

/// The lines of a diff, or of a window of one, as the patch view draws them.
/// A line keeps its numbers where the hunk heading gives them, and a diff of
/// two diffs (whose headings give none) its marks stripped all the same.
fn excerpt(path: &str, lines: &[GitLine]) -> ReviewPatch {
    let language = language(path).map(str::to_owned);
    let mut hunks = Vec::new();
    let mut current = ReviewHunk {
        number: None,
        heading: String::new(),
        lines: Vec::new(),
    };
    let mut number = 0;
    for (line, numbers) in lines.iter().zip(review::numbered(lines)) {
        let kind = match line.kind {
            GitKind::Hunk => {
                if current.number.is_some() || !current.lines.is_empty() {
                    hunks.push(current);
                }
                number += 1;
                current = ReviewHunk {
                    number: Some(number),
                    heading: line.text.clone(),
                    lines: Vec::new(),
                };
                continue;
            }
            GitKind::File => continue,
            GitKind::Added => DiffKind::Added,
            GitKind::Removed => DiffKind::Removed,
            _ => DiffKind::Same,
        };
        // `\ No newline at end of file` has no mark to strip.
        let marked = !line.text.starts_with('\\');
        let text = if marked {
            let mark = line.text.chars().next().map_or(0, char::len_utf8);
            &line.text[mark..]
        } else {
            &line.text
        };
        current.lines.push(ReviewLine {
            code: DiffLine {
                kind,
                text: text.to_owned(),
                language: marked.then(|| language.clone()).flatten(),
            },
            old: numbers.old,
            new: numbers.new,
            words: Vec::new(),
        });
    }
    if current.number.is_some() || !current.lines.is_empty() {
        hunks.push(current);
    }
    ReviewPatch { hunks }
}

// ---------------------------------------------------------------- views

pub(crate) fn since_view(since: ReviewSince) -> ReviewSinceView {
    let count = |change| {
        since
            .files
            .iter()
            .filter(|file| file.change == change)
            .count() as u32
    };
    let (added, changed, removed) = (
        count(SinceChange::Added),
        count(SinceChange::Changed),
        count(SinceChange::Removed),
    );
    let left_out = since
        .files
        .iter()
        .filter(|file| file.mention == GuideMention::NotInGuide)
        .count() as u32;
    ReviewSinceView {
        confirmed_at_ms: since.confirmed_at_ms,
        token: since.token,
        unchanged: since.unchanged,
        files: since.files.into_iter().map(since_file).collect(),
        added,
        changed,
        removed,
        left_out,
    }
}

fn since_file(file: SinceFile) -> ReviewSinceFile {
    ReviewSinceFile {
        change: match file.change {
            SinceChange::Added => ReviewSinceChange::Added,
            SinceChange::Changed => ReviewSinceChange::Changed,
            SinceChange::Removed => ReviewSinceChange::Removed,
        },
        mention: match file.mention {
            GuideMention::InGuide => ReviewGuideMention::Named,
            GuideMention::NotInGuide => ReviewGuideMention::LeftOut,
            GuideMention::NoGuide => ReviewGuideMention::Unguided,
        },
        history_expired: file.history_expired,
        patch: excerpt(&file.path, &file.lines),
        path: file.path,
    }
}

fn history_view(entry: CommentHistory) -> ReviewCommentHistory {
    let comment = entry.comment;
    let path = comment.anchor.path;
    let edited = entry.first_text != comment.text;
    let outdated = entry.freshness == Freshness::Outdated;
    let same = matches!(entry.now, SpotNow::Same { .. });
    let now = match entry.now {
        SpotNow::Same { lines } => ReviewSpot::Same {
            lines: excerpt(&path, &lines),
        },
        SpotNow::Edited { lines } => ReviewSpot::Edited {
            lines: excerpt(&path, &lines),
        },
        SpotNow::Moved { lines } => ReviewSpot::Moved {
            lines: excerpt(&path, &lines),
        },
        SpotNow::Gone => ReviewSpot::Gone,
    };
    ReviewCommentHistory {
        id: comment.id,
        side: comment.anchor.side.into(),
        start: comment.anchor.start,
        end: comment.anchor.end,
        text: comment.text,
        first_text: entry.first_text,
        edited,
        resolved: comment.resolved,
        outdated,
        before: (!entry.before.is_empty()).then(|| excerpt(&path, &entry.before)),
        now,
        notable: outdated || !same || edited,
        path,
    }
}

// ---------------------------------------------------------------- answers

/// What an ask came to when it did not give the answer it was after.
enum Missed {
    Unsupported,
    Failed(String),
    Lost(String),
}

/// The answer of `reached`, or what kept it from being one.
fn answered(reached: Reached) -> Result<Answer, Missed> {
    match reached {
        Reached::Answer(Answer::Failed { text }) => Err(Missed::Failed(text)),
        Reached::Answer(answer) => Ok(answer),
        Reached::Unsupported => Err(Missed::Unsupported),
        Reached::Failed(why) => Err(Missed::Failed(why)),
        Reached::Lost(why) => Err(Missed::Lost(why)),
    }
}

fn unexpected(what: &str) -> String {
    format!("The work machine did not return {what}")
}

pub(crate) fn finish_since(reached: Reached) -> ReviewSinceOutcome {
    match answered(reached) {
        Ok(Answer::ReviewSince { since }) => ReviewSinceOutcome::Read {
            since: since_view(*since),
        },
        Ok(_) => ReviewSinceOutcome::Failed {
            why: unexpected("what changed since the review point"),
        },
        Err(Missed::Unsupported) => ReviewSinceOutcome::Unsupported,
        Err(Missed::Failed(why) | Missed::Lost(why)) => ReviewSinceOutcome::Failed { why },
    }
}

pub(crate) fn finish_history(reached: Reached) -> ReviewHistoryOutcome {
    match answered(reached) {
        Ok(Answer::ReviewCommentHistory { comments }) => ReviewHistoryOutcome::Read {
            comments: comments.into_iter().map(history_view).collect(),
        },
        Ok(_) => ReviewHistoryOutcome::Failed {
            why: unexpected("the comment history"),
        },
        Err(Missed::Unsupported) => ReviewHistoryOutcome::Unsupported,
        Err(Missed::Failed(why) | Missed::Lost(why)) => ReviewHistoryOutcome::Failed { why },
    }
}

/// The ask that confirms the review point `token` names. The token is the one
/// of the list the user was shown, never another.
pub(crate) fn confirm_ask(scope: ReviewScope, token: String) -> Ask {
    Ask::ConfirmReviewPoint { scope, token }
}

pub(crate) fn finish_confirm(reached: Reached) -> ReviewConfirmOutcome {
    match answered(reached) {
        Ok(Answer::ReviewConfirmed { confirmed, since }) => {
            let since = since_view(*since);
            if confirmed {
                ReviewConfirmOutcome::Confirmed { since }
            } else {
                ReviewConfirmOutcome::Refused { since }
            }
        }
        Ok(_) => ReviewConfirmOutcome::Failed {
            why: unexpected("whether the review point was confirmed"),
        },
        Err(Missed::Unsupported) => ReviewConfirmOutcome::Unsupported,
        Err(Missed::Failed(why)) => ReviewConfirmOutcome::Failed { why },
        Err(Missed::Lost(why)) => ReviewConfirmOutcome::Lost { why },
    }
}

// ---------------------------------------------------------------- the hold

/// A section of the guide the screen shows: its title and the file of each
/// item.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outline {
    title: String,
    items: Vec<String>,
}

#[derive(Debug, Default)]
struct Held {
    outline: Vec<Outline>,
    /// The position as last read or moved, which a move is based on.
    resume: Option<ReviewResume>,
    /// A move is on its way.
    moving: bool,
    /// The latest navigation made while it was.
    pending: Option<ReviewPosition>,
}

impl Held {
    /// The position `navigation` names, from the guide that is shown.
    fn position(&self, navigation: &ReviewNavigation) -> Result<ReviewPosition, String> {
        let section = self
            .outline
            .get(navigation.section as usize)
            .ok_or("The guide has no such section")?;
        let (item, path) = match (navigation.item, &navigation.path) {
            (Some(item), _) => {
                let path = section
                    .items
                    .get(item as usize)
                    .ok_or("The section has no such item")?;
                (Some(item), Some(path.clone()))
            }
            (None, Some(path)) => (
                section
                    .items
                    .iter()
                    .position(|named| named == path)
                    .map(|at| at as u32),
                Some(path.clone()),
            ),
            (None, None) => (None, None),
        };
        Ok(ReviewPosition {
            section: navigation.section,
            title: section.title.clone(),
            item,
            path,
        })
    }

    /// Whether the position read is `position` already.
    fn is_there(&self, position: &ReviewPosition) -> bool {
        matches!(
            self.resume.as_ref().map(|resume| &resume.state),
            Some(ResumeState::Continue { position: now }) if now == position
        )
    }

    /// The move to `position`, from the revision last read. None before the
    /// position was read or without a guide to base it on.
    fn ask(&self, scope: &ReviewScope, position: ReviewPosition) -> Option<Ask> {
        let resume = self.resume.as_ref()?;
        Some(Ask::MoveReviewPosition {
            scope: scope.clone(),
            guide: resume.guide.clone()?,
            based_on: resume.revision,
            position,
        })
    }

    fn state(&self) -> ReviewResumeState {
        self.resume
            .as_ref()
            .map_or(ReviewResumeState::Unread, |resume| {
                resume.state.clone().into()
            })
    }
}

/// What beginning a move came to.
#[derive(Debug, PartialEq)]
pub(crate) enum Begin {
    /// Send this, and finish with the answer.
    Send(Ask),
    /// Nothing is sent: `Skipped`, `Queued` or a refusal to move.
    Done(ReviewMoveOutcome),
}

/// What an answer to a move came to.
#[derive(Debug, PartialEq)]
pub(crate) struct Moved {
    pub outcome: ReviewMoveOutcome,
    /// The navigation made meanwhile, to be sent now.
    pub next: Option<Ask>,
}

/// What the phone holds of each session's review position, for one
/// connection.
#[derive(Debug, Default)]
pub(crate) struct ReviewResumeHold {
    each: BTreeMap<String, Held>,
}

impl ReviewResumeHold {
    /// The guide the screen shows, which the navigations are made in. Called
    /// with every overview that is read.
    pub fn show_guide(&mut self, session: &str, guide: Option<&ReviewGuide>) {
        self.each.entry(session.to_owned()).or_default().outline = guide
            .map(|guide| {
                guide
                    .sections
                    .iter()
                    .map(|section| Outline {
                        title: section.title.clone(),
                        items: section.items.iter().map(|i| i.path.clone()).collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    pub fn finish_read(&mut self, session: &str, reached: Reached) -> ReviewResumeOutcome {
        match answered(reached) {
            Ok(Answer::ReviewResume { resume }) => {
                let held = self.each.entry(session.to_owned()).or_default();
                // An answer to an earlier read never takes the place of a
                // newer position.
                if held
                    .resume
                    .as_ref()
                    .is_none_or(|have| have.revision <= resume.revision)
                {
                    held.resume = Some(*resume);
                }
                ReviewResumeOutcome::Read {
                    state: held.state(),
                }
            }
            Ok(_) => ReviewResumeOutcome::Failed {
                why: unexpected("where the review was left"),
            },
            Err(Missed::Unsupported) => ReviewResumeOutcome::Unsupported,
            Err(Missed::Failed(why) | Missed::Lost(why)) => ReviewResumeOutcome::Failed { why },
        }
    }

    /// The user navigated to `navigation`. At most one move is on its way at
    /// a time.
    pub fn begin_move(
        &mut self,
        session: &str,
        scope: &ReviewScope,
        navigation: &ReviewNavigation,
    ) -> Begin {
        let held = self.each.entry(session.to_owned()).or_default();
        let position = match held.position(navigation) {
            Ok(position) => position,
            Err(why) => return Begin::Done(ReviewMoveOutcome::Failed { why }),
        };
        if held.moving {
            held.pending = Some(position);
            return Begin::Done(ReviewMoveOutcome::Queued);
        }
        if held.is_there(&position) {
            return Begin::Done(ReviewMoveOutcome::Skipped);
        }
        match held.ask(scope, position) {
            Some(ask) => {
                held.moving = true;
                Begin::Send(ask)
            }
            None => Begin::Done(ReviewMoveOutcome::Failed {
                why: "The review position has not been read".into(),
            }),
        }
    }

    pub fn finish_move(&mut self, session: &str, scope: &ReviewScope, reached: Reached) -> Moved {
        let held = self.each.entry(session.to_owned()).or_default();
        held.moving = false;
        let pending = held.pending.take();
        let done = |outcome| Moved {
            outcome,
            next: None,
        };
        match answered(reached) {
            Ok(Answer::ReviewPositionMoved { accepted, resume }) => {
                held.resume = Some(*resume);
                if !accepted {
                    // The other device's position is shown, and what waited
                    // is not written over it.
                    return done(ReviewMoveOutcome::Refused {
                        state: held.state(),
                    });
                }
                let next = pending
                    .filter(|position| !held.is_there(position))
                    .and_then(|position| held.ask(scope, position));
                held.moving = next.is_some();
                Moved {
                    outcome: ReviewMoveOutcome::Moved {
                        state: held.state(),
                    },
                    next,
                }
            }
            Ok(_) => done(ReviewMoveOutcome::Failed {
                why: unexpected("the moved position"),
            }),
            Err(Missed::Unsupported) => done(ReviewMoveOutcome::Unsupported),
            Err(Missed::Failed(why)) => done(ReviewMoveOutcome::Failed { why }),
            Err(Missed::Lost(why)) => {
                // Whether it was written is not known, so what is held is
                // not a revision to base a move on.
                held.resume = None;
                done(ReviewMoveOutcome::Lost { why })
            }
        }
    }
}

#[cfg(test)]
mod tests;
