use super::*;
use tsumugi_model::repository::DiffKind;

#[test]
fn mobile_file_summaries_use_the_desktop_viewed_digest() {
    let line = |kind, text: &str| DiffLine {
        kind,
        text: text.into(),
    };
    let lines = [
        line(DiffKind::File, "src/メモ.rs"),
        line(DiffKind::Hunk, "@@ -1 +1 @@"),
        line(DiffKind::Removed, "-let a = 0;"),
        line(DiffKind::Added, "+let a = 1;"),
        line(DiffKind::File, "image.png"),
    ];
    let files = summarize(&lines, &[("src/メモ.rs".to_owned(), (18, 8))].into());
    assert_eq!(files[0].path, "src/メモ.rs");
    assert_eq!((files[0].added, files[0].removed), (18, 8));
    assert_eq!(files[0].digest, tsumugi_model::review::digest(&lines[..4]));
    assert_eq!(files[1].path, "image.png");
    assert_eq!((files[1].added, files[1].removed), (0, 0));
}
