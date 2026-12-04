use super::*;
use std::io::Cursor;

#[tokio::test]
async fn publication_is_monotonic_and_an_open_download_keeps_its_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("android-apk");
    let offered = publish_apk(&path, 2, Cursor::new(b"first")).unwrap();
    assert_eq!(
        publish_apk(&path, 2, Cursor::new(b"first")).unwrap(),
        offered
    );
    assert!(publish_apk(&path, 2, Cursor::new(b"changed")).is_err());
    assert!(publish_apk(&path, 1, Cursor::new(b"old")).is_err());
    let (old, mut opened) = open_apk(&path).await.unwrap().unwrap();
    assert_eq!(old, offered);
    let next = publish_apk(&path, 3, Cursor::new(b"second")).unwrap();
    assert_eq!(open_apk(&path).await.unwrap().unwrap().0, next);
    let mut data = Vec::new();
    opened.read_to_end(&mut data).await.unwrap();
    assert_eq!(data, b"first");
}

#[tokio::test]
async fn a_short_or_modified_download_is_refused_before_it_replaces_the_output_file() {
    let dir = tempfile::tempdir().unwrap();
    let apk = dir.path().join("android-apk");
    let output = dir.path().join("download.apk");
    let offered = publish_apk(&apk, 2, Cursor::new(b"first")).unwrap();
    std::fs::write(&output, b"existing").unwrap();
    for invalid in [b"firs".as_slice(), b"other".as_slice()] {
        assert!(receive_apk(invalid, offered, &output).await.is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"existing");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    receive_apk(b"first".as_slice(), offered, &output)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), b"first");
}
