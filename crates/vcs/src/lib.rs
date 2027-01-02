//! What tsumugi reads of and makes in Git repositories, and the repositories
//! ghq keeps.

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use tokio::process::Command;

pub mod branch;
mod discover;
pub mod generate;
pub mod ghq;
pub mod git;
pub mod github;
pub mod integrate;
pub mod overlap;
mod picture;
mod review;
#[cfg(test)]
mod testing;
pub mod turn_snapshots;
mod view;
pub mod worktree;
pub mod write;

pub use discover::*;
pub use picture::{version as picture_version, version_upto as file_version};
pub use review::worktree_line_counts;
pub use tsumugi_model::repository::*;
pub use view::*;

/// The most diff lines read; the rest is cut.
pub const DIFF_LINES: usize = 2000;

/// The most diff bytes read, for a diff of few but very long lines.
pub const DIFF_BYTES: usize = 1 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot run {program}: {source}")]
    Spawn {
        program: String,
        source: std::io::Error,
    },
    #[error("{program} failed: {stderr}")]
    Failed { program: String, stderr: String },
}

/// The version control a directory belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Git,
}

impl Backend {
    /// Git when `dir` or an ancestor holds `.git`; `None` outside Git.
    pub fn of(dir: impl AsRef<Path>) -> Option<Backend> {
        dir.as_ref()
            .ancestors()
            .find(|d| d.join(".git").exists())
            .map(|_| Backend::Git)
    }
}

/// A worktree, read through the version control it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repo {
    Git(PathBuf),
}

impl Repo {
    /// The worktree at `path`, where reading fails outside Git.
    pub fn open(path: impl Into<PathBuf>) -> Repo {
        Repo::Git(path.into())
    }

    pub fn path(&self) -> &Path {
        match self {
            Repo::Git(path) => path,
        }
    }

    /// What `spot` shows, read through Git.
    pub async fn load(&self, spot: &Spot, limits: Limits) -> View {
        view::load(self, spot, limits).await
    }

    /// What Git says of each file of the worktree.
    pub async fn marks(&self) -> Marks {
        let root = self.path();
        let changes = git::changes(root).await.unwrap_or_default();
        let ignored = git::ignored(root).await.unwrap_or_default();
        Marks::new(root, &changes, &ignored)
    }

    /// The files git tracks or would track, at most [`git::FILES`].
    pub async fn files(&self) -> Result<Vec<String>, Error> {
        git::files(self.path()).await
    }
}

fn command(program: &str, args: &[&str], cwd: Option<&Path>) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    cmd
}

