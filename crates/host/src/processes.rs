//! The live processes of an agent session or a terminal, and stopping one.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
use tsumugi_model::config::format_command;
use tsumugi_model::daemon::hex;
use tsumugi_model::{Session, TerminalSession};

pub use tsumugi_model::Process;

type ProcessKey = (Pid, u64);

#[cfg(target_os = "linux")]
mod linux;

type Reading = (Vec<Vec<Process>>, BTreeMap<String, bool>);

#[derive(Default)]
pub(crate) struct Reader {
    #[cfg(not(target_os = "linux"))]
    sampler: Sampler,
}

impl Reader {
    pub(crate) fn observe(&mut self, read: &[Target], shells: &[Target]) -> Reading {
        #[cfg(target_os = "linux")]
        {
            if read.is_empty() && shells.is_empty() {
                return Reading::default();
            }
            linux::shared(false).sample(read, shells, true)
        }
        #[cfg(not(target_os = "linux"))]
        self.sampler.sample_with_shells(read, shells)
    }
}

pub(crate) fn idle_now(target: &Target) -> bool {
    #[cfg(target_os = "linux")]
    let mut sampler = linux::shared(true);
    #[cfg(not(target_os = "linux"))]
    let mut sampler = Sampler::default();
    let (_, busy) = sampler.sample_with_shells(&[], std::slice::from_ref(target));
    busy.get(&target.id) == Some(&false)
}

/// What processes work for: an agent session or a terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    /// The daemon's id, which it names to the programs it starts.
    pub id: String,
    pid: Option<u32>,
    /// Whether the first program it runs is work too. A shell may have
    /// replaced itself with a server; an agent's own program is no work of
    /// its session.
    root_works: bool,
}

impl From<&Session> for Target {
    fn from(session: &Session) -> Self {
        Self {
            id: session.id.clone(),
            pid: session.pid,
            root_works: false,
        }
    }
}

impl From<&TerminalSession> for Target {
    fn from(terminal: &TerminalSession) -> Self {
        Self {
            id: hex(terminal.id),
            pid: None,
            root_works: true,
        }
    }
}

#[derive(Default)]
pub struct Sampler {
    #[cfg(target_os = "linux")]
    schedule: linux::Schedule,
    system: sysinfo::System,
    owners: HashMap<ProcessKey, Option<String>>,
}

impl Sampler {
    fn in_scope(&self, _pid: Pid) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.schedule.includes(_pid)
        }
        #[cfg(not(target_os = "linux"))]
        {
            true
        }
    }

    fn refresh_owners(&mut self) {
        self.owners.retain(|&(pid, started), _| {
            self.system
                .process(pid)
                .is_some_and(|p| p.start_time() == started)
        });
        let missing: Vec<_> = self
            .system
            .processes()
            .values()
            .filter(|p| self.in_scope(p.pid()))
            .map(|p| (p.pid(), p.start_time()))
            .filter(|key| !self.owners.contains_key(key))
            .collect();
        read_owners(&missing, &mut self.owners);
    }

    fn owner(&self, key: ProcessKey) -> Option<&str> {
        self.owners.get(&key).and_then(Option::as_deref)
    }

    fn scan(&mut self, kind: ProcessRefreshKind) {
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, kind.without_tasks());
        self.refresh_owners();
    }

    fn groups(&self, targets: &[Target]) -> Vec<Vec<ProcessKey>> {
        let links: Vec<_> = self
            .system
            .processes()
            .values()
            .filter(|p| self.in_scope(p.pid()))
            .map(|p| ProcessLink {
                pid: p.pid().as_u32(),
                parent: p.parent().map(Pid::as_u32),
                started_secs: p.start_time(),
                owner: self.owner((p.pid(), p.start_time())),
            })
            .collect();
        associated_by_target(&links, targets)
    }

    fn row(&self, key @ (pid, started): ProcessKey) -> Option<Process> {
        let p = self.system.process(pid)?;
        // A PID can be reused between the two reads.
        if p.start_time() != started {
            return None;
        }
        process_row(p, self.owner(key))
    }

    /// The live work processes of each target, in the order given.
    pub fn sample_all(&mut self, targets: &[Target]) -> Vec<Vec<Process>> {
        self.sample_with_shells(targets, &[]).0
    }

    /// One process scan serves both the details panel and the shells.
    pub(crate) fn sample_with_shells(&mut self, read: &[Target], shells: &[Target]) -> Reading {
        self.sample(read, shells, false)
    }

    fn sample(&mut self, read: &[Target], shells: &[Target], reuse: bool) -> Reading {
        let mut targets = read.to_vec();
        targets.extend(shells.iter().filter(|t| !read.contains(t)).cloned());
        if targets.is_empty() {
            return Default::default();
        }
        #[cfg(target_os = "linux")]
        let reuse = reuse && linux::reusable(self, &targets);
        if !reuse {
            #[cfg(target_os = "linux")]
            self.discover(&targets);
            #[cfg(not(target_os = "linux"))]
            self.scan(ProcessRefreshKind::nothing());
        }
        let groups = self.groups(&targets);
        let pids: HashSet<_> = groups.iter().flatten().map(|&(pid, _)| pid).collect();
        if !reuse && !pids.is_empty() {
            let pids: Vec<_> = pids.into_iter().collect();
            let started = std::time::Instant::now();
            let processes = self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&pids),
                false,
                command_details().with_cwd(UpdateKind::Always).with_memory(),
            );
            tracing::debug!(caller = "details", processes, elapsed = ?started.elapsed(), "process sample");
        }
        // Count children before hiding agent runtimes from the process list.
        let busy = targets
            .iter()
            .zip(&groups)
            .filter(|(t, _)| shells.contains(t))
            .filter_map(|(target, group)| {
                let &(pid, started) = group.first()?;
                let root = self
                    .system
                    .process(pid)
                    .filter(|p| p.start_time() == started)?;
                let busy = shell_busy(group.len(), root.exe(), root.cmd())?;
                Some((target.id.clone(), busy))
            })
            .collect();
        let rows = groups
            .into_iter()
            .take(read.len())
            .map(|group| group.into_iter().filter_map(|key| self.row(key)).collect())
            .collect();
        (rows, busy)
    }
}

