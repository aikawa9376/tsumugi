//! The guide, saved remarks and numbered line diffs displayed on Android.

use tsumugi_model::conversation::tools::language;
use tsumugi_model::repository::{DiffKind as GitKind, DiffLine as GitLine, Rev};
use tsumugi_model::review::{
    self, Freshness, GuideFreshness, GuideKind, Judged, JudgedGuide, Side, Viewed,
};
use tsumugi_protocol::ReviewRange as WireRange;
use tsumugi_protocol::{
    MobileReviewFile, MobileReviewGeneration, MobileReviewOverview, ReviewScope,
};

use crate::conversation::{DiffKind, DiffLine};

/// The range a review reads: the uncommitted changes alone, or the default,
/// the worktree's whole change.
pub(crate) fn range_of(uncommitted_only: bool) -> WireRange {
    if uncommitted_only {
        WireRange::Uncommitted
    } else {
        WireRange::Worktree
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct ReviewTarget {
    pub worktree: String,
    pub base: Option<String>,
    /// Whether this is the worktree's uncommitted changes alone rather than its
    /// whole change, which `worktree` and `base` do not say where the worktree
    /// has no base.
    #[uniffi(default = false)]
    pub uncommitted_only: bool,
}

impl From<ReviewTarget> for ReviewScope {
    fn from(target: ReviewTarget) -> Self {
        Self {
            worktree: target.worktree.into(),
            rev: target.base.map_or(Rev::WorkingCopy, Rev::Base),
        }
    }
}

impl ReviewTarget {
    pub(crate) fn of(scope: ReviewScope, range: WireRange) -> Self {
        Self {
            worktree: scope.worktree.to_string_lossy().into_owned(),
            base: match scope.rev {
                Rev::Base(base) => Some(base),
                _ => None,
            },
            uncommitted_only: range == WireRange::Uncommitted,
        }
    }
}

impl ReviewTarget {
    pub(crate) fn range(&self) -> WireRange {
        range_of(self.uncommitted_only)
    }
}

/// What a review's change is compared with, for the screen to name; the
/// screen words it and decides nothing from it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewComparison {
    /// The work host does not say, as one that predates the range.
    Unknown,
    /// What is not committed.
    Uncommitted,
    /// The worktree against the branch or commit `name`.
    Base { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub viewed: bool,
    pub digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReviewSectionKind {
    Core,
    Supporting,
    Glue,
    Test,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewItem {
    pub path: String,
    pub hunks: Option<Vec<u32>>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewSection {
    pub title: String,
    pub kind: ReviewSectionKind,
    pub explanation: String,
    pub items: Vec<ReviewItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewGuide {
    pub summary: String,
    pub sections: Vec<ReviewSection>,
    pub stale_files: Vec<String>,
}

impl From<JudgedGuide> for ReviewGuide {
    fn from(judged: JudgedGuide) -> Self {
        let draft = judged.guide.draft;
        Self {
            summary: draft.summary,
            sections: draft
                .sections
                .into_iter()
                .map(|section| ReviewSection {
                    title: section.title,
                    kind: match section.kind {
                        GuideKind::Core => ReviewSectionKind::Core,
                        GuideKind::Supporting => ReviewSectionKind::Supporting,
                        GuideKind::Glue => ReviewSectionKind::Glue,
                        GuideKind::Test => ReviewSectionKind::Test,
                    },
                    explanation: section.explanation,
                    items: section
                        .items
                        .into_iter()
                        .map(|item| ReviewItem {
                            path: item.path,
                            hunks: item
                                .hunks
                                .map(|hunks| hunks.into_iter().map(|h| h as u32).collect()),
                        })
                        .collect(),
                })
                .collect(),
            stale_files: match judged.freshness {
                GuideFreshness::Fresh => Vec::new(),
                GuideFreshness::Stale { paths } => paths,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ReviewSide {
    Old,
    New,
}

impl From<Side> for ReviewSide {
    fn from(side: Side) -> Self {
        match side {
            Side::Old => Self::Old,
            Side::New => Self::New,
        }
    }
}

impl From<ReviewSide> for Side {
    fn from(side: ReviewSide) -> Self {
        match side {
            ReviewSide::Old => Self::Old,
            ReviewSide::New => Self::New,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewRemark {
    pub id: u64,
    pub path: String,
    pub side: ReviewSide,
    pub start: u32,
    pub end: u32,
    pub quoted: Vec<String>,
    pub text: String,
    pub author: Option<String>,
    pub resolved: bool,
    pub sent: bool,
    pub outdated: bool,
    pub on_change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewSnapshot {
    pub target: ReviewTarget,
    /// What the files below are compared with.
    pub comparison: ReviewComparison,
    /// Whether the user may switch between the worktree's whole change and its
    /// uncommitted changes alone: the work host reads both, and they differ.
    pub range_choosable: bool,
    pub files: Vec<ReviewFile>,
    pub guide: Option<ReviewGuide>,
    pub generating: bool,
    pub generation_error: Option<String>,
    pub remarks: Vec<ReviewRemark>,
    pub open_comments: u32,
    pub preview: String,
}

fn viewed(rev: &Rev, file: &MobileReviewFile, marks: &[Viewed]) -> bool {
    marks
        .iter()
        .any(|mark| &mark.rev == rev && mark.path == file.path && mark.digest == file.digest)
}

fn comparison(overview: &MobileReviewOverview, range_supported: bool) -> ReviewComparison {
    if !range_supported {
        return ReviewComparison::Unknown;
    }
    match (&overview.range, &overview.worktree_base) {
        (WireRange::Worktree, Some(base)) => ReviewComparison::Base { name: base.clone() },
        _ => ReviewComparison::Uncommitted,
    }
}

pub(crate) fn snapshot(
    overview: MobileReviewOverview,
    guide: Option<Box<JudgedGuide>>,
    comments: Vec<Judged>,
    marks: &[Viewed],
    range_supported: bool,
) -> ReviewSnapshot {
    let comparison = comparison(&overview, range_supported);
    let range_choosable = range_supported && overview.worktree_base.is_some();
    let files = overview
        .files
        .into_iter()
        .map(|state| ReviewFile {
            viewed: viewed(&overview.scope.rev, &state, marks),
            path: state.path,
            added: state.added,
            removed: state.removed,
            digest: state.digest,
        })
        .collect();
    let generating = matches!(overview.generation, Some(MobileReviewGeneration::Running));
    let generation_error = match overview.generation {
        Some(MobileReviewGeneration::Failed { text }) => Some(text),
        _ => None,
    };
    let preview = review::prompt(&comments);
    let open_comments = comments.iter().filter(|j| j.comment.is_carried()).count() as u32;
    let remarks = comments
        .into_iter()
        .map(|judged| {
            let comment = judged.comment;
            ReviewRemark {
                id: comment.id,
                path: comment.anchor.path,
                side: comment.anchor.side.into(),
                start: comment.anchor.start,
                end: comment.anchor.end,
                quoted: comment.quoted,
                text: comment.text,
                author: comment.author,
                resolved: comment.resolved,
                sent: comment.sent,
                outdated: judged.freshness == Freshness::Outdated,
                on_change: comment.rev == overview.scope.rev,
            }
        })
        .collect();
    ReviewSnapshot {
        target: ReviewTarget::of(overview.scope, overview.range),
        comparison,
        range_choosable,
        files,
        guide: guide.map(|g| (*g).into()),
        generating,
        generation_error,
        remarks,
        open_comments,
        preview,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewWord {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewLine {
    pub code: DiffLine,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub words: Vec<ReviewWord>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewHunk {
    pub number: Option<u32>,
    pub heading: String,
    pub lines: Vec<ReviewLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReviewPatch {
    pub hunks: Vec<ReviewHunk>,
}

pub(crate) fn file(path: &str, patch: &[GitLine], words: Vec<Vec<(usize, usize)>>) -> ReviewPatch {
    let mut hunks = Vec::new();
    let mut current = ReviewHunk {
        number: None,
        heading: String::new(),
        lines: Vec::new(),
    };
    let mut number = 0;
    let language = language(path).map(str::to_owned);
    let mut words = words.into_iter();
    for (line, numbers) in patch.iter().zip(review::numbered(patch)) {
        let marks = words.next().unwrap_or_default();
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
        let numbered = numbers.old.is_some() || numbers.new.is_some();
        let offset = usize::from(numbered);
        let text = line.text.get(offset..).unwrap_or(&line.text);
        let units = |i: usize| {
            let bytes = i.checked_sub(offset)?;
            Some(text.get(..bytes)?.encode_utf16().count() as u32)
        };
        current.lines.push(ReviewLine {
            code: DiffLine {
                kind,
                text: text.to_owned(),
                language: numbered.then(|| language.clone()).flatten(),
            },
            old: numbers.old,
            new: numbers.new,
            words: marks
                .into_iter()
                .filter_map(|(start, end)| {
                    Some(ReviewWord {
                        start: units(start)?,
                        end: units(end)?,
                    })
                })
                .collect(),
        });
    }
    if current.number.is_some() || !current.lines.is_empty() {
        hunks.push(current);
    }
    ReviewPatch { hunks }
}

#[derive(Debug, uniffi::Enum)]
pub enum ReviewAction {
    Generate,
    Add {
        path: String,
        side: ReviewSide,
        line: u32,
        quoted: String,
        text: String,
    },
    Delete {
        id: u64,
    },
    SetViewed {
        file: ReviewFile,
        viewed: bool,
    },
    Send {
        preview: String,
    },
}

#[cfg(test)]
mod tests;
