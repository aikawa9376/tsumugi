//! Opening the original of a picture an agent drew in the console, told from
//! the session's last reported files.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tsumugi_model::links::is_image;
use tsumugi_protocol::SessionRead;

use crate::{content::Tab, host::Work, tree};

/// How many of the newest images of a session a drawn picture is compared
/// with.
const COMPARED: usize = 60;

/// What opens for a picture clicked. The file named in the rows right above
/// it is its original; an agent that names none there is answered by `alike`,
/// which picks, of the small copies of the session's images, newest first,
/// the one that shows the same. Without either the picture opens as drawn.
pub fn target(
    tab: &Tab,
    id: u64,
    [width, height]: [u32; 2],
    top: f32,
    work: Option<Work<'_>>,
    rows: impl FnOnce(Range<usize>) -> Vec<String>,
    alike: impl FnOnce(Vec<SmallCopy>) -> Option<PathBuf>,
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
        if let Some(path) = original(read, cwd, &lines).or_else(|| alike(copies(read))) {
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

/// An image's file and its small copy, a `data:` URL.
pub type SmallCopy = (PathBuf, Arc<str>);

/// The small copies of the session's images, newest first.
fn copies(read: &SessionRead) -> Vec<SmallCopy> {
    let mut images: Vec<_> = read.links.iter().flat_map(|l| &l.images).collect();
    images.sort_by_key(|file| std::cmp::Reverse(file.at_ms));
    images
        .into_iter()
        .filter_map(|file| {
            let copy = read.thumbs.get(&file.path)?.clone()?;
            Some((PathBuf::from(&file.path), copy))
        })
        .take(COMPARED)
        .collect()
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
    fn a_picture_with_no_file_named_above_it_opens_the_image_that_looks_the_same() {
        let file = |path: &str, at_ms| ImageFile {
            path: path.into(),
            touch: Touch::Read,
            at_ms,
        };
        let read = SessionRead {
            links: Some(Links {
                images: vec![
                    file("/work/old.png", Some(1)),
                    file("/work/new.png", Some(3)),
                    file("/work/unread.png", Some(2)),
                ],
                ..Default::default()
            }),
            thumbs: [
                ("/work/old.png".to_owned(), Some("old".into())),
                ("/work/new.png".to_owned(), Some("new".into())),
                ("/work/unread.png".to_owned(), None),
            ]
            .into(),
            ..Default::default()
        };
        let mut work = tsumugi_protocol::WorkSnapshot::default();
        work.details.sessions.insert("s".into(), read);
        let tab = Tab::Session(crate::testing::here(), "s".into());
        let open = |row: &str, pick: fn(&[SmallCopy]) -> Option<PathBuf>| {
            let row = row.to_owned();
            let rows = move |_| vec![row];
            let alike = |copies: Vec<_>| pick(&copies);
            target(
                &tab,
                7,
                [40, 30],
                5.0,
                Some(Work::whole(&work)),
                rows,
                alike,
            )
        };
        let seen = open("● Catching how it looks", |copies| {
            let paths: Vec<_> = copies.iter().map(|(p, _)| p.to_str().unwrap()).collect();
            assert_eq!(paths, ["/work/new.png", "/work/old.png"]);
            Some(copies[1].0.clone())
        });
        assert!(matches!(seen, Some(Tab::Viewer(_, path)) if path == Path::new("/work/old.png")));
        // The file named above it is its original, whatever looks alike.
        let named = open("Read /work/new.png", |copies| Some(copies[1].0.clone()));
        assert!(matches!(named, Some(Tab::Viewer(_, path)) if path == Path::new("/work/new.png")));
        let none = open("● Catching how it looks", |_| None);
        assert!(matches!(none, Some(Tab::Drawn { id: 7, .. })));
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
