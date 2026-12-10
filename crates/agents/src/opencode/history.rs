//! The prompts sent in a project, recalled from the conversations OpenCode
//! keeps there.
//!
//! OpenCode's interface keeps the prompts it recalls in
//! `prompt-history.jsonl` under its state folder, at most fifty, for every
//! project at once and without a word of where each was sent
//! (`packages/tui/src/prompt/history.tsx` in github.com/anomalyco/opencode),
//! so they cannot be told apart by project. The conversations' own user
//! messages can, and are read as OpenCode's server lists them: each read
//! starts a server of its own, so it is made of few commands and kept while
//! the database stays as it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::AgentContext;

/// How many of the project's latest conversations are read. Each costs a
/// server of its own to start.
const CONVERSATIONS: usize = 5;

/// How many of a conversation's latest prompts are read.
const PROMPTS: usize = 50;

/// How long what was read stands while the database is written, which it
/// is by any conversation of the login, whichever one the prompts are of.
const BUSY_FOR: Duration = Duration::from_secs(5);

/// What was read, by the folder of the login and the project: when the
/// database was last written then, when it was read, and the prompts.
type Kept = HashMap<(Option<PathBuf>, PathBuf), (Vec<Option<SystemTime>>, Instant, Vec<String>)>;

static KEPT: std::sync::LazyLock<Mutex<Kept>> = std::sync::LazyLock::new(Mutex::default);

/// The files OpenCode keeps its database in for `context`'s login.
fn database(context: &AgentContext) -> [PathBuf; 2] {
    let data = match &context.home {
        Some(home) => home.join("data"),
        None => tsumugi_model::paths::data_dir(),
    };
    let db = data.join("opencode").join("opencode.db");
    [db.with_extension("db-wal"), db]
}

/// Whether what was read when the database was written as `was`, `ago`,
/// stands now that it is written as `written`: the database has not changed,
/// or it has, but only just.
fn stands(was: &[Option<SystemTime>], ago: Duration, written: &[Option<SystemTime>]) -> bool {
    ago < BUSY_FOR || (was == written && written.iter().any(Option::is_some))
}

/// The prompts sent in `project`, oldest first, as `context`'s login keeps
/// them in its conversations there, `home` being the user's home.
pub(super) fn read(context: &AgentContext, home: &Path, project: &Path) -> Vec<String> {
    let written = database(context)
        .iter()
        .map(|file| std::fs::metadata(file).and_then(|m| m.modified()).ok())
        .collect();
    read_as(context, home, project, written)
}

/// [`read`], the database written as `written`.
fn read_as(
    context: &AgentContext,
    home: &Path,
    project: &Path,
    written: Vec<Option<SystemTime>>,
) -> Vec<String> {
    let key = (context.home.clone(), project.to_path_buf());
    if let Some((was, at, prompts)) = KEPT.lock().ok().and_then(|kept| kept.get(&key).cloned())
        && stands(&was, at.elapsed(), &written)
    {
        return prompts;
    }
    let asked = Instant::now();
    let prompts = ask(context, home, project);
    if let Ok(mut kept) = KEPT.lock() {
        kept.insert(key, (written, asked, prompts.clone()));
    }
    prompts
}

