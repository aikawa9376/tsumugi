//! Resuming a guided review: where the user was reading, what changed since
//! they confirmed a review point, and what a comment's spot read like when
//! it was made. The work host keeps them; clients read the types here.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::repository::{DiffKind, DiffLine};
use crate::review::{Comment, Freshness, Guide, Side, digest, numbered, shown};

/// Where a guide was last read: the section, the item and the file opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPosition {
    /// Zero-based index into the guide's sections.
    pub section: u32,
    /// The section's title at that index, so a section is never taken for
    /// another that took its place.
    pub title: String,
    /// Zero-based index into the section's items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    /// The file last opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// A section of a guide, as the position was made in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionRef {
    pub index: u32,
    pub title: String,
    /// The files its items name, in order, each once.
    pub paths: Vec<String>,
}

/// Why a saved position no longer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoneReason {
    /// A guide was generated again, even with the same titles.
    GuideReplaced,
    GuideDeleted,
    /// The file the position is on is no longer in the change.
    FileRemoved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ResumeState {
    /// Nothing has been read in this guide yet.
    Unread,
    Continue {
        position: ReviewPosition,
    },
    Gone {
        reason: GoneReason,
        previous: ReviewPosition,
        /// The sections from the position on, as the old guide had them.
        re_review: Vec<SectionRef>,
        /// Files those sections name that are no longer in the change.
        missing: Vec<String>,
    },
}

/// What a client reads to offer "continue".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewResume {
    /// Counts accepted moves; a move names the one it was based on.
    pub revision: u64,
    /// The version of the current guide, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<String>,
    pub state: ResumeState,
}

/// The position kept for one worktree and change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewProgress {
    pub revision: u64,
    /// The version of the guide the position was made in.
    #[serde(default)]
    pub guide: Option<String>,
    #[serde(default)]
    pub outline: Vec<SectionRef>,
    #[serde(default)]
    pub position: Option<ReviewPosition>,
}

impl Guide {
    /// What a guide's content comes to. A regenerated guide has another
    /// version even when its titles are the same; the digests of the files
    /// are not part of it, so a stale guide keeps its version.
    pub fn version(&self) -> String {
        let json = serde_json::to_string(&self.draft).expect("a guide is JSON");
        digest(&[DiffLine {
            kind: DiffKind::Context,
            text: json,
        }])
    }

    pub fn outline(&self) -> Vec<SectionRef> {
        self.draft
            .sections
            .iter()
            .enumerate()
            .map(|(index, section)| {
                let mut paths: Vec<String> = Vec::new();
                for item in &section.items {
                    if !paths.contains(&item.path) {
                        paths.push(item.path.clone());
                    }
                }
                SectionRef {
                    index: index as u32,
                    title: section.title.clone(),
                    paths,
                }
            })
            .collect()
    }
}

impl ReviewProgress {
    /// The position as it stands against the guide and the files of the
    /// change now. Reads only.
    pub fn resume(&self, guide: Option<&Guide>, paths: &BTreeSet<String>) -> ReviewResume {
        let version = guide.map(Guide::version);
        let state = match &self.position {
            None => ResumeState::Unread,
            Some(position) => {
                let reason = if self.guide != version {
                    Some(if guide.is_none() {
                        GoneReason::GuideDeleted
                    } else {
                        GoneReason::GuideReplaced
                    })
                } else if position.path.as_ref().is_some_and(|p| !paths.contains(p)) {
                    Some(GoneReason::FileRemoved)
                } else {
                    None
                };
                match reason {
                    None => ResumeState::Continue {
                        position: position.clone(),
                    },
                    Some(reason) => {
                        let re_review: Vec<SectionRef> = self
                            .outline
                            .iter()
                            .filter(|section| section.index >= position.section)
                            .cloned()
                            .collect();
                        let mut missing: Vec<String> = Vec::new();
                        let named = re_review
                            .iter()
                            .flat_map(|s| s.paths.iter())
                            .chain(position.path.iter());
                        for path in named {
                            if !paths.contains(path) && !missing.contains(path) {
                                missing.push(path.clone());
                            }
                        }
                        ResumeState::Gone {
                            reason,
                            previous: position.clone(),
                            re_review,
                            missing,
                        }
                    }
                }
            }
        };
        ReviewResume {
            revision: self.revision,
            guide: version,
            state,
        }
    }

