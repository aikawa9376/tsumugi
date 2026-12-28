//! The permission dialogs that sessions of Claude Code open, as the hook that
//! runs as a dialog opens told the work host of them, and the keys that
//! answer one. The hook is answered at once, so the agent's own dialog stays
//! where every window can answer it; a phone's answer is pressed into it, and
//! only after the screen showed the dialog the hook told of.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;
use tsumugi_model::{State, Wait};
use tsumugi_protocol::{PermissionAnswer, PermissionRequest, Typing};

/// The built-in read-only choice and equivalent custom agent modes.
pub(crate) fn read_only(permissions: &tsumugi_model::AgentPermissions) -> bool {
    use tsumugi_model::{AgentPermissions, CustomPermissions};
    match permissions {
        AgentPermissions::ReadOnly => true,
        AgentPermissions::Default => false,
        AgentPermissions::Custom(custom) => match custom.as_ref() {
            CustomPermissions::Codex { sandbox_mode, .. } => sandbox_mode == "read-only",
            CustomPermissions::Claude {
                permission_mode, ..
            } => permission_mode == "plan",
            _ => false,
        },
    }
}

/// How long a request may be told of before its session shows as waiting on
/// it: the hook runs ahead of the report that the session waits.
const GRACE: Duration = Duration::from_secs(5);

/// The most characters of what a call is given that a phone is sent.
const TEXT_LIMIT: usize = 8000;

/// The most characters of a command, path or address that a phone is sent.
const TARGET_LIMIT: usize = 20_000;

/// How many characters of a request's target are looked for on the screen.
const ANCHOR: usize = 32;

/// The keys of a call's input that name what it acts on, in the order the
/// first one a call is given is taken.
const TARGETS: [&str; 7] = [
    "command",
    "file_path",
    "notebook_path",
    "path",
    "url",
    "query",
    "pattern",
];

#[derive(Debug, Clone)]
pub struct Pending {
    pub id: u64,
    tool: String,
    target: String,
    text: String,
    pub dangerous: bool,
    told: Instant,
    /// The wait the session stood in when the request was first looked at; a
    /// request does not outlive it.
    wait: Option<u64>,
}

/// The request each session was last told of, by the session's id.
#[derive(Debug, Default)]
pub struct Requests {
    next: u64,
    by_session: BTreeMap<String, Pending>,
}

impl Requests {
    /// `session`'s dialog asks to run `tool` with `input`, as of `now`; what
    /// it was told of before is replaced.
    pub fn tell(&mut self, session: &str, tool: &str, input: &Value, now: Instant) -> u64 {
        self.next += 1;
        let (target, text) = describe(input);
        let dangerous = tool == "Bash" && dangerous_command(&target);
        self.by_session.insert(
            session.to_string(),
            Pending {
                id: self.next,
                tool: tool.to_string(),
                target: cut(&target, TARGET_LIMIT),
                text: cut(&text, TEXT_LIMIT),
                dangerous,
                told: now,
                wait: None,
            },
        );
        self.next
    }

    /// What `session` was told of while it still stands: it waits on a
    /// permission, in the wait `wait` it first stood in, and is not at rest.
    /// What it stopped waiting on is let go once the hook that ran ahead of
    /// the report has had its time.
    pub fn live(
        &mut self,
        session: &str,
        state: &State,
        at_rest: bool,
        wait: Option<u64>,
        now: Instant,
    ) -> Option<&Pending> {
        let pending = self.by_session.get_mut(session)?;
        let waits = *state == State::Waiting(Wait::Permission);
        let over = at_rest
            || (!waits && now.duration_since(pending.told) > GRACE)
            || (waits && wait.is_some() && pending.wait.is_some() && pending.wait != wait);
        if over {
            self.by_session.remove(session);
            return None;
        }
        if !waits {
            return None;
        }
        let pending = self.by_session.get_mut(session)?;
        if pending.wait.is_none() {
            pending.wait = wait;
        }
        self.by_session.get(session)
    }

