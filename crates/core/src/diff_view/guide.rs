use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use tsumugi_model::repository::DiffLine;
use tsumugi_model::review::{GuideDraft, GuideFreshness, GuideKind, GuideSection, JudgedGuide};

use super::{hunk_starts, parts};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideOffer<'a> {
    None,
    Generate,
    Regenerate(&'a [String]),
}

impl<'a> GuideOffer<'a> {
    pub fn for_guide(guide: Option<&'a JudgedGuide>) -> Self {
        match guide.map(|g| &g.freshness) {
            None => Self::Generate,
            Some(GuideFreshness::Fresh) => Self::None,
            Some(GuideFreshness::Stale { paths }) => Self::Regenerate(paths),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideHeading {
    pub id: usize,
    pub kind: Option<GuideKind>,
    pub title: String,
    pub explanation: String,
    pub files: usize,
    pub hunks: usize,
    pub viewed: usize,
    pub folded: bool,
    pub range: Range<usize>,
}

/// The same line diff in the guide's order, with section cards at the
/// boundaries of its file blocks. Every block keeps its file and hunk headers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuideLayout {
    pub sections: Vec<GuideHeading>,
    pub lines: Vec<DiffLine>,
    /// Each displayed row’s offset in the unfiltered diff stream.
    pub indices: Vec<usize>,
}

struct FileDiff {
    range: Range<usize>,
    hunks: Vec<usize>,
}

impl FileDiff {
    fn header_end(&self) -> usize {
        self.hunks.first().copied().unwrap_or(self.range.end)
    }

    fn hunk(&self, index: usize) -> Range<usize> {
        let end = self.hunks.get(index + 1).copied().unwrap_or(self.range.end);
        self.hunks[index]..end
    }

    /// A file with no hunks still has its own header and metadata to show.
    fn items(&self) -> Range<usize> {
        0..self.hunks.len().max(1)
    }
}

fn group(kind: GuideKind) -> u8 {
    match kind {
        GuideKind::Core => 0,
        GuideKind::Supporting => 1,
        GuideKind::Glue | GuideKind::Test => 2,
    }
}

impl GuideLayout {
    pub fn new(
        lines: &[DiffLine],
        draft: &GuideDraft,
        seen: &BTreeSet<String>,
        toggled: impl Fn(usize) -> bool,
    ) -> Self {
        let files: Vec<_> = parts(lines)
            .into_iter()
            .map(|(path, range)| {
                let hunks = hunk_starts(&lines[range.clone()])
                    .into_iter()
                    .map(|i| range.start + i)
                    .collect();
                (path, FileDiff { range, hunks })
            })
            .collect();
        let by_path: HashMap<_, _> = files
            .iter()
            .enumerate()
            .map(|(i, (path, _))| (path.as_str(), i))
            .collect();
        let mut covered = vec![BTreeSet::new(); files.len()];
        let mut sections: Vec<_> = draft.sections.iter().enumerate().collect();
        sections.sort_by_key(|(_, section)| group(section.kind));
        let mut layout = Self::default();
        for (id, section) in sections {
            let mut selected: Vec<(usize, Vec<usize>)> = Vec::new();
            for item in &section.items {
                let Some(&file) = by_path.get(item.path.as_str()) else {
                    continue;
                };
                let diff = &files[file].1;
                let indices = match &item.hunks {
                    Some(hunks) => hunks
                        .iter()
                        .filter_map(|n| n.checked_sub(1).filter(|&i| i < diff.hunks.len()))
                        .collect(),
                    None => diff.items().collect::<Vec<_>>(),
                };
                if indices.is_empty() {
                    continue;
                }
                let existing = selected.iter().position(|(i, _)| *i == file);
                let hunks = if let Some(at) = existing {
                    &mut selected[at].1
                } else {
                    selected.push((file, Vec::new()));
                    &mut selected.last_mut().expect("file just added").1
                };
                for i in indices {
                    if !hunks.contains(&i) {
                        hunks.push(i);
                    }
                    covered[file].insert(i);
                }
            }
            let folded = (group(section.kind) == 2) ^ toggled(id);
            layout.push_section(
                lines,
                &files,
                seen,
                selected,
                GuideHeading::new(id, Some(section), folded),
            );
        }
        let other = files
            .iter()
            .enumerate()
            .filter_map(|(file, (_, diff))| {
                let hunks: Vec<_> = diff
                    .items()
                    .filter(|i| !covered[file].contains(i))
                    .collect();
                (!hunks.is_empty()).then_some((file, hunks))
            })
            .collect::<Vec<_>>();
        if !other.is_empty() {
            let id = draft.sections.len();
            layout.push_section(
                lines,
                &files,
                seen,
                other,
                GuideHeading::new(id, None, toggled(id)),
            );
        }
        layout
    }

    fn push_section(
        &mut self,
        source: &[DiffLine],
        files: &[(String, FileDiff)],
        seen: &BTreeSet<String>,
        selected: Vec<(usize, Vec<usize>)>,
        mut heading: GuideHeading,
    ) {
        heading.files = selected.len();
        heading.range.start = self.lines.len();
        for (file, indices) in selected {
            let (path, diff) = &files[file];
            let viewed = seen.contains(path);
            heading.viewed += usize::from(viewed);
            if !diff.hunks.is_empty() {
                heading.hunks += indices.len();
            }
            if heading.folded {
                continue;
            }
            if viewed {
                self.extend(source, diff.range.start..diff.range.start + 1);
            } else {
                self.extend(source, diff.range.start..diff.header_end());
                if !diff.hunks.is_empty() {
                    for i in indices {
                        self.extend(source, diff.hunk(i));
                    }
                }
            }
        }
        heading.range.end = self.lines.len();
        self.sections.push(heading);
    }

    fn extend(&mut self, source: &[DiffLine], range: Range<usize>) {
        self.lines.extend_from_slice(&source[range.clone()]);
        self.indices.extend(range);
    }
}

impl GuideHeading {
    fn new(id: usize, section: Option<&GuideSection>, folded: bool) -> Self {
        Self {
            id,
            kind: section.map(|s| s.kind),
            title: section.map_or_else(|| "Other changes".into(), |s| s.title.clone()),
            explanation: section.map_or_else(String::new, |s| s.explanation.clone()),
            files: 0,
            hunks: 0,
            viewed: 0,
            folded,
            range: 0..0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff_view::{Unpatchable, new_line_at, patch, patch_guided};
    use crate::review::{Pane, Reading, Target};
    use tsumugi_model::repository::{DiffKind::*, Rev};
    use tsumugi_model::review::{Guide, GuideDraft, GuideItem, Side};

    fn stream() -> Vec<DiffLine> {
        [
            (File, "a.rs"),
            (Hunk, "@@ -2 +3 @@"),
            (Removed, "-old"),
            (Added, "+first"),
            (Hunk, "@@ -12 +14 @@"),
            (Removed, "-prior"),
            (Added, "+second"),
            (File, "b.rs"),
            (Hunk, "@@ -30 +40 @@"),
            (Added, "+helper"),
            (File, "image.png"),
            (Context, "Binary file"),
        ]
        .into_iter()
        .map(|(kind, text)| DiffLine {
            kind,
            text: text.into(),
        })
        .collect()
    }

    fn section(
        title: &str,
        kind: GuideKind,
        path: &str,
        hunks: Option<Vec<usize>>,
    ) -> GuideSection {
        GuideSection {
            title: title.into(),
            kind,
            explanation: String::new(),
            items: vec![GuideItem {
                path: path.into(),
                hunks,
            }],
        }
    }

    fn guide(sections: Vec<GuideSection>) -> JudgedGuide {
        JudgedGuide {
            guide: Guide {
                rev: Rev::WorkingCopy,
                draft: GuideDraft {
                    summary: "Summary".into(),
                    sections,
                },
                digests: Default::default(),
            },
            freshness: GuideFreshness::Fresh,
        }
    }

    #[test]
    fn guide_groups_sections_stably_and_keeps_the_original_hunk_numbers() {
        let lines = stream();
        let g = guide(vec![
            section("Tests", GuideKind::Test, "b.rs", None),
            section("Support", GuideKind::Supporting, "b.rs", None),
            section("Second", GuideKind::Core, "a.rs", Some(vec![2])),
            section("First", GuideKind::Core, "a.rs", Some(vec![1])),
            section("Glue", GuideKind::Glue, "image.png", None),
        ]);
        let layout = GuideLayout::new(&lines, &g.guide.draft, &BTreeSet::new(), |_| false);
        let titles = layout
            .sections
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>();
        assert_eq!(titles, ["Second", "First", "Support", "Tests", "Glue"]);
        assert_eq!(
            layout.lines[layout.sections[0].range.clone()],
            [
                lines[0].clone(),
                lines[4].clone(),
                lines[5].clone(),
                lines[6].clone()
            ]
        );
        assert_eq!(new_line_at(&layout.lines, 3), Some(14));
        assert_eq!(new_line_at(&layout.lines, 7), Some(3));
    }

    #[test]
    fn glue_and_test_sections_start_folded_and_can_be_opened() {
        let lines = stream();
        let g = guide(vec![
            section("Glue", GuideKind::Glue, "a.rs", None),
            section("Tests", GuideKind::Test, "b.rs", None),
        ]);
        let layout = GuideLayout::new(&lines, &g.guide.draft, &BTreeSet::new(), |_| false);
        assert!(layout.sections[0].folded && layout.sections[0].range.is_empty());
        assert!(layout.sections[1].folded && layout.sections[1].range.is_empty());
        let layout = GuideLayout::new(&lines, &g.guide.draft, &BTreeSet::new(), |id| id == 1);
        assert!(!layout.sections[1].folded);
        assert_eq!(layout.lines[layout.sections[1].range.clone()], lines[7..10]);
    }

    #[test]
    fn section_progress_counts_unique_viewed_files_even_when_folded() {
        let lines = stream();
        let mut test = section("Tests", GuideKind::Test, "a.rs", Some(vec![1]));
        test.items.extend([
            GuideItem {
                path: "a.rs".into(),
                hunks: Some(vec![2]),
            },
            GuideItem {
                path: "b.rs".into(),
                hunks: None,
            },
        ]);
        let g = guide(vec![test]);
        let layout = GuideLayout::new(
            &lines,
            &g.guide.draft,
            &BTreeSet::from(["a.rs".into()]),
            |_| false,
        );
        let section = &layout.sections[0];
        assert_eq!((section.viewed, section.files, section.hunks), (1, 2, 3));
    }

    #[test]
    fn a_guide_line_uses_the_same_comment_anchor_and_neovim_line_as_in_files() {
        let lines = stream();
        let g = guide(vec![section(
            "Second",
            GuideKind::Core,
            "a.rs",
            Some(vec![2]),
        )]);
        let layout = GuideLayout::new(&lines, &g.guide.draft, &BTreeSet::new(), |_| false);
        let rev = Rev::WorkingCopy;
        let comment = |lines: &[DiffLine], at| {
            let mut pane = Pane::default();
            pane.place(at);
            pane.comment(&Reading::new(lines, "", &rev, &[]));
            let crate::review::Mode::Writing {
                target: Target::Add { anchor, .. },
                ..
            } = pane.mode
            else {
                panic!("no comment");
            };
            anchor
        };
        let guide_anchor = comment(&layout.lines, 3);
        assert_eq!(guide_anchor, comment(&lines, 6));
        assert_eq!((guide_anchor.side, guide_anchor.start), (Side::New, 14));
        assert_eq!(new_line_at(&layout.lines, 3), new_line_at(&lines, 6));
    }

    #[test]
    fn other_changes_contains_uncovered_files_and_unmentioned_hunks() {
        let lines = stream();
        let g = guide(vec![section(
            "Second",
            GuideKind::Core,
            "a.rs",
            Some(vec![0, 2, 9]),
        )]);
        let layout = GuideLayout::new(&lines, &g.guide.draft, &BTreeSet::new(), |_| false);
        let other = layout.sections.last().unwrap();
        assert_eq!(other.title, "Other changes");
        assert_eq!((other.files, other.hunks), (3, 2));
        assert_eq!(
            &layout.lines[other.range.clone()],
            [&lines[..4], &lines[7..]].concat()
        );
    }

    #[test]
    fn the_guide_can_stage_a_later_hunk_without_losing_file_metadata() {
        let lines = stream();
        let g = guide(vec![section("Full file", GuideKind::Core, "a.rs", None)]);
        let layout = GuideLayout::new(&lines, &g.guide.draft, &BTreeSet::new(), |_| false);
        let hunk = [&lines[..1], &lines[4..7]].concat();
        assert_eq!(
            patch_guided(&layout.lines, 4, 4, false),
            patch(&hunk, 1, 1, false)
        );
        assert_eq!(
            patch_guided(&layout.lines, 6, 6, true),
            patch(&hunk, 3, 3, true)
        );
        let mut renamed = layout.lines;
        renamed.insert(
            1,
            DiffLine {
                kind: Context,
                text: "Renamed".into(),
            },
        );
        assert_eq!(
            patch_guided(&renamed, 5, 5, false),
            Err(Unpatchable::WholeFile)
        );
    }

    #[test]
    fn missing_guide_offers_generation_and_stale_guide_offers_regeneration() {
        assert_eq!(GuideOffer::for_guide(None), GuideOffer::Generate);
        let mut g = guide(Vec::new());
        assert_eq!(GuideOffer::for_guide(Some(&g)), GuideOffer::None);
        let paths = vec!["a.rs".to_string()];
        g.freshness = GuideFreshness::Stale {
            paths: paths.clone(),
        };
        assert_eq!(
            GuideOffer::for_guide(Some(&g)),
            GuideOffer::Regenerate(&paths)
        );
    }
}
