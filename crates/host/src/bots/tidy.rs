//! Tidying a bot's memory: a session of the bot of its own, started in a
//! folder of its home, that the work host guards. The host starts one only
//! when the bot's Home Chat is not in a turn and no other tidy of the bot
//! runs, keeps the memory it replaced and what changed, and puts back a
//! soul the tidy changed.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tsumugi_model::bot::Bot;
use tsumugi_model::{Past, SessionId, State};

use super::Chat;
use crate::delegation::app::{root, with_store};
use crate::delegation::{Code, Error};
use crate::watch::Watched;

/// How many of the memories a tidy replaced a bot keeps.
const KEPT: usize = 10;
/// How long a tidy may run before the host ends it.
const LIMIT_MS: u64 = 90 * 60 * 1000;
/// How soon after its start a tidy that stands idle is taken to have done its
/// turn, rather than not to have begun it.
const BEGUN_MS: u64 = 20 * 1000;
/// How many conversations a tidy is told of.
const CONVERSATIONS: usize = 20;

/// The folder of a bot's home the tidy works from and the host keeps what it
/// replaced in.
fn folder(bot: &Bot) -> PathBuf {
    bot.home.join("tidy")
}

fn running_file(bot: &Bot) -> PathBuf {
    folder(bot).join("running.json")
}

fn last_file(bot: &Bot) -> PathBuf {
    folder(bot).join("last.json")
}

/// A tidy under way, as the host keeps it beside the bot's memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Running {
    /// The record of its session.
    pub(crate) session: String,
    /// Its terminal, in hex, once started.
    #[serde(default)]
    pub(crate) terminal: Option<String>,
    pub(crate) started_ms: u64,
    /// The soul as it was when the tidy began, to put back.
    soul: String,
}

/// How the last tidy of a bot ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Last {
    pub(crate) started_ms: u64,
    pub(crate) ended_ms: u64,
    /// Whether the memory is not what it was.
    pub(crate) changed: bool,
    /// Whether the soul had to be put back.
    pub(crate) soul_restored: bool,
}

/// What the tidy of a bot did to its files, as the user reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finished {
    pub(crate) last: Last,
    /// The lines the memory lost and gained, as a diff of it.
    pub(crate) diff: String,
}

/// The prompt a tidy starts from. `conversations` are those of the bot and of
/// the tasks it led that ended after its last tidy, newest first.
pub(crate) fn prompt(bot: &Bot, conversations: &[Past]) -> String {
    let mut told = format!(
        "{TITLE}: it is time to tidy the memory of {name}, which is you.\n\n\
         Keep what lasts, and nothing else:\n\
         1. Read your MEMORY.md and the files under memory/.\n\
         2. Take stock of what the conversations below taught you. Do not read them end to \
         end: search them for what matters, the decisions made, what the user prefers or \
         corrected, lessons, and facts about the project that will still hold.\n\
         3. Write MEMORY.md again: one fact per line, merging entries that say the same, \
         dropping what no longer holds or can be read from the code or the git history, and \
         writing a date as a date rather than as \"yesterday\". Keep it short, well under \
         {head} lines. Move detail that does not fit a line into memory/<topic>.md and point \
         to it from its line, and notes of work that has ended into memory/journal/.\n\
         4. Write nothing else: not SOUL.md, and nothing outside your home. Do not start \
         sessions or ask other bots. Your last line says in a few words what you changed.\n\n",
        name = bot.name,
        head = tsumugi_model::bot::MEMORY_HEAD,
    );
    if conversations.is_empty() {
        told.push_str(
            "No conversation has ended since your last tidy: work from the files you have.\n",
        );
        return told;
    }
    told.push_str("Conversations since your last tidy, newest first:\n");
    for past in conversations {
        let title: String = past
            .title
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect();
        match &past.log {
            Some(log) => told.push_str(&format!("- {title} ({})\n", log.display())),
            None => told.push_str(&format!("- {title} (no file to read)\n")),
        }
    }
    told
}

/// The title the prompt of a tidy starts with.
pub(crate) const TITLE: &str = "Memory tidy";

