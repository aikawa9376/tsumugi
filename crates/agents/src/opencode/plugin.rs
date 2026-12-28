//! The plugin, skill and instructions every OpenCode session tsumugi starts
//! loads, written into tsumugi's state folder.

use std::path::{Path, PathBuf};

use crate::integration::{write_skill, write_whole};

const PLUGIN: &str = include_str!("../../opencode/tsumugi.js");

/// The plugin, naming `program` as tsumugi's command.
fn plugin(program: &Path) -> String {
    let quoted = |text: &str| serde_json::to_string(text).expect("a string as JSON");
    PLUGIN
        .replace("\"@TSUMUGI@\"", &quoted(&program.to_string_lossy()))
        .replace("\"@OUTSIDE@\"", &quoted(crate::own_login::OUTSIDE))
        .replace("\"@SESSION@\"", &quoted(super::SESSION))
}

/// Write the plugin and tsumugi's skill into `dir`, naming `program`, over
/// what an earlier tsumugi wrote there: the folder OpenCode loads the plugin
/// from, a folder of its own as OpenCode loads no other, and the folder it
/// finds the skill in.
pub(super) fn install(program: &Path, dir: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let plugin_dir = dir.join("plugin");
    std::fs::create_dir_all(&plugin_dir)?;
    write_whole(&plugin_dir.join("index.js"), &plugin(program))?;
    let skills = dir.join("skills");
    write_skill(program, &skills)?;
    Ok((plugin_dir, skills))
}