    /// Move the position to `position` in `guide`, if the move was based on
    /// the revision it stands at and made in the guide it was written for.
    /// `Ok(false)` leaves everything as it was.
    pub fn moved(
        &mut self,
        guide: &Guide,
        written_for: &str,
        based_on: u64,
        position: ReviewPosition,
    ) -> Result<bool, String> {
        if based_on != self.revision || written_for != guide.version() {
            return Ok(false);
        }
        let section = guide
            .draft
            .sections
            .get(position.section as usize)
            .filter(|section| section.title == position.title)
            .ok_or("The guide has no such section")?;
        if let Some(item) = position.item {
            let item = section
                .items
                .get(item as usize)
                .ok_or("The section has no such item")?;
            if position
                .path
                .as_ref()
                .is_some_and(|path| path != &item.path)
            {
                return Err("The item is not on that file".into());
            }
        }
        self.revision += 1;
        self.guide = Some(guide.version());
        self.outline = guide.outline();
        self.position = Some(position);
        Ok(true)
    }
}

/// How a file differs from the diff confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SinceChange {
    Added,
    Changed,
    Removed,
}

/// Whether the guide names a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideMention {
    InGuide,
    /// The guide leaves it out: it is still to be reviewed.
    NotInGuide,
    /// There is no guide to name it.
    NoGuide,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinceFile {
    pub path: String,
    pub change: SinceChange,
    pub mention: GuideMention,
    /// The host no longer holds the confirmed lines of this file.
    pub history_expired: bool,
    /// Added: the diff now. Removed: the diff that was confirmed. Changed: the
    /// difference between the confirmed diff and the diff now, with its lines
    /// marked as the unified diff of two diffs; the diff now when the history
    /// expired.
    pub lines: Vec<DiffLine>,
}

/// The change against the last confirmed review point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSince {
    /// When the point was confirmed; none if it never was, and then nothing
    /// is compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_at_ms: Option<u64>,
    /// Names the state of the change this describes; confirming carries it.
    pub token: String,
    pub files: Vec<SinceFile>,
    /// How many files read as they did when confirmed.
    pub unchanged: u32,
}

/// What a comment's spot reads like in the diff now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "spot", rename_all = "snake_case")]
pub enum SpotNow {
    /// The lines it was made on read as they did.
    Same {
        lines: Vec<DiffLine>,
    },
    /// The same numbers on the same side read differently.
    Edited {
        lines: Vec<DiffLine>,
    },
    /// The lines it quoted read so elsewhere; the comment stays where it is.
    Moved {
        lines: Vec<DiffLine>,
    },
    Gone,
}

/// The lines around a comment as the diff read when it was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentContext {
    /// What the comment said first.
    pub text: String,
    pub before: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentHistory {
    pub comment: Comment,
    pub freshness: Freshness,
    /// What it said when made; as now if it was made before this was kept.
    pub first_text: String,
    /// Empty if it was made before this was kept.
    pub before: Vec<DiffLine>,
    pub now: SpotNow,
}

/// The lines of the diff from `first` to `last` and `around` more each side,
/// never past a file or hunk heading.
pub fn window(lines: &[DiffLine], first: usize, last: usize, around: usize) -> Vec<DiffLine> {
    let heading = |at: usize| matches!(lines[at].kind, DiffKind::File | DiffKind::Hunk);
    let mut from = first;
    while from > 0 && first - from < around && !heading(from - 1) {
        from -= 1;
    }
    let mut to = last;
    while to + 1 < lines.len() && to - last < around && !heading(to + 1) {
        to += 1;
    }
    lines[from..=to].to_vec()
}

/// How many lines around a spot are kept and shown.
pub const SPOT_AROUND: usize = 3;

