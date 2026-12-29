#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::links::{ImageFile, Links, Touch};
    use tsumugi_protocol::{MessagePictures, TranscriptRead};

    fn resolve(rows: &[&str]) -> Option<PathBuf> {
        let file = ImageFile {
            path: "/work/a.png".into(),
            touch: Touch::Read,
            at_ms: Some(10),
        };
        let read = SessionRead {
            links: Some(Links {
                images: vec![file.clone(), file],
                ..Default::default()
            }),
            transcript: Some(TranscriptRead {
                pictures: vec![MessagePictures {
                    message: 0,
                    paths: vec!["/work/sub/a.png".into(), "/tmp/long name.png".into()],
                    stamps: Default::default(),
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        original(&read, Some(Path::new("/work")), rows.len(), |i| {
            rows[i].to_string()
        })
    }

    #[test]
    fn nearest_read_wins_even_when_another_folder_has_the_same_name() {
        assert_eq!(
            resolve(&["Read /work/sub/a.png", "Read ./a.png", ""]),
            Some("/work/a.png".into())
        );
        assert_eq!(
            resolve(&["Read a.png", "Read(sub/a.png)"]),
            Some("/work/sub/a.png".into())
        );
    }

    #[test]
    fn a_wrapped_path_takes_precedence_over_its_last_row() {
        assert_eq!(
            resolve(&["Read /work/sub/", "a.png"]),
            Some("/work/sub/a.png".into())
        );
        assert_eq!(
            resolve(&["Read '/tmp/long na", "me.png'"]),
            Some("/tmp/long name.png".into())
        );
    }

    #[test]
    fn unknown_ambiguous_and_distant_paths_leave_the_drawing_alone() {
        for rows in [
            &["Read /other/a.png"][..],
            &["Read /work/a.png /work/sub/a.png"],
            &["Read a.png", "", "", "", ""],
            &["plot"],
            &["Read a.png", "Read missing.png"],
        ] {
            assert_eq!(resolve(rows), None, "{rows:?}");
        }
    }
}
