//! The colours of a diff's code, told by the whole of both versions of each
//! file: a hunk alone may start inside a comment or a string.
use super::{DiffKind, DiffLine, State, notes};
use crate::syntax;
use eframe::egui;
use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::mpsc,
};
use tsumugi_core::diff_view::{self, Source};
use tsumugi_model::{
    EnvironmentId,
    repository::{Change, Rev},
};
use tsumugi_protocol::{Answer, Ask};

/// The most files read at once; the others in sight wait their turn.
const AT_ONCE: usize = 3;

/// One version of a file and the colours of its lines.
struct Version {
    text: String,
    lines: Vec<Range<usize>>,
    spans: syntax::Lines,
    scopes: Vec<syntax::Scope>,
}

impl Version {
    fn new(text: String, language: &str) -> Self {
        let mut end = 0;
        let lines = text
            .split_inclusive('\n')
            .map(|line| {
                let start = end;
                end += line.len();
                start..start + line.trim_end_matches(['\r', '\n']).len()
            })
            .collect();
        let (spans, scopes) = syntax::highlight_with_scopes(&text, language);
        Self {
            text,
            lines,
            spans,
            scopes,
        }
    }

    /// The colours of the line `number`, counted from one, if it still reads
    /// `text`: the worktree may have changed since the diff was made.
    fn line(&self, number: u32, text: &str) -> Option<&[syntax::Span]> {
        let at = (number as usize).checked_sub(1)?;
        let same = self.text[self.lines.get(at)?.clone()] == *text.trim_end_matches('\r');
        same.then(|| self.spans.get(at).map_or(&[][..], Vec::as_slice))
    }
}

/// The most scopes named around a hunk, and among the lines hidden before it.
const AROUND: usize = 3;
const AMONG: usize = 2;

/// Where in the file the line `at` is, by the innermost of `scopes` around
/// it; outside all of them, what begins in the `hidden` lines before it.
/// Lines are counted from zero.
fn place(scopes: &[syntax::Scope], at: usize, hidden: usize) -> Option<String> {
    let around: Vec<_> = scopes
        .iter()
        .filter(|scope| scope.lines.contains(&at))
        .map(|scope| &*scope.label)
        .collect();
    if !around.is_empty() {
        let over = around.len().saturating_sub(AROUND);
        let more = if over > 0 { "… › " } else { "" };
        return Some(format!("{more}{}", around[over..].join(" › ")));
    }
    let mut end = 0;
    let mut among = vec![];
    for scope in scopes {
        // Each comes before those inside it.
        if scope.lines.start < end {
            continue;
        }
        end = scope.lines.end;
        if (at.saturating_sub(hidden)..at).contains(&scope.lines.start) {
            among.push(&*scope.label);
        }
    }
    let named = among.iter().take(AMONG).copied().collect::<Vec<_>>();
    let named = named.join(", ");
    match among.len() {
        0 => None,
        n if n > AMONG => Some(format!("{named} (+{})", n - AMONG)),
        _ => Some(named),
    }
}

type Read = (usize, Option<Version>);

/// Both versions of a file, those read for an earlier diff until the new ones
/// are there.
#[derive(Default)]
struct File {
    /// The digest of the diff and the `syntax::rev` they were asked for.
    key: Option<(String, u64)>,
    versions: [Option<Version>; 2],
    reading: Option<mpsc::Receiver<Read>>,
}

/// What a tab's files are coloured by.
#[derive(Default)]
pub(super) struct Codes(HashMap<String, File>);

/// Where the versions of a tab's files are read.
pub(super) struct From<'a> {
    pub ctx: &'a egui::Context,
    pub state: &'a State,
    pub environment: &'a EnvironmentId,
    pub worktree: &'a PathBuf,
    pub rev: &'a Rev,
    pub changes: &'a [Change],
}

/// Whether the lines of `path` are code.
pub(super) fn is(path: &str) -> bool {
    syntax::of_path(Path::new(path)).is_some()
}

impl Codes {
    pub fn receive(&mut self) {
        for file in self.0.values_mut() {
            while let Some(reading) = &file.reading {
                match reading.try_recv() {
                    Ok((side, version)) => file.versions[side] = version,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => file.reading = None,
                }
            }
        }
    }

    /// Reads everything in sight again, as after a host that did not answer.
    pub fn again(&mut self) {
        for file in self.0.values_mut() {
            (file.key, file.reading) = (None, None);
        }
    }

