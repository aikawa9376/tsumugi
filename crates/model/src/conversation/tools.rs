//! What a tool call did, read from its name and input: the kind of work it
//! was, the words its line says, the edit it made, the plan it wrote.

use super::{CUT, Tool};
use serde_json::Value;

/// The kind of work a call did, whichever agent named its tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Command,
    Read,
    Edit,
    Search,
    List,
    Web,
    Agent,
    Plan,
    /// A notice Claude Code put in the session's turn, as a background
    /// task's end.
    Notice,
    Other,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "bash" | "shell" | "exec_command" | "local_shell" | "bashoutput" | "killshell"
            | "run_command" | "terminal" => Kind::Command,
            "read" | "read_file" | "view" | "notebookread" | "view_image" => Kind::Read,
            "edit" | "multiedit" | "write" | "notebookedit" | "apply_patch" | "patch"
            | "write_file" | "edit_file" | "str_replace" | "strreplace" | "applypatch"
            | "delete" => Kind::Edit,
            "grep" | "search" | "rg" | "codebase_search" | "grep_search" | "codesearch" => {
                Kind::Search
            }
            "glob" | "ls" | "list" | "list_dir" | "list_files" | "find" => Kind::List,
            "webfetch" | "websearch" | "web_search" | "web_fetch" | "fetch" | "search_web" => {
                Kind::Web
            }
            "task" | "agent" | "spawn_agent" | "subagent" | "invoke_subagent" => Kind::Agent,
            "todowrite" | "update_plan" | "todo_write" | "update_steps" | "taskcreate"
            | "taskupdate" => Kind::Plan,
            NOTICE => Kind::Notice,
            _ => Kind::Other,
        }
    }

    /// The class its line is coloured by.
    pub fn class(self) -> &'static str {
        match self {
            Kind::Command => "command",
            Kind::Read => "read",
            Kind::Edit => "edit",
            Kind::Search => "search",
            Kind::List => "list",
            Kind::Web => "web",
            Kind::Agent => "agent",
            Kind::Plan => "plan",
            Kind::Notice => "notice",
            Kind::Other => "other",
        }
    }

    /// The verb a call of this kind is told with, as it runs, once it is
    /// done, and once it failed.
    fn verbs(self) -> [&'static str; 3] {
        match self {
            Kind::Command => ["Running", "Ran", "Tried to run"],
            Kind::Read => ["Reading", "Read", "Tried to read"],
            Kind::Edit => ["Editing", "Edited", "Tried to edit"],
            Kind::Search => ["Searching", "Searched", "Tried to search"],
            Kind::List => ["Listing", "Listed", "Tried to list"],
            Kind::Web => ["Fetching", "Fetched", "Tried to fetch"],
            Kind::Agent => ["Running agent", "Agent", "Agent failed"],
            Kind::Plan => [
                "Updating the plan",
                "Updated the plan",
                "Tried to update the plan",
            ],
            Kind::Notice => ["Waiting", "Notified", "Notified"],
            Kind::Other => ["Using", "Used", "Tried to use"],
        }
    }

    /// How a run's heading counts calls of this kind, once and many times.
    fn counted(self) -> (&'static str, &'static str) {
        match self {
            Kind::Command => ("ran 1 command", "ran {} commands"),
            Kind::Read => ("read 1 file", "read {} files"),
            Kind::Edit => ("edited 1 file", "edited {} files"),
            Kind::Search => ("searched 1 time", "searched {} times"),
            Kind::List => ("listed 1 directory", "listed {} directories"),
            Kind::Web => ("fetched 1 page", "fetched {} pages"),
            Kind::Agent => ("ran 1 agent", "ran {} agents"),
            Kind::Plan => ("updated the plan", "updated the plan {} times"),
            Kind::Notice => ("got 1 notice", "got {} notices"),
            Kind::Other => ("used 1 tool", "used {} tools"),
        }
    }
}