/// Why a tidy of `bot` cannot start now, if it cannot. `chat` is how its Home
/// Chat stands, none when none runs.
pub(crate) fn blocked(running: bool, chat: Option<&State>) -> Option<&'static str> {
    if running {
        return Some("A tidy of this bot runs already");
    }
    match chat {
        Some(State::Idle | State::Done | State::Failed) | None => None,
        Some(_) => Some("Its Home Chat is in the middle of a turn; tidy once the turn ends"),
    }
}

/// Keep the memory the tidy is about to replace, and the soul it must leave,
/// and note that the tidy begins with `session`.
pub(crate) fn begin(bot: &Bot, session: SessionId, now_ms: u64) -> std::io::Result<Running> {
    let dir = folder(bot);
    std::fs::create_dir_all(&dir)?;
    let memory = std::fs::read_to_string(bot.memory()).unwrap_or_default();
    std::fs::write(kept_memory(bot, now_ms), memory)?;
    prune(&dir)?;
    let running = Running {
        session: session.to_string(),
        terminal: None,
        started_ms: now_ms,
        soul: std::fs::read_to_string(bot.soul()).unwrap_or_default(),
    };
    write_json(&running_file(bot), &running)?;
    Ok(running)
}

fn kept_memory(bot: &Bot, started_ms: u64) -> PathBuf {
    folder(bot).join(format!("{started_ms}.MEMORY.md"))
}

fn kept_diff(bot: &Bot, started_ms: u64) -> PathBuf {
    folder(bot).join(format!("{started_ms}.diff"))
}