// A shell can exec another program without changing PID. Its arguments also
// matter: a lone shell running a script is still busy.
fn shell_busy(count: usize, exe: Option<&Path>, argv: &[OsString]) -> Option<bool> {
    match count {
        0 => None,
        1 => {
            let name = exe?.file_name()?.to_str()?;
            let (_, args) = argv.split_first()?;
            let shell = matches!(
                name,
                "bash" | "zsh" | "sh" | "dash" | "ksh" | "fish" | "ash" | "nu" | "tcsh" | "csh"
            );
            let plain = args.iter().all(|arg| {
                matches!(
                    arg.to_str(),
                    Some("-l" | "-i" | "-il" | "-li" | "--login" | "--interactive")
                )
            });
            Some(!shell || !plain)
        }
        _ => Some(true),
    }
}

fn command_details() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cmd(UpdateKind::Always)
        .with_exe(UpdateKind::Always)
}

#[cfg(target_os = "linux")]
fn read_owners(missing: &[ProcessKey], owners: &mut HashMap<ProcessKey, Option<String>>) {
    let mut bytes = 0usize;
    owners.extend(missing.iter().map(|&key @ (pid, _)| {
        let owner = std::fs::read(format!("/proc/{pid}/environ"))
            .ok()
            .and_then(|env| {
                bytes += env.len();
                env.split(|&byte| byte == 0).find_map(|entry| {
                    let value = entry.strip_prefix(b"FELIS_SESSION_ID=")?;
                    std::str::from_utf8(value).ok().map(str::to_owned)
                })
            });
        (key, owner)
    }));
    if !missing.is_empty() {
        tracing::debug!(processes = missing.len(), bytes, "read process owner tags");
    }
}

#[cfg(not(target_os = "linux"))]
fn read_owners(missing: &[ProcessKey], owners: &mut HashMap<ProcessKey, Option<String>>) {
    if missing.is_empty() {
        return;
    }
    // Use a temporary system on platforms where procfs is unavailable, so
    // the long-lived sampler only retains the session ID.
    let mut system = sysinfo::System::new();
    let pids: Vec<_> = missing.iter().map(|&(pid, _)| pid).collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_environ(UpdateKind::Always),
    );
    owners.extend(missing.iter().map(|&key @ (pid, started)| {
        let owner = system
            .process(pid)
            .filter(|p| p.start_time() == started)
            .and_then(|p| {
                p.environ()
                    .iter()
                    .filter_map(|entry| entry.to_str())
                    .find_map(|entry| entry.strip_prefix("FELIS_SESSION_ID="))
                    .map(str::to_owned)
            });
        (key, owner)
    }));
}