/// The name a notice is kept under as a call, lower-cased as [`Kind::of`]
/// reads names.
pub const NOTICE: &str = "task_notification";

/// Where a call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Running,
    Done,
    Failed,
}

impl Phase {
    /// `live`: the call is in the turn still being worked, where a call with
    /// no result yet is still running; elsewhere it is not waited on.
    pub fn of(tool: &Tool, live: bool) -> Phase {
        match (&tool.output, tool.failed) {
            (_, true) => Phase::Failed,
            (None, false) if live => Phase::Running,
            _ => Phase::Done,
        }
    }

    pub fn class(self) -> &'static str {
        match self {
            Phase::Running => "running",
            Phase::Done => "done",
            Phase::Failed => "failed",
        }
    }
}

/// What a call's line says: its verb and what it was done to, with the
/// whole of that for its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub verb: String,
    pub target: String,
    pub title: String,
}

pub fn line(tool: &Tool, phase: Phase) -> Line {
    let kind = Kind::of(&tool.name);
    let input = parsed(tool);
    let [running, done, failed] = kind.verbs();
    let verb = match phase {
        Phase::Running => running,
        Phase::Done => done,
        Phase::Failed => failed,
    };
    let path = input.as_ref().and_then(file_path);
    let (target, title) = match kind {
        Kind::Read | Kind::Edit if path.is_some() => {
            let path = path.unwrap_or_default();
            (file_name(&path).to_string(), path)
        }
        Kind::Edit if patch_files(&tool.input).len() == 1 => {
            let path = patch_files(&tool.input).remove(0);
            (file_name(&path).to_string(), path)
        }
        Kind::Web => {
            let url = tool.summary.clone();
            let bare = url
                .split_once("://")
                .map_or(url.as_str(), |(_, rest)| rest)
                .to_string();
            (bare, url)
        }
        Kind::Other => (
            readable_name(&tool.name),
            format!("{}: {}", tool.name, tool.summary),
        ),
        _ => (tool.summary.clone(), tool.summary.clone()),
    };
    // A tool named for itself says nothing more by its summary.
    let target = if kind != Kind::Other && target == tool.name {
        String::new()
    } else {
        target
    };
    Line {
        verb: verb.into(),
        target,
        title,
    }
}

/// A tool's name as words: an MCP tool's server and tool, without the
/// prefix it is called by.
fn readable_name(name: &str) -> String {
    match name.strip_prefix("mcp__") {
        Some(rest) => rest.replacen("__", " · ", 1),
        None => name.to_string(),
    }
}

fn parsed(tool: &Tool) -> Option<Value> {
    serde_json::from_str::<Value>(&tool.input)
        .ok()
        .filter(Value::is_object)
}

fn file_path(input: &Value) -> Option<String> {
    ["file_path", "path", "notebook_path", "filePath"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|p| !p.is_empty())
        .unwrap_or(path)
}

/// The files a patch in Codex's own format touches.
fn patch_files(input: &str) -> Vec<String> {
    let text = patch_text(input);
    text.lines()
        .filter_map(|l| {
            ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
                .iter()
                .find_map(|p| l.strip_prefix(p))
        })
        .map(|p| p.trim().to_string())
        .collect()
}