    pub fn keep(&mut self, digests: &HashMap<String, String>) {
        self.0.retain(|path, _| digests.contains_key(path));
    }

    /// Reads `path`, which is in sight, unless what is there is of its
    /// `digest` already.
    pub fn want(&mut self, path: &str, digest: &str, from: &From<'_>) {
        let rev = syntax::rev();
        let of = |file: &File| {
            let key = file.key.as_ref();
            key.is_some_and(|(held, at)| held == digest && *at == rev)
        };
        if self.0.get(path).is_some_and(of)
            || self.0.values().filter(|f| f.reading.is_some()).count() >= AT_ONCE
        {
            return;
        }
        let Some(language) = syntax::of_path(Path::new(path)) else {
            return;
        };
        let change = from.changes.iter().find(|c| c.path == path).cloned();
        let change = change.unwrap_or_else(|| Change {
            status: "M".into(),
            path: path.to_owned(),
            from: None,
        });
        let (old, new) = diff_view::versions(from.rev, &change);
        let (tx, rx) = mpsc::channel();
        for (side, source) in [old, new].into_iter().enumerate() {
            let Some(Source { rev, path }) = source else {
                let _ = tx.send((side, None));
                continue;
            };
            let ask = Ask::DiffFile {
                worktree: from.worktree.clone(),
                rev,
                path,
            };
            let (tx, language, ctx) = (tx.clone(), language.clone(), from.ctx.clone());
            from.state.ask_in(from.environment, ask, move |answer| {
                let Answer::DiffFile { text: Some(text) } = answer else {
                    let _ = tx.send((side, None));
                    return Vec::new();
                };
                // Parsing takes too long for the threads that carry answers.
                std::thread::spawn(move || {
                    let _ = tx.send((side, Some(Version::new(text, &language))));
                    drop(tx);
                    ctx.request_repaint();
                });
                Vec::new()
            });
        }
        let file = self.0.entry(path.to_owned()).or_default();
        file.key = Some((digest.to_owned(), rev));
        file.reading = Some(rx);
    }

    /// The colours of `line`, in bytes of what follows its sign. A line both
    /// versions have is the new one's unless it stands in the `old` column.
    pub fn of(
        &self,
        path: &str,
        line: &DiffLine,
        number: notes::Numbers,
        old: bool,
    ) -> &[syntax::Span] {
        let Some(file) = self.0.get(path) else {
            return &[];
        };
        let text = line.text.get(1..).unwrap_or_default();
        let numbers = [number.old, number.new];
        let first = usize::from(!old);
        let sides = match line.kind {
            DiffKind::Removed => [0, 0],
            DiffKind::Added => [1, 1],
            _ => [first, 1 - first],
        };
        sides
            .into_iter()
            .find_map(|side| file.versions[side].as_ref()?.line(numbers[side]?, text))
            .unwrap_or_default()
    }