fn process_row(p: &sysinfo::Process, owner: Option<&str>) -> Option<Process> {
    let argv = p.cmd();
    let executable = p.exe().or_else(|| argv.first().map(Path::new));
    if agent_runtime(p.name(), executable, argv) {
        return None;
    }
    let pid = p.pid().as_u32();
    let args: Vec<String> = argv
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    Some(Process {
        key: format!("\0process:{pid}:{}", p.start_time()),
        pid,
        parent: p.parent().map(Pid::as_u32),
        name: p.name().to_string_lossy().into_owned(),
        command: format_command(&args),
        executable: executable.map(PathBuf::from),
        cwd: p.cwd().map(PathBuf::from),
        memory: p.memory(),
        started_secs: p.start_time(),
        zombie: p.status() == sysinfo::ProcessStatus::Zombie,
        owner: owner.map(str::to_owned),
    })
}

fn agent_runtime(name: &OsStr, executable: Option<&Path>, argv: &[OsString]) -> bool {
    let reserved = |name: &OsStr| {
        matches!(
            name.to_str(),
            Some("codex" | "claude" | "node_repl" | "codex-code-mode-host")
        )
    };
    let file = executable.and_then(Path::file_name);
    reserved(name)
        || file.is_some_and(reserved)
        || (file == Some(OsStr::new("tsumugi")) && argv.get(1).is_some_and(|arg| arg == "mcp"))
}

struct ProcessLink<'a> {
    pid: u32,
    parent: Option<u32>,
    started_secs: u64,
    owner: Option<&'a str>,
}

fn associated_by_target(all: &[ProcessLink<'_>], targets: &[Target]) -> Vec<Vec<ProcessKey>> {
    targets
        .iter()
        .map(|target| {
            candidates(all, target)
                .into_iter()
                .map(|p| (Pid::from_u32(p.pid), p.started_secs))
                .collect()
        })
        .collect()
}

fn candidates<'a>(all: &'a [ProcessLink<'a>], target: &Target) -> Vec<&'a ProcessLink<'a>> {
    let own = (!target.id.is_empty()).then_some(target.id.as_str());
    let root = target
        .pid
        .and_then(|pid| all.iter().find(|p| p.pid == pid))
        .or_else(|| {
            all.iter()
                .filter(|p| own.is_some() && p.owner == own)
                .min_by_key(|p| (p.started_secs, p.pid))
        });
    let Some(root) = root else { return Vec::new() };
    let owner = own.or(root.owner);
    let mut included = HashSet::from([root.pid]);
    loop {
        let mut changed = false;
        for p in all {
            if (p.owner.is_none() || p.owner == owner)
                && p.parent.is_some_and(|parent| included.contains(&parent))
            {
                changed |= included.insert(p.pid);
            }
        }
        if !changed {
            break;
        }
    }
    let mut selected: Vec<_> = all
        .iter()
        .filter(|p| {
            (target.root_works || p.pid != root.pid)
                && (included.contains(&p.pid) || (own.is_some() && p.owner == own))
        })
        .collect();
    selected.sort_by_key(|p| p.pid);
    selected
}

fn verified<'a>(rows: &'a [Process], target: &Process) -> Result<&'a Process, String> {
    let found = rows
        .iter()
        .find(|p| p.pid == target.pid && p.started_secs == target.started_secs)
        .ok_or_else(|| "The process ended, changed, or no longer runs there".to_string())?;
    if found.zombie {
        return Err(format!(
            "PID {} has already exited; its parent PID {} must reap it",
            found.pid,
            found.parent.unwrap_or(0)
        ));
    }
    Ok(found)
}

