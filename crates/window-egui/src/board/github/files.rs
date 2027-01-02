#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_has_a_letter_and_semantic_ink_even_for_unknown_changes() {
        assert_eq!(status("added"), ("A", "--done"));
        assert_eq!(status("removed"), ("D", "--fail"));
        assert_eq!(status("renamed"), ("R", "--coord"));
        assert_eq!(status("modified"), ("M", "--wait"));
        assert_eq!(status("changed"), ("M", "--wait"));
    }

    #[test]
    fn patch_keeps_row_indices_and_strips_only_the_diff_marker() {
        let patch = "@@ -1 +1 @@\n---x\n+++x\n context\n+\n";
        let (code, rows) = split(patch);
        assert_eq!(code, "\n--x\n++x\ncontext\n\n");
        assert_eq!(rows.len(), 5);
        assert_eq!(&patch[rows[0].clone()], "@@ -1 +1 @@");
        assert_eq!(&patch[rows[3].clone()], " context");
    }

    #[test]
    fn a_single_file_opens_once_and_refresh_preserves_manual_collapse() {
        let mut page = Page::default();
        page.sync_files(&["only"], true);
        assert!(page.expanded_files.remove("only"));
        page.sync_files(&["only"], false);
        assert!(page.expanded_files.is_empty());
        page.sync_files(&["one", "two"], true);
        assert!(page.expanded_files.is_empty());
        page.expanded_files.insert("one".into());
        page.sync_files(&["two"], false);
        assert!(!page.expanded_files.contains("one"));
    }
}