/// A patch given as a string, or as the string the input's one field holds.
fn patch_text(input: &str) -> String {
    match serde_json::from_str::<Value>(input) {
        Ok(Value::Object(map)) => map
            .values()
            .find_map(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        Ok(Value::String(s)) => s,
        _ => input.to_string(),
    }
}

/// The file an edit was made to, when its input names one.
pub fn edited_file(tool: &Tool) -> Option<String> {
    parsed(tool).as_ref().and_then(file_path)
}

/// The file `tool` read, when it is a reading of one.
pub fn read_file(tool: &Tool) -> Option<String> {
    (Kind::of(&tool.name) == Kind::Read)
        .then(|| parsed(tool).as_ref().and_then(file_path))
        .flatten()
}

/// The language highlight.js colours the file at `path` in, by its name or
/// extension; `None` for one it is not known to colour.
pub fn language(path: &str) -> Option<&'static str> {
    let name = file_name(path).to_ascii_lowercase();
    match name.as_str() {
        "dockerfile" | "containerfile" => return Some("dockerfile"),
        "makefile" | "gnumakefile" => return Some("makefile"),
        "cmakelists.txt" => return Some("cmake"),
        _ => {}
    }
    let (_, extension) = name.rsplit_once('.')?;
    Some(match extension {
        "rs" => "rust",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "json" | "jsonc" | "json5" => "json",
        "py" | "pyi" => "python",
        "go" => "go",
        "rb" => "ruby",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "csharp",
        "php" => "php",
        "lua" => "lua",
        "sh" | "bash" | "zsh" => "bash",
        "ps1" => "powershell",
        "html" | "htm" | "xml" | "svg" | "plist" | "vue" => "xml",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "md" | "markdown" => "markdown",
        "toml" | "ini" | "cfg" => "ini",
        "yaml" | "yml" => "yaml",
        "sql" => "sql",
        "nix" => "nix",
        "vim" => "vim",
        "ex" | "exs" => "elixir",
        "hs" => "haskell",
        "scala" => "scala",
        "dart" => "dart",
        "diff" | "patch" => "diff",
        "gradle" => "gradle",
        "proto" => "protobuf",
        "graphql" | "gql" => "graphql",
        _ => return None,
    })
}

/// A line of an edit, as a diff shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Same(String),
    Removed(String),
    Added(String),
    /// Where an edit's hunks part, or a patch names its file.
    Gap(String),
}

/// The edit a call made, line by line, when its input tells it. An input
/// that was cut tells the start of its edit, and a [`Change::Gap`] saying
/// [`CUT`] ends where it was cut.
pub fn edit(tool: &Tool) -> Option<Vec<Change>> {
    if Kind::of(&tool.name) != Kind::Edit {
        return None;
    }
    let Some(input) = parsed(tool) else {
        let text = patch_text(&tool.input);
        return text.contains("*** Begin Patch").then(|| patch(&text));
    };
    if let Some(text) = input
        .get("patch")
        .or_else(|| input.get("patchText"))
        .or_else(|| input.get("input"))
        .and_then(Value::as_str)
        .filter(|t| t.contains("*** Begin Patch"))
    {
        return Some(patch(text));
    }
    if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        let mut out = Vec::new();
        for (i, e) in edits.iter().enumerate() {
            if i > 0 {
                out.push(Change::Gap(String::new()));
            }
            let (old, new) = replacement(e);
            out.extend(replaced(old.unwrap_or(""), new.unwrap_or("")));
        }
        return Some(out);
    }
    if let (old, Some(new)) = replacement(&input) {
        return Some(replaced(old.unwrap_or(""), new));
    }
    input.get("content").and_then(Value::as_str).map(added)
}

/// The lines an edit adds and removes, as the call holds them: counted from
/// the whole of an input that was cut, not from what is left of it.
pub fn counted(tool: &Tool, changes: &[Change]) -> (usize, usize) {
    match tool.lines {
        Some(lines) => (lines.added, lines.removed),
        None => counts(changes),
    }
}

/// `text` without the line saying it was cut, and whether it was.
fn uncut(text: &str) -> (&str, bool) {
    match text.strip_suffix(CUT) {
        Some(head) if head.is_empty() || head.ends_with('\n') => {
            (head.strip_suffix('\n').unwrap_or(head), true)
        }
        _ => (text, false),
    }
}

/// The lines of a file written, ending in a [`Change::Gap`] when it was cut.
fn added(text: &str) -> Vec<Change> {
    let (text, cut) = uncut(text);
    let mut out: Vec<Change> = text.lines().map(|l| Change::Added(l.into())).collect();
    if cut {
        out.push(Change::Gap(CUT.into()));
    }
    out
}