/// Kill `process`, which still has to work for `target`.
pub fn kill(target: &Target, process: &Process) -> Result<(), String> {
    let mut sampler = Sampler::default();
    // Always verify a signal target on a fresh snapshot.
    #[cfg(not(target_os = "linux"))]
    sampler.scan(command_details());
    #[cfg(target_os = "linux")]
    sampler.scan(ProcessRefreshKind::nothing());
    let wanted = (Pid::from_u32(process.pid), process.started_secs);
    #[cfg(target_os = "linux")]
    sampler.system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[wanted.0]),
        true,
        command_details(),
    );
    let rows: Vec<_> = sampler
        .groups(std::slice::from_ref(target))
        .into_iter()
        .flatten()
        .filter(|&key| key == wanted)
        .filter_map(|key| sampler.row(key))
        .collect();
    let current = verified(&rows, process)?;
    let running = sampler
        .system
        .process(Pid::from_u32(current.pid))
        .filter(|p| p.exists())
        .ok_or_else(|| "The process has ended".to_string())?;
    match running.kill_with(sysinfo::Signal::Kill) {
        Some(true) => Ok(()),
        Some(false) => Err(format!(
            "Cannot kill PID {}: permission denied or process ended",
            current.pid
        )),
        None => Err("Killing processes is not supported on this platform".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::Session;
    use tsumugi_model::config::parse_command;
    use tsumugi_model::testing::session;

    fn links(all: &[Process]) -> Vec<ProcessLink<'_>> {
        all.iter()
            .map(|p| ProcessLink {
                pid: p.pid,
                parent: p.parent,
                started_secs: p.started_secs,
                owner: p.owner.as_deref(),
            })
            .collect()
    }

    fn is_runtime(process: &Process) -> bool {
        let args: Vec<OsString> = parse_command(&process.command)
            .unwrap_or_default()
            .into_iter()
            .map(OsString::from)
            .collect();
        agent_runtime(
            OsStr::new(&process.name),
            process.executable.as_deref(),
            &args,
        )
    }

    fn associated<'a>(all: &'a [Process], session: &Session) -> Vec<&'a Process> {
        candidates(&links(all), &session.into())
            .into_iter()
            .filter_map(|link| all.iter().find(|p| p.pid == link.pid))
            .filter(|p| !is_runtime(p))
            .collect()
    }

    fn verified(all: &[Process], session: &Session, target: &Process) -> Result<(), String> {
        let rows: Vec<_> = associated(all, session).into_iter().cloned().collect();
        super::verified(&rows, target).map(|_| ())
    }

    fn process(pid: u32, parent: u32, owner: Option<&str>) -> Process {
        Process {
            key: format!("\0process:{pid}:1"),
            pid,
            parent: Some(parent),
            owner: owner.map(str::to_owned),
            started_secs: u64::from(pid),
            name: format!("process-{pid}"),
            ..Process::default()
        }
    }

    #[test]
    fn an_agent_runtime_is_protected_by_its_executable_even_when_its_display_name_changes() {
        let root = process(10, 1, None);
        let mut runtime = process(11, 10, None);
        runtime.name = "worker".into();
        runtime.executable =
            Some("/Applications/ChatGPT.app/Contents/Resources/cua_node/bin/node_repl".into());
        let session = Session {
            pid: Some(10),
            ..Default::default()
        };
        assert!(verified(&[root, runtime.clone()], &session, &runtime).is_err());
        for name in ["codex", "claude", "node_repl", "codex-code-mode-host"] {
            runtime.executable = Some(PathBuf::from("/runtime/bin").join(name));
            assert!(is_runtime(&runtime), "{name}");
        }
    }

    #[test]
    fn agent_runtimes_are_never_listed_or_killable_but_their_work_processes_are() {
        let mut all = vec![
            process(100, 1, Some("session")),
            process(110, 100, Some("session")),
            process(120, 100, Some("session")),
            process(130, 120, Some("session")),
            process(140, 130, None),
            process(150, 1, Some("session")),
            process(160, 1, None),
        ];
        all[0].name = "codex".into();
        all[1].name = "node_repl".into();
        all[2].name = "codex-code-mode-host".into();
        all[3].name = "zsh".into();
        all[4].name = "node".into();
        let session = session("session").pid(100).build();
        assert_eq!(
            associated(&all, &session)
                .iter()
                .map(|p| p.pid)
                .collect::<Vec<_>>(),
            [130, 140, 150]
        );
        for runtime in &all[..3] {
            assert!(verified(&all, &session, runtime).is_err());
        }
        assert!(verified(&all, &session, &all[3]).is_ok());
    }

    #[test]
    fn tsumugi_s_own_helper_is_a_supporting_runtime_but_its_other_commands_are_work() {
        let mut helper = process(11, 10, None);
        helper.executable = Some("/Applications/Tsumugi.app/Contents/MacOS/tsumugi".into());
        helper.command = "/Applications/Tsumugi.app/Contents/MacOS/tsumugi mcp --channel".into();
        assert!(is_runtime(&helper));
        helper.command = "'/Users/me/My Apps/tsumugi' mcp".into();
        assert!(is_runtime(&helper));
        let mut work = helper.clone();
        work.command = "tsumugi terminal start --name probe".into();
        assert!(!is_runtime(&work));
        let mut other = helper;
        other.executable = Some("/usr/local/bin/my-tool".into());
        other.command = "my-tool mcp".into();
        assert!(!is_runtime(&other));
    }

    #[test]
    fn descendants_exclude_the_agent_unrelated_processes_and_other_sessions() {
        let all = vec![
            process(10, 1, Some("session")),
            process(11, 10, Some("session")),
            process(12, 11, None),
            process(13, 1, Some("session")),
            process(20, 1, Some("other")),
            process(21, 20, Some("other")),
        ];
        let session = session("session").build();
        let shown = associated(&all, &session);
        assert_eq!(
            shown.iter().map(|p| p.pid).collect::<Vec<_>>(),
            [11, 12, 13]
        );
        let external = Session {
            pid: Some(20),
            ..Session::default()
        };
        assert_eq!(
            associated(&all, &external)
                .iter()
                .map(|p| p.pid)
                .collect::<Vec<_>>(),
            [21]
        );
        assert!(associated(&all, &Session::default()).is_empty());
    }

    #[test]
    fn a_terminal_s_program_is_its_own_work_but_a_session_s_agent_is_not() {
        let id = hex(7);
        let all = [
            process(10, 1, Some(&id)),
            process(11, 10, Some(&id)),
            process(12, 11, None),
            process(20, 10, Some("other")),
            process(30, 1, None),
        ];
        let pids = |target: Target| {
            candidates(&links(&all), &target)
                .iter()
                .map(|p| p.pid)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pids((&tsumugi_model::testing::shell(7, "/w")).into()),
            [10, 11, 12]
        );
        assert_eq!(pids((&session(&id).build()).into()), [11, 12]);
    }

    #[test]
    fn one_snapshot_groups_processes_in_the_order_of_the_shown_sessions() {
        let all = [
            process(10, 1, Some("first")),
            process(22, 20, None),
            process(12, 10, None),
            process(20, 1, Some("second")),
            process(21, 1, Some("second")),
            process(11, 10, Some("first")),
            process(30, 1, None),
        ];
        let targets = [
            session("second").pid(20).build(),
            session("missing").pid(99).build(),
            session("first").build(),
        ]
        .each_ref()
        .map(Target::from);
        let groups: Vec<Vec<_>> = associated_by_target(&links(&all), &targets)
            .into_iter()
            .map(|group| group.into_iter().map(|(pid, _)| pid.as_u32()).collect())
            .collect();
        assert_eq!(groups, [vec![21, 22], vec![], vec![11, 12]]);
    }

    #[test]
    fn a_known_external_pid_does_not_claim_ancestors_with_inherited_session_environment() {
        let all = vec![
            process(10, 1, Some("same")),
            process(11, 10, Some("same")),
            process(12, 11, Some("same")),
        ];
        let session = Session {
            pid: Some(11),
            ..Session::default()
        };
        assert_eq!(
            associated(&all, &session)
                .iter()
                .map(|p| p.pid)
                .collect::<Vec<_>>(),
            [12]
        );
        assert!(verified(&all, &session, &all[0]).is_err());
        let mut zombie = all[2].clone();
        zombie.zombie = true;
        assert!(
            verified(&[all[1].clone(), zombie.clone()], &session, &zombie)
                .unwrap_err()
                .contains("parent PID 11")
        );
    }

    #[test]
    fn process_identity_includes_start_time_and_refuses_unrelated_or_reused_pids() {
        let session = Session {
            pid: Some(10),
            ..Session::default()
        };
        let all = vec![
            process(10, 1, None),
            process(11, 10, None),
            process(20, 1, None),
        ];
        let target = all[1].clone();
        assert!(verified(&all, &session, &target).is_ok());
        let mut reused = target.clone();
        reused.started_secs += 1;
        assert!(verified(&all, &session, &reused).is_err());
        assert!(verified(&all, &session, &all[2]).is_err());
        assert!(verified(&all, &session, &all[0]).is_err());
    }

    #[test]
    fn only_a_plain_shell_without_children_is_idle() {
        let shell = Path::new("/bin/bash");
        let args = [OsString::from("bash"), OsString::from("-l")];
        assert_eq!(shell_busy(1, Some(shell), &args), Some(false));
        assert_eq!(shell_busy(2, Some(shell), &args), Some(true));
        assert_eq!(
            shell_busy(1, Some(Path::new("/bin/server")), &args),
            Some(true)
        );
        assert_eq!(
            shell_busy(1, Some(shell), &["bash".into(), "-c".into(), "work".into()]),
            Some(true)
        );
        assert_eq!(shell_busy(0, None, &[]), None);
        assert_eq!(shell_busy(1, None, &args), None);
        assert_eq!(shell_busy(1, Some(shell), &[]), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_fresh_sample_catches_a_background_job_started_since_the_idle_report() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        let mut target = Target::from(&tsumugi_model::testing::shell(7, "/w"));
        target.id = format!("shell-test-{}", std::process::id());
        let mut child = Command::new("/bin/sh")
            .env("FELIS_SESSION_ID", &target.id)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut sample = |command: &str| {
            writeln!(input, "{command}").unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let (_, busy) =
                Sampler::default().sample_with_shells(&[], std::slice::from_ref(&target));
            busy.get(&target.id).copied()
        };
        let idle = sample("echo ready");
        let busy = sample("sleep 30 & job=$!; echo started");
        writeln!(input, "kill $job; wait $job 2>/dev/null; exit 0").unwrap();
        child.wait().unwrap();
        assert_eq!(idle, Some(false));
        assert_eq!(busy, Some(true));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_scan_retains_only_owner_tags_and_reads_arguments_for_associated_processes() {
        let mut launch = std::process::Command::new("/bin/sleep");
        launch.arg("30");
        let mut shown = launch.env("FELIS_SESSION_ID", "shown").spawn().unwrap();
        let mut other = launch.env("FELIS_SESSION_ID", "other").spawn().unwrap();
        let target = Target::from(&session("shown").pid(std::process::id()).build());
        let mut sampler = Sampler::default();
        let rows = sampler.sample_all(std::slice::from_ref(&target));
        let pids = [shown.id(), other.id()];
        let details = pids.map(|pid| {
            sampler.system.process(Pid::from_u32(pid)).map(|p| {
                (
                    p.cmd().is_empty(),
                    p.environ().is_empty(),
                    sampler
                        .owners
                        .get(&(p.pid(), p.start_time()))
                        .cloned()
                        .flatten(),
                )
            })
        });
        for child in [&mut shown, &mut other] {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(rows[0].iter().any(|p| p.pid == pids[0]));
        assert!(rows[0].iter().all(|p| p.pid != pids[1]));
        assert_eq!(
            details,
            [
                Some((false, true, Some("shown".into()))),
                Some((true, true, Some("other".into()))),
            ]
        );
        sampler.sample_all(std::slice::from_ref(&target));
        assert!(
            sampler
                .owners
                .keys()
                .all(|(pid, _)| pid.as_u32() != pids[0])
        );
        // A reading follows the known trees alone; the rest is forgotten at
        // the next census.
        #[cfg(target_os = "linux")]
        {
            sampler.schedule = Default::default();
        }
        sampler.sample_all(&[target]);
        assert!(
            sampler
                .owners
                .keys()
                .all(|(pid, _)| !pids.contains(&pid.as_u32()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_identified_child_can_be_killed_and_an_exited_child_cannot_be_killed_again() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let this = Target {
            pid: Some(std::process::id()),
            ..Target::default()
        };
        let target = Sampler::default()
            .sample_all(std::slice::from_ref(&this))
            .into_iter()
            .flatten()
            .find(|p| p.pid == child.id());
        let Some(target) = target else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the child must be associated with its test parent");
        };
        let result = kill(&this, &target);
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        assert!(result.is_ok(), "{result:?}");
        assert!(!status.success());
        assert!(kill(&this, &target).is_err());
    }
}
