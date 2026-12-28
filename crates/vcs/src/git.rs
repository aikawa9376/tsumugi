//! What git says about a worktree: the files changed in it, its recent
//! commits, what each changed, and a file's diff.

use std::path::Path;

use tsumugi_model::Worktree;

use crate::{
    Change, Commit, DIFF_BYTES, DiffKind, DiffLine, Error, Rev, Revision, run_head, run_read,
};

pub fn parse_revision(out: &str) -> Option<Revision> {
    let mut fields = out.splitn(3, '\0');
    Some(Revision {
        id: fields.next()?.to_string(),
        short: fields.next()?.to_string(),
        description: fields.next()?.trim_end_matches('\n').to_string(),
    })
}

pub async fn revision(path: &Path, rev: &str) -> Result<Revision, Error> {
    let out = run_read(
        "git",
        &[
            "show",
            "--no-patch",
            "--no-show-signature",
            "--format=%H%x00%h%x00%B",
            "--end-of-options",
            rev,
            "--",
        ],
        Some(path),
    )
    .await?;
    parse_revision(&out).ok_or_else(|| Error::Failed {
        program: "git".into(),
        stderr: "Cannot read the commit description".into(),
    })
}

const FIELD: char = '\u{1f}';

struct Status<'a> {
    code: &'a str,
    path: &'a [u8],
    from: Option<&'a [u8]>,
}

/// A rename or copy in porcelain v1 is followed by its source without a status.
fn status_entries(out: &[u8]) -> impl Iterator<Item = Status<'_>> {
    let mut fields = out.split(|&b| b == 0);
    std::iter::from_fn(move || {
        while let Some(entry) = fields.next() {
            let Some((prefix, path)) = entry.split_at_checked(3) else {
                continue;
            };
            let Ok(code) = std::str::from_utf8(&prefix[..2]) else {
                continue;
            };
            let from = if code.contains(['R', 'C']) {
                fields.next()
            } else {
                None
            };
            return Some(Status { code, path, from });
        }
        None
    })
}

pub fn parse_status(out: &str) -> Vec<Change> {
    status_changes(out.as_bytes())
}

fn status_changes(out: &[u8]) -> Vec<Change> {
    status_entries(out)
        .map(|entry| Change {
            status: entry.code.into(),
            path: String::from_utf8_lossy(entry.path).into_owned(),
            from: entry
                .from
                .map(|raw| String::from_utf8_lossy(raw).into_owned()),
        })
        .collect()
}

/// Read `git show --name-status -z`: a status, then the path, or for a
/// rename or copy, scored as `R100`, the path it came from and the path.
pub fn parse_name_status(out: &str) -> Vec<Change> {
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    let mut found = Vec::new();
    while let Some(code) = fields.next() {
        let Some(letter) = code.get(..1) else {
            continue;
        };
        let Some(first) = fields.next() else { break };
        let (path, from) = if matches!(letter, "R" | "C") {
            match fields.next() {
                Some(to) => (to, Some(first.to_string())),
                None => (first, None),
            }
        } else {
            (first, None)
        };
        found.push(Change {
            status: letter.to_string(),
            path: path.to_string(),
            from,
        });
    }
    found
}

/// Read `git log` printed with [`LOG_FORMAT`].
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.split(FIELD);
            let id = f.next()?.to_string();
            let parents = f.next()?.split_whitespace().map(str::to_string).collect();
            Some(Commit {
                node: id.clone(),
                id,
                parents,
                short: f.next()?.to_string(),
                subject: f.next()?.to_string(),
                when: f.next()?.to_string(),
                ..Default::default()
            })
        })
        .collect()
}

const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%h%x1f%s%x1f%cr";