/// The text a replacement takes out and the text it puts in, as the agent
/// words them: Claude Code and Cursor `old_string`, OpenCode `oldString`,
/// Pi `oldText`.
fn replacement(edit: &Value) -> (Option<&str>, Option<&str>) {
    let text = |keys: [&str; 3]| {
        keys.iter()
            .find_map(|k| edit.get(*k).and_then(Value::as_str))
    };
    (
        text(["old_string", "oldString", "oldText"]),
        text(["new_string", "newString", "newText"]),
    )
}

/// `old` replaced by `new`: the lines both begin and end with kept, those
/// between removed and added.
fn replaced(old: &str, new: &str) -> Vec<Change> {
    let ((old, old_cut), (new, new_cut)) = (uncut(old), uncut(new));
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out: Vec<Change> = old[..head]
        .iter()
        .map(|l| Change::Same((*l).into()))
        .collect();
    out.extend(
        old[head..old.len() - tail]
            .iter()
            .map(|l| Change::Removed((*l).into())),
    );
    out.extend(
        new[head..new.len() - tail]
            .iter()
            .map(|l| Change::Added((*l).into())),
    );
    out.extend(
        old[old.len() - tail..]
            .iter()
            .map(|l| Change::Same((*l).into())),
    );
    if old_cut || new_cut {
        out.push(Change::Gap(CUT.into()));
    }
    out
}

/// A patch in Codex's own format, or a unified diff, by its lines' marks.
fn patch(text: &str) -> Vec<Change> {
    let (text, cut) = uncut(text);
    let mut out: Vec<Change> = text
        .lines()
        .filter(|l| {
            !matches!(
                l.trim(),
                "*** Begin Patch" | "*** End Patch" | "*** End of File"
            )
        })
        .map(|l| {
            if let Some(file) = ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
                .iter()
                .find_map(|p| l.strip_prefix(p))
            {
                Change::Gap(file.trim().into())
            } else if l.starts_with("@@") {
                Change::Gap(String::new())
            } else if let Some(r) = l.strip_prefix('+') {
                Change::Added(r.into())
            } else if let Some(r) = l.strip_prefix('-') {
                Change::Removed(r.into())
            } else {
                Change::Same(l.strip_prefix(' ').unwrap_or(l).into())
            }
        })
        .collect();
    if cut {
        out.push(Change::Gap(CUT.into()));
    }
    out
}

/// The lines an edit adds and removes.
pub fn counts(changes: &[Change]) -> (usize, usize) {
    changes.iter().fold((0, 0), |(a, r), c| match c {
        Change::Added(_) => (a + 1, r),
        Change::Removed(_) => (a, r + 1),
        _ => (a, r),
    })
}

/// Where a step of a plan stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Pending,
    Doing,
    Done,
}

/// The plan a call wrote, step by step, when it wrote one.
pub fn plan(tool: &Tool) -> Option<Vec<(Step, String)>> {
    if Kind::of(&tool.name) != Kind::Plan {
        return None;
    }
    let input = parsed(tool)?;
    let steps = input
        .get("todos")
        .or_else(|| input.get("plan"))
        .or_else(|| input.get("steps"))
        .and_then(Value::as_array)?;
    Some(
        steps
            .iter()
            .filter_map(|s| {
                let text = ["content", "step", "text", "title"]
                    .iter()
                    .find_map(|k| s.get(*k).and_then(Value::as_str))?;
                let step = match s.get("status").and_then(Value::as_str) {
                    Some("completed" | "done") => Step::Done,
                    Some("in_progress" | "in-progress" | "active") => Step::Doing,
                    _ => Step::Pending,
                };
                Some((step, text.to_string()))
            })
            .collect(),
    )
}

