//! The extension and skill every Pi session tsumugi starts loads, written
//! into tsumugi's state folder, and what the extension records there of the
//! conversations Pi holds.

use std::path::{Path, PathBuf};

use tsumugi_model::{Agent, Running};

use crate::integration::{write_skill, write_whole};

const EXTENSION: &str = include_str!("../../pi/tsumugi.ts");
const LOGIN: &str = include_str!("../../pi/login.ts");

/// The environment variable the launch names the user's MCP servers in: a JSON
/// list of `{name, args, timeout?, remote?, bots_only?, inherit?}`, which holds no secret
/// as each server is `tsumugi` run by its name.
pub const SERVERS_ENV: &str = "TSUMUGI_PI_MCP_SERVERS";

/// How far apart the start a record names and the one the system tells of
/// its process may be for both to be the same process: the extension can
/// only reckon its own from how long it has run.
const START_SLACK_SECS: u64 = 5;

/// `text` as a string of the extension's script.
fn quoted(text: &Path) -> String {
    serde_json::to_string(&text.to_string_lossy()).expect("a path as JSON")
}

/// The extension, naming `program` as tsumugi's command and `running` as the
/// folder it keeps its records in.
fn extension(program: &Path, running: &Path) -> String {
    EXTENSION
        .replace("\"@TSUMUGI@\"", &quoted(program))
        .replace("\"@RUNNING@\"", &quoted(running))
}

/// The folder in `dir`, tsumugi's own for Pi, the extension keeps the record
/// of each Pi process in.
fn running_in(dir: &Path) -> PathBuf {
    dir.join("running")
}

/// tsumugi's own folder for this instance's Pi.
fn instance_dir() -> PathBuf {
    crate::integration::instance_dir(Agent::Pi)
}

/// The folder this instance's Pi sessions keep their records in.
pub(super) fn running_dir() -> PathBuf {
    running_in(&instance_dir())
}

/// Write the extension and tsumugi's skill into `dir`, naming `program`, over
/// what an earlier tsumugi wrote there: the extension's path and the skill's.
fn install(program: &Path, dir: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    let script = dir.join("tsumugi.ts");
    write_whole(&script, &extension(program, &running_in(dir)))?;
    let skill = write_skill(program, &dir.join("skills"))?;
    Ok((script, skill))
}

/// The arguments that load the extension and the skill, written afresh into
/// `dir` for the session about to start; none when they cannot be written,
/// as the session runs without them.
pub(super) fn args(program: &Path, dir: &Path) -> Vec<String> {
    match install(program, dir) {
        Ok((script, skill)) => vec![
            "-e".into(),
            script.display().to_string(),
            "--skill".into(),
            skill.display().to_string(),
        ],
        Err(_) => Vec::new(),
    }
}

/// What opens Pi to log in: its own interface with `/login` typed in, keeping
/// no session.
pub(super) fn login_args() -> Vec<String> {
    login_args_in(&instance_dir())
}

/// What opens Pi to log in, with the extension that types `/login` written
/// into `dir`, tsumugi's own folder for Pi: a shared temporary folder would
/// let another user put a script of theirs in its place.
fn login_args_in(dir: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["--no-session", "--tui-mode", "regular"]
        .map(String::from)
        .to_vec();
    let script = dir.join("login.ts");
    let written = std::fs::create_dir_all(dir).and_then(|()| write_whole(&script, LOGIN));
    if written.is_ok() {
        args.extend(["-e".into(), script.display().to_string()]);
    }
    args
}

/// When the process `pid` started, in seconds since the epoch, while it runs.
fn started_secs(pid: u32) -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system
        .process(pid)
        .filter(|p| p.status() != sysinfo::ProcessStatus::Zombie)
        .map(|p| p.start_time())
}