/// Where `comment`'s lines are, and what they read like, in `lines`: the
/// file's diff now.
pub fn spot_now(comment: &Comment, lines: &[DiffLine]) -> SpotNow {
    let numbers = numbered(lines);
    let side = |at: usize| match comment.anchor.side {
        Side::Old => numbers[at].old,
        Side::New => numbers[at].new,
    };
    let at_numbers: Option<Vec<usize>> = (comment.anchor.start..=comment.anchor.end)
        .map(|wanted| (0..lines.len()).find(|&at| side(at) == Some(wanted)))
        .collect();
    let read = |at: &[usize]| -> Vec<String> { at.iter().map(|&i| shown(&lines[i])).collect() };
    if let Some(at) = &at_numbers
        && read(at) == comment.quoted
    {
        return SpotNow::Same {
            lines: window(lines, at[0], at[at.len() - 1], SPOT_AROUND),
        };
    }
    let side_lines: Vec<usize> = (0..lines.len()).filter(|&at| side(at).is_some()).collect();
    let wanted = comment.quoted.len();
    if wanted > 0 {
        for run in side_lines.windows(wanted) {
            let consecutive = run
                .windows(2)
                .all(|pair| side(pair[0]).and_then(|n| n.checked_add(1)) == side(pair[1]));
            if consecutive && read(run) == comment.quoted {
                return SpotNow::Moved {
                    lines: window(lines, run[0], run[wanted - 1], SPOT_AROUND),
                };
            }
        }
    }
    if let Some(at) = at_numbers {
        return SpotNow::Edited {
            lines: window(lines, at[0], at[at.len() - 1], SPOT_AROUND),
        };
    }
    SpotNow::Gone
}

