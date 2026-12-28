//! Builders for what the adapter tests start from: stand-in programs, the
//! lines they answer with, and the screens and files tsumugi reads back.

use std::path::{Path, PathBuf};

use crate::Started;

#[test]
fn channel_listeners_retry_when_the_program_cannot_start() {
    let harness = r#"
import childProcess from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
import assert from "node:assert/strict";
const spawn = childProcess.spawn;
let starts = 0, closed;
childProcess.spawn = (...args) => {
    starts++;
    const child = spawn(...args);
    closed = new Promise(resolve => child.once("close", resolve));
    return child;
};
syncBuiltinESMExports();
const { default: plugin } = await import("./listener.mjs");
const retries = [];
globalThis.setTimeout = run => {
    retries.push(run);
    return { unref() {} };
};
let stop;
if (plugin.setup) {
    stop = await plugin.setup({
        shell: { hook: async () => {} },
        event: { subscribe: () => [] },
    });
} else {
    const handlers = {};
    plugin({ registerMcpServer() {}, on: (name, run) => handlers[name] = run });
    await handlers.session_start({}, { sessionManager: { getSessionId: () => "one" } });
}
await closed;
assert.equal(retries.length, 1);
retries.shift()();
assert.equal(starts, 2);
await closed;
stop?.();
"#;
    for script in [
        include_str!("../pi/tsumugi.ts"),
        include_str!("../opencode/tsumugi.js"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("listener.mjs"),
            script.replace("@TSUMUGI@", "./missing"),
        )
        .unwrap();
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
}

/// A stand-in program named `name` that runs `body`, a shell script, in a
/// directory of its own: the directory, gone once dropped, and the
/// program's path.
pub fn program(name: &str, body: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join(name);
    write_program(&program, &format!("#!/bin/sh\n{body}\n"));
    tsumugi_sys::fs::set_mode(&program, 0o755).unwrap();
    (dir, program)
}

/// Write `text` to `path` from a child of its own. A program written by this
/// process cannot be run while a child another test forked still holds the
/// file open for writing, which Linux refuses as busy; the child that writes
/// it has ended before anyone runs it.
#[cfg(unix)]
fn write_program(path: &Path, text: &str) {
    use std::io::Write;
    let mut writing = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writing
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert!(writing.wait().unwrap().success());
}

#[cfg(not(unix))]
fn write_program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

/// `program` started with the arguments a probe asks for and nothing else.
pub fn launching(program: &Path) -> impl FnOnce(Vec<String>) -> Started + use<> {
    let program = program.to_str().unwrap().to_string();
    move |args| (program, args, Vec::new())
}

/// `program` started with `args` and nothing else.
pub fn started(program: &Path, args: &[&str]) -> Started {
    (
        program.to_str().unwrap().to_string(),
        args.iter().map(|a| a.to_string()).collect(),
        Vec::new(),
    )
}

/// The script of a Codex app server that answers initializing, keeps the
/// request after it in `capture`, in the directory it runs in, and answers
/// it with `answer`.
pub fn app_server(capture: &str, answer: &str) -> String {
    format!(
        "read line\necho '{{\"id\":\"tsumugi-init\",\"result\":{{}}}}'\nread line\nIFS= read -r line\nprintf '%s\\n' \"$line\" > {capture}\necho '{answer}'\nexec sleep 30"
    )
}

/// Claude Code's answer to tsumugi's control request, carrying `response`.
pub fn control_success(response: &str) -> String {
    format!(
        r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"tsumugi","response":{response}}}}}"#
    )
}

/// Claude Code refusing tsumugi's control request with `error`.
pub fn control_error(error: &str) -> String {
    format!(
        r#"{{"type":"control_response","response":{{"subtype":"error","request_id":"tsumugi","error":"{error}"}}}}"#
    )
}

/// A screen showing `text`, a row a line.
pub fn screen(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

/// A screen kept under `tests/screens`; `claude::dialog`'s tests tell where
/// each was recorded.
pub fn recorded(name: &str) -> Vec<String> {
    let path = format!("{}/tests/screens/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    screen(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")))
}

/// `text` written onto the end of the file at `path`, made if missing.
pub fn append(path: &Path, text: &str) {
    use std::io::Write;
    std::fs::File::options()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}