/// Read a unified diff, keeping at most `max` lines.
pub fn parse_diff(out: &str, max: usize) -> Vec<DiffLine> {
    // Between a file's `diff --git` line and its first hunk come header lines
    // (`index`, `---`, `+++`, modes, renames) that repeat what the file line
    // says; inside a hunk a line starting with `---` is a removed line.
    let mut in_header = false;
    let mut lines = Vec::new();
    for l in out.lines().take(max) {
        let kind = if l.starts_with("diff --git") {
            in_header = true;
            DiffKind::File
        } else if l.starts_with("@@") {
            in_header = false;
            DiffKind::Hunk
        } else if in_header {
            // Nothing else tells what happened to a file with no hunk.
            let note = if let Some(from) = l.strip_prefix("rename from ") {
                Some(format!("Renamed from {from}"))
            } else if l.starts_with("Binary files ") || l.starts_with("GIT binary patch") {
                Some("Binary files differ".to_string())
            } else {
                None
            };
            if let Some(text) = note {
                lines.push(DiffLine {
                    kind: DiffKind::Context,
                    text,
                });
            }
            continue;
        } else if l.starts_with('+') {
            DiffKind::Added
        } else if l.starts_with('-') {
            DiffKind::Removed
        } else {
            DiffKind::Context
        };
        let text = match kind {
            DiffKind::File => l.rsplit_once(" b/").map_or(l, |(_, path)| path),
            _ => l,
        };
        lines.push(DiffLine {
            kind,
            text: text.to_string(),
        });
    }
    lines
}

/// A file git does not track yet, as the diff that would add it, at most
/// `max` lines.
pub fn added(path: &str, content: &[u8], max: usize) -> Vec<DiffLine> {
    let line = |kind, text: String| DiffLine { kind, text };
    let mut lines = vec![line(DiffKind::File, path.to_string())];
    if content.contains(&0) {
        lines.push(line(DiffKind::Context, "Binary file".into()));
        return lines;
    }
    let text = String::from_utf8_lossy(content);
    let count = text.lines().count();
    let hunk = match count {
        1 => "@@ -0,0 +1 @@".to_string(),
        n => format!("@@ -0,0 +1,{n} @@"),
    };
    lines.push(line(DiffKind::Hunk, hunk));
    lines.extend(text.lines().map(|l| line(DiffKind::Added, format!("+{l}"))));
    lines.truncate(max);
    lines
}

/// Has git write a path as it is rather than octal escapes for anything
/// outside ASCII, so a Japanese name reads as itself.
pub(crate) const UNQUOTED: &str = "core.quotePath=false";

pub(crate) fn git_dir(path: &Path) -> Result<&str, Error> {
    path.to_str().ok_or_else(|| Error::Failed {
        program: "git".into(),
        stderr: format!("{} is not valid UTF-8", path.display()),
    })
}

fn git_args<'a>(path: &'a Path, args: &[&'a str]) -> Result<Vec<&'a str>, Error> {
    let mut all = vec!["-C", git_dir(path)?];
    all.extend(args);
    Ok(all)
}

pub(crate) async fn git_read(path: &Path, args: &[&str]) -> Result<String, Error> {
    run_read("git", &git_args(path, args)?, None).await
}

pub(crate) async fn git_long_read(path: &Path, args: &[&str]) -> Result<String, Error> {
    crate::run_with_limit("git", &git_args(path, args)?, None, crate::WRITE_LIMIT).await
}

pub(crate) async fn git_write(path: &Path, args: &[&str]) -> Result<String, Error> {
    crate::run_local_write(&git_args(path, args)?).await
}

/// The paths of a `-z` listing, at most [`FILES`].
fn nul_paths(out: &str) -> Vec<String> {
    out.split('\0')
        .filter(|f| !f.is_empty())
        .take(FILES)
        .map(str::to_string)
        .collect()
}

/// The files changed in a worktree, staged or not, and every untracked one,
/// each file of an untracked directory too.
pub async fn changes(path: &Path) -> Result<Vec<Change>, Error> {
    let out = status_bytes(path).await?;
    Ok(status_changes(&out))
}

async fn status_bytes(path: &Path) -> Result<Vec<u8>, Error> {
    let args = git_args(
        path,
        &["status", "--porcelain", "-z", "--untracked-files=all"],
    )?;
    let mut command = crate::command("git", &args, None);
    crate::read_bytes("git", &mut command, crate::WRITE_LIMIT).await
}

pub(crate) async fn lossy_names(path: &Path) -> Result<std::collections::HashSet<String>, Error> {
    let out = status_bytes(path).await?;
    let names = status_entries(&out)
        .flat_map(|entry| entry.from.into_iter().chain([entry.path]))
        .filter(|raw| std::str::from_utf8(raw).is_err())
        .map(|raw| String::from_utf8_lossy(raw).into_owned())
        .collect();
    Ok(names)
}

/// The last `n` commits of a worktree's branch, each before its parents.
pub async fn history(path: &Path, n: usize) -> Result<Vec<Commit>, Error> {
    let count = format!("-n{n}");
    let out = git_long_read(path, &["log", "--topo-order", &count, LOG_FORMAT]).await?;
    Ok(parse_log(&out))
}

/// The files commit `rev` changed.
pub async fn commit_files(path: &Path, rev: &str) -> Result<Vec<Change>, Error> {
    let out = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "show",
            "--name-status",
            "-z",
            "--format=",
            rev,
            "--",
        ],
    )
    .await?;
    Ok(parse_name_status(&out))
}