/// The conversation each Pi process recorded in `dir` holds. A record whose
/// process is gone, as one killed or crashed leaves it, or whose pid now
/// names a process started at another time, is removed.
pub(super) fn running(dir: &Path) -> Vec<Running> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            Some((
                serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).ok()?).ok()?,
                path,
            ))
        })
        .filter_map(|(record, path)| {
            let pid = u32::try_from(record["pid"].as_u64()?).ok()?;
            let alive = record["started"].as_u64().is_some_and(|started| {
                started_secs(pid).is_some_and(|now| now.abs_diff(started) <= START_SLACK_SECS)
            });
            if !alive {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            Some(Running {
                pid,
                session_id: record["sessionId"].as_str()?.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_names_the_tsumugi_that_wrote_it_and_where_it_keeps_its_records() {
        let script = extension(
            Path::new("/My Apps/\"tsumugi\""),
            Path::new("/state/pi/running"),
        );
        assert!(
            script.contains(r#"const TSUMUGI = "/My Apps/\"tsumugi\"";"#),
            "{script}"
        );
        assert!(script.contains(r#"const RUNNING = "/state/pi/running";"#));
        assert!(!script.contains("@TSUMUGI@") && !script.contains("@RUNNING@"));
    }

    /// A stand-in for Pi that loads the extension, written into `dir` naming
    /// `tsumugi`, opens a conversation, takes what the extension does, moves
    /// to another conversation as `/new` does, and prints what it saw as JSON.
    const HARNESS: &str = r#"
const [, , extension, delegated] = process.argv;
if (delegated !== "yes") {
    delete process.env.TSUMUGI_DELEGATION_TOKEN;
}
const { default: load } = await import(extension);
const seen = { servers: [], handed: [] };
const session = (id) => {
    const handlers = {};
    let active = true;
    const pi = {
        registerMcpServer: (name, config) => seen.servers.push({ name, ...config }),
        on: (event, handler) => (handlers[event] = handler),
        // Pi's own returns nothing, and refuses every call once replaced.
        sendUserMessage: (content, options) => {
            if (!active) throw new Error("replaced");
            seen.handed.push({ session: id, content, deliverAs: options?.deliverAs });
        },
    };
    load(pi);
    return {
        start: () => handlers.session_start({}, { sessionManager: { getSessionId: () => id } }),
        stop: async () => {
            await handlers.session_shutdown({});
            active = false;
        },
    };
};
const until = async (check) => {
    for (let i = 0; i < 100 && !check(); i++) await new Promise((r) => setTimeout(r, 50));
};
const first = session("conv-1");
seen.exitListeners = [process.listenerCount("exit")];
await first.start();
if (delegated === "yes") {
    await until(() => seen.handed.length === 1);
    const { readFileSync } = await import("node:fs");
    seen.record = JSON.parse(readFileSync(`${process.env.RECORDS}/${process.pid}.json`, "utf8"));
    await first.stop();
    const second = session("conv-2");
    seen.exitListeners.push(process.listenerCount("exit"));
    await second.start();
    await until(() => seen.handed.length === 2);
    globalThis[Symbol.for("tsumugi.pi")].listener?.kill();
} else {
    await new Promise((r) => setTimeout(r, 300));
}
console.log(JSON.stringify(seen));
process.exit(0);
"#;

    /// What the harness saw, the extension naming `tsumugi` as tsumugi's
    /// command, with a session's credential when `delegated`.
    fn run_in_node(dir: &Path, tsumugi: &Path, delegated: bool) -> serde_json::Value {
        run_in_node_with(dir, tsumugi, delegated, None)
    }

    /// The same, the launch naming the user's MCP servers as `servers` when given.
    fn run_in_node_with(
        dir: &Path,
        tsumugi: &Path,
        delegated: bool,
        servers: Option<&str>,
    ) -> serde_json::Value {
        let script = dir.join("tsumugi.mjs");
        std::fs::write(&script, extension(tsumugi, &running_in(dir))).unwrap();
        let harness = dir.join("harness.mjs");
        std::fs::write(&harness, HARNESS).unwrap();
        let mut node = std::process::Command::new("node");
        node.arg(&harness)
            .arg(&script)
            .arg(if delegated { "yes" } else { "no" });
        match servers {
            Some(servers) => node.env(SERVERS_ENV, servers),
            None => node.env_remove(SERVERS_ENV),
        };
        let out = node
            .env("HOME_TOKEN", "a-value")
            .env("TSUMUGI_DELEGATION_TOKEN", "secret")
            .env("TSUMUGI_DELEGATION_ROOT", dir)
            .env("RECORDS", running_in(dir))
            .output()
            .expect("node");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn messages_heard_through_tsumugi_s_channel_are_handed_to_the_conversation_open() {
        let dir = tempfile::tempdir().unwrap();
        // tsumugi's server, answering the extension as it answers Claude Code:
        // it is told who asks, then writes each message as a notification.
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!(
                r#"printf '%s ' "$@" > {args}
IFS= read -r initialize
echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'
IFS= read -r initialized
printf '%s' "$initialized" > {initialized}
echo '{{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{{"content":"[message] one"}}}}'
sleep 1
echo '{{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{{"content":"[message] two"}}}}'
exec sleep 30"#,
                args = dir.path().join("args").display(),
                initialized = dir.path().join("initialized").display(),
            ),
        );
        let seen = {
            let record = running_in(dir.path());
            std::fs::create_dir_all(&record).unwrap();
            let seen = run_in_node(dir.path(), &tsumugi, true);
            assert!(
                running(&record).is_empty(),
                "a record outlived its conversation"
            );
            seen
        };
        assert_eq!(
            std::fs::read_to_string(dir.path().join("args")).unwrap(),
            "mcp --channel "
        );
        assert!(
            std::fs::read_to_string(dir.path().join("initialized"))
                .unwrap()
                .contains("notifications/initialized")
        );
        assert_eq!(
            seen["handed"],
            serde_json::json!([
                {"session": "conv-1", "content": "[message] one", "deliverAs": "followUp"},
                {"session": "conv-2", "content": "[message] two", "deliverAs": "followUp"},
            ])
        );
        let servers = seen["servers"].as_array().unwrap();
        assert!(servers.iter().all(|s| s["name"] == "tsumugi"
            && s["command"] == tsumugi.display().to_string()
            && s["args"] == serde_json::json!(["mcp"])
            && s["exposure"] == "direct"));
        assert_eq!(seen["record"]["sessionId"], "conv-1");
        assert!(seen["record"]["pid"].as_u64().is_some());
        assert!(seen["record"]["started"].as_u64().is_some());
        assert_eq!(
            seen["exitListeners"][0], seen["exitListeners"][1],
            "each load added a listener of its own"
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn a_pi_without_a_session_s_credential_gets_no_server_and_hears_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!("touch {}", dir.path().join("ran").display()),
        );
        let seen = run_in_node(dir.path(), &tsumugi, false);
        assert_eq!(seen["servers"], serde_json::json!([]));
        assert_eq!(seen["handed"], serde_json::json!([]));
        assert!(!dir.path().join("ran").exists());
    }

    const KEPT: &str = r#"[
        {"name": "files", "args": ["mcp-server", "run", "files", "--root", "/data/mcp"],
         "inherit": ["HOME_TOKEN", "NOT_SET_HERE"]},
        {"name": "bot", "args": ["mcp-server", "run", "bot"], "bots_only": true},
        {"name": "api", "args": ["mcp-server", "run", "api", "--root", "/data/mcp", "--patience", "840"],
         "remote": true, "timeout": 900},
        {"name": "tsumugi", "args": ["mcp-server", "run", "tsumugi"]},
        {"args": ["mcp-server"]}
    ]"#;

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn the_servers_the_launch_names_are_registered_as_tsumugi_running_each_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, tsumugi) = crate::testing::program("tsumugi", "exit 0");
        let program = tsumugi.display().to_string();
        let seen = run_in_node_with(dir.path(), &tsumugi, false, Some(KEPT));
        let servers = seen["servers"].as_array().unwrap();
        // One that names Tsumugi's own server, or no name, is not registered.
        let names: Vec<_> = servers
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["files", "bot", "api"]);
        assert_eq!(servers[0]["command"], program);
        assert_eq!(
            servers[0]["args"],
            serde_json::json!(["mcp-server", "run", "files", "--root", "/data/mcp"])
        );
        assert_eq!(servers[0]["exposure"], "direct");
        assert!(servers[0]["timeout"].is_null());
        assert!(servers[1]["timeout"].is_null());
        assert_eq!(servers[2]["timeout"], 900);
        assert!(servers[2]["env"].is_null());
        assert!(servers[1]["env"].is_null(), "no session, no credential");
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn remote_and_bot_servers_and_inherited_variables_are_given_by_reference_only() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            r#"IFS= read -r initialize
echo '{"jsonrpc":"2.0","id":1,"result":{}}'
IFS= read -r initialized
echo '{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{"content":"one"}}'
sleep 1
echo '{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{"content":"two"}}'
exec sleep 30"#,
        );
        let seen = run_in_node_with(dir.path(), &tsumugi, true, Some(KEPT));
        let servers = seen["servers"].as_array().unwrap();
        let api = servers.iter().find(|s| s["name"] == "api").unwrap();
        assert_eq!(
            api["env"],
            serde_json::json!({
                "TSUMUGI_DELEGATION_TOKEN": "${TSUMUGI_DELEGATION_TOKEN}",
                "TSUMUGI_DELEGATION_ROOT": "${TSUMUGI_DELEGATION_ROOT}",
            })
        );
        let bot = servers.iter().find(|s| s["name"] == "bot").unwrap();
        assert_eq!(bot["env"], api["env"]);
        assert!(bot["timeout"].is_null());
        let files = servers.iter().find(|s| s["name"] == "files").unwrap();
        assert_eq!(
            files["env"],
            serde_json::json!({"HOME_TOKEN": "${HOME_TOKEN}"}),
            "a variable the process lacks is not named"
        );
        let all = seen.to_string();
        assert!(!all.contains("secret") && !all.contains("a-value"), "{all}");
        // Loaded again for the next conversation, each is registered again.
        assert_eq!(
            servers.iter().filter(|s| s["name"] == "api").count(),
            2,
            "{servers:?}"
        );
    }

    #[test]
    fn a_launch_that_names_no_servers_or_names_them_badly_registers_none() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, tsumugi) = crate::testing::program("tsumugi", "exit 0");
        for named in [None, Some("not json"), Some(r#"{"name": "x"}"#), Some("[]")] {
            let seen = run_in_node_with(dir.path(), &tsumugi, false, named);
            assert_eq!(seen["servers"], serde_json::json!([]), "{named:?}");
        }
    }

    /// A stand-in for Pi that runs the tools named on its command line,
    /// each through the extension's handlers around it as Pi runs them, in
    /// `/w`, and prints after each handler what tsumugi was told by then.
    const TOOLS: &str = r#"
const [, , extension, told, ...tools] = process.argv;
const { readFileSync } = await import("node:fs");
const { default: load } = await import(extension);
const handlers = {};
load({ registerMcpServer: () => {}, on: (event, handler) => (handlers[event] = handler) });
const now = () => { try { return readFileSync(told, "utf8"); } catch { return ""; } };
const seen = [];
for (const [k, tool] of tools.entries()) {
    const [toolName, path] = tool.split(":");
    const event = { toolName, toolCallId: `call-${k}`, input: { path } };
    const before = await handlers.tool_call(event, { cwd: "/w" });
    seen.push({ before, told: now() });
    const after = await handlers.tool_result(event, { cwd: "/w" });
    seen.push({ after, told: now() });
}
await handlers.agent_end({}, { cwd: "/w" });
seen.push({ told: now() });
console.log(JSON.stringify(seen));
process.exit(0);
"#;

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn tsumugi_is_told_of_each_write_before_and_after_it_and_of_no_other_tool() {
        let dir = tempfile::tempdir().unwrap();
        let told = dir.path().join("told");
        // It answers late, so a handler that does not wait for it is caught.
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!(
                "sleep 0.2\n{{ printf '%s ' \"$@\"; cat; echo; }} >> {}",
                told.display()
            ),
        );
        let script = dir.path().join("tsumugi.mjs");
        std::fs::write(&script, extension(&tsumugi, &running_in(dir.path()))).unwrap();
        let harness = dir.path().join("tools.mjs");
        std::fs::write(&harness, TOOLS).unwrap();
        let out = std::process::Command::new("node")
            .arg(&harness)
            .arg(&script)
            .arg(&told)
            .args(["edit:@src/a.rs", "read:src/a.rs", "write:/elsewhere/b.rs"])
            .env("TSUMUGI_DELEGATION_TOKEN", "secret")
            .env("TSUMUGI_DELEGATION_ROOT", dir.path())
            .output()
            .expect("node");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let seen: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let lines = |k: usize| -> Vec<serde_json::Value> {
            seen[k]["told"]
                .as_str()
                .unwrap()
                .lines()
                .map(|line| {
                    let json = line.strip_prefix("mcp writing ").expect(line);
                    serde_json::from_str(json).unwrap()
                })
                .collect()
        };
        let write = |call: &str, done: bool, path: &str| serde_json::json!({"call": call, "done": done, "cwd": "/w", "paths": [path]});
        assert_eq!(lines(0), [write("call-0", false, "src/a.rs")]);
        assert_eq!(lines(1)[1], write("call-0", true, "src/a.rs"));
        assert_eq!(lines(3).len(), 2, "a read was told");
        assert_eq!(lines(4)[2], write("call-2", false, "/elsewhere/b.rs"));
        assert_eq!(lines(5)[3], write("call-2", true, "/elsewhere/b.rs"));
        assert_eq!(
            seen[6]["told"].as_str().unwrap().lines().last(),
            Some(r#"mcp hook {"hook_event_name":"TurnSnapshot"}"#)
        );
        for k in 0..6 {
            assert_eq!(seen[k].get("before"), None, "a tool was held: {seen}");
            assert_eq!(seen[k].get("after"), None, "a result was changed: {seen}");
        }
    }

    #[test]
    fn a_session_loads_the_extension_and_tsumugi_s_skill_written_afresh() {
        let dir = tempfile::tempdir().unwrap();
        let args = args(Path::new("/old/tsumugi"), dir.path());
        let args = super::args(Path::new("/new/tsumugi"), dir.path())
            .into_iter()
            .chain(args)
            .collect::<Vec<_>>();
        let script = dir.path().join("tsumugi.ts");
        let skill = dir.path().join("skills").join("start-session");
        assert_eq!(
            args[..4],
            [
                "-e".to_string(),
                script.display().to_string(),
                "--skill".into(),
                skill.display().to_string()
            ]
        );
        let written = std::fs::read_to_string(&script).unwrap();
        assert!(written.contains("/new/tsumugi") && !written.contains("/old/tsumugi"));
        assert!(written.contains(&quoted(&dir.path().join("running"))));
        let skill = std::fs::read_to_string(skill.join("SKILL.md")).unwrap();
        assert!(skill.starts_with("---\nname: start-session\n"));
        assert!(skill.contains("/new/tsumugi session start"));
    }

    #[test]
    fn a_folder_that_cannot_be_written_starts_the_session_without_them() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(args(Path::new("/tsumugi"), &file.join("pi")).is_empty());
    }

    #[test]
    fn a_pi_reading_the_extension_as_another_session_starts_reads_it_whole() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = install(Path::new("/old/tsumugi"), dir.path()).unwrap();
        let mut reading = std::fs::File::open(&script).unwrap();
        install(Path::new("/new/tsumugi"), dir.path()).unwrap();
        let mut read = String::new();
        std::io::Read::read_to_string(&mut reading, &mut read).unwrap();
        assert_eq!(
            read,
            extension(Path::new("/old/tsumugi"), &running_in(dir.path()))
        );
    }

    #[test]
    fn the_extension_and_the_skill_are_left_alone_when_they_would_be_written_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let (script, skill) = install(Path::new("/tsumugi"), dir.path()).unwrap();
        let skill = skill.join("SKILL.md");
        let inode =
            |path: &Path| tsumugi_sys::fs::file_id(&std::fs::File::open(path).unwrap()).unwrap();
        let before = (inode(&script), inode(&skill));
        install(Path::new("/tsumugi"), dir.path()).unwrap();
        assert_eq!((inode(&script), inode(&skill)), before);
    }

    #[test]
    fn the_login_opens_pi_s_own_interface_with_login_typed_in_and_keeps_no_session() {
        let dir = tempfile::tempdir().unwrap();
        let args = login_args_in(dir.path());
        assert_eq!(args[..3], ["--no-session", "--tui-mode", "regular"]);
        assert_eq!(args[3], "-e");
        assert_eq!(Path::new(&args[4]).parent(), Some(dir.path()));
        let script = std::fs::read_to_string(&args[4]).unwrap();
        assert!(script.contains("setEditorText(\"/login\")"));
    }

    #[cfg(unix)]
    #[test]
    fn the_login_s_extension_is_the_user_s_alone_and_replaces_whatever_stood_at_its_path() {
        use tsumugi_sys::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let planted = dir.path().join("planted.ts");
        std::fs::write(&planted, "planted").unwrap();
        std::os::unix::fs::symlink(&planted, dir.path().join("login.ts")).unwrap();
        let args = login_args_in(dir.path());
        let script = Path::new(&args[4]);
        assert_eq!(std::fs::read_to_string(&planted).unwrap(), "planted");
        assert!(!script.is_symlink());
        assert_eq!(std::fs::read_to_string(script).unwrap(), LOGIN);
        let mode = std::fs::metadata(script).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    /// A record of the process `pid`, started at `started`, holding `session`.
    fn record(dir: &Path, file: &str, pid: u32, started: u64, session: &str) {
        let record = serde_json::json!({"pid": pid, "started": started, "sessionId": session});
        std::fs::write(dir.join(file), record.to_string()).unwrap();
    }

    #[test]
    fn each_record_names_the_process_and_the_conversation_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        let started = started_secs(me).unwrap();
        record(dir.path(), "11.json", me, started, "a");
        std::fs::write(dir.path().join("12.json"), r#"{"pid":12}"#).unwrap();
        std::fs::write(
            dir.path().join("13.json.13.tmp"),
            r#"{"pid":13,"sessionId":"c"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("14.json"), "half").unwrap();
        assert_eq!(
            running(dir.path()),
            [Running {
                pid: me,
                session_id: "a".into()
            }]
        );
        assert!(running(&dir.path().join("none")).is_empty());
    }

    #[test]
    #[cfg_attr(windows, ignore = "runs the Unix program true")]
    fn a_record_left_by_a_process_gone_or_by_one_whose_pid_is_now_another_s_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        let started = started_secs(me).unwrap();
        let gone = {
            let mut child = std::process::Command::new("true").spawn().unwrap();
            child.wait().unwrap();
            child.id()
        };
        record(dir.path(), "live.json", me, started, "live");
        record(dir.path(), "gone.json", gone, started, "gone");
        record(dir.path(), "reused.json", me, started - 3600, "reused");
        assert_eq!(
            running(dir.path()),
            [Running {
                pid: me,
                session_id: "live".into()
            }]
        );
        assert!(dir.path().join("live.json").exists());
        assert!(!dir.path().join("gone.json").exists());
        assert!(!dir.path().join("reused.json").exists());
    }
}