/// Remove the oldest of what the tidies kept beyond [`KEPT`] of them.
fn prune(dir: &Path) -> std::io::Result<()> {
    let mut starts: Vec<u64> = std::fs::read_dir(dir)?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".MEMORY.md")?.parse().ok()
        })
        .collect();
    starts.sort_unstable();
    let excess = starts.len().saturating_sub(KEPT);
    for start in &starts[..excess] {
        for name in [format!("{start}.MEMORY.md"), format!("{start}.diff")] {
            match std::fs::remove_file(dir.join(name)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    Ok(())
}

fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The tidy of `bot` under way, if one is noted.
pub(crate) fn running(bot: &Bot) -> Option<Running> {
    read_json(&running_file(bot))
}

/// How the last tidy of `bot` ended.
pub(crate) fn last(bot: &Bot) -> Option<Last> {
    read_json(&last_file(bot))
}

/// What the last tidy of `bot` changed, as a diff, if it changed anything.
pub(crate) fn last_diff(bot: &Bot) -> Option<String> {
    let last = last(bot)?;
    std::fs::read_to_string(kept_diff(bot, last.started_ms)).ok()
}

/// Settle the tidy of `bot` that has ended: put the soul back if it changed,
/// write what the memory lost and gained, and note how it ended.
pub(crate) fn finish(bot: &Bot, now_ms: u64) -> std::io::Result<Finished> {
    let running = running(bot).ok_or_else(|| std::io::Error::other("no tidy is noted"))?;
    let soul_restored = std::fs::read_to_string(bot.soul()).unwrap_or_default() != running.soul;
    if soul_restored {
        std::fs::write(bot.soul(), &running.soul)?;
    }
    let before = std::fs::read_to_string(kept_memory(bot, running.started_ms)).unwrap_or_default();
    let after = std::fs::read_to_string(bot.memory()).unwrap_or_default();
    let diff = diff(&before, &after);
    let changed = !diff.is_empty();
    if changed {
        std::fs::write(kept_diff(bot, running.started_ms), &diff)?;
    }
    let last = Last {
        started_ms: running.started_ms,
        ended_ms: now_ms,
        changed,
        soul_restored,
    };
    write_json(&last_file(bot), &last)?;
    std::fs::remove_file(running_file(bot))?;
    Ok(Finished { last, diff })
}

/// The lines `before` lost and `after` gained, each marked, and nothing
/// when they are the same.
pub(crate) fn diff(before: &str, after: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let mut out = String::new();
    for op in similar::capture_diff_slices(similar::Algorithm::Myers, &old, &new) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if tag == similar::DiffTag::Equal {
            continue;
        }
        for line in &old[old_range] {
            out.push_str(&format!("- {line}\n"));
        }
        for line in &new[new_range] {
            out.push_str(&format!("+ {line}\n"));
        }
    }
    out
}

/// Bots whose tidy the host follows to its end, found once from the homes and
/// kept from then on, so a tidy is looked for without reading every home each
/// time the sessions are.
static FOLLOWED: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

fn follow(id: &str) {
    if let Some(set) = FOLLOWED.lock().expect("the tidies' lock").as_mut() {
        set.insert(id.to_owned());
    }
}

/// Start a tidy of the bot of `id`, opened by `opener`: refused while the
/// bot's Home Chat is in a turn or another tidy of it runs. `chat` is how its
/// Home Chat stands among the sessions the tree shows.
pub(crate) async fn start(
    watched: &Watched,
    id: String,
    opener: Option<SessionId>,
) -> crate::delegation::Result<super::ChatSession> {
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _starting = STARTING.lock().await;
    let bot = super::known(id).await?;
    super::furnish(&bot).map_err(|e| {
        Error::new(
            Code::Refused,
            format!("cannot make {}: {e}", bot.home.display()),
        )
    })?;
    let records = with_store(&root(), |store| store.sessions()).await?;
    let shown = watched.host().work().tree().sessions().to_vec();
    let chat = match super::chat_for(&bot, &records, false) {
        Chat::Running(id) => shown
            .iter()
            .find(|s| s.delegation == Some(id))
            .map(|s| s.state.clone()),
        _ => None,
    };
    let noted = running(&bot).filter(|r| tidy_lives(&shown, r));
    if let Some(why) = blocked(noted.is_some(), chat.as_ref()) {
        return Err(Error::new(Code::Refused, why));
    }
    let conversations = conversations_of(&bot, last(&bot).map_or(0, |l| l.ended_ms)).await;
    let settings = crate::settings::current();
    let profile = bot
        .profile
        .as_deref()
        .map(str::parse::<tsumugi_model::profile::ProfileId>)
        .transpose()
        .map_err(|e| Error::new(Code::Invalid, e.to_string()))?;
    let context = crate::programs::starting(&settings, None, profile.as_ref())
        .map_err(|e| Error::new(Code::Refused, e))?;
    let dir = folder(&bot);
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::new(Code::Refused, format!("cannot make {}: {e}", dir.display())))?;
    if context.agent() == tsumugi_model::Agent::Claude
        && let Err(error) =
            tsumugi_agents::claude::places::trust(&context, &crate::paths::home(), &dir)
    {
        tracing::warn!(%error, dir = %dir.display(), "could not mark the tidy's folder trusted");
    }
    let session = SessionId::new();
    let now_ms = tsumugi_model::time::now_ms();
    begin(&bot, session, now_ms)
        .map_err(|e| Error::new(Code::Refused, format!("cannot keep the memory: {e}")))?;
    let request = crate::execution::StartRequest {
        agent: context.agent(),
        profile: Some(context.profile),
        model: bot.model.clone(),
        name: format!("Tidy {}", bot.name),
        name_given: true,
        prompt: prompt(&bot, &conversations),
        persona: Some(super::persona(&bot, true).await),
        writable: vec![bot.home.clone()],
        permissions: tsumugi_model::AgentPermissions::Default,
        env: crate::daemon::agent_env(),
        started_ms: now_ms,
        show: false,
        ..Default::default()
    };
    let daemon = crate::daemon::daemon();
    let program = crate::work_host::tsumugi_program();
    let root = root();
    let host = crate::starting::Host {
        daemon: &daemon,
        root: &root,
        program: &program,
    };
    let place = crate::starting::Place {
        dir,
        worktree: false,
        base: None,
    };
    let started = match crate::starting::start(host, &settings, opener, place, request).await {
        Ok(started) => started,
        Err(failure) => {
            let _ = std::fs::remove_file(running_file(&bot));
            return Err(Error::new(Code::Refused, failure.message));
        }
    };
    let noted = Running {
        session: started.recorded.id.to_string(),
        terminal: Some(crate::sessions::hex(started.terminal)),
        started_ms: now_ms,
        soul: running(&bot).map(|r| r.soul).unwrap_or_default(),
    };
    if let Err(error) = write_json(&running_file(&bot), &noted) {
        tracing::warn!(%error, "cannot note the tidy's session");
    }
    follow(&bot.id);
    watched.relist();
    Ok(super::ChatSession {
        id: started.recorded.id,
        code: started.recorded.code,
        name: started.name,
        terminal: Some(started.terminal),
    })
}