/// Write `instructions` into `dir` as a file OpenCode reads them from, named
/// by what it holds so that sessions told alike share one: its path.
pub(super) fn instructions(dir: &Path, instructions: &str) -> std::io::Result<PathBuf> {
    let dir = dir.join("instructions");
    std::fs::create_dir_all(&dir)?;
    // FNV-1a, which names the same text alike in every build.
    let hash = instructions
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    let path = dir.join(format!("{hash:016x}.md"));
    write_whole(&path, instructions)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg_attr(windows, ignore = "checks Unix file modes")]
    fn the_plugin_and_skill_are_written_naming_the_tsumugi_that_wrote_them() {
        let dir = tempfile::tempdir().unwrap();
        let (plugin, skills) = install(Path::new("/opt/my tsumugi"), dir.path()).unwrap();
        let script = std::fs::read_to_string(plugin.join("index.js")).unwrap();
        assert!(
            script.contains(r#"const TSUMUGI = "/opt/my tsumugi";"#),
            "{script}"
        );
        assert!(
            script.contains(&format!(
                r#"const OUTSIDE = "{}";"#,
                crate::own_login::OUTSIDE
            )),
            "{script}"
        );
        assert!(!script.contains("@TSUMUGI@") && !script.contains("@OUTSIDE@"));
        let skill = std::fs::read_to_string(skills.join("start-session/SKILL.md")).unwrap();
        assert!(skill.contains("'/opt/my tsumugi'"), "{skill}");
        use tsumugi_sys::fs::PermissionsExt;
        let mode = std::fs::metadata(plugin.join("index.js"))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        // Written again by another tsumugi, it names that one.
        let (plugin, _) = install(Path::new("/opt/other"), dir.path()).unwrap();
        let script = std::fs::read_to_string(plugin.join("index.js")).unwrap();
        assert!(script.contains(r#"const TSUMUGI = "/opt/other";"#));
    }

    #[test]
    fn instructions_told_alike_are_kept_in_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let one = instructions(dir.path(), "be brief").unwrap();
        assert_eq!(std::fs::read_to_string(&one).unwrap(), "be brief");
        assert_eq!(instructions(dir.path(), "be brief").unwrap(), one);
        assert_ne!(instructions(dir.path(), "be kind").unwrap(), one);
    }

    /// A stand-in for OpenCode's server that loads the plugin, written into
    /// `dir` naming `tsumugi`, hands it the events of a conversation made once
    /// its first prompt is sent and of a new one opened after it, runs a
    /// shell command through its hook, and prints what it saw as JSON. As
    /// OpenCode, it takes a message once by its id; the first it takes, it
    /// fails to answer.
    const HARNESS: &str = r#"
const [, , plugin, delegated] = process.argv;
if (delegated !== "yes") delete process.env.TSUMUGI_DELEGATION_TOKEN;
const { default: definition } = await import(plugin);
const seen = { id: definition.id, handed: [], refused: 0, tried: [] };
const made = new Set();
const events = [];
let wake;
const event = (type, data) => {
    events.push({ type, data });
    wake?.();
};
const hooks = {};
const ctx = {
    options: {},
    shell: { hook: async (name, hook) => (hooks[name] = hook) },
    event: {
        subscribe: ({ signal }) => ({
            async *[Symbol.asyncIterator]() {
                while (!signal.aborted) {
                    while (events.length > 0) yield events.shift();
                    await new Promise((r) => (wake = r));
                }
            },
        }),
    },
    session: {
        prompt: async (input) => {
            seen.tried.push(input.id);
            if (!made.has(input.sessionID)) {
                seen.refused++;
                throw new Error("session not found");
            }
            if (seen.handed.some((handed) => handed.id === input.id)) return;
            seen.handed.push(input);
            if (seen.handed.length === 1) throw new Error("the answer was lost");
        },
    },
};
const until = async (check) => {
    for (let i = 0; i < 100 && !check(); i++) await new Promise((r) => setTimeout(r, 50));
};
const stop = await definition.setup(ctx);
const env = {
    XDG_STATE_HOME: "/account/state",
    XDG_DATA_HOME: "/account/data",
    PATH: "/bin",
    "@OUTSIDE@XDG_STATE_HOME": "/me/state",
    "@OUTSIDE@XDG_DATA_HOME": "",
};
await hooks["create.before"]({ command: "ls", env });
seen.shell = env;
if (delegated === "yes") {
    await until(() => seen.refused > 0);
    made.add("ses_first");
    event("session.inbox.enqueued", { sessionID: "ses_first" });
    await until(() => seen.handed.length === 1);
    event("session.updated", { sessionID: "ses_first" });
    const tries = () => seen.tried.filter((id) => id === seen.handed[0].id).length;
    await until(() => tries() >= seen.refused + 2);
    made.add("ses_new");
    made.add("ses_child");
    event("session.created", { sessionID: "ses_new" });
    event("session.created", { sessionID: "ses_child", parentID: "ses_new" });
    await until(() => seen.handed.length === 2);
} else {
    await new Promise((r) => setTimeout(r, 300));
}
await stop();
console.log(JSON.stringify(seen));
process.exit(0);
"#;

    /// What the harness saw, the plugin naming `tsumugi` as tsumugi's command,
    /// with a session's credential when `delegated`.
    fn run_in_node(dir: &Path, tsumugi: &Path, delegated: bool) -> serde_json::Value {
        let script = dir.join("index.mjs");
        std::fs::write(&script, plugin(tsumugi)).unwrap();
        let harness = dir.join("harness.mjs");
        std::fs::write(
            &harness,
            HARNESS.replace("@OUTSIDE@", crate::own_login::OUTSIDE),
        )
        .unwrap();
        let out = std::process::Command::new("node")
            .arg(&harness)
            .arg(&script)
            .arg(if delegated { "yes" } else { "no" })
            .env("TSUMUGI_DELEGATION_TOKEN", "secret")
            .env("TSUMUGI_DELEGATION_ROOT", dir)
            .env(super::super::SESSION, "ses_first")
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
    fn messages_heard_through_tsumugi_s_channel_are_queued_for_the_conversation_shown() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!(
                r#"printf '%s ' "$@" > {args}
IFS= read -r initialize
echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'
IFS= read -r initialized
echo '{{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{{"content":"[message] one"}}}}'
sleep 1
echo '{{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{{"content":"[message] two"}}}}'
exec sleep 30"#,
                args = dir.path().join("args").display(),
            ),
        );
        let seen = run_in_node(dir.path(), &tsumugi, true);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("args")).unwrap(),
            "mcp --channel "
        );
        assert_eq!(seen["id"], "tsumugi");
        // The first waits for the conversation, made once its prompt is sent.
        assert!(seen["refused"].as_u64().unwrap() >= 1);
        let handed = seen["handed"].as_array().unwrap();
        let ids: Vec<&str> = handed.iter().map(|h| h["id"].as_str().unwrap()).collect();
        assert!(ids.iter().all(|id| id.starts_with("msg_")), "{ids:?}");
        assert_ne!(ids[0], ids[1]);
        // Each try of a message names it alike, so one taken is not taken again.
        let tried = seen["tried"].as_array().unwrap();
        assert!(
            tried.iter().filter(|id| *id == ids[0]).count() >= 3,
            "{tried:?}"
        );
        assert_eq!(
            handed
                .iter()
                .map(|h| serde_json::json!([h["sessionID"], h["text"], h["delivery"]]))
                .collect::<Vec<_>>(),
            [
                serde_json::json!(["ses_first", "[message] one", "queue"]),
                serde_json::json!(["ses_new", "[message] two", "queue"]),
            ]
        );
    }

    #[test]
    fn a_stopped_plugin_does_not_restart_its_channel() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("index.mjs");
        std::fs::write(&script, plugin(Path::new("tsumugi"))).unwrap();
        let harness = r#"
