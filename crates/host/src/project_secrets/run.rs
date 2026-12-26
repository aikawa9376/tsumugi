use super::mask::Mask;
use super::*;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout};
use tsumugi_protocol::{ChoiceOption, ChoiceQuestion};

fn quote(word: &str) -> String {
    let mut out = String::from("'");
    for c in word.chars() {
        match c {
            '\'' => out.push_str("'\\''"),
            c if c.is_control()
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{61c}') =>
            {
                out.extend(c.escape_default())
            }
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

pub(super) fn display(argv: &[String]) -> Result<String, String> {
    if argv.first().is_none_or(String::is_empty) || argv.iter().any(|a| a.contains('\0')) {
        return Err("Supply a program and arguments without NUL".into());
    }
    let line = argv.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    if line.len() > MAX_COMMAND {
        return Err("The quoted command exceeds 4096 bytes".into());
    }
    Ok(line)
}

fn resolve(cwd: &Path, program: &str) -> Result<PathBuf, String> {
    let path = if Path::new(program).components().count() > 1 || program.contains('/') {
        cwd.join(program)
    } else {
        search(&std::env::var_os("PATH").unwrap_or_default(), program).ok_or("Program not found")?
    };
    path.canonicalize()
        .map_err(|_| "Cannot resolve program".into())
}

/// The program a shell would find along `path`, its relative directories left
/// out: they would name files of the project.
pub(super) fn search(path: &std::ffi::OsStr, program: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|file| {
            file.metadata().is_ok_and(|m| {
                #[cfg(unix)]
                let runs = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
                #[cfg(not(unix))]
                let runs = true;
                m.is_file() && runs
            })
        })
}

impl Fingerprint {
    fn read(directory: &Path, roots: &[PathBuf], argv: &[String]) -> Result<Self, String> {
        let cwd = within_project(directory, roots)
            .ok_or("Working directory is outside this session's project")?;
        let program = resolve(&cwd, &argv[0])?;
        if !program.is_file() {
            return Err("Program must be a regular file".into());
        }
        let mut files = vec![];
        for (i, arg) in argv.iter().enumerate() {
            let path = if i == 0 {
                program.clone()
            } else {
                cwd.join(arg)
            };
            match path.metadata() {
                Ok(m) if !m.is_file() => continue,
                Err(e)
                    if i > 0
                        && matches!(
                            e.kind(),
                            std::io::ErrorKind::NotFound
                                | std::io::ErrorKind::NotADirectory
                                | std::io::ErrorKind::InvalidFilename
                        ) =>
                {
                    continue;
                }
                Err(_) => return Err("Cannot inspect command file".into()),
                _ => {}
            }
            let path = path
                .canonicalize()
                .map_err(|_| "Cannot resolve command file")?;
            let mut file = std::fs::File::open(&path).map_err(|_| "Cannot open command file")?;
            let mut hash = Sha256::new();
            use std::io::Read;
            let mut buf = [0; 65536];
            loop {
                let n = file
                    .read(&mut buf)
                    .map_err(|_| "Cannot hash command file")?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
            }
            files.push((i, path, crate::mcp_servers::hex(&hash.finalize())));
        }
        Ok(Self {
            cwd,
            program,
            files,
        })
    }
}

pub(super) fn limits(agent: tsumugi_model::Agent) -> (Duration, Duration) {
    use tsumugi_model::Agent;
    let (answer, total) = match agent {
        Agent::Claude | Agent::Codex => (600, crate::connectors::PATIENCE_SECONDS),
        _ => (100, 160),
    };
    (Duration::from_secs(answer), Duration::from_secs(total))
}

impl Run {
    pub(crate) async fn execute(
        &self,
        args: RunWithSecrets,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Value, String> {
        let (patience, total) = limits(self.agent);
        let deadline = Instant::now() + total;
        tokio::time::timeout_at(deadline, self.run(args, changed, patience, deadline))
            .await
            .map_err(|_| "Project command request timed out")?
    }

    pub(super) async fn run(
        &self,
        args: RunWithSecrets,
        changed: impl Fn() + Send + Sync + 'static,
        patience: Duration,
        deadline: Instant,
    ) -> Result<Value, String> {
        let argv: Vec<_> = std::iter::once(args.program).chain(args.args).collect();
        let line = display(&argv)?;
        let directory = args
            .cwd
            .map_or_else(|| self.cwd.clone(), |dir| self.cwd.join(dir));
        let inspect = || {
            let (roots, dir, argv) = (self.roots.clone(), directory.clone(), argv.clone());
            tokio::task::spawn_blocking(move || Fingerprint::read(&dir, &roots, &argv))
        };
        let store = self.store.clone();
        let project = self.project.clone();
        let (mut entries, missing) = tokio::task::spawn_blocking(move || {
            let _lock = store.lock(false)?;
            store.selected(&project, &args.secrets)
        })
        .await
        .map_err(|_| "Cannot read project entries")??;
        let before = inspect().await.map_err(|_| "Cannot inspect command")??;
        let key = serde_json::to_string(&argv).expect("argv");
        let listed =
            missing.is_empty() && entries.values().all(|e| e.allowed_commands.contains(&argv));
        let remembered = listed
            && entries
                .values()
                .all(|e| e.approvals.get(&key) == Some(&before));
        let remember = listed && !remembered && !self.read_only;
        if self.read_only || !remembered {
            let (accept, notice) = if remember {
                (
                    "Run and remember",
                    "\nOnce approved, this command runs without asking until its directory or a file named in it changes.",
                )
            } else {
                ("Run once", "")
            };
            let mut keys: Vec<_> = entries.keys().chain(&missing).cloned().collect();
            keys.sort();
            let mut question = ChoiceQuestion {
                header: "Run with project entries".into(),
                text: format!(
                    "Project {}\nSession {} asks to run outside the agent's sandbox.\nKeys: {}\nCommand: {line}\nDirectory: {}{notice}",
                    quote(&self.project_name),
                    quote(&self.name),
                    keys.join(", "),
                    quote(
                        before
                            .cwd
                            .to_str()
                            .ok_or("Cannot display working directory")?
                    )
                ),
                options: [accept, "Deny"]
                    .into_iter()
                    .map(|label| ChoiceOption {
                        label: label.into(),
                        about: String::new(),
                    })
                    .collect(),
                multiple: false,
                allows_own: false,
            };
            if missing.is_empty() {
                let (_held, answered) = crate::approvals::hold(&self.session, question, changed);
                match timeout(patience, answered).await {
                    Ok(Ok(1)) => {}
                    Ok(Ok(_)) => return Err("Run denied".into()),
                    Ok(Err(_)) => return Err("Approval withdrawn".into()),
                    Err(_) => return Err("No approval in time".into()),
                }
            } else {
                question.options.remove(0);
                question.text.push_str(&format!("\nNo value yet for {}. Saving these as project Secrets approves this run once. If no fields appear, add the keys in the project's Secrets & Variables and try again.",missing.join(", ")));
                let until = Instant::now() + patience;
                let request = Request {
                    names: missing.clone(),
                    until,
                    store: self.store.clone(),
                    project: self.project.clone(),
                };
                let (guard, rx) =
                    crate::approvals::hold_secrets(&self.session, question, changed, request);
                entries.extend(saved(guard, rx, until).await?);
            }
        }
        let mask = Mask::new(&entries)?;
        let store = self.store.clone();
        let project = self.project.clone();
        let selected = entries.clone();
        let (lock, mut current) = tokio::task::spawn_blocking(move || {
            let lock = store.lock(remember)?;
            let current = store.load(&project)?;
            if selected.iter().any(|(name, entry)| {
                !current
                    .get(name)
                    .is_some_and(|now| now.same_definition(entry))
            }) {
                return Err("Project entries changed before launch".to_string());
            }
            Ok((lock, current))
        })
        .await
        .map_err(|_| "Cannot check project entries")??;
        if before != inspect().await.map_err(|_| "Cannot inspect command")?? {
            return Err("Command files changed before launch".into());
        }
        if !missing.is_empty()
            && deadline.saturating_duration_since(Instant::now()) < Duration::from_secs(10)
        {
            return Err(RETRY.into());
        }
        let duration = Duration::from_secs(args.timeout_seconds.unwrap_or(60).min(150))
            .min(deadline.saturating_duration_since(Instant::now() + Duration::from_secs(1)));
        if duration.is_zero() {
            return Err("No time left to run the command".into());
        }
        let command_deadline = Instant::now() + duration;
        let running = launch(&before, &argv, &entries)?;
        if remember {
            for name in entries.keys() {
                current
                    .get_mut(name)
                    .expect("checked")
                    .approvals
                    .insert(key.clone(), before.clone());
            }
            self.store.write(&self.project, &current)?;
        }
        drop(lock);
        running.finish(command_deadline, &mask).await
    }
}

const RETRY: &str = "The missing keys are saved now. Call run_with_secrets again";

pub(super) async fn saved(
    guard: crate::approvals::Guard,
    mut rx: tokio::sync::oneshot::Receiver<Result<Entries, String>>,
    until: Instant,
) -> Result<Entries, String> {
    let result = match tokio::time::timeout_at(until, &mut rx).await {
        Ok(result) => result,
        Err(_) => {
            // Withdrawal drops an unclaimed sender. A writer that already claimed it
            // must tell us whether the Secrets reached disk before we reply.
            drop(guard);
            rx.await
        }
    };
    let entries = result.map_err(|_| "No approval in time")??;
    if Instant::now() >= until {
        return Err(RETRY.into());
    }
    Ok(entries)
}

struct Running {
    child: tokio::process::Child,
    group: Group,
}

struct Group(#[cfg(unix)] i32);

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: the child was made leader of its own process group.
        unsafe {
            libc::killpg(self.0, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn launch(_: &Fingerprint, _: &[String], _: &Entries) -> Result<Running, String> {
    Err("Running with secrets requires process group support".into())
}

#[cfg(unix)]
fn launch(files: &Fingerprint, argv: &[String], entries: &Entries) -> Result<Running, String> {
    use std::process::Stdio;
    let mut command = tokio::process::Command::new(&files.program);
    command
        .arg0(&argv[0])
        .process_group(0)
        .kill_on_drop(true)
        .current_dir(&files.cwd)
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(crate::env::reserved_delegation) {
            command.env_remove(name);
        }
    }
    for (name, entry) in entries {
        command.env(name, entry.value.expose());
    }
    let child = command
        .spawn()
        .map_err(|_| "Cannot start project command")?;
    Ok(Running {
        group: Group(child.id().expect("new child") as i32),
        child,
    })
}

impl Running {
    async fn finish(mut self, deadline: Instant, mask: &Mask) -> Result<Value, String> {
        let stdout = self.child.stdout.take().expect("piped");
        let stderr = self.child.stderr.take().expect("piped");
        let wait = async {
            tokio::join!(
                self.child.wait(),
                mask.capture(stdout),
                mask.capture(stderr)
            )
        };
        tokio::pin!(wait);
        let (timed_out, result) = match tokio::time::timeout_at(deadline, &mut wait).await {
            Ok(result) => (false, result),
            Err(_) => {
                // Drain output already in the pipes, even when the deadline
                // killed the command. A detached process may keep one open.
                drop(self.group);
                match timeout(Duration::from_millis(750), wait).await {
                    Ok(result) => (true, result),
                    Err(_) => {
                        return Ok(json!({
                            "exit_code": null, "signal": null, "timed_out": true,
                            "stdout": "", "stderr": "",
                            "stdout_truncated": true, "stderr_truncated": true
                        }));
                    }
                }
            }
        };
        let (status, out, err) = result;
        let status = status.map_err(|_| "Cannot wait for project command")?;
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status);
        #[cfg(not(unix))]
        let signal = None::<i32>;
        let (stdout, stdout_truncated) = out?;
        let (stderr, stderr_truncated) = err?;
        Ok(json!({
            "exit_code": status.code(), "signal": signal, "timed_out": timed_out,
            "stdout": stdout, "stderr": stderr,
            "stdout_truncated": stdout_truncated, "stderr_truncated": stderr_truncated
        }))
    }
}
