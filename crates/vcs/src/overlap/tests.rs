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

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A file taken back to what is committed is stat-dirty but content-clean,
/// and the `git diff` that reads the inventory then refreshes the index of
/// the repository, which writes it. That is not a change by someone else,
/// so reading it must not give up as though the repository moved under it.
#[tokio::test]
async fn a_file_restored_to_what_is_committed_is_read_though_git_refreshes_the_index() {
    let root = crate::testing::outside_repository();
    let repo = root.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("f"), "a\nb\n").unwrap();
    git(&repo, &["add", "f"]);
    git(&repo, &["commit", "-qm", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    // Edited, then restored with an hour-old modification time: its size and
    // contents match the index, its stat does not.
    std::fs::write(repo.join("f"), "a\nX\n").unwrap();
    std::fs::write(repo.join("f"), "a\nb\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(repo.join("f"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let common = tsumugi_sys::fs::canonicalize(repo.join(".git")).unwrap();
    for round in 0..2 {
        let inventory = inventory(&repo, &common, Baseline::Recorded(&base))
            .await
            .unwrap_or_else(|| panic!("round {round}: the inventory is not read"));
        assert!(inventory.paths.is_empty(), "round {round}");
        assert!(inventory.complete, "round {round}");
    }
}