/// [`read`], whatever was kept: the project's latest conversations listed,
/// and the prompts of each asked for at once.
fn ask(context: &AgentContext, home: &Path, project: &Path) -> Vec<String> {
    let mut listed = super::sessions::past(context, home, Some(project));
    listed.sort_by_key(|past| std::cmp::Reverse(past.at_ms));
    listed.truncate(CONVERSATIONS);
    let said: Vec<Vec<(u64, String)>> = std::thread::scope(|scope| {
        listed
            .iter()
            .map(|past| scope.spawn(|| said_in(context, project, &past.id)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|reading| reading.join().unwrap_or_default())
            .collect()
    });
    let mut said: Vec<(u64, String)> = said.into_iter().flatten().collect();
    said.sort_by_key(|(at, _)| *at);
    said.into_iter().map(|(_, prompt)| prompt).collect()
}

/// The prompts the conversation `id` holds, each with when it was sent.
fn said_in(context: &AgentContext, project: &Path, id: &str) -> Vec<(u64, String)> {
    let limit = format!("limit={PROMPTS}");
    let session = format!("sessionID={id}");
    let args = [
        "api",
        "session.message.list",
        super::STANDALONE,
        "--param",
        &session,
        "--param",
        "type=user",
        "--param",
        "order=desc",
        "--param",
        &limit,
    ]
    .map(String::from)
    .to_vec();
    let start = crate::launch_in(context, args, Vec::new());
    match super::cli::ask_blocking(start, project, super::cli::ASKED_FOR) {
        Some((Some(0), out)) => prompts(&out),
        _ => Vec::new(),
    }
}

/// The prompts the answer `out` of `session.message.list` holds, each with
/// when it was sent in milliseconds since the epoch, oldest first; the blank
/// are left out.
///
/// Source: `packages/protocol/src/groups/message.ts` and
/// `packages/schema/src/session-message.ts` in github.com/anomalyco/opencode.
fn prompts(out: &str) -> Vec<(u64, String)> {
    let Ok(answer) = serde_json::from_str::<Value>(out) else {
        return Vec::new();
    };
    let mut found: Vec<(u64, String)> = answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|message| message["type"] == "user")
        .filter_map(|message| {
            let text = message["text"].as_str().filter(|t| !t.trim().is_empty())?;
            Some((
                message["time"]["created"].as_u64().unwrap_or(0),
                text.into(),
            ))
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::Agent;

    fn at(secs: u64) -> Option<SystemTime> {
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
    }

    #[test]
    fn the_prompts_of_an_answer_are_the_user_s_oldest_first_without_the_blank() {
        let got = prompts(
            r#"{"data":[
                {"type":"user","id":"m3","text":"third","time":{"created":30}},
                {"type":"assistant","id":"m2b","time":{"created":25}},
                {"type":"user","id":"m2","text":"  \n","time":{"created":20}},
                {"type":"user","id":"m1","text":"first\nline two","time":{"created":10}},
                {"type":"user","id":"m0","time":{"created":5}},
                {"type":"synthetic","text":"not said","time":{"created":1}}
            ],"cursor":{}}"#,
        );
        assert_eq!(
            got,
            [
                (10, "first\nline two".to_string()),
                (30, "third".to_string())
            ]
        );
        assert!(prompts("not json").is_empty());
        assert!(prompts(r#"{"data":"x"}"#).is_empty());
    }

    #[test]
    fn the_database_is_in_the_login_s_own_data_folder_or_the_user_s() {
        let own = AgentContext {
            home: Some("/w/oc".into()),
            ..AgentContext::builtin(Agent::OpenCode)
        };
        assert_eq!(
            database(&own),
            [
                PathBuf::from("/w/oc/data/opencode/opencode.db-wal"),
                PathBuf::from("/w/oc/data/opencode/opencode.db")
            ]
        );
        let plain = database(&AgentContext::builtin(Agent::OpenCode));
        assert!(plain[1].ends_with("opencode/opencode.db"));
        assert!(!plain[1].starts_with("/w/oc"));
    }

    #[test]
    fn what_was_read_stands_while_the_database_is_unchanged_or_only_just_written() {
        let secs = Duration::from_secs;
        assert!(stands(&[None, at(1)], secs(60), &[None, at(1)]));
        assert!(!stands(&[None, at(1)], secs(60), &[None, at(2)]));
        assert!(stands(&[None, at(1)], secs(1), &[None, at(2)]));
        // A database that cannot be told by its time is read again.
        assert!(!stands(&[None, None], secs(60), &[None, None]));
    }

    /// An `opencode` that lists `sessions` and answers each conversation's
    /// prompts with the file of its id, noting what it was asked.
    fn stand_in(sessions: &str) -> (tempfile::TempDir, AgentContext, PathBuf) {
        let (dir, opencode) = crate::testing::program(
            "opencode",
            &format!(
                r#"echo "$*" >> "$0.asked"
case "$*" in
"api session.list "*) cat <<'EOF'
{sessions}
EOF
;;
"api session.message.list "*)
  id=$(echo "$*" | sed 's/.*sessionID=\([^ ]*\).*/\1/')
  cat "$0.$id" 2>/dev/null || exit 1 ;;
*) exit 1 ;;
esac"#
            ),
        );
        let mut context = AgentContext::builtin(Agent::OpenCode);
        context.launch.command = vec![opencode.display().to_string()];
        (dir, context, opencode)
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    fn the_prompts_of_the_projects_latest_conversations_are_read_in_the_order_sent() {
        let project = tempfile::tempdir().unwrap();
        let cwd = project.path().canonicalize().unwrap();
        let place = serde_json::to_string(&cwd).unwrap();
        let sessions = format!(
            r#"{{"data":[
            {{"id":"ses_old","time":{{"updated":10}},"location":{{"directory":{place}}}}},
            {{"id":"ses_new","time":{{"updated":20}},"location":{{"directory":{place}}}}},
            {{"id":"ses_sub","parentID":"ses_new","time":{{"updated":30}},"location":{{"directory":{place}}}}},
            {{"id":"ses_else","time":{{"updated":40}},"location":{{"directory":"/elsewhere"}}}}
        ]}}"#
        );
        let (_dir, context, opencode) = stand_in(&sessions);
        std::fs::write(
            opencode.with_extension("ses_old"),
            r#"{"data":[{"type":"user","text":"b","time":{"created":200}},{"type":"user","text":"a","time":{"created":100}}]}"#,
        )
        .unwrap();
        std::fs::write(
            opencode.with_extension("ses_new"),
            r#"{"data":[{"type":"user","text":"d","time":{"created":400}},{"type":"user","text":"c","time":{"created":300}}]}"#,
        )
        .unwrap();
        let got = ask(&context, Path::new("/"), &cwd);
        assert_eq!(got, ["a", "b", "c", "d"]);
        let asked = std::fs::read_to_string(opencode.with_extension("asked")).unwrap();
        assert!(asked.contains("api session.list --standalone"), "{asked}");
        assert!(
            asked.contains(
                "api session.message.list --standalone --param sessionID=ses_new --param type=user"
            ),
            "{asked}"
        );
        assert!(
            !asked.contains("ses_sub") && !asked.contains("ses_else"),
            "{asked}"
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    fn a_conversation_that_cannot_be_read_or_a_program_that_is_missing_leaves_nothing() {
        let project = tempfile::tempdir().unwrap();
        let cwd = project.path().canonicalize().unwrap();
        let place = serde_json::to_string(&cwd).unwrap();
        let sessions = format!(
            r#"{{"data":[{{"id":"ses_x","time":{{"updated":1}},"location":{{"directory":{place}}}}}]}}"#
        );
        let (_dir, context, _opencode) = stand_in(&sessions);
        assert!(ask(&context, Path::new("/"), &cwd).is_empty());
        let mut gone = AgentContext::builtin(Agent::OpenCode);
        gone.launch.command = vec!["/nonexistent/opencode".into()];
        assert!(ask(&gone, Path::new("/"), &cwd).is_empty());
    }

    #[test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    fn what_was_read_is_kept_for_the_project_while_the_database_stays() {
        let project = tempfile::tempdir().unwrap();
        let cwd = project.path().canonicalize().unwrap();
        let place = serde_json::to_string(&cwd).unwrap();
        let sessions = format!(
            r#"{{"data":[{{"id":"ses_x","time":{{"updated":1}},"location":{{"directory":{place}}}}}]}}"#
        );
        let (_dir, context, opencode) = stand_in(&sessions);
        let said = |text: &str| {
            std::fs::write(
                opencode.with_extension("ses_x"),
                format!(r#"{{"data":[{{"type":"user","text":"{text}","time":{{"created":1}}}}]}}"#),
            )
            .unwrap();
        };
        let read = |written| read_as(&context, Path::new("/"), &cwd, written);
        said("one");
        assert_eq!(read(vec![None, at(1)]), ["one"]);
        said("two");
        // Just read, and read long ago with the database as it was: kept.
        assert_eq!(read(vec![None, at(2)]), ["one"]);
        age(&context, &cwd);
        assert_eq!(read(vec![None, at(1)]), ["one"]);
        // Read long ago, and the database written since: read again.
        assert_eq!(read(vec![None, at(2)]), ["two"]);
    }

    /// Make what `read` kept for `context` and `project` look as old as a
    /// busy database waits for.
    fn age(context: &AgentContext, project: &Path) {
        let key = (context.home.clone(), project.to_path_buf());
        let mut kept = KEPT.lock().unwrap();
        let entry = kept.get_mut(&key).unwrap();
        entry.1 = Instant::now()
            .checked_sub(BUSY_FOR * 2)
            .unwrap_or_else(Instant::now);
    }
}