    /// Take the request numbered `id` of `session` to be answered: it, if it
    /// was there to take, so no second answer takes it again.
    pub fn take(&mut self, session: &str, id: u64) -> Option<Pending> {
        match self.by_session.get(session) {
            Some(pending) if pending.id == id => self.by_session.remove(session),
            _ => None,
        }
    }

    /// `session` goes on without answering.
    pub fn forget(&mut self, session: &str) {
        self.by_session.remove(session);
    }
}

static REQUESTS: Mutex<Option<Requests>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Requests) -> T) -> T {
    f(REQUESTS
        .lock()
        .unwrap()
        .get_or_insert_with(Requests::default))
}

/// `session`'s dialog asks to run `tool` with `input`.
pub fn tell(session: &str, tool: &str, input: &Value) {
    with(|requests| requests.tell(session, tool, input, Instant::now()));
}

/// What `session` was told of while it still stands, as it is listed now.
pub fn live(session: &str, state: &State, at_rest: bool) -> Option<Pending> {
    let wait = crate::waits::current(session);
    with(|requests| {
        requests
            .live(session, state, at_rest, wait, Instant::now())
            .cloned()
    })
}

/// What a phone is told of the permission dialog `session` waits on: the
/// request its hook told of, once the screen shows the dialog it is about.
pub async fn shown(session: &tsumugi_model::Session) -> Option<PermissionRequest> {
    if session.agent != tsumugi_model::Agent::Claude {
        return None;
    }
    let pending = live(&session.id, &session.state, session.rest.is_some())?;
    let id = crate::sessions::id_of(&session.id)?;
    let lines = crate::daemon::daemon().visible(id).await.ok()?;
    let dialog = confirm(&lines, &pending)?;
    Some(request(&pending, &dialog))
}

/// Take the request numbered `id` of `session` to be answered now.
pub fn take(session: &str, id: u64) -> Option<Pending> {
    with(|requests| requests.take(session, id))
}

/// `session` goes on without answering what its dialog asked.
pub fn forget(session: &str) {
    with(|requests| requests.forget(session));
}