/// What `change` does to its file: in commit `rev`, or in the worktree
/// against its last commit when `rev` is `None`; up to `lines` lines.
pub async fn file_diff(
    path: &Path,
    rev: Option<&str>,
    change: &Change,
    lines: usize,
) -> Result<Vec<DiffLine>, Error> {
    file_diff_with(path, rev, change, lines, false).await
}

/// The unchanged lines a diff of a file shown whole keeps around each
/// change: more than a file shown has.
const WHOLE: &str = "-U1000000";

/// As [`file_diff`], with every line of the file when `whole`.
pub async fn file_diff_with(
    path: &Path,
    rev: Option<&str>,
    change: &Change,
    lines: usize,
    whole: bool,
) -> Result<Vec<DiffLine>, Error> {
    if rev.is_none() && change.status == "??" {
        let content =
            read_head(&path.join(&change.path), DIFF_BYTES).map_err(|e| Error::Failed {
                program: "git".into(),
                stderr: format!("cannot read {}: {e}", change.path),
            })?;
        return Ok(added(&change.path, &content, lines));
    }
    let command = match rev {
        Some(rev) => vec!["show", "--format=", rev],
        None => vec!["diff", "HEAD"],
    };
    let out = line_patch(path, &command, change, lines, whole, false).await?;
    Ok(parse_diff(&out, lines))
}

/// What `change` does to its file in the commits made since `since`, up to
/// `lines` lines: the line diff of `since` against HEAD, which leaves the
/// worktree out.
pub async fn since_diff(
    path: &Path,
    since: &str,
    change: &Change,
    lines: usize,
) -> Result<Vec<DiffLine>, Error> {
    compared_diff(path, &[since, "HEAD"], change, lines).await
}

/// The files the commits made since `since` changed.
pub async fn since_files(path: &Path, since: &str) -> Result<Vec<Change>, Error> {
    compared_files(path, &[since, "HEAD"]).await
}

/// What `change` does to its file in the worktree against `since`,
/// committed or not, up to `lines` lines; an untracked file is all added.
pub async fn base_diff(
    path: &Path,
    since: &str,
    change: &Change,
    lines: usize,
) -> Result<Vec<DiffLine>, Error> {
    if change.status == "??" {
        return file_diff(path, None, change, lines).await;
    }
    compared_diff(path, &[since], change, lines).await
}

/// The files the worktree changes against `since`, committed or not, and
/// every untracked one.
pub async fn base_files(path: &Path, since: &str) -> Result<Vec<Change>, Error> {
    let mut files = compared_files(path, &[since]).await?;
    let untracked = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    )
    .await?;
    files.extend(nul_paths(&untracked).into_iter().map(|path| Change {
        status: "??".into(),
        path,
        from: None,
    }));
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.truncate(FILES);
    Ok(files)
}

/// The line diff of `change` between `revs`: two revisions, or one against
/// the worktree.
async fn compared_diff(
    path: &Path,
    revs: &[&str],
    change: &Change,
    lines: usize,
) -> Result<Vec<DiffLine>, Error> {
    compared_diff_with(path, revs, change, lines, false).await
}

/// As [`compared_diff`], with every line of the file when `whole`.
pub async fn compared_diff_with(
    path: &Path,
    revs: &[&str],
    change: &Change,
    lines: usize,
    whole: bool,
) -> Result<Vec<DiffLine>, Error> {
    let mut command = vec!["diff", "-M"];
    command.extend(revs);
    let out = line_patch(path, &command, change, lines, whole, false).await?;
    Ok(parse_diff(&out, lines))
}