    /// Where in `path` the hunk of `lines` is, whose heading stands before
    /// them and which `hidden` lines come before, as the new version tells it
    /// or else the old one.
    pub fn place(
        &self,
        path: &str,
        lines: &[DiffLine],
        numbers: &[notes::Numbers],
        hidden: u32,
    ) -> Option<String> {
        let file = self.0.get(path)?;
        [1, 0].into_iter().find_map(|side| {
            let version = file.versions[side].as_ref()?;
            let (line, number) = lines
                .iter()
                .zip(numbers)
                .take_while(|(line, _)| !matches!(line.kind, DiffKind::Hunk | DiffKind::File))
                .find_map(|(line, number)| Some((line, [number.old, number.new][side]?)))?;
            // Of a file that changed since, the scopes lie elsewhere.
            version.line(number, line.text.get(1..)?)?;
            place(&version.scopes, number as usize - 1, hidden as usize)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(old: &str, new: &str) -> Codes {
        let versions = [old, new].map(|t| Some(Version::new(t.to_owned(), "rust")));
        let file = File {
            versions,
            ..Default::default()
        };
        Codes(HashMap::from([("a.rs".to_owned(), file)]))
    }

    fn line(kind: DiffKind, text: &str) -> DiffLine {
        DiffLine {
            kind,
            text: text.to_owned(),
        }
    }

    fn at(old: impl Into<Option<u32>>, new: impl Into<Option<u32>>) -> notes::Numbers {
        notes::Numbers {
            old: old.into(),
            new: new.into(),
        }
    }

    #[test]
    fn each_line_is_coloured_by_the_version_it_is_of() {
        let codes = codes("/*\nlet a\n*/\n", "let b\r\nlet a\n");
        let role = |line: DiffLine, number, old| {
            let spans = codes.of("a.rs", &line, number, old);
            spans.first().map(|span| span.role)
        };
        use syntax::Role::{Comment, Keyword};
        let removed = line(DiffKind::Removed, "-let a");
        assert_eq!(role(removed, at(2, None), false), Some(Comment));
        let added = line(DiffKind::Added, "+let b\r");
        assert_eq!(role(added, at(None, 1), false), Some(Keyword));
        let shared = line(DiffKind::Context, " let a");
        assert_eq!(role(shared.clone(), at(2, 2), true), Some(Comment));
        assert_eq!(role(shared, at(2, 2), false), Some(Keyword));
    }

    fn scope(lines: Range<usize>, label: &str) -> syntax::Scope {
        syntax::Scope {
            lines,
            label: label.to_owned(),
        }
    }

    #[test]
    fn a_hunk_is_placed_by_the_innermost_scopes_around_it() {
        let scopes = [
            scope(0..50, "mod a"),
            scope(1..40, "impl B"),
            scope(2..30, "fn c"),
            scope(3..20, "fn d"),
        ];
        let place = |at| place(&scopes, at, 9);
        assert_eq!(place(10).as_deref(), Some("… › impl B › fn c › fn d"));
        assert_eq!(place(25).as_deref(), Some("mod a › impl B › fn c"));
        assert_eq!(place(45).as_deref(), Some("mod a"));
        assert_eq!(place(50), None);
    }

    #[test]
    fn a_hunk_outside_all_scopes_is_placed_by_what_begins_before_it() {
        let scopes = [
            scope(0..3, "fn a"),
            scope(4..20, "impl B"),
            scope(5..9, "fn inner"),
            scope(21..22, "fn c"),
            scope(23..24, "fn d"),
            scope(30..40, "fn after"),
        ];
        let place = |at, hidden| place(&scopes, at, hidden);
        assert_eq!(place(25, 25).as_deref(), Some("fn a, impl B (+2)"));
        assert_eq!(place(25, 4).as_deref(), Some("fn c, fn d"));
        assert_eq!(place(25, 2).as_deref(), Some("fn d"));
        assert_eq!(place(25, 1), None);
    }

    #[test]
    fn a_place_is_told_by_the_new_version_while_it_still_reads_the_same() {
        let mut codes = codes("old\n", "new\n");
        let file = codes.0.get_mut("a.rs").unwrap();
        for (version, label) in file.versions.iter_mut().flatten().zip(["fn old", "fn new"]) {
            version.scopes = vec![scope(0..1, label)];
        }
        let removed = (line(DiffKind::Removed, "-old"), at(1, None));
        let place = |rows: &[(DiffLine, notes::Numbers)]| {
            let (lines, numbers): (Vec<_>, Vec<_>) = rows.iter().cloned().unzip();
            codes.place("a.rs", &lines, &numbers, 1)
        };
        let added = |text| (line(DiffKind::Added, text), at(None, 1));
        let both = [removed.clone(), added("+new")];
        assert_eq!(place(&both).as_deref(), Some("fn new"));
        let stale = [removed.clone(), added("+newer")];
        assert_eq!(place(&stale).as_deref(), Some("fn old"));
        let next = [(line(DiffKind::Hunk, "@@"), at(None, None)), removed];
        assert_eq!(place(&next), None);
    }

    #[test]
    fn a_line_that_reads_otherwise_than_the_file_now_does_is_left_plain() {
        let codes = codes("let a\n", "let 日本 = 1;\n");
        for (text, number) in [
            ("+let b", at(None, 1)),
            ("+let a", at(None, 9)),
            ("+", at(None, 0)),
            ("", at(None, None)),
        ] {
            let spans = codes.of("a.rs", &line(DiffKind::Added, text), number, false);
            assert!(spans.is_empty(), "{text}");
        }
        assert!(
            codes
                .of("b.rs", &line(DiffKind::Added, "+x"), at(None, 1), false)
                .is_empty()
        );
    }
}
