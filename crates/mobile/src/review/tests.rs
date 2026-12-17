use super::*;
use tsumugi_model::repository::{DiffKind as GitKind, DiffLine as GitLine};

#[test]
fn the_review_file_numbers_both_sides_and_marks_unicode_words_in_utf16() {
    let line = |kind, text: &str| GitLine {
        kind,
        text: text.into(),
    };
    let patch = [
        line(GitKind::Hunk, "@@ -9,2 +12,2 @@"),
        line(GitKind::Removed, "-let 名前 = 🐈古;"),
        line(GitKind::Added, "+let 名前 = 🐈新;"),
        line(GitKind::Context, " return;"),
    ];
    let lines = [
        vec![],
        vec![(
            patch[1].text.find('古').unwrap(),
            patch[1].text.find(';').unwrap(),
        )],
        vec![(
            patch[2].text.find('新').unwrap(),
            patch[2].text.find(';').unwrap(),
        )],
        vec![],
    ];
    let file = file("src/メモ.rs", &patch, lines.to_vec());
    let lines = &file.hunks[0].lines;
    assert_eq!(file.hunks[0].number, Some(1));
    assert_eq!((lines[0].old, lines[0].new), (Some(9), None));
    assert_eq!((lines[1].old, lines[1].new), (None, Some(12)));
    assert_eq!((lines[2].old, lines[2].new), (Some(10), Some(13)));
    assert_eq!(lines[1].code.language.as_deref(), Some("rust"));
    assert_eq!(lines[1].code.text, "let 名前 = 🐈新;");
    let units: Vec<_> = lines[1].code.text.encode_utf16().collect();
    let mark = &lines[1].words[0];
    assert_eq!(
        String::from_utf16_lossy(&units[mark.start as usize..mark.end as usize]),
        "新"
    );
}

#[test]
fn review_comments_and_viewed_marks_belong_to_the_snapshot_change() {
    use tsumugi_model::repository::Rev;
    use tsumugi_model::review::Viewed;
    use tsumugi_protocol::MobileReviewFile;

    let rev = Rev::Base("base".into());
    let current = MobileReviewFile {
        path: "test.rs".into(),
        added: 2,
        removed: 1,
        digest: "after".into(),
    };
    let mark = |rev, digest: &str| Viewed {
        rev,
        path: current.path.clone(),
        digest: digest.into(),
    };
    assert!(!viewed(
        &rev,
        &current,
        &[mark(Rev::WorkingCopy, "after"), mark(rev.clone(), "before")]
    ));
    assert!(viewed(&rev, &current, &[mark(rev.clone(), "after")]));
}

fn overview(range: WireRange, worktree_base: Option<&str>) -> MobileReviewOverview {
    MobileReviewOverview {
        scope: ReviewScope {
            worktree: "/work".into(),
            rev: match (range, worktree_base) {
                (WireRange::Worktree, Some(_)) => Rev::Base("abc".into()),
                _ => Rev::WorkingCopy,
            },
        },
        files: Vec::new(),
        generation: None,
        range,
        worktree_base: worktree_base.map(str::to_owned),
    }
}

fn shown(overview: MobileReviewOverview, supported: bool) -> ReviewSnapshot {
    snapshot(overview, None, Vec::new(), &[], supported)
}

#[test]
fn a_review_says_what_it_is_compared_with_and_whether_the_range_can_be_switched() {
    let whole = shown(overview(WireRange::Worktree, Some("main")), true);
    assert_eq!(
        whole.comparison,
        ReviewComparison::Base {
            name: "main".into()
        }
    );
    assert!(whole.range_choosable);
    assert!(!whole.target.uncommitted_only);
    assert_eq!(whole.target.base.as_deref(), Some("abc"));

    // Only the uncommitted changes are shown, and the whole change is one
    // switch away.
    let wip = shown(overview(WireRange::Uncommitted, Some("main")), true);
    assert_eq!(wip.comparison, ReviewComparison::Uncommitted);
    assert!(wip.range_choosable);
    assert!(wip.target.uncommitted_only);
    assert_eq!(wip.target.base, None);

    // A worktree without a base has the one change, so there is nothing to
    // switch to.
    let alone = shown(overview(WireRange::Worktree, None), true);
    assert_eq!(alone.comparison, ReviewComparison::Uncommitted);
    assert!(!alone.range_choosable);
    assert!(!alone.target.uncommitted_only);
}

#[test]
fn a_work_host_without_the_range_is_not_said_to_compare_with_anything_and_cannot_switch() {
    // Its overview carries neither field, so what it is against is unknown
    // rather than the uncommitted changes.
    let old = shown(overview(WireRange::Worktree, None), false);
    assert_eq!(old.comparison, ReviewComparison::Unknown);
    assert!(!old.range_choosable);
    let old = shown(overview(WireRange::Worktree, Some("main")), false);
    assert_eq!(old.comparison, ReviewComparison::Unknown);
    assert!(!old.range_choosable);
}

#[test]
fn a_target_keeps_the_range_it_was_read_in_through_the_scope_the_host_checks() {
    let target = |uncommitted_only| ReviewTarget {
        worktree: "/work".into(),
        base: None,
        uncommitted_only,
    };
    assert_eq!(target(false).range(), WireRange::Worktree);
    assert_eq!(target(true).range(), WireRange::Uncommitted);
    assert_eq!(range_of(true), WireRange::Uncommitted);
    assert_eq!(range_of(false), WireRange::Worktree);
    // The same scope, but two targets: the range is what tells them apart.
    assert_ne!(target(false), target(true));
    assert_eq!(
        ReviewScope::from(target(true)),
        ReviewScope::from(target(false))
    );
}