import childProcess from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
import { PassThrough } from "node:stream";
import { EventEmitter } from "node:events";
import assert from "node:assert/strict";
let child, starts = 0;
childProcess.spawn = () => {
    starts++;
    child = Object.assign(new EventEmitter(), {
        stdin: new PassThrough(), stdout: new PassThrough(), kill() {},
    });
    return child;
};
syncBuiltinESMExports();
const { default: definition } = await import("./index.mjs");
let retry;
globalThis.setTimeout = (run) => {
    retry = run;
    return { unref() {} };
};
const stop = await definition.setup({
    shell: { hook: async () => {} },
    event: { subscribe: () => [] },
});
child.emit("exit", 1);
child.emit("close", 1);
await stop();
retry();
assert.equal(starts, 1);
"#;
        let out = std::process::Command::new("node")
            .args(["--input-type=module", "-e", harness])
            .current_dir(dir.path())
            .env("TSUMUGI_DELEGATION_TOKEN", "secret")
            .env("TSUMUGI_DELEGATION_ROOT", dir.path())
            .output()
            .expect("node");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A stand-in for OpenCode's server that runs the tools given as JSON on
    /// its command line, each through the plugin's hooks around it as
    /// OpenCode runs them, and prints after each hook what tsumugi was told
    /// by then.
    const TOOLS: &str = r#"