/// Whether the session of `running` is still there among `shown`.
fn tidy_lives(shown: &[tsumugi_model::Session], running: &Running) -> bool {
    shown.iter().any(|s| {
        s.delegation
            .is_some_and(|id| id.to_string() == running.session)
    })
}

/// The conversations of `bot` and of the tasks it led that were written to
/// after `since_ms`, newest first.
async fn conversations_of(bot: &Bot, since_ms: u64) -> Vec<Past> {
    let id = bot.id.clone();
    let dirs: Vec<PathBuf> = std::iter::once(bot.home.clone())
        .chain(
            with_store(&root(), |store| store.local_issues())
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|issue| issue.bot.as_deref() == Some(id.as_str()))
                .map(|issue| issue.dir),
        )
        .collect();
    crate::environment::spawn_blocking(move || {
        let (settings, home) = (crate::settings::current(), crate::paths::home());
        let logins = crate::programs::logins(&settings);
        let mut found: Vec<Past> = dirs
            .iter()
            .flat_map(|dir| {
                logins.iter().flat_map(|login| {
                    tsumugi_agents::adapter(login.agent()).past(login, &home, Some(dir))
                })
            })
            .filter(|past| past.at_ms > since_ms)
            .collect();
        found.sort_by(|a, b| b.at_ms.cmp(&a.at_ms));
        found.truncate(CONVERSATIONS);
        found
    })
    .await
    .unwrap_or_default()
}

/// Follow the tidies that run to their end: one whose session finished its
/// turn, ended, or ran too long is settled, its session ended, and the
/// outcome logged. `shown` is the sessions the tree shows.
pub(crate) async fn settle(shown: &[tsumugi_model::Session]) {
    let unknown = FOLLOWED.lock().expect("the tidies' lock").is_none();
    if unknown {
        let found = noted_tidies().await;
        FOLLOWED
            .lock()
            .expect("the tidies' lock")
            .get_or_insert(found);
    }
    let followed: Vec<String> = FOLLOWED
        .lock()
        .expect("the tidies' lock")
        .iter()
        .flatten()
        .cloned()
        .collect();
    for id in followed {
        let Ok(bot) = super::known(id.clone()).await else {
            forget(&id);
            continue;
        };
        let Some(noted) = running(&bot) else {
            forget(&id);
            continue;
        };
        let now_ms = tsumugi_model::time::now_ms();
        let age = now_ms.saturating_sub(noted.started_ms);
        let state = shown
            .iter()
            .find(|s| {
                s.delegation
                    .is_some_and(|id| id.to_string() == noted.session)
            })
            .map(|s| s.state.clone());
        let over = match state {
            Some(State::Idle | State::Done | State::Failed) => age > BEGUN_MS,
            Some(_) => age > LIMIT_MS,
            None => true,
        };
        if !over {
            continue;
        }
        if state.is_some()
            && let Some(terminal) = noted
                .terminal
                .as_deref()
                .and_then(|hex| u128::from_str_radix(hex, 16).ok())
            && let Err(error) = crate::daemon::daemon().end(terminal).await
        {
            tracing::warn!(%error, bot = %bot.name, "cannot end the tidy session");
        }
        if let Ok(session) = noted.session.parse::<SessionId>() {
            let _ = with_store(&root(), move |store| store.end(session)).await;
        }
        match finish(&bot, now_ms) {
            Ok(done) => tracing::info!(
                bot = %bot.name,
                changed = done.last.changed,
                soul_restored = done.last.soul_restored,
                "a memory tidy ended"
            ),
            Err(error) => tracing::warn!(%error, bot = %bot.name, "cannot settle a memory tidy"),
        }
        forget(&id);
    }
}

fn forget(id: &str) {
    if let Some(set) = FOLLOWED.lock().expect("the tidies' lock").as_mut() {
        set.remove(id);
    }
}

