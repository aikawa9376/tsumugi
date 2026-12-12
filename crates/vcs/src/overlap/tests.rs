use super::*;

#[test]
fn old_ranges_measure_touching_in_gap_coordinates() {
    let line_10 = old_range(b"-10").unwrap();
    for (span, touch) in [
        ("-8", false),
        ("-9", true),
        ("-10", true),
        ("-11", true),
        ("-12", false),
        ("-8,2", true),
        ("-8,0", false),
        ("-9,0", true),
        ("-10,0", true),
        ("-11,0", false),
    ] {
        assert_eq!(
            line_10.touches(old_range(span.as_bytes()).unwrap()),
            touch,
            "{span}"
        );
    }
    assert_eq!(old_range(b"-0,0"), Some(OldRange { first: 0, last: 0 }));
    assert_eq!(old_range(b"-0"), None);
    assert_eq!(old_range(b"-4294967295,3"), None);
}

#[test]
fn only_a_complete_plain_patch_yields_ranges() {
    let patch = b"diff --git a/x b/x\nindex old..new 100644\n--- a/x\n+++ b/x\n@@ -10 +10 @@\n-old\n+new\n@@ -17,0 +18 @@\n+inserted\n\\ No newline at end of file\n";
    assert_eq!(
        patch_ranges(patch, "old", "new", "100644"),
        Some(vec![
            old_range(b"-10").unwrap(),
            old_range(b"-17,0").unwrap()
        ])
    );
    for malformed in [
        &patch[..patch.len() - 5],
        &patch[..patch.iter().position(|b| *b == b'+').unwrap()],
        b"diff --git a/x b/x\nindex old..new 100644\nBinary files a/x and b/x differ\n",
        b"diff --git a/x b/x\nold mode 100644\nnew mode 100755\nindex old..new\n--- a/x\n+++ b/x\n@@ -10 +10 @@\n-old\n+new\n",
        b"diff --git a/x b/x\nindex old..new 100644\n--- a/x\n+++ b/x\n@@ -10 +10 @@\n-old\n",
        b"diff --git a/x b/x\nindex old..new 100644\n--- a/x\n+++ b/x\n@@ -10 +10 @@\n-old\n+nu\0ll\n",
    ] {
        assert_eq!(patch_ranges(malformed, "old", "new", "100644"), None);
    }
    assert_eq!(patch_ranges(patch, "other", "new", "100644"), None);
    assert_eq!(patch_ranges(patch, "old", "other", "100644"), None);
}