async fn line_patch(
    path: &Path,
    command: &[&str],
    change: &Change,
    lines: usize,
    whole: bool,
    full_index: bool,
) -> Result<String, Error> {
    let dir = git_dir(path)?;
    let mut args = vec!["-C", dir, "-c", UNQUOTED, "--literal-pathspecs"];
    args.extend(command);
    if whole {
        args.push(WHOLE);
    }
    if full_index {
        args.push("--full-index");
    }
    args.extend(["--no-color", "--no-ext-diff", "--no-textconv"]);
    args.push("--");
    args.extend(change.paths());
    run_head("git", &args, None, lines, DIFF_BYTES).await
}

/// The displayable lines and the patch headers that identify the full diff,
/// even for binary files or when the window can only draw its beginning.
pub(crate) async fn guide_file(
    path: &Path,
    rev: &Rev,
    change: &Change,
    lines: usize,
) -> Result<(Vec<DiffLine>, String), Error> {
    if matches!(rev, Rev::WorkingCopy | Rev::Base(_)) && change.status == "??" {
        let file = path.join(&change.path);
        let read_error = |error| Error::Failed {
            program: "git".into(),
            stderr: format!("cannot read {}: {error}", change.path),
        };
        let metadata = std::fs::symlink_metadata(&file).map_err(read_error)?;
        return if metadata.is_symlink() {
            let target = std::fs::read_link(file).map_err(read_error)?;
            let target = target.to_string_lossy();
            Ok((
                added(&change.path, target.as_bytes(), lines),
                format!("symlink {target}"),
            ))
        } else if metadata.is_file() {
            let identity =
                git_long_read(path, &["hash-object", "--no-filters", "--", &change.path]).await?;
            Ok((file_diff(path, None, change, lines).await?, identity))
        } else {
            Ok((vec![], String::new()))
        };
    }
    let command = match rev {
        Rev::WorkingCopy => vec!["diff", "HEAD"],
        Rev::Commit(id) => vec!["show", "--format=", id],
        Rev::Branch(from) => vec!["diff", "-M", from, "HEAD"],
        Rev::Base(from) => vec!["diff", "-M", from],
        Rev::Range(from, to) => vec!["diff", "-M", from, to],
    };
    let raw = line_patch(path, &command, change, lines.max(32), false, true).await?;
    let headers = raw
        .lines()
        .take_while(|line| !line.starts_with("@@"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok((parse_diff(&raw, lines), headers))
}

/// The files that differ between `revs`: two revisions, or one against the
/// worktree.
async fn compared_files(path: &Path, revs: &[&str]) -> Result<Vec<Change>, Error> {
    let mut args = vec![
        "-c",
        UNQUOTED,
        "diff",
        "--name-status",
        "-z",
        "-M",
        "--no-ext-diff",
    ];
    args.extend(revs);
    args.push("--");
    let out = git_long_read(path, &args).await?;
    Ok(parse_name_status(&out))
}

/// The full id of the commit `rev` names; a name that is not of a commit is
/// refused.
pub async fn commit_id(path: &Path, rev: &str) -> Result<String, Error> {
    let refused = || Error::Failed {
        program: "git".into(),
        stderr: format!("{rev} is not a commit of the repository"),
    };
    if rev.trim().is_empty() {
        return Err(refused());
    }
    let named = format!("{rev}^{{commit}}");
    let out = git_read(
        path,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &named,
        ],
    )
    .await
    .map_err(|_| refused())?;
    let id = out.trim();
    if id.is_empty() {
        return Err(refused());
    }
    Ok(id.to_string())
}

/// The line diff of `change` from `from` to `to`.
pub async fn range_diff(
    path: &Path,
    from: &str,
    to: &str,
    change: &Change,
    lines: usize,
) -> Result<Vec<DiffLine>, Error> {
    compared_diff(path, &[from, to], change, lines).await
}

/// The files that differ from `from` to `to`.
pub async fn range_files(path: &Path, from: &str, to: &str) -> Result<Vec<Change>, Error> {
    compared_files(path, &[from, to]).await
}

/// At most `max` bytes from the start of a file or its link text.
fn read_head(file: &Path, max: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    if std::fs::symlink_metadata(file)?.is_symlink() {
        let target = std::fs::read_link(file)?;
        let text = target.to_string_lossy();
        let bytes = text.as_bytes();
        return Ok(bytes[..bytes.len().min(max)].to_vec());
    }
    let mut kept = Vec::new();
    std::fs::File::open(file)?
        .take(u64::try_from(max).unwrap_or(u64::MAX))
        .read_to_end(&mut kept)?;
    Ok(kept)
}

/// Read `git worktree list --porcelain`: the first entry is the main checkout,
/// which every worktree belongs to. A bare repository and a worktree whose
/// directory is gone are left out.
pub fn parse_worktrees(out: &str) -> Vec<Worktree> {
    let mut repo = None::<std::path::PathBuf>;
    let mut found = Vec::new();
    for entry in out.split("\n\n") {
        let mut path = None;
        let mut branch = None;
        let mut skip = false;
        for line in entry.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(std::path::PathBuf::from(p));
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "bare" || line.starts_with("prunable") {
                skip = true;
            }
        }
        let Some(path) = path else { continue };
        let repo = repo.get_or_insert_with(|| path.clone()).clone();
        if !skip {
            found.push(Worktree { path, repo, branch });
        }
    }
    found
}

