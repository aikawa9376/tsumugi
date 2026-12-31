#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_preserves_local_paths_in_order() {
        let list = b"# comment\r\nfile:///tmp/a%20b\r\n\r\nhttps://example.org/a\r\nfile://server/tmp/x\r\nfile://localhost/tmp/%E6%97%A5%23.txt\r\n";
        assert_eq!(
            paths(list),
            [PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/日#.txt")]
        );
    }

    #[test]
    fn a_single_file_needs_no_final_newline() {
        assert_eq!(paths(b"file:///tmp/a+b"), [PathBuf::from("/tmp/a+b")]);
    }
}