const [, , plugin, told, tools] = process.argv;
const { readFileSync } = await import("node:fs");
const { default: definition } = await import(plugin);
const hooks = {};
let release, settle;
const ready = new Promise((resolve) => { release = resolve; });
const settled = new Promise((resolve) => { settle = resolve; });
const ctx = {
    options: {},
    shell: { hook: async () => {} },
    tool: { hook: async (name, hook) => (hooks[name] = hook) },
    event: { subscribe: () => ({
        async *[Symbol.asyncIterator]() {
            await ready;
            yield { type: "session.created", data: { sessionID: "main" } };
            yield { type: "session.created", data: { sessionID: "child", parentID: "main" } };
            for (const [sessionID, type] of [
                ["main", "idle"], ["main", "busy"], ["child", "idle"],
                ["main", "idle"], ["main", "idle"],
            ]) {
                yield { type: "session.status", data: { sessionID, status: { type } } };
            }
            settle();
        }
    }) },
    session: { prompt: async () => {} },
};
const stop = await definition.setup(ctx);
const now = () => { try { return readFileSync(told, "utf8"); } catch { return ""; } };
const seen = [];
for (const [tool, input, omitInput] of JSON.parse(tools)) {
    await hooks["execute.before"]({ tool, input });
    seen.push(now());
    await hooks["execute.after"]({ tool, input: omitInput ? undefined : input, status: "completed", result: {} });
    seen.push(now());
}
release();
await settled;
await stop();
console.log(JSON.stringify(seen));
process.exit(0);
"#;

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn tsumugi_is_told_of_each_file_a_tool_writes_before_and_after_it_and_of_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let told = dir.path().join("told");
        let snapshots = dir.path().join("snapshots");
        // It answers late, so a hook that does not wait for it is caught.
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!(
                "case \"$2\" in writing) out={} ;; hook) out={} ;; *) exit 0 ;; esac\nsleep 0.2\n{{ cat; echo; }} >> \"$out\"",
                told.display(),
                snapshots.display()
            ),
        );
        let script = dir.path().join("index.mjs");
        std::fs::write(&script, plugin(&tsumugi)).unwrap();
        let harness = dir.path().join("tools.mjs");
        std::fs::write(&harness, TOOLS).unwrap();
        let patch = "*** Begin Patch\n*** Update File: src/b.rs\n*** Move to: src/c.rs\n@@\n-x\n+y\n*** Add File: d.rs\n+z\n*** End Patch";
        let tools = serde_json::json!([
            ["edit", {"path": "src/a.rs", "oldString": "a", "newString": "b"}],
            ["read", {"path": "src/a.rs"}],
            ["patch", {"patchText": patch}],
        ]);
        let out = std::process::Command::new("node")
            .arg(&harness)
            .arg(&script)
            .arg(&told)
            .arg(tools.to_string())
            .current_dir(dir.path())
            .env("TSUMUGI_DELEGATION_TOKEN", "secret")
            .env("TSUMUGI_DELEGATION_ROOT", dir.path())
            .output()
            .expect("node");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let seen: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
        let lines = |k: usize| -> Vec<serde_json::Value> {
            seen[k]
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        };
        let cwd = std::fs::canonicalize(dir.path()).unwrap();
        let cwd = cwd.to_str().unwrap();
        let first = &lines(0)[0];
        assert_eq!(first["done"], false);
        assert_eq!(first["cwd"], cwd);
        assert_eq!(first["paths"], serde_json::json!(["src/a.rs"]));
        let after = &lines(1)[1];
        assert_eq!(
            (&after["call"], &after["done"], &after["paths"]),
            (&first["call"], &serde_json::json!(true), &first["paths"])
        );
        assert_eq!(lines(3).len(), 2, "a read was told");
        let patched = &lines(4)[2];
        assert_ne!(patched["call"], first["call"]);
        assert_eq!(
            patched["paths"],
            serde_json::json!(["src/b.rs", "src/c.rs", "d.rs"])
        );
        assert_eq!(lines(5)[3]["call"], patched["call"]);
        assert_eq!(lines(5)[3]["done"], true);
        assert_eq!(
            std::fs::read_to_string(snapshots).unwrap(),
            "{\"hook_event_name\":\"TurnSnapshot\"}\n"
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn tsumugi_is_told_of_each_plan_the_todo_tool_wrote_once_it_ran() {
        let dir = tempfile::tempdir().unwrap();
        let told = dir.path().join("told");
        let plans = dir.path().join("plans");
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!(
                "case \"$2\" in plan) {{ cat; echo; }} >> {} ;; esac",
                plans.display()
            ),
        );
        let script = dir.path().join("index.mjs");
        std::fs::write(&script, plugin(&tsumugi)).unwrap();
        let harness = dir.path().join("tools.mjs");
        std::fs::write(&harness, TOOLS).unwrap();
        let todos = serde_json::json!({"todos": [{"content": "a", "status": "pending", "priority": "high"}]});
        let done = serde_json::json!({"todos": [{"content": "a", "status": "completed", "priority": "high"}]});
        // The second call supplies its input only before the tool runs.
        let tools = serde_json::json!([
            ["todowrite", todos],
            ["read", {"path": "a"}],
            ["todowrite", done, true],
        ]);
        let out = std::process::Command::new("node")
            .arg(&harness)
            .arg(&script)
            .arg(&told)
            .arg(tools.to_string())
            .current_dir(dir.path())
            .env("TSUMUGI_DELEGATION_TOKEN", "secret")
            .env("TSUMUGI_DELEGATION_ROOT", dir.path())
            .output()
            .expect("node");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let said: Vec<serde_json::Value> = std::fs::read_to_string(plans)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            said,
            [
                serde_json::json!({"tool": "todowrite", "input": todos}),
                serde_json::json!({"tool": "todowrite", "input": done}),
            ]
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes tsumugi with a shell script")]
    fn commands_the_session_runs_get_back_the_folders_from_outside_its_login() {
        let dir = tempfile::tempdir().unwrap();
        let (_bin, tsumugi) = crate::testing::program(
            "tsumugi",
            &format!("touch {}", dir.path().join("ran").display()),
        );
        let seen = run_in_node(dir.path(), &tsumugi, false);
        assert_eq!(
            seen["shell"],
            serde_json::json!({"XDG_STATE_HOME": "/me/state", "PATH": "/bin"})
        );
        // Without a session's credential it hears nothing.
        assert_eq!(seen["handed"], serde_json::json!([]));
        assert!(!dir.path().join("ran").exists());
    }
}