/// What a call's `input` acts on and what else it is given, as text.
fn describe(input: &Value) -> (String, String) {
    let Some(fields) = input.as_object() else {
        return (String::new(), String::new());
    };
    let target = TARGETS
        .iter()
        .find(|key| fields.get(**key).is_some_and(Value::is_string))
        .copied();
    let target_text = target
        .and_then(|key| fields[key].as_str())
        .unwrap_or_default()
        .to_string();
    let text = fields
        .iter()
        .filter(|(key, _)| Some(key.as_str()) != target)
        .map(|(key, value)| {
            let value = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            if value.contains('\n') {
                format!("{key}:\n{value}")
            } else {
                format!("{key}: {value}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    (target_text, text)
}

fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// What the screen showed of a permission dialog: its numbered rows, and the
/// lines above the question they answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    /// Each row's number as the dialog draws it and its words.
    pub rows: Vec<(u8, String)>,
    above: Vec<String>,
    clipped: bool,
}

impl Dialog {
    /// The number of the row that allows the same for the rest of the
    /// session, where the dialog draws one. A row that remembers the
    /// permission for good is not it.
    pub fn session_row(&self) -> Option<u8> {
        self.rows.iter().skip(1).find_map(|(number, words)| {
            let words = words.to_lowercase();
            (words.starts_with("yes") && words.contains("during this session")).then_some(*number)
        })
    }

    /// Whether the row `number` allows, as the first row of a dialog does.
    fn allows(&self, number: u8) -> bool {
        self.rows
            .iter()
            .any(|(n, words)| *n == number && words.to_lowercase().starts_with("yes"))
    }

    /// Whether the last row refuses, as a permission dialog's does.
    fn refuses(&self) -> bool {
        self.rows
            .last()
            .is_some_and(|(_, words)| words.to_lowercase().starts_with("no"))
    }
}

const FRAME: [char; 4] = ['│', '┃', '║', '|'];

/// `line` without its spaces and the frame a box drew around it.
fn unframed(line: &str) -> &str {
    let line = line.trim();
    let line = line.strip_prefix(FRAME).unwrap_or(line).trim_start();
    line.strip_suffix(FRAME).unwrap_or(line).trim_end()
}

/// The number and the words of the row `line` draws, with or without the
/// pointer at its start.
fn row(line: &str) -> Option<(u8, String)> {
    let line = unframed(line).trim_start_matches(['❯', '>', '›', '▶', '→', ' ']);
    let mut chars = line.chars();
    let number = chars.next()?.to_digit(10).filter(|n| *n >= 1)?;
    let rest = chars.as_str().strip_prefix('.')?;
    let words = rest.strip_prefix(' ')?.trim();
    (!words.is_empty()).then(|| (number as u8, words.to_string()))
}

/// The permission dialog `lines` of a screen show, the lowest one: a question
/// above rows numbered from 1.
pub fn dialog(lines: &[String]) -> Option<Dialog> {
    let mut found = None;
    let mut at = 0;
    while at < lines.len() {
        if !matches!(row(&lines[at]), Some((1, _))) {
            at += 1;
            continue;
        }
        let first = at;
        let mut rows: Vec<(u8, String)> = Vec::new();
        let mut last = at;
        let mut next = at;
        let mut clipped = false;
        while next < lines.len() {
            let expected = u8::try_from(rows.len() + 1).unwrap_or(u8::MAX);
            match row(&lines[next]) {
                Some((number, words)) if number == expected => {
                    rows.push((number, words));
                    last = next;
                }
                Some(_) => break,
                None if unframed(&lines[next]).starts_with('↑') => {
                    clipped = true;
                    break;
                }
                // The words of a row that wrap go on below it.
                None if next - last <= 2 && !unframed(&lines[next]).is_empty() => {
                    if let Some((_, words)) = rows.last_mut() {
                        words.push(' ');
                        words.push_str(unframed(&lines[next]));
                    }
                }
                None => break,
            }
            next += 1;
        }
        at = next.max(first + 1);
        if rows.len() < 2 {
            continue;
        }
        let asks = (first.saturating_sub(3)..first)
            .rev()
            .find(|i| !unframed(&lines[*i]).is_empty());
        if let Some(asks) = asks.filter(|i| unframed(&lines[*i]).ends_with('?')) {
            let from = asks.saturating_sub(60);
            found = Some(Dialog {
                rows,
                clipped,
                above: lines[from..=asks]
                    .iter()
                    .map(|line| line.to_string())
                    .collect(),
            });
        }
    }
    found
}

/// `text` with its spaces and the box-drawing characters taken out, so that
/// what a dialog wrapped or framed still reads as it was written.
fn squeezed(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !('\u{2500}'..='\u{257f}').contains(c))
        .collect()
}

/// What of a request the dialog on the screen has to show for it to be the
/// request's: the start of what it acts on, a file's name where it acts on
/// a file, or the tool's name where it names nothing.
fn anchor(pending: &Pending) -> String {
    let line = pending
        .target
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim();
    let named = if pending.tool != "Bash" && line.contains('/') && !line.contains(' ') {
        line.rsplit('/').next().unwrap_or(line)
    } else {
        line
    };
    let named = if named.is_empty() {
        pending.tool.rsplit("__").next().unwrap_or(&pending.tool)
    } else {
        named
    };
    squeezed(named).chars().take(ANCHOR).collect()
}

/// Only the first run of framed lines belongs to the clipped command.
/// Claude frames its warning separately below the command's separator.
fn matches_end(above: &[String], command: &str) -> bool {
    let mut visible = String::new();
    for line in above.iter().filter(|line| !line.trim().is_empty()) {
        let Some(content) = line.trim_start().strip_prefix(FRAME) else {
            break;
        };
        visible.push_str(content);
    }
    let end = squeezed(&visible);
    end.chars().count() >= ANCHOR && squeezed(command).ends_with(&end)
}

/// The dialog `lines` show if it is the one `pending` is about and allows as
/// its first row does.
pub fn confirm(lines: &[String], pending: &Pending) -> Option<Dialog> {
    let dialog = dialog(lines)?;
    if !dialog.allows(1) || !dialog.refuses() {
        return None;
    }
    let matches = if dialog.clipped {
        pending.tool == "Bash"
            && tsumugi_agents::adapter(tsumugi_model::Agent::Claude).screen_state(lines)
                == Some(State::Waiting(Wait::Permission))
            && matches_end(&dialog.above, &pending.target)
    } else {
        squeezed(&dialog.above.join("\n")).contains(&anchor(pending))
    };
    matches.then_some(dialog)
}

/// What a phone is sent of the request `pending` the screen `dialog` shows.
pub fn request(pending: &Pending, dialog: &Dialog) -> PermissionRequest {
    PermissionRequest {
        id: pending.id,
        tool: pending.tool.clone(),
        target: pending.target.clone(),
        text: pending.text.clone(),
        offers_session: !pending.dangerous && dialog.session_row().is_some(),
        dangerous: pending.dangerous,
    }
}

/// The keys that give `answer` to the `dialog` the screen shows of the
/// request `pending`, or why they cannot be pressed.
pub fn typing(
    answer: PermissionAnswer,
    pending: &Pending,
    dialog: &Dialog,
) -> Result<Vec<Typing>, String> {
    let key = |name: String| vec![Typing::Key { name }];
    match answer {
        PermissionAnswer::Allow => Ok(key("1".into())),
        PermissionAnswer::Deny => Ok(key("Escape".into())),
        PermissionAnswer::AllowSession => {
            if pending.dangerous {
                return Err("a dangerous request is not allowed for the session".into());
            }
            let number = dialog
                .session_row()
                .ok_or("the dialog does not offer to allow it for the session")?;
            Ok(key(number.to_string()))
        }
    }
}

/// Whether `command` does what cannot be undone: it deletes recursively,
/// forces a push, resets or cleans a repository, formats or writes a disk, or
/// runs what it downloads. A command that only names one, in a quotation, is
/// not.
pub fn dangerous_command(command: &str) -> bool {
    let parts = segments(command);
    parts.iter().enumerate().any(|(at, (words, _))| {
        let Some((name, args)) = invocation(words) else {
            return false;
        };
        let downloads = matches!(name, "curl" | "wget")
            && parts
                .get(at)
                .is_some_and(|(_, sep)| *sep == Separator::Pipe)
            && parts
                .get(at + 1)
                .and_then(|(next, _)| invocation(next))
                .is_some_and(|(next, _)| is_shell(next));
        downloads || destructive(name, args)
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Separator {
    Pipe,
    Other,
}

/// The words of each command of `text`, with the quotes taken off and the
/// separator that follows it.
fn segments(text: &str) -> Vec<(Vec<String>, Separator)> {
    let mut parts = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut has_word = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    let end = |words: &mut Vec<String>,
               word: &mut String,
               has_word: &mut bool,
               parts: &mut Vec<(Vec<String>, Separator)>,
               sep| {
        if *has_word {
            words.push(std::mem::take(word));
            *has_word = false;
        }
        if !words.is_empty() {
            parts.push((std::mem::take(words), sep));
        } else if let Some(last) = parts.last_mut()
            && sep == Separator::Pipe
        {
            last.1 = Separator::Pipe;
        }
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has_word = true;
            }
            (None, '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                    has_word = true;
                }
            }
            (None, '|') if chars.peek() == Some(&'|') => {
                chars.next();
                end(
                    &mut words,
                    &mut word,
                    &mut has_word,
                    &mut parts,
                    Separator::Other,
                );
            }
            (None, '|') => end(
                &mut words,
                &mut word,
                &mut has_word,
                &mut parts,
                Separator::Pipe,
            ),
            (None, ';' | '&' | '\n' | '(' | ')' | '`') => end(
                &mut words,
                &mut word,
                &mut has_word,
                &mut parts,
                Separator::Other,
            ),
            (None, c) if c.is_whitespace() => {
                if has_word {
                    words.push(std::mem::take(&mut word));
                    has_word = false;
                }
            }
            (None, c) => {
                word.push(c);
                has_word = true;
            }
        }
    }
    end(
        &mut words,
        &mut word,
        &mut has_word,
        &mut parts,
        Separator::Other,
    );
    parts
}

/// The command a segment runs and its arguments, past what only wraps it:
/// variables set for it, `sudo`, `env`, and the like.
fn invocation(words: &[String]) -> Option<(&str, &[String])> {
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let assigned = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        if assigned {
            at += 1;
            continue;
        }
        let name = word.rsplit('/').next().unwrap_or(word);
        if matches!(
            name,
            "sudo" | "doas" | "env" | "command" | "nohup" | "time" | "nice" | "xargs" | "exec"
        ) {
            at += 1;
            while let Some(option) = words.get(at).filter(|w| w.starts_with('-')) {
                at += 1;
                let takes = matches!(name, "sudo" | "doas")
                    && matches!(
                        option.as_str(),
                        "-u" | "-g" | "-h" | "-p" | "-C" | "-D" | "-R" | "-T" | "-U"
                    );
                if takes {
                    at += 1;
                }
            }
            continue;
        }
        return Some((name, &words[at + 1..]));
    }
    None
}

fn is_shell(name: &str) -> bool {
    matches!(name, "sh" | "bash" | "zsh" | "dash" | "fish" | "ksh")
}

fn short_flag(arg: &str, letters: &[char]) -> bool {
    arg.starts_with('-') && !arg.starts_with("--") && arg.chars().any(|c| letters.contains(&c))
}

fn destructive(name: &str, args: &[String]) -> bool {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let by_itself = match name {
        "rm" => args
            .iter()
            .any(|arg| arg == "--recursive" || short_flag(arg, &['r', 'R'])),
        "dd" => args.iter().any(|arg| arg.starts_with("of=/dev/")),
        "wipefs" | "shred" | "fdisk" | "sfdisk" | "parted" | "mkswap" => true,
        name if name.starts_with("mkfs") => true,
        "find" => has("-delete") || (has("-exec") || has("-execdir")) && has("rm"),
        "git" => git_destructive(args),
        name if is_shell(name) => {
            let script = args
                .iter()
                .position(|arg| short_flag(arg, &['c']))
                .and_then(|at| args.get(at + 1));
            script.is_some_and(|script| {
                let lower = script.to_lowercase();
                dangerous_command(script) || lower.contains("curl") || lower.contains("wget")
            })
        }
        _ => false,
    };
    by_itself || writes_to_disk(args)
}

fn git_destructive(args: &[String]) -> bool {
    let mut rest = args.iter();
    let mut subcommand = None;
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" => {
                rest.next();
            }
            arg if arg.starts_with('-') => {}
            arg => {
                subcommand = Some(arg);
                break;
            }
        }
    }
    let after: Vec<&String> = rest.collect();
    let any = |test: &dyn Fn(&str) -> bool| after.iter().any(|arg| test(arg));
    match subcommand {
        Some("push") => any(&|arg| {
            arg.starts_with("--force")
                || arg == "--delete"
                || arg == "--mirror"
                || short_flag(arg, &['f'])
                || arg.starts_with('+')
        }),
        Some("reset") => any(&|arg| arg == "--hard"),
        Some("clean") => any(&|arg| arg == "--force" || short_flag(arg, &['f'])),
        Some("branch") => any(&|arg| arg == "-D"),
        Some("stash") => any(&|arg| arg == "drop" || arg == "clear"),
        _ => false,
    }
}

/// Whether the words redirect into a disk.
fn writes_to_disk(args: &[String]) -> bool {
    let disk = |path: &str| {
        ["/dev/sd", "/dev/nvme", "/dev/hd", "/dev/vd", "/dev/mmcblk"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
    };
    args.iter().enumerate().any(|(at, arg)| {
        let into = arg.trim_start_matches('>');
        (arg.starts_with('>') && disk(into))
            || ((arg == ">" || arg == ">>") && args.get(at + 1).is_some_and(|next| disk(next)))
    })
}

#[cfg(test)]
mod tests;
