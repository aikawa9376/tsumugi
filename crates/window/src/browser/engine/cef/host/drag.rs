use super::*;

#[test]
fn only_local_files_in_an_external_drop_become_paths(){
    let drop=content(["file:///tmp/a%20b","https://example.org/"],String::new());
    assert_eq!(drop.files,["/tmp/a b"]);
    assert_eq!(drop.url,"https://example.org/");
}