/// The context to keep for a comment made on `lines`, when its quoted lines
/// are there as it says.
pub fn context_of(comment: &Comment, lines: &[DiffLine]) -> Option<CommentContext> {
    match spot_now(comment, lines) {
        SpotNow::Same { lines } => Some(CommentContext {
            text: comment.text.clone(),
            before: lines,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::Rev;
    use crate::review::{Anchor, GuideDraft, GuideItem, GuideKind, GuideSection};

    fn guide(titles: &[(&str, &[&str])]) -> Guide {
        Guide {
            rev: Rev::WorkingCopy,
            draft: GuideDraft {
                summary: "One.\nTwo.".into(),
                sections: titles
                    .iter()
                    .map(|(title, paths)| GuideSection {
                        title: (*title).into(),
                        kind: GuideKind::Core,
                        explanation: "Why.".into(),
                        items: paths
                            .iter()
                            .map(|path| GuideItem {
                                path: (*path).into(),
                                hunks: None,
                            })
                            .collect(),
                    })
                    .collect(),
            },
            digests: Default::default(),
        }
    }

    fn at(section: u32, title: &str, item: Option<u32>, path: Option<&str>) -> ReviewPosition {
        ReviewPosition {
            section,
            title: title.into(),
            item,
            path: path.map(Into::into),
        }
    }

    fn files(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn every_resume_type_round_trips_through_json() {
        let position = at(1, "メモ", Some(0), Some("src/メモ.rs"));
        let states = [
            ResumeState::Unread,
            ResumeState::Continue {
                position: position.clone(),
            },
            ResumeState::Gone {
                reason: GoneReason::FileRemoved,
                previous: position.clone(),
                re_review: vec![SectionRef {
                    index: 1,
                    title: "メモ".into(),
                    paths: vec!["a".into()],
                }],
                missing: vec!["a".into()],
            },
        ];
        for state in states {
            let resume = ReviewResume {
                revision: 3,
                guide: Some("abc".into()),
                state,
            };
            let json = serde_json::to_string(&resume).unwrap();
            assert_eq!(serde_json::from_str::<ReviewResume>(&json).unwrap(), resume);
        }
        let since = ReviewSince {
            confirmed_at_ms: Some(5),
            token: "t".into(),
            files: vec![SinceFile {
                path: "a".into(),
                change: SinceChange::Changed,
                mention: GuideMention::NotInGuide,
                history_expired: true,
                lines: vec![DiffLine {
                    kind: DiffKind::Added,
                    text: "+x".into(),
                }],
            }],
            unchanged: 2,
        };
        let json = serde_json::to_string(&since).unwrap();
        assert_eq!(serde_json::from_str::<ReviewSince>(&json).unwrap(), since);
        for now in [
            SpotNow::Gone,
            SpotNow::Moved { lines: vec![] },
            SpotNow::Edited { lines: vec![] },
            SpotNow::Same { lines: vec![] },
        ] {
            let json = serde_json::to_string(&now).unwrap();
            assert_eq!(serde_json::from_str::<SpotNow>(&json).unwrap(), now);
        }
    }

    #[test]
    fn a_position_is_unread_until_a_move_and_reading_writes_nothing() {
        let progress = ReviewProgress::default();
        let g = guide(&[("Core", &["a"])]);
        let before = progress.clone();
        let resume = progress.resume(Some(&g), &files(&["a"]));
        assert_eq!(resume.state, ResumeState::Unread);
        assert_eq!(resume.revision, 0);
        assert_eq!(resume.guide, Some(g.version()));
        assert_eq!(progress, before);
    }

    #[test]
    fn a_move_based_on_an_older_revision_is_refused_and_leaves_the_position() {
        let g = guide(&[("Core", &["a", "b"]), ("Tests", &["t"])]);
        let paths = files(&["a", "b", "t"]);
        let mut progress = ReviewProgress::default();
        let v = g.version();
        assert_eq!(
            progress.moved(&g, &v, 0, at(0, "Core", Some(1), Some("b"))),
            Ok(true)
        );
        // A stale screen still based on revision 0 writes nothing.
        assert_eq!(
            progress.moved(&g, &v, 0, at(1, "Tests", None, None)),
            Ok(false)
        );
        assert_eq!(progress.revision, 1);
        assert_eq!(
            progress.resume(Some(&g), &paths).state,
            ResumeState::Continue {
                position: at(0, "Core", Some(1), Some("b"))
            }
        );
        assert_eq!(
            progress.moved(&g, &v, 1, at(1, "Tests", Some(0), Some("t"))),
            Ok(true)
        );
        assert_eq!(progress.revision, 2);
    }

    #[test]
    fn a_move_to_what_the_guide_does_not_have_is_refused() {
        let g = guide(&[("Core", &["a"])]);
        let v = g.version();
        let mut progress = ReviewProgress::default();
        for bad in [
            at(1, "Core", None, None),
            at(0, "Other", None, None),
            at(0, "Core", Some(1), None),
            at(0, "Core", Some(0), Some("b")),
        ] {
            assert!(progress.moved(&g, &v, 0, bad).is_err());
        }
        assert_eq!(progress, ReviewProgress::default());
    }

    #[test]
    fn a_write_made_for_another_guide_version_is_refused() {
        let old = guide(&[("Core", &["a"])]);
        let new = guide(&[("Core", &["a", "b"])]);
        let mut progress = ReviewProgress::default();
        assert_eq!(
            progress.moved(&new, &old.version(), 0, at(0, "Core", None, None)),
            Ok(false)
        );
        assert_eq!(progress, ReviewProgress::default());
    }

    #[test]
    fn a_regenerated_guide_with_the_same_titles_does_not_inherit_the_position() {
        let old = guide(&[("Core", &["a"]), ("Tests", &["t"])]);
        let new = guide(&[("Core", &["a", "b"]), ("Tests", &["t"])]);
        assert_ne!(old.version(), new.version());
        let paths = files(&["a", "b"]);
        let mut progress = ReviewProgress::default();
        progress
            .moved(&old, &old.version(), 0, at(1, "Tests", Some(0), Some("t")))
            .unwrap();
        let resume = progress.resume(Some(&new), &paths);
        assert_eq!(resume.guide, Some(new.version()));
        assert_eq!(
            resume.state,
            ResumeState::Gone {
                reason: GoneReason::GuideReplaced,
                previous: at(1, "Tests", Some(0), Some("t")),
                re_review: vec![SectionRef {
                    index: 1,
                    title: "Tests".into(),
                    paths: vec!["t".into()]
                }],
                missing: vec!["t".into()],
            }
        );
        // The first navigation in the new guide is based on what was seen.
        assert_eq!(
            progress.moved(&new, &new.version(), 1, at(0, "Core", None, None)),
            Ok(true)
        );
        assert_eq!(
            progress.resume(Some(&new), &paths).state,
            ResumeState::Continue {
                position: at(0, "Core", None, None)
            }
        );
    }

    #[test]
    fn a_deleted_guide_and_a_removed_file_make_the_position_gone() {
        let g = guide(&[("Core", &["a", "b"])]);
        let mut progress = ReviewProgress::default();
        progress
            .moved(&g, &g.version(), 0, at(0, "Core", Some(1), Some("b")))
            .unwrap();
        let gone = progress.resume(None, &files(&["a"]));
        assert!(matches!(
            gone.state,
            ResumeState::Gone {
                reason: GoneReason::GuideDeleted,
                ..
            }
        ));
        assert_eq!(gone.guide, None);
        let ResumeState::Gone {
            reason, missing, ..
        } = progress.resume(Some(&g), &files(&["a"])).state
        else {
            panic!("the file left the change");
        };
        assert_eq!(reason, GoneReason::FileRemoved);
        assert_eq!(missing, ["b"]);
    }

    #[test]
    fn a_stale_guide_keeps_its_version_and_so_its_position() {
        let mut g = guide(&[("Core", &["a"])]);
        let mut progress = ReviewProgress::default();
        progress
            .moved(&g, &g.version(), 0, at(0, "Core", None, Some("a")))
            .unwrap();
        g.digests.insert("a".into(), "changed".into());
        assert!(matches!(
            progress.resume(Some(&g), &files(&["a"])).state,
            ResumeState::Continue { .. }
        ));
    }

    fn line(kind: DiffKind, text: &str) -> DiffLine {
        DiffLine {
            kind,
            text: text.into(),
        }
    }

    fn diff(new: &[&str]) -> Vec<DiffLine> {
        let mut lines = vec![
            line(DiffKind::File, "a.rs"),
            line(DiffKind::Hunk, &format!("@@ -1,2 +1,{} @@", new.len())),
            line(DiffKind::Context, " keep"),
        ];
        lines.extend(
            new.iter()
                .map(|text| line(DiffKind::Added, &format!("+{text}"))),
        );
        lines
    }

    fn comment(quoted: &[&str], start: u32) -> Comment {
        Comment {
            id: 1,
            rev: Rev::WorkingCopy,
            anchor: Anchor {
                path: "a.rs".into(),
                side: Side::New,
                start,
                end: start + quoted.len() as u32 - 1,
            },
            quoted: quoted.iter().map(|s| (*s).to_owned()).collect(),
            text: "why".into(),
            resolved: false,
            sent: false,
            author: None,
            github: None,
        }
    }

    #[test]
    fn a_spot_is_the_same_edited_moved_or_gone_and_is_never_rebound() {
        let c = comment(&["two", "three"], 3);
        let then = diff(&["one", "two", "three"]);
        assert!(matches!(spot_now(&c, &then), SpotNow::Same { .. }));
        let context = context_of(&c, &then).unwrap();
        assert_eq!(context.before.len(), 4);
        assert_eq!(context.text, "why");
        let edited = diff(&["one", "two", "THREE"]);
        assert!(matches!(spot_now(&c, &edited), SpotNow::Edited { .. }));
        let moved = diff(&["zero", "one", "two", "three"]);
        let SpotNow::Moved { lines } = spot_now(&c, &moved) else {
            panic!("the lines read so elsewhere");
        };
        assert!(lines.iter().any(|l| l.text == "+two"));
        assert_eq!(spot_now(&c, &diff(&["x"])), SpotNow::Gone);
        assert_eq!(spot_now(&c, &[]), SpotNow::Gone);
        // The judged comment is the old rule: outdated, anchor untouched.
        assert_eq!(crate::review::judge(&c, &moved), Freshness::Outdated);
        assert_eq!(c.anchor.start, 3);
        // Lines that are not there as quoted keep no context.
        assert_eq!(context_of(&c, &edited), None);
    }

    #[test]
    fn a_quote_cannot_move_across_a_gap_between_hunks() {
        let c = comment(&["two", "three"], 3);
        let now = [
            line(DiffKind::Hunk, "@@ -9,0 +10 @@"),
            line(DiffKind::Added, "+two"),
            line(DiffKind::Hunk, "@@ -28,0 +30 @@"),
            line(DiffKind::Added, "+three"),
        ];
        assert_eq!(spot_now(&c, &now), SpotNow::Gone);
    }

    #[test]
    fn a_window_stops_at_the_headings() {
        let lines = diff(&["one", "two"]);
        let all = window(&lines, 3, 4, 10);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].text, " keep");
        assert_eq!(window(&lines, 4, 4, 1).len(), 2);
    }
}