/// The bots with a tidy noted in their homes.
async fn noted_tidies() -> BTreeSet<String> {
    let projects = with_store(&root(), |store| store.projects())
        .await
        .unwrap_or_default();
    let mut found = BTreeSet::new();
    for mut project in projects {
        super::homed(&mut project, &crate::projects::projects_root());
        for bot in &project.bots {
            if running(bot).is_some() {
                found.insert(bot.id.clone());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(home: &Path) -> Bot {
        Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            profile: None,
            model: None,
            home: home.to_path_buf(),
        }
    }

    fn past(title: &str, log: Option<&str>) -> Past {
        Past {
            agent: tsumugi_model::Agent::Claude,
            home: None,
            profile: "claude".parse().unwrap(),
            profile_name: String::new(),
            id: "c1".into(),
            cwd: "/home".into(),
            title: title.into(),
            at_ms: 10,
            log: log.map(PathBuf::from),
            command: String::new(),
        }
    }

    #[test]
    fn a_tidy_is_told_what_to_keep_what_to_leave_and_the_conversations_to_search() {
        let told = prompt(
            &bot(Path::new("/h")),
            &[
                past("Fix the release\nmore", Some("/logs/a.jsonl")),
                past("Chat", None),
            ],
        );
        for said in [
            TITLE,
            "one fact per line",
            "memory/<topic>.md",
            "memory/journal/",
            "not SOUL.md",
            "Do not start sessions",
            "- Fix the release (/logs/a.jsonl)",
            "- Chat (no file to read)",
        ] {
            assert!(told.contains(said), "{said} in {told}");
        }
        assert!(!told.contains("more"), "a title is its first line: {told}");
        assert!(prompt(&bot(Path::new("/h")), &[]).contains("No conversation has ended"));
    }

    #[test]
    fn a_tidy_waits_for_its_bot_to_finish_a_turn_and_for_another_tidy_to_end() {
        assert_eq!(blocked(false, None), None);
        assert_eq!(blocked(false, Some(&State::Idle)), None);
        assert_eq!(blocked(false, Some(&State::Done)), None);
        assert!(blocked(false, Some(&State::Working)).is_some());
        assert!(blocked(false, Some(&State::Awaiting)).is_some());
        assert!(blocked(true, None).is_some());
    }

    #[test]
    fn a_tidy_keeps_the_memory_it_replaces_and_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.soul(), "Be terse.").unwrap();
        std::fs::write(bot.memory(), "a\nb\nc\n").unwrap();
        let session = SessionId::new();
        begin(&bot, session, 100).unwrap();
        std::fs::write(bot.memory(), "a\nc\nd\n").unwrap();
        let done = finish(&bot, 200).unwrap();
        assert!(done.last.changed && !done.last.soul_restored);
        assert_eq!(done.diff, "- b\n+ d\n");
        assert_eq!(
            std::fs::read_to_string(kept_memory(&bot, 100)).unwrap(),
            "a\nb\nc\n"
        );
        assert_eq!(last_diff(&bot).as_deref(), Some("- b\n+ d\n"));
        assert!(running(&bot).is_none(), "the tidy is over");
        assert_eq!(last(&bot).unwrap().ended_ms, 200);
    }

    #[test]
    fn a_tidy_that_changed_the_soul_has_it_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.soul(), "Be terse.").unwrap();
        std::fs::write(bot.memory(), "a\n").unwrap();
        begin(&bot, SessionId::new(), 1).unwrap();
        std::fs::write(bot.soul(), "Be chatty.").unwrap();
        let done = finish(&bot, 2).unwrap();
        assert!(done.last.soul_restored && !done.last.changed);
        assert_eq!(std::fs::read_to_string(bot.soul()).unwrap(), "Be terse.");
        assert_eq!(last_diff(&bot), None, "nothing changed in the memory");
    }

    #[test]
    fn only_the_latest_tidies_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.memory(), "a\n").unwrap();
        for n in 1..=(KEPT as u64 + 3) {
            begin(&bot, SessionId::new(), n).unwrap();
            std::fs::write(bot.memory(), format!("a\n{n}\n")).unwrap();
            finish(&bot, n + 1000).unwrap();
        }
        let kept = |n: u64| kept_memory(&bot, n).exists();
        assert!(!kept(1) && !kept(3) && kept(4) && kept(KEPT as u64 + 3));
        assert!(!kept_diff(&bot, 1).exists());
    }
}