/// Whether a call's line says all it was given: an input of one field,
/// which the line names.
pub fn said_by_its_line(tool: &Tool) -> bool {
    let Some(input) = parsed(tool) else {
        return false;
    };
    input.as_object().is_some_and(|fields| match fields.len() {
        0 => true,
        1 if matches!(Kind::of(&tool.name), Kind::Read | Kind::Edit)
            && file_path(&input).is_some() =>
        {
            true
        }
        1 => fields.values().next().and_then(Value::as_str) == Some(tool.summary.as_str()),
        _ => false,
    })
}

/// The command a call ran, whole, when its input names one.
pub fn command(tool: &Tool) -> Option<String> {
    if Kind::of(&tool.name) != Kind::Command {
        return None;
    }
    let input = parsed(tool)?;
    match input.get("command").or_else(|| input.get("cmd"))? {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => Some(
            parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    }
}

/// A run's heading: what its calls did, by kind in the order first done.
pub fn sentence(tools: &[&Tool]) -> String {
    let mut counts: Vec<(Kind, usize)> = Vec::new();
    for tool in tools {
        let kind = Kind::of(&tool.name);
        match counts.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((kind, 1)),
        }
    }
    let clauses: Vec<String> = counts
        .iter()
        .map(|(kind, n)| {
            let (one, many) = kind.counted();
            if *n == 1 {
                one.to_string()
            } else {
                many.replace("{}", &n.to_string())
            }
        })
        .collect();
    let joined = match clauses.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    };
    let mut chars = joined.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

pub use super::Question;

/// The questions a call asked the user, when it asked them.
pub fn questions(tool: &Tool) -> Option<Vec<Question>> {
    tool.questions()
}

/// How long a turn took, as a person says it.
pub fn took(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        _ => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    fn call(name: &str, input: &str) -> Tool {
        Tool {
            id: "1".into(),
            name: name.into(),
            summary: String::new(),
            input: input.into(),
            output: None,
            failed: false,
            lines: None,
        }
    }

    #[test]
    fn every_agent_s_plan_tool_is_a_plan_and_antigravity_s_steps_are_read() {
        for name in [
            "TodoWrite",
            "todowrite",
            "update_plan",
            "update_steps",
            "TaskCreate",
            "TaskUpdate",
        ] {
            assert_eq!(Kind::of(name), Kind::Plan, "{name}");
        }
        assert_eq!(Kind::of("Task"), Kind::Agent);
        let steps = plan(&call(
            "update_steps",
            r#"{"steps":[{"status":"done","title":"a"},{"status":"in_progress","title":"b"}]}"#,
        ))
        .unwrap();
        assert_eq!(
            steps,
            [
                (Step::Done, "a".to_string()),
                (Step::Doing, "b".to_string())
            ]
        );
    }
}

