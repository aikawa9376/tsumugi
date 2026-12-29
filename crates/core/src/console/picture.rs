//! Opening a terminal preview using only the session's last reported files.

use std::ops::Range;
use std::path::{Path, PathBuf};

use tsumugi_model::links::is_image;
use tsumugi_protocol::SessionRead;

use crate::{content::Tab, host::Work, tree};

pub fn target(
    tab: &Tab,
    id: u64,
    [width, height]: [u32; 2],
    top: f32,
    work: Option<Work<'_>>,
    rows: impl FnOnce(Range<usize>) -> Vec<String>,
) -> Option<Tab> {
    let Tab::Session(environment, session) = tab else {
        return None;
    };
    if let Some(work) = work
        && let Some(read) = work.details.sessions.get(session)
    {
        let cwd = tree::nav::find(work.tree.tree(), session).map(|(_, s)| s.cwd.as_path());
        let end = top.floor() as usize;
        let lines = rows(above(end));
        if let Some(path) = original(read, cwd, &lines) {
            return Some(Tab::Viewer(environment.clone(), path));
        }
    }
    Some(Tab::Drawn {
        environment: environment.clone(),
        session: session.clone(),
        id,
        width,
        height,
    })
}

fn above(end: usize) -> Range<usize> {
    end.saturating_sub(4)..end
}

fn known(read: &SessionRead, path: &Path) -> bool {
    read.links.as_ref().is_some_and(|links| {
        links
            .images
            .iter()
            .any(|file| Path::new(&file.path) == path)
    }) || read.transcript.as_ref().is_some_and(|t| {
        t.pictures
            .iter()
            .any(|p| p.paths.iter().any(|file| file == path))
    })
}

fn paths(line: &str) -> impl Iterator<Item = &str> {
    line.split(['(', ')', '[', ']', '<', '>', '"', '\'', '`', ','])
        .flat_map(|part| {
            let part = part.trim();
            let part = part
                .split_once("Read ")
                .map_or(part, |(_, path)| path.trim());
            let whole = is_image(part)
                && part
                    .split_whitespace()
                    .filter(|word| is_image(word))
                    .count()
                    <= 1;
            whole.then_some(part).into_iter().chain(
                part.split_whitespace()
                    .filter(move |word| !whole && is_image(word)),
            )
        })
}

fn original(read: &SessionRead, cwd: Option<&Path>, lines: &[String]) -> Option<PathBuf> {
    let resolve = |name: &str| {
        let path = Path::new(name);
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            cwd?.join(path.strip_prefix(".").unwrap_or(path))
        };
        known(read, &path).then_some(path)
    };
    for (i, line) in lines.iter().enumerate().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // A continuation can itself be a valid filename in the session folder.
        if let Some(previous) = i.checked_sub(1).map(|n| lines[n].trim_end())
            && !previous.is_empty()
            && paths(previous).next().is_none()
        {
            let joined = format!("{previous}{line}");
            let mut wrapped = paths(&joined);
            if let Some(name) = wrapped.next()
                && wrapped.next().is_none()
                && let Some(path) = resolve(name)
            {
                return Some(path);
            }
            if previous.contains('/') && !line.contains("Read") && is_image(line) {
                return None;
            }
        }
        let mut names = paths(line);
        if let Some(name) = names.next() {
            return if names.next().is_none() {
                resolve(name)
            } else {
                None
            };
        }
    }
    None
}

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
        original(
            &read,
            Some(Path::new("/work")),
            &rows[above(rows.len())]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn nearest_read_wins_even_when_another_folder_has_the_same_name() {
        assert_eq!(
            resolve(&["Read /work/sub/a.png", "● Read ./a.png", ""]),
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
            &["Read /other/prefix", "a.png"],
            &["Read /work/a.png /work/sub/a.png"],
            &["Read a.png", "", "", "", ""],
            &["plot"],
            &["Read a.png", "Read missing.png"],
        ] {
            assert_eq!(resolve(rows), None, "{rows:?}");
        }
    }
}