/// Every worktree of the repository whose main checkout is `repo`, each
/// belonging to `repo`. git names the main checkout by the repository's git
/// directory when that is not its `.git`, as for a submodule, so `repo` is
/// taken for it instead.
pub async fn worktrees(repo: &Path) -> Result<Vec<Worktree>, Error> {
    let out = git_read(repo, &["worktree", "list", "--porcelain"]).await?;
    Ok(parse_worktrees(&out)
        .into_iter()
        .map(|w| Worktree {
            path: if w.is_main() {
                repo.to_path_buf()
            } else {
                w.path
            },
            repo: repo.to_path_buf(),
            branch: w.branch,
        })
        .collect())
}

/// The most files `files` lists.
pub const FILES: usize = 5000;

/// The files of a worktree git tracks or would track, at most [`FILES`].
pub async fn files(path: &Path) -> Result<Vec<String>, Error> {
    let out = git_long_read(
        path,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )
    .await?;
    Ok(nul_paths(&out))
}

/// The paths in a worktree git ignores, relative to it; a directory ignored
/// whole is named once, with a trailing `/`.
pub async fn ignored(path: &Path) -> Result<Vec<String>, Error> {
    let out = git_long_read(
        path,
        &[
            "-c",
            UNQUOTED,
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )
    .await?;
    Ok(nul_paths(&out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DIFF_LINES;

    #[tokio::test]
    async fn ignored_paths_name_a_directory_ignored_whole_once() {
        let dir = std::env::temp_dir().join(format!("tsumugi-git-ignored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join(".gitignore"), "target/\n*.log\n").unwrap();
        std::fs::write(dir.join("target/debug/a"), "x").unwrap();
        std::fs::write(dir.join("run.log"), "x").unwrap();
        std::fs::write(dir.join("kept.rs"), "x").unwrap();
        let mut got = ignored(&dir).await.unwrap();
        got.sort();
        assert_eq!(got, ["run.log", "target/"]);
    }

    #[tokio::test]
    async fn revision_details_keep_the_whole_message_and_read_the_selected_commit() {
        let dir = repo("revision-description");
        git(
            &dir,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "first subject",
                "-m",
                "Why this matters.\n\n日本語 and \"quotes\".",
            ],
        );
        let first = revision(&dir, "HEAD").await.unwrap();
        assert_eq!(
            first.description,
            "first subject\n\nWhy this matters.\n\n日本語 and \"quotes\"."
        );
        assert!(first.id.starts_with(&first.short));
        git(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "second subject"],
        );
        assert_eq!(
            revision(&dir, "HEAD").await.unwrap().description,
            "second subject"
        );
        assert_eq!(revision(&dir, &first.id).await.unwrap(), first);
    }

    #[test]
    fn revision_descriptions_keep_blank_lines_and_separator_characters() {
        let detail = parse_revision("full\0short\0subject\n\nbody\t日本語\u{1f}\u{1e}\n").unwrap();
        assert_eq!(detail.description, "subject\n\nbody\t日本語\u{1f}\u{1e}");
        assert_eq!(parse_revision("id\0id\0").unwrap().description, "");
        assert!(parse_revision("invalid").is_none());
    }

    #[test]
    fn every_worktree_belongs_to_the_main_checkout_listed_first() {
        let out = "worktree /src/api\nHEAD 1\nbranch refs/heads/main\n\n\
                   worktree /src/api/.claude/worktrees/x\nHEAD 2\nbranch refs/heads/feat/x\n\n\
                   worktree /src/api/.claude/worktrees/d\nHEAD 3\ndetached\n";
        let got = parse_worktrees(out);
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|w| w.repo == Path::new("/src/api")));
        assert_eq!(got[0].branch.as_deref(), Some("main"));
        assert_eq!(got[1].branch.as_deref(), Some("feat/x"));
        assert_eq!(got[2].branch, None);
    }

    #[test]
    fn a_bare_repository_and_a_vanished_worktree_are_left_out() {
        let out = "worktree /src/api.git\nbare\n\n\
                   worktree /src/w1\nHEAD 1\nbranch refs/heads/a\nprunable gitdir file points to non-existent location\n\n\
                   worktree /src/w2\nHEAD 2\nbranch refs/heads/b\n";
        let got = parse_worktrees(out);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, Path::new("/src/w2"));
        assert_eq!(got[0].repo, Path::new("/src/api.git"));
    }

    #[tokio::test]
    async fn a_file_named_in_japanese_is_listed_by_its_name() {
        let dir = std::env::temp_dir().join(format!("tsumugi-git-ja-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        // Quoted, as git does unless told otherwise.
        let ok = std::process::Command::new("git")
            .args(["config", "core.quotePath", "true"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::write(dir.join("日本語.md"), "x").unwrap();
        assert_eq!(files(&dir).await.unwrap(), ["日本語.md"]);
        assert_eq!(changes(&dir).await.unwrap()[0].path, "日本語.md");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "names a file as Windows cannot")]
    async fn a_file_name_git_would_quote_is_listed_as_it_is() {
        let dir = std::env::temp_dir().join(format!("tsumugi-git-quote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::write(dir.join("a\"b\\c.md"), "x").unwrap();
        assert_eq!(files(&dir).await.unwrap(), ["a\"b\\c.md"]);
        assert_eq!(changes(&dir).await.unwrap()[0].path, "a\"b\\c.md");
    }

    fn change(status: &str, path: &str, from: Option<&str>) -> Change {
        Change {
            status: status.into(),
            path: path.into(),
            from: from.map(Into::into),
        }
    }

    #[test]
    fn a_nul_separated_listing_names_each_path_once_up_to_files() {
        assert_eq!(nul_paths("a\0b c\0\0dir/\0"), ["a", "b c", "dir/"]);
        let many = "f\0".repeat(FILES + 3);
        assert_eq!(nul_paths(&many).len(), FILES);
    }

    #[test]
    fn status_entries_split_into_code_and_path() {
        let got = parse_status(" M src/lib.rs\0?? notes.md\0R  new.rs\0old.rs\0");
        assert_eq!(
            got,
            vec![
                change(" M", "src/lib.rs", None),
                change("??", "notes.md", None),
                change("R ", "new.rs", Some("old.rs")),
            ]
        );
    }

    #[test]
    fn log_lines_carry_hash_parents_subject_and_age() {
        let got = parse_log(
            "abc1234def\u{1f}1111111aaa 2222222bbb\u{1f}abc1234\u{1f}merge: the callback\u{1f}2 hours ago\n\
             0000000aaa\u{1f}\u{1f}0000000\u{1f}\u{1f}3 days ago\n",
        );
        assert_eq!(
            got,
            vec![
                Commit {
                    id: "abc1234def".into(),
                    short: "abc1234".into(),
                    subject: "merge: the callback".into(),
                    when: "2 hours ago".into(),
                    node: "abc1234def".into(),
                    parents: vec!["1111111aaa".into(), "2222222bbb".into()],
                    ..Default::default()
                },
                Commit {
                    id: "0000000aaa".into(),
                    short: "0000000".into(),
                    subject: "".into(),
                    when: "3 days ago".into(),
                    node: "0000000aaa".into(),
                    ..Default::default()
                },
            ]
        );
    }

    #[test]
    fn what_a_commit_changed_is_read_with_a_rename_s_two_paths() {
        let got =
            parse_name_status("M\0src/a.rs\0R100\0old.rs\0new.rs\0A\0日本語.md\0D\0gone.txt\0");
        assert_eq!(
            got,
            vec![
                change("M", "src/a.rs", None),
                change("R", "new.rs", Some("old.rs")),
                change("A", "日本語.md", None),
                change("D", "gone.txt", None),
            ]
        );
    }

    #[test]
    fn a_new_file_reads_as_every_line_added() {
        let got: Vec<_> = added("notes.md", b"one\ntwo\n", 100)
            .into_iter()
            .map(|d| (d.kind, d.text))
            .collect();
        assert_eq!(
            got,
            vec![
                (DiffKind::File, "notes.md".into()),
                (DiffKind::Hunk, "@@ -0,0 +1,2 @@".into()),
                (DiffKind::Added, "+one".into()),
                (DiffKind::Added, "+two".into()),
            ]
        );
    }

    #[test]
    fn a_new_binary_file_is_not_spelled_out_and_a_long_one_is_cut() {
        let got = added("logo.png", b"\x89PNG\0\0", 100);
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].kind, DiffKind::Context);
        assert_eq!(added("long.txt", "x\n".repeat(50).as_bytes(), 10).len(), 10);
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=a", "-c", "user.email=a@b"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tsumugi-git-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        dir
    }

    #[tokio::test]
    async fn a_file_s_diff_in_the_worktree_is_against_the_last_commit_or_whole_when_untracked() {
        let dir = repo("file-diff");
        std::fs::write(dir.join("a.txt"), "old\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "first"]);
        std::fs::write(dir.join("a.txt"), "new\n").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/b.txt"), "fresh\n").unwrap();

        let listed = changes(&dir).await.unwrap();
        assert_eq!(
            listed,
            vec![change(" M", "a.txt", None), change("??", "sub/b.txt", None)]
        );
        let texts = |d: Vec<DiffLine>| d.into_iter().map(|d| d.text).collect::<Vec<_>>();
        let a = texts(file_diff(&dir, None, &listed[0], DIFF_LINES).await.unwrap());
        assert_eq!(a, ["a.txt", "@@ -1 +1 @@", "-old", "+new"]);
        let b = texts(file_diff(&dir, None, &listed[1], DIFF_LINES).await.unwrap());
        assert_eq!(b, ["sub/b.txt", "@@ -0,0 +1 @@", "+fresh"]);
    }

    #[tokio::test]
    async fn a_revision_compared_is_the_commit_it_names_and_anything_else_is_refused() {
        let dir = repo("commit-id");
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "first"]);
        git(&dir, &["tag", "v1"]);
        let id = commit_id(&dir, "v1").await.unwrap();
        assert_eq!(id.len(), 40);
        assert_eq!(commit_id(&dir, "HEAD").await.unwrap(), id);
        for wrong in ["nothing-here", "--all", "HEAD:a.txt", ""] {
            assert!(commit_id(&dir, wrong).await.is_err(), "{wrong:?}");
        }
    }

    #[tokio::test]
    async fn a_file_shown_whole_keeps_every_unchanged_line() {
        let dir = repo("whole");
        let text: String = (1..=20).map(|n| format!("{n}\n")).collect();
        std::fs::write(dir.join("a.txt"), &text).unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "first"]);
        std::fs::write(dir.join("a.txt"), text.replace("10\n", "ten\n")).unwrap();
        let a = change(" M", "a.txt", None);
        let folded = file_diff(&dir, None, &a, DIFF_LINES).await.unwrap();
        let whole = file_diff_with(&dir, None, &a, DIFF_LINES, true)
            .await
            .unwrap();
        assert!(!folded.iter().any(|l| l.text == " 1"));
        assert!(whole.iter().any(|l| l.text == " 1"));
        assert!(whole.iter().any(|l| l.text == " 20"));
        let compared = compared_diff_with(&dir, &["HEAD"], &a, DIFF_LINES, true)
            .await
            .unwrap();
        assert!(compared.iter().any(|l| l.text == " 20"));
    }

    #[tokio::test]
    async fn a_commit_lists_what_it_changed_and_diffs_one_file_of_it() {
        let dir = repo("commit-files");
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        std::fs::write(dir.join("b.txt"), "two\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "first"]);

        let log = history(&dir, 10).await.unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].subject, "first");
        let files = commit_files(&dir, &log[0].id).await.unwrap();
        assert_eq!(
            files,
            vec![change("A", "a.txt", None), change("A", "b.txt", None)]
        );
        let diff = file_diff(&dir, Some(&log[0].id), &files[1], DIFF_LINES)
            .await
            .unwrap();
        let texts: Vec<_> = diff.into_iter().map(|d| d.text).collect();
        assert_eq!(texts, ["b.txt", "@@ -0,0 +1 @@", "+two"]);
    }

    #[tokio::test]
    async fn a_branch_s_log_comes_children_first_with_a_merge_s_parents_in_order() {
        let dir = repo("merge-log");
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "base"]);
        git(&dir, &["branch", "side"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "main"]);
        git(&dir, &["switch", "-q", "side"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "side"]);
        git(&dir, &["switch", "-q", "-"]);
        git(&dir, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);

        let log = history(&dir, 10).await.unwrap();
        let subjects: Vec<_> = log.iter().map(|c| c.subject.as_str()).collect();
        let at = |s: &str| subjects.iter().position(|x| *x == s).unwrap();
        let node = |s: &str| log[at(s)].node.clone();
        assert_eq!(log[at("merge")].parents, [node("main"), node("side")]);
        assert_eq!(at("merge"), 0);
        assert!(at("main") < at("base") && at("side") < at("base"));
        assert!(log[at("base")].parents.is_empty());
    }

    #[test]
    fn a_diff_names_each_file_once_and_marks_what_changed() {
        let out = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@\n keep\n-old\n+new\n";
        let kinds: Vec<_> = parse_diff(out, 100)
            .into_iter()
            .map(|d| (d.kind, d.text))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (DiffKind::File, "src/a.rs".into()),
                (DiffKind::Hunk, "@@ -1,2 +1,2 @@".into()),
                (DiffKind::Context, " keep".into()),
                (DiffKind::Removed, "-old".into()),
                (DiffKind::Added, "+new".into()),
            ]
        );
    }

    #[test]
    fn a_binary_file_and_a_pure_rename_say_what_happened_where_no_hunk_does() {
        let out = "diff --git a/old.png b/new.png\nsimilarity index 100%\nrename from old.png\nrename to new.png\ndiff --git a/b.bin b/b.bin\nindex 1..2 100644\nBinary files a/b.bin and b/b.bin differ\n";
        let lines: Vec<_> = parse_diff(out, 100)
            .into_iter()
            .map(|d| (d.kind, d.text))
            .collect();
        assert_eq!(
            lines,
            vec![
                (DiffKind::File, "new.png".into()),
                (DiffKind::Context, "Renamed from old.png".into()),
                (DiffKind::File, "b.bin".into()),
                (DiffKind::Context, "Binary files differ".into()),
            ]
        );
    }

    #[test]
    fn a_long_diff_is_cut() {
        let out = "+a\n".repeat(10);
        assert_eq!(parse_diff(&out, 3).len(), 3);
    }
    #[test]
    fn a_removed_line_that_looks_like_a_header_is_kept() {
        let out = "diff --git a/x.lua b/x.lua\n--- a/x.lua\n+++ b/x.lua\n@@ -1 +1 @@\n--- old note\n+++i;\n";
        let kinds: Vec<_> = parse_diff(out, 100).into_iter().map(|d| d.kind).collect();
        assert_eq!(
            kinds,
            [
                DiffKind::File,
                DiffKind::Hunk,
                DiffKind::Removed,
                DiffKind::Added
            ]
        );
    }
}