#[cfg(test)]
mod agent_tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, input: Value) -> Tool {
        Tool {
            id: "1".into(),
            name: name.into(),
            summary: String::new(),
            input: input.to_string(),
            output: None,
            failed: false,
            lines: None,
        }
    }

    fn diff(name: &str, input: Value) -> (usize, usize) {
        counts(&edit(&call(name, input)).expect("an edit"))
    }

    #[test]
    fn a_single_argument_is_hidden_only_when_the_line_has_it_whole() {
        let mut tool = call(
            "mcp__tsumugi__timeline_tasks",
            json!({"ops":[{"op":"remove","id":"a"}]}),
        );
        tool.summary = tool.name.clone();
        assert!(!said_by_its_line(&tool));

        let mut search = call("Grep", json!({"pattern":"first\nsecond"}));
        search.summary = "first".into();
        assert!(!said_by_its_line(&search));
        search.input = json!({"pattern":"first"}).to_string();
        assert!(said_by_its_line(&search));

        let read = call("Read", json!({"file_path":"/r/a.rs"}));
        assert!(said_by_its_line(&read));
    }

    #[test]
    fn the_tools_of_every_agent_are_told_as_the_work_they_do() {
        for (name, kind) in [
            ("search_web", Kind::Web),
            ("websearch", Kind::Web),
            ("invoke_subagent", Kind::Agent),
            ("subagent", Kind::Agent),
            ("spawn_agent", Kind::Agent),
            ("codesearch", Kind::Search),
            ("list_dir", Kind::List),
            ("patch", Kind::Edit),
            ("StrReplace", Kind::Edit),
            ("Shell", Kind::Command),
            ("exec_command", Kind::Command),
        ] {
            assert_eq!(Kind::of(name), kind, "{name}");
        }
    }

    #[test]
    fn opencode_s_and_pi_s_edits_and_writes_are_read_as_diffs() {
        // OpenCode: `oldString`/`newString`, and `content` for a file written.
        assert_eq!(
            diff(
                "edit",
                json!({"path":"/a.rs", "oldString":"a\nb", "newString":"a\nc\nd"})
            ),
            (2, 1)
        );
        assert_eq!(
            diff("write", json!({"path":"/a.rs", "content":"x\ny"})),
            (2, 0)
        );
        let patch = "*** Begin Patch\n*** Update File: a.rs\n@@\n-old\n+new\n*** End Patch";
        assert_eq!(diff("patch", json!({"patchText": patch})), (1, 1));
        // Pi: one or several `oldText`/`newText`, and the older flat pair.
        assert_eq!(
            diff(
                "edit",
                json!({"path":"/a.rs", "edits":[
                    {"oldText":"1", "newText":"2"}, {"oldText":"3", "newText":"4\n5"}]})
            ),
            (3, 2)
        );
        assert_eq!(
            diff(
                "edit",
                json!({"path":"/a.rs", "oldText":"1", "newText":"2"})
            ),
            (1, 1)
        );
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;
    use crate::conversation::{CUT, KEPT, given};
    use serde_json::json;

    fn lines(n: usize, tag: &str) -> String {
        (0..n)
            .map(|i| format!("{tag} line {i}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The call as the conversation keeps it: its input cut, its counts held.
    fn kept_call(name: &str, input: Value) -> Tool {
        let (input, lines) = given(name, &input);
        Tool {
            id: "1".into(),
            name: name.into(),
            summary: String::new(),
            input,
            output: None,
            failed: false,
            lines,
        }
    }

    fn shown(tool: &Tool) -> (Vec<Change>, (usize, usize)) {
        let changes = edit(tool).expect("an edit");
        let counted = counted(tool, &changes);
        (changes, counted)
    }

    #[test]
    fn a_long_input_is_cut_in_each_of_its_strings_and_stays_json() {
        let long = "x".repeat(KEPT * 3);
        let tool = kept_call(
            "Edit",
            json!({"file_path":"/a.rs", "old_string":long, "new_string":"short", "n":3}),
        );
        let input: Value = serde_json::from_str(&tool.input).expect("still JSON");
        assert_eq!(input["file_path"], "/a.rs");
        assert_eq!(input["new_string"], "short");
        assert_eq!(input["n"], 3);
        let old = input["old_string"].as_str().unwrap();
        assert!(old.ends_with(&format!("\n{CUT}")));
        assert_eq!(old.chars().count(), KEPT + 1 + CUT.chars().count());
        // The cut is of each string alone, so a long input of several is kept
        // in all of them.
        let both = kept_call(
            "Edit",
            json!({"edits":[{"old_string":long, "new_string":long}, {"old_string":"a", "new_string":"b"}]}),
        );
        let input: Value = serde_json::from_str(&both.input).unwrap();
        assert!(
            input["edits"][0]["new_string"]
                .as_str()
                .unwrap()
                .ends_with(CUT)
        );
        assert_eq!(input["edits"][1]["new_string"], "b");
    }

    #[test]
    fn an_input_that_fits_is_kept_as_it_was_and_counted_by_what_it_holds() {
        let tool = kept_call(
            "Edit",
            json!({"file_path":"/a.rs", "old_string":"a", "new_string":"b\nc"}),
        );
        assert!(!tool.input.contains(CUT));
        assert_eq!(tool.lines, None);
        assert_eq!(shown(&tool).1, (2, 1));
    }

    #[test]
    fn a_long_edit_is_counted_whole_and_opens_to_a_diff_that_says_it_was_cut() {
        let tool = kept_call(
            "Edit",
            json!({"file_path":"/a.rs", "old_string":lines(600, "old"), "new_string":lines(700, "new")}),
        );
        let (changes, counted) = shown(&tool);
        assert_eq!(counted, (700, 600));
        // Only the start of the edit is drawn, and it says it stops there.
        assert_eq!(changes.first(), Some(&Change::Removed("old line 0".into())));
        assert_eq!(changes.last(), Some(&Change::Gap(CUT.into())));
        let shown_lines = changes.len();
        assert!(shown_lines > 100 && shown_lines < 1000, "{shown_lines}");
        let (a, r) = counts(&changes);
        assert!(a < 700 && r < 600, "the diff itself is the head: {a} {r}");
    }

    #[test]
    fn a_long_write_is_counted_whole() {
        let tool = kept_call(
            "Write",
            json!({"file_path":"/new.rs", "content":lines(1000, "n")}),
        );
        let (changes, counted) = shown(&tool);
        assert_eq!(counted, (1000, 0));
        assert_eq!(changes.last(), Some(&Change::Gap(CUT.into())));
        assert_eq!(changes.first(), Some(&Change::Added("n line 0".into())));
    }

    #[test]
    fn a_long_antigravity_write_file_keeps_its_diff_and_exact_counts() {
        let tool = kept_call(
            "write_file",
            json!({"path":"/new.rs", "content":lines(900, "agy")}),
        );
        assert_eq!(shown(&tool).1, (900, 0));
    }

    #[test]
    fn a_long_opencode_and_pi_edit_keep_their_diff_and_exact_counts() {
        let opencode = kept_call(
            "edit",
            json!({"path":"/a.rs", "oldString":lines(500, "o"), "newString":lines(520, "p")}),
        );
        assert_eq!(shown(&opencode).1, (520, 500));
        let pi = kept_call(
            "edit",
            json!({"path":"/a.rs", "edits":[
                {"oldText":lines(400, "o"), "newText":lines(450, "p")},
                {"oldText":"1", "newText":"2\n3"}]}),
        );
        let (changes, counted) = shown(&pi);
        assert_eq!(counted, (452, 401));
        assert!(changes.contains(&Change::Gap(CUT.into())));
        assert!(changes.contains(&Change::Added("3".into())));
    }

    #[test]
    fn a_long_patch_is_counted_whole() {
        let body: String = (0..800)
            .map(|i| format!("+added {i}\n-removed {i}\n"))
            .collect();
        let patch = format!("*** Begin Patch\n*** Update File: a.rs\n@@\n{body}*** End Patch");
        for input in [json!({"patchText": patch}), json!(patch)] {
            let tool = kept_call("apply_patch", input);
            let (changes, counted) = shown(&tool);
            assert_eq!(counted, (800, 800));
            assert_eq!(changes.last(), Some(&Change::Gap(CUT.into())));
        }
    }

    #[test]
    fn a_tool_that_is_not_an_edit_is_cut_with_no_counts() {
        let tool = kept_call("Bash", json!({"command": "x".repeat(KEPT * 2)}));
        assert_eq!(tool.lines, None);
        let input: Value = serde_json::from_str(&tool.input).expect("still JSON");
        assert!(input["command"].as_str().unwrap().ends_with(CUT));
        assert_eq!(
            command(&tool).map(|c| c.chars().count()),
            Some(KEPT + 1 + CUT.chars().count())
        );
    }
}