async fn run_read(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<String, Error> {
    run_with_limit(program, args, cwd, READ_LIMIT).await
}

async fn run_with_limit(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    limit: Duration,
) -> Result<String, Error> {
    run_output_with_limit(program, &mut command(program, args, cwd), limit).await
}

async fn run_output_with_limit(
    program: &str,
    command: &mut Command,
    limit: Duration,
) -> Result<String, Error> {
    let bytes = read_bytes(program, command, limit).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn read_bytes(
    program: &str,
    command: &mut Command,
    limit: Duration,
) -> Result<Vec<u8>, Error> {
    if program == "git" {
        // A cancelled status must not leave an index lock behind.
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
    stdout_bytes(program, run_bounded(program, command, limit).await?)
}

async fn run_write(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<String, Error> {
    stdout(
        program,
        write_output(program, command(program, args, cwd), Some(WRITE_LIMIT)).await?,
    )
}

// A disconnected caller must not close a writer's pipes or cancel its wait.
// Local index and worktree updates can leave locks or partial edits if timed out.
async fn write_output(
    program: &str,
    mut command: Command,
    limit: Option<Duration>,
) -> Result<Output, Error> {
    let name = program.to_owned();
    tokio::spawn(async move {
        if let Some(limit) = limit {
            return run_bounded(&name, &mut command, limit).await;
        }
        prepare(&name, &mut command);
        command.output().await.map_err(|source| Error::Spawn {
            program: name,
            source,
        })
    })
    .await
    .map_err(|error| Error::Failed {
        program: program.into(),
        stderr: error.to_string(),
    })?
}

async fn run_local_write(args: &[&str]) -> Result<String, Error> {
    stdout(
        "git",
        write_output("git", command("git", args, None), None).await?,
    )
}

fn stdout(program: &str, out: Output) -> Result<String, Error> {
    Ok(String::from_utf8_lossy(&stdout_bytes(program, out)?).into_owned())
}

fn stdout_bytes(program: &str, out: Output) -> Result<Vec<u8>, Error> {
    if !out.status.success() {
        return Err(Error::Failed {
            program: program.into(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(out.stdout)
}

/// How long a git command that only reads is given: past it the answer is
/// no longer worth the wait.
pub(crate) const READ_LIMIT: Duration = Duration::from_secs(30);

/// Hooks, remote writes and large reads can take longer than a status query.
pub(crate) const WRITE_LIMIT: Duration = Duration::from_secs(300);

fn prepare(program: &str, command: &mut Command) {
    tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::program(program));
    command.stdin(std::process::Stdio::null());
    if program == "git" {
        command.env("GIT_TERMINAL_PROMPT", "0");
    }
}

/// What `command` printed on both outputs and how it ended, or why it did
/// not: a command still running after `limit` is killed and reaped, so none
/// is left behind, and the error says it timed out. It is also killed when
/// the caller's future is dropped, and never reads from the terminal.
pub(crate) async fn run_bounded(
    program: &str,
    command: &mut Command,
    limit: Duration,
) -> Result<Output, Error> {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;
    prepare(program, command);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|source| Error::Spawn {
            program: program.into(),
            source,
        })?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    // Read beside the wait: a child blocked writing to a full pipe would
    // never exit.
    let finished = tokio::time::timeout(limit, async {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (read_out, read_err, status) = tokio::join!(
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err),
            child.wait()
        );
        read_out?;
        read_err?;
        Ok::<_, std::io::Error>(Output {
            status: status?,
            stdout: out,
            stderr: err,
        })
    })
    .await;
    match finished {
        Ok(result) => result.map_err(|source| Error::Spawn {
            program: program.into(),
            source,
        }),
        Err(_) => {
            let _ = child.kill().await;
            Err(Error::Failed {
                program: program.into(),
                stderr: format!("timed out after {} seconds", limit.as_secs_f32()),
            })
        }
    }
}

/// What [`run_read`] prints, up to `max_lines` lines and `max_bytes` bytes: the
/// program is killed once either is read, so output past them is never read
/// nor waited for. Whether it would have failed is then unknown, and not told.
async fn run_head(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    max_lines: usize,
    max_bytes: usize,
) -> Result<String, Error> {
    run_command_head(command(program, args, cwd), program, max_lines, max_bytes).await
}

async fn run_command_head(
    mut cmd: Command,
    program: &str,
    max_lines: usize,
    max_bytes: usize,
) -> Result<String, Error> {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    let spawn_error = |source| Error::Spawn {
        program: program.into(),
        source,
    };
    prepare(program, &mut cmd);
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(spawn_error)?;
    // Read beside the output: a child blocked writing errors no one reads
    // would never finish the output either.
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let errors = tokio::spawn(async move {
        let mut kept = Vec::new();
        let _ = (&mut stderr).take(ERRORS_KEPT).read_to_end(&mut kept).await;
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        kept
    });
    let stdout = child.stdout.take().expect("stdout is piped");
    let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    let mut reader = BufReader::new(stdout.take(limit));
    let mut read = Vec::new();
    let mut lines = 0;
    while lines < max_lines {
        if reader
            .read_until(b'\n', &mut read)
            .await
            .map_err(spawn_error)?
            == 0
        {
            break;
        }
        lines += 1;
    }
    let text = String::from_utf8_lossy(&read).into_owned();
    if lines == max_lines || reader.get_ref().limit() == 0 {
        let _ = child.start_kill();
        let _ = child.wait().await;
        return Ok(text);
    }
    let status = child.wait().await.map_err(spawn_error)?;
    if !status.success() {
        let errors = errors.await.unwrap_or_default();
        return Err(Error::Failed {
            program: program.into(),
            stderr: String::from_utf8_lossy(&errors).trim().to_string(),
        });
    }
    Ok(text)
}

/// The most of a capped command's errors kept to report.
const ERRORS_KEPT: u64 = 64 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_git_metadata_identifies_a_repository() {
        let scratch = crate::testing::outside_repository();
        let dir = scratch.path();
        for d in [
            "jj/.jj",
            "jj/src",
            "colo/.jj",
            "colo/.git",
            "jj/wt/.git",
            "plain/.git",
        ] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        assert_eq!(Backend::of(dir.join("jj/src")), None);
        assert_eq!(Backend::of(dir.join("colo")), Some(Backend::Git));
        assert_eq!(Backend::of(dir.join("jj/wt")), Some(Backend::Git));
        assert_eq!(Backend::of(dir.join("plain")), Some(Backend::Git));
        assert_eq!(Repo::open(dir.join("colo")), Repo::Git(dir.join("colo")));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_timed_out_read_is_reaped_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let error = run_with_limit(
            "sh",
            &["-c", "echo $$ > pid; exec sleep 30"],
            Some(dir.path()),
            Duration::from_millis(500),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("timed out"), "{error}");
        let pid = std::fs::read_to_string(dir.path().join("pid")).unwrap();
        assert!(!Path::new("/proc").join(pid.trim()).exists());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn dropping_a_read_kills_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let mut read = Box::pin(run_read(
            "sh",
            &["-c", "echo $$ > pid; exec sleep 30"],
            Some(dir.path()),
        ));
        let pid = tokio::select! {
            result = &mut read => panic!("read ended early: {result:?}"),
            pid = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Ok(pid) = std::fs::read_to_string(dir.path().join("pid"))
                        && let Ok(pid) = pid.trim().parse::<u32>() {
                        break pid;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }) => pid.unwrap(),
        };
        drop(read);
        tokio::time::timeout(Duration::from_secs(5), async {
            while Path::new("/proc").join(pid.to_string()).exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_write_keeps_its_output_pipe_after_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let mut write = Box::pin(run_write(
            "sh",
            &[
                "-c",
                "touch ready; for i in 1 2 3 4 5; do test -f resume && break; sleep 1; done; echo output && touch done",
            ],
            Some(dir.path()),
        ));
        tokio::select! {
            result = &mut write => panic!("write ended early: {result:?}"),
            result = tokio::time::timeout(Duration::from_secs(5), async {
                while !dir.path().join("ready").exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }) => result.unwrap(),
        }
        drop(write);
        std::fs::write(dir.path().join("resume"), "").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !dir.path().join("done").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn a_command_that_outlives_its_limit_is_killed_and_reported_as_timed_out() {
        let scratch = tempfile::tempdir().unwrap();
        let pid_file = scratch.path().join("pid");
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(r#"echo $$ > "$1"; exec sleep 30"#)
            .arg("sh")
            .arg(&pid_file);
        let started = std::time::Instant::now();
        let got = run_bounded("sh", &mut command, Duration::from_millis(500)).await;
        assert!(started.elapsed() < Duration::from_secs(10));
        let error = got.unwrap_err();
        assert!(matches!(error, Error::Failed { .. }), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert!(
            !Path::new("/proc").join(pid.trim()).exists(),
            "process {} still exists",
            pid.trim()
        );
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn a_command_within_its_limit_returns_both_outputs_and_a_failure_carries_them() {
        let mut command = Command::new("sh");
        command.args(["-c", "echo out; echo err >&2"]);
        let out = run_bounded("sh", &mut command, Duration::from_secs(10))
            .await
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"out\n");
        assert_eq!(out.stderr, b"err\n");
        let mut command = Command::new("sh");
        command.args(["-c", "echo out; echo err >&2; exit 3"]);
        let out = run_bounded("sh", &mut command, Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(out.status.code(), Some(3));
        assert_eq!(out.stderr, b"err\n");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn output_past_its_line_cap_is_not_waited_for() {
        let got = tokio::time::timeout(
            Duration::from_secs(5),
            run_head("yes", &["+a"], None, 3, usize::MAX),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(got, "+a\n+a\n+a\n");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn more_errors_than_a_pipe_holds_do_not_stall_the_output() {
        let got = tokio::time::timeout(
            Duration::from_secs(5),
            run_head(
                "sh",
                &["-c", "head -c 200000 /dev/zero >&2; echo done"],
                None,
                10,
                usize::MAX,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(got, "done\n");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn output_past_its_byte_cap_is_not_waited_for() {
        let got = tokio::time::timeout(
            Duration::from_secs(5),
            run_head("yes", &["a long line"], None, usize::MAX, 8),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(got, "a long l");
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn output_within_its_caps_comes_whole() {
        assert_eq!(
            run_head("printf", &["a\\nb"], None, 3, 100).await.unwrap(),
            "a\nb"
        );
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "runs Unix programs")]
    async fn a_failure_within_the_caps_is_reported() {
        assert!(matches!(
            run_head("false", &[], None, 3, 100).await,
            Err(Error::Failed { .. })
        ));
    }
}

#[cfg(all(test, unix))]
mod review_tests;
