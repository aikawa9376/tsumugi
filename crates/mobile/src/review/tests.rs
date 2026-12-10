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
