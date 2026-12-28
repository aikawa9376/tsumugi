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
use tsumugi_model::{Past, ScheduleRun, SessionId, State};

use crate::delegation::app::{root, with_store};
use crate::delegation::{Code, Error};
use crate::usage_guard::{Review, Verdict};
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
pub(super) fn folder(bot: &Bot) -> PathBuf {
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
    #[serde(default)]
    scheduled: Option<(String, ScheduleRun)>,
    #[serde(default)]
    end_chat: bool,
    /// The soul as it was when the tidy began, to put back.
    soul: String,
}

impl Running {
    fn switch(&self, bot: &Bot, completed: bool) -> Option<super::chat::Switch> {
        use super::chat::Switch;
        if !completed {
            None
        } else if self.end_chat {
            Some(Switch::End {
                started_ms: self.started_ms,
            })
        } else {
            super::chat::after_tidy(bot).then_some(Switch::Reopen)
        }
    }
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
    /// When the bot was switched to a new Home Chat after the tidy, or when
    /// its next one was made new where none ran.
    #[serde(default)]
    pub(crate) chat_switched_ms: Option<u64>,
    #[serde(default)]
    pub(crate) chat_ended: bool,
    /// Whether the Home Chat was left alone to preserve work, a reply or input.
    #[serde(default)]
    pub(crate) chat_left: bool,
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

/// Whether the bot can be tidied now, given its running Home Chat and the
/// sessions shown by the tree.
pub(crate) fn free(bot: &Bot, chat: Option<SessionId>, shown: &[tsumugi_model::Session]) -> bool {
    why_not(bot, chat, shown).is_none()
}

fn why_not(
    bot: &Bot,
    chat: Option<SessionId>,
    shown: &[tsumugi_model::Session],
) -> Option<&'static str> {
    let chat = chat.and_then(|id| {
        shown
            .iter()
            .find(|s| s.delegation == Some(id))
            .map(|s| &s.state)
    });
    blocked(running(bot).is_some(), chat)
}

/// Keep the memory the tidy is about to replace, and the soul it must leave,
/// and note that the tidy begins with `session`.
pub(crate) fn begin(
    bot: &Bot,
    session: SessionId,
    now_ms: u64,
    end_chat: bool,
) -> std::io::Result<Running> {
    let dir = folder(bot);
    std::fs::create_dir_all(&dir)?;
    let memory = std::fs::read_to_string(bot.memory()).unwrap_or_default();
    std::fs::write(kept_memory(bot, now_ms), memory)?;
    prune(&dir)?;
    let running = Running {
        session: session.to_string(),
        terminal: None,
        scheduled: None,
        end_chat,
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

/// Whether a tidy whose session stood as `state` when it was settled ended
/// well: its turn ended, rather than the session being stopped or gone, or
/// the tidy running past its time.
pub(crate) fn ended_well(state: Option<&State>) -> bool {
    matches!(state, Some(State::Idle | State::Done))
}

/// Note in the record of the last tidy of `bot` what became of its Home Chat.
pub(crate) fn note_chat(
    bot: &Bot,
    outcome: super::chat::Outcome,
    now_ms: u64,
) -> std::io::Result<()> {
    use super::chat::Outcome;
    let Some(mut last) = last(bot) else {
        return Ok(());
    };
    match outcome {
        Outcome::Switched | Outcome::Marked => last.chat_switched_ms = Some(now_ms),
        Outcome::Ended => last.chat_ended = true,
        Outcome::Left => last.chat_left = true,
        Outcome::Gone => {}
    }
    write_json(&last_file(bot), &last)
}

/// What the last tidy of `bot` changed, as a diff, if it changed anything.
pub(crate) fn last_diff(bot: &Bot) -> Option<String> {
    let last = last(bot)?;
    std::fs::read_to_string(kept_diff(bot, last.started_ms)).ok()
}

/// How the memory of `bot` is tidied, as the window shows it.
pub(crate) fn read(
    store: &crate::delegation::store::Store,
    bot: &Bot,
) -> crate::delegation::Result<tsumugi_protocol::BotTidy> {
    Ok(tsumugi_protocol::BotTidy {
        nightly: store
            .tidy_schedules(&bot.id)?
            .iter()
            .any(|schedule| schedule.enabled),
        new_chat: super::chat::after_tidy(bot),
        running: running(bot).is_some(),
        last: last(bot).map(|last| tsumugi_protocol::BotTidyLast {
            started_ms: last.started_ms,
            ended_ms: last.ended_ms,
            changed: last.changed,
            soul_restored: last.soul_restored,
            chat_switched_ms: last.chat_switched_ms,
            chat_left: last.chat_left,
            chat_ended: last.chat_ended,
        }),
        diff: last_diff(bot).unwrap_or_default(),
    })
}

/// Settle the tidy of `bot` that has ended: put the soul back if it changed,
/// write what the memory lost and gained, and note how it ended.
fn conclude(bot: &Bot, now_ms: u64, completed: bool) -> std::io::Result<Finished> {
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
        chat_switched_ms: None,
        chat_left: false,
        chat_ended: false,
    };
    let path = if completed {
        last_file(bot)
    } else {
        folder(bot).join("interrupted.json")
    };
    write_json(&path, &last)?;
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

/// The nightly cadence a bot is tidied on: once each night, at a minute
/// between 03:00 and 08:00 that its id picks, so that the bots of a project do
/// not all start at once.
pub(crate) fn nightly(bot_id: &str) -> tsumugi_model::Cadence {
    let spread = bot_id.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    let minute_of_day = 3 * 60 + spread % (5 * 60);
    tsumugi_model::Cadence::Daily {
        hour: (minute_of_day / 60) as u8,
        minute: (minute_of_day % 60) as u8,
    }
}

/// How long after its time a nightly tidy may still start, so that it is
/// still a night's work when the host was asleep at the time.
const NIGHT_GRACE_MINUTES: u32 = 12 * 60;

/// Give `bot` its nightly tidy, enabled, the first time it is seen: a bot
/// whose home notes that it was scheduled once is left as the user has it,
/// so a schedule the user paused or deleted does not come back. Says whether
/// a schedule was made.
pub(crate) fn schedule_nightly(
    store: &mut crate::delegation::store::Store,
    bot: &Bot,
    now_ms: u64,
) -> crate::delegation::Result<bool> {
    let marker = folder(bot).join("scheduled");
    // Old hosts wrote an empty marker. Stamp it once so an explicit
    // change back to four hours survives the next restart.
    if std::fs::read(&marker).is_ok_and(|bytes| bytes.is_empty()) {
        for schedule in store.tidy_schedules(&bot.id)? {
            if schedule.grace_minutes == 240
                && schedule.cadence == nightly(&bot.id)
                && schedule.prompt.starts_with("Tidy the memory of ")
            {
                store.edit_schedule(
                    &schedule.id,
                    tsumugi_model::ScheduleEdit {
                        grace_minutes: Some(NIGHT_GRACE_MINUTES),
                        ..Default::default()
                    },
                    now_ms,
                )?;
            }
        }
        if let Err(error) = std::fs::write(&marker, "12h") {
            tracing::warn!(%error, "cannot mark the nightly tidy upgrade");
        }
        return Ok(false);
    }
    if marker.exists() || !store.tidy_schedules(&bot.id)?.is_empty() {
        return Ok(false);
    }
    make_schedule(store, bot, now_ms)?;
    let marked = std::fs::create_dir_all(folder(bot)).and_then(|()| std::fs::write(&marker, "12h"));
    if let Err(error) = marked {
        tracing::warn!(%error, bot = %bot.name, "cannot note that the bot's tidy was scheduled");
    }
    Ok(true)
}

/// Turn the nightly tidy of `bot` on or off: its schedule is enabled or
/// paused, and made when it is turned on and none is left.
pub(crate) fn set_nightly(
    store: &mut crate::delegation::store::Store,
    bot: &Bot,
    on: bool,
    now_ms: u64,
) -> crate::delegation::Result<()> {
    let schedules = store.tidy_schedules(&bot.id)?;
    if schedules.is_empty() && on {
        make_schedule(store, bot, now_ms)?;
    }
    for schedule in schedules {
        if schedule.enabled != on {
            store.set_schedule_enabled(&schedule.id, on, now_ms)?;
        }
    }
    Ok(())
}

fn make_schedule(
    store: &mut crate::delegation::store::Store,
    bot: &Bot,
    now_ms: u64,
) -> crate::delegation::Result<()> {
    let new = tsumugi_model::NewSchedule {
        id: SessionId::new().to_string(),
        name: format!("Tidy {}", bot.name),
        prompt: format!("Tidy the memory of {}", bot.name),
        dir: bot.home.clone(),
        profile: None,
        timezone: crate::schedule_time::system_zone(),
        cadence: nightly(&bot.id),
        target: tsumugi_model::ScheduleTarget::Tidy {
            bot: bot.id.clone(),
        },
        grace_minutes: NIGHT_GRACE_MINUTES,
    };
    let id = new.id.clone();
    store.add_schedule(new)?;
    store.set_schedule_enabled(&id, true, now_ms)
}

/// Give every bot of every project its nightly tidy, once each.
async fn schedule_all() {
    let projects = with_store(&root(), |store| store.projects())
        .await
        .unwrap_or_default();
    let root_dir = crate::projects::projects_root();
    for mut project in projects {
        super::homed(&mut project, &root_dir);
        for bot in project.bots {
            let now_ms = tsumugi_model::time::now_ms();
            let made = with_store(&root(), move |store| {
                schedule_nightly(store, &bot, now_ms).map(|made| (made, bot))
            })
            .await;
            match made {
                Ok((true, bot)) => {
                    tracing::info!(bot = %bot.name, "scheduled the bot's nightly tidy")
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "cannot schedule a bot's nightly tidy"),
            }
        }
    }
}

/// What an attempt to start a tidy came to.
pub(crate) enum Tried {
    Started(super::ChatSession),
    /// A busy bot can be retried.
    Busy(&'static str),
    /// A tidy that came due has no conversation to take in.
    NothingNew,
}

/// Whether the tick due at `due_ms` was asked for by hand: a time of a cadence
/// is a whole minute, and `run` holds the moment it was asked.
pub(crate) fn by_hand(due_ms: u64) -> bool {
    !due_ms.is_multiple_of(60_000)
}

fn nothing_to_take_in(scheduled: Option<&ScheduleRun>, conversations: &[Past]) -> bool {
    scheduled.is_some_and(|run| !by_hand(run.due_ms)) && conversations.is_empty()
}

fn profile_of(bot: &Bot) -> crate::delegation::Result<Option<tsumugi_model::profile::ProfileId>> {
    bot.profile
        .as_deref()
        .map(str::parse::<tsumugi_model::profile::ProfileId>)
        .transpose()
        .map_err(|e| Error::new(Code::Invalid, e.to_string()))
}

/// What the usage guard makes of a tidy of `bot` that nobody asked for now.
/// One whose profile cannot start goes on, to fail where that is said.
pub(crate) async fn usage_verdict(watched: &Watched, bot: &Bot) -> Verdict {
    let settings = crate::settings::current();
    let Ok(profile) = profile_of(bot) else {
        return Verdict::Go;
    };
    let Ok(context) = crate::programs::starting(&settings, None, profile.as_ref()) else {
        return Verdict::Go;
    };
    let settings = crate::usage_guard::unattended(&settings);
    Review::new(watched, &root(), &settings)
        .verdict((&context.profile, bot.model.as_deref()), None, |_| false)
        .await
}

/// Start a tidy of the bot of `id`, opened by `opener`: refused while the
/// bot's Home Chat is in a turn or another tidy of it runs.
pub(crate) async fn start(
    watched: &Watched,
    id: String,
    opener: Option<SessionId>,
    end_chat: bool,
) -> crate::delegation::Result<super::ChatSession> {
    match try_start(watched, id, opener, None, end_chat).await? {
        Tried::Started(chat) => Ok(chat),
        Tried::Busy(why) => Err(Error::new(Code::Refused, why)),
        Tried::NothingNew => Err(Error::new(Code::Refused, "There is nothing new to tidy")),
    }
}

/// Errors end the scheduled run.
pub(crate) async fn try_start(
    watched: &Watched,
    id: String,
    opener: Option<SessionId>,
    scheduled: Option<(String, ScheduleRun)>,
    end_chat: bool,
) -> crate::delegation::Result<Tried> {
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _starting = STARTING.lock().await;
    let bot = super::known(id).await?;
    super::furnish(&bot).map_err(|e| {
        Error::new(
            Code::Refused,
            format!("cannot make {}: {e}", bot.home.display()),
        )
    })?;
    let home = bot.home.clone();
    let chat = with_store(&root(), move |store| {
        Ok(store.running_session_dirs()?.first_at(&home))
    })
    .await?;
    let shown = watched.host().work().tree().sessions().to_vec();
    if let Some(why) = why_not(&bot, chat, &shown) {
        return Ok(Tried::Busy(why));
    }
    // A switch of the Home Chat closes the old one, which may write to its
    // conversation once more.
    let since = last(&bot).map_or(0, |l| l.ended_ms.max(l.chat_switched_ms.unwrap_or(0)));
    let conversations = conversations_of(&bot, since).await;
    if nothing_to_take_in(scheduled.as_ref().map(|(_, run)| run), &conversations) {
        return Ok(Tried::NothingNew);
    }
    let settings = crate::settings::current();
    let profile = profile_of(&bot)?;
    let context = crate::programs::starting(&settings, None, profile.as_ref())
        .map_err(|e| Error::new(Code::Refused, e))?;
    let dir = folder(&bot);
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::new(Code::Refused, format!("cannot make {}: {e}", dir.display())))?;
    let session = SessionId::new();
    let now_ms = tsumugi_model::time::now_ms();
    let initial = begin(&bot, session, now_ms, end_chat)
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
        scheduled,
        session: started.recorded.id.to_string(),
        terminal: Some(crate::sessions::hex(started.terminal)),
        ..initial
    };
    if let Err(error) = write_json(&running_file(&bot), &noted) {
        tracing::warn!(%error, "cannot note the tidy's session");
    }
    follow(&bot.id);
    watched.relist();
    Ok(Tried::Started(super::ChatSession {
        id: started.recorded.id,
        code: started.recorded.code,
        name: started.name,
        terminal: Some(started.terminal),
    }))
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
        found.sort_by_key(|past| std::cmp::Reverse(past.at_ms));
        found.truncate(CONVERSATIONS);
        found
    })
    .await
    .unwrap_or_default()
}

fn retry_interrupted(
    store: &mut crate::delegation::store::Store,
    bot: &str,
    id: &str,
    run: &ScheduleRun,
    now_ms: u64,
) -> crate::delegation::Result<()> {
    if store.tidy_schedules(bot)?.iter().any(|s| {
        s.id == id
            && s.enabled
            && now_ms.saturating_sub(run.due_ms) <= u64::from(s.grace_minutes) * 60_000
    }) {
        store.hold_tidy(id, run)?;
    }
    Ok(())
}

/// Whether a scheduled tidy that was settled as `completed` or not is to be
/// tried again: one whose session is gone was interrupted, and one that came
/// due and stopped while its account is `short` waits for the usage to return.
fn tries_again(completed: bool, state: Option<&State>, run: &ScheduleRun, short: bool) -> bool {
    !completed && (state.is_none() || short && !by_hand(run.due_ms))
}

async fn stop_if_over<F: std::future::Future<Output = bool>>(
    noted: &Running,
    state: Option<&State>,
    now_ms: u64,
    stop: impl FnOnce(u128) -> F,
) -> Option<bool> {
    let age = now_ms.saturating_sub(noted.started_ms);
    let over = match state {
        Some(State::Idle | State::Done | State::Failed) => age > BEGUN_MS,
        Some(_) => age > LIMIT_MS,
        None => true,
    };
    if !over {
        return None;
    }
    if let Some(terminal) = noted
        .terminal
        .as_deref()
        .and_then(|hex| u128::from_str_radix(hex, 16).ok())
        && !stop(terminal).await
    {
        return None;
    }
    Some(ended_well(state))
}

/// Follow the tidies that run to their end: one whose session finished its
/// turn, ended, or ran too long is settled, its session ended, and the
/// outcome logged. `shown` is the sessions the tree shows.
pub(crate) async fn settle(watched: &Watched, shown: &[tsumugi_model::Session]) {
    let unknown = FOLLOWED.lock().expect("the tidies' lock").is_none();
    if unknown {
        schedule_all().await;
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
        let state = shown
            .iter()
            .find(|s| {
                s.delegation
                    .is_some_and(|id| id.to_string() == noted.session)
            })
            .map(|s| s.state.clone());
        let Some(completed) = stop_if_over(&noted, state.as_ref(), now_ms, |terminal| async move {
            let daemon = crate::daemon::daemon();
            if let Err(error) = daemon.end(terminal).await {
                tracing::warn!(%error, terminal = %terminal, "cannot end the tidy session");
                return daemon
                    .sessions()
                    .await
                    .is_ok_and(|sessions| !sessions.iter().any(|s| s.id == terminal && !s.exited));
            }
            true
        })
        .await
        else {
            continue;
        };
        let switch = noted.switch(&bot, completed);
        let short = !completed
            && noted.scheduled.is_some()
            && matches!(usage_verdict(watched, &bot).await, Verdict::Hold { .. });
        if let Ok(session) = noted.session.parse::<SessionId>() {
            let bot_id = bot.id.clone();
            if let Err(error) = with_store(&root(), move |store| {
                if store.session(session)?.is_some() {
                    store.end(session)?;
                    store.let_go(session)?;
                }
                if let Some((schedule, run)) = noted.scheduled
                    && tries_again(completed, state.as_ref(), &run, short)
                {
                    retry_interrupted(store, &bot_id, &schedule, &run, now_ms)?;
                }
                Ok(())
            })
            .await
            {
                tracing::warn!(%error, "cannot retire the tidy session");
                continue;
            }
        }
        match conclude(&bot, now_ms, completed) {
            Ok(done) => {
                tracing::info!(
                    bot = %bot.name,
                    completed,
                    changed = done.last.changed,
                    soul_restored = done.last.soul_restored,
                    "a memory tidy ended"
                );
                if let Some(how) = switch {
                    switch_chat(watched, &bot, shown, now_ms, how).await;
                }
            }
            Err(error) => {
                tracing::warn!(%error, bot = %bot.name, "cannot settle a memory tidy");
                continue;
            }
        }
        forget(&id);
    }
}

/// Record what happened to the Home Chat after a successful tidy.
async fn switch_chat(
    watched: &Watched,
    bot: &Bot,
    shown: &[tsumugi_model::Session],
    now_ms: u64,
    how: super::chat::Switch,
) {
    match super::chat::switch(watched, bot, shown, how).await {
        Ok(outcome) => {
            tracing::info!(bot = %bot.name, ?outcome, "settled a Home Chat after a tidy");
            // Timed after the switch, which closed the old Home Chat.
            let switched_ms = now_ms.max(tsumugi_model::time::now_ms());
            if let Err(error) = note_chat(bot, outcome, switched_ms) {
                tracing::warn!(%error, bot = %bot.name, "cannot note what became of the Home Chat");
            }
        }
        Err(error) => {
            tracing::warn!(error = %error.message, bot = %bot.name, "cannot switch a Home Chat after a tidy")
        }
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
            effort: None,
            role: None,
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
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

    fn due(due_ms: u64) -> ScheduleRun {
        ScheduleRun {
            due_ms,
            at_ms: due_ms,
            outcome: tsumugi_model::RunOutcome::Delivered,
            issue: None,
            note: None,
        }
    }

    #[test]
    fn a_scheduled_tidy_with_nothing_new_opens_no_session_and_says_so_on_its_run() {
        let new = [past("Chat", None)];
        assert!(nothing_to_take_in(Some(&due(60_000)), &[]));
        assert!(!nothing_to_take_in(Some(&due(60_000)), &new));
        // One started by hand starts whatever is new.
        assert!(!nothing_to_take_in(Some(&due(60_001)), &[]));
        assert!(!nothing_to_take_in(None, &[]));
    }

    #[test]
    fn a_tidy_asked_for_by_hand_is_told_from_one_that_came_due() {
        let cadence = nightly("b1");
        let came_due = crate::schedule_time::next_after("UTC", &cadence, 1_234_567).unwrap();
        assert!(!by_hand(came_due));
        assert!(by_hand(came_due + 4_321));
    }

    #[test]
    fn a_tidy_that_stopped_while_its_account_was_short_is_tried_again_and_no_other_failure_is() {
        let (run, failed) = (due(60_000), Some(&State::Failed));
        assert!(tries_again(false, failed, &run, true));
        assert!(!tries_again(false, failed, &run, false));
        assert!(!tries_again(true, Some(&State::Idle), &run, true));
        assert!(tries_again(false, None, &run, false), "interrupted");
        // By hand it would start at once again, short or not.
        assert!(!tries_again(false, failed, &due(60_001), true));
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
    fn a_bot_is_free_to_tidy_unless_its_home_chat_works_or_a_tidy_runs() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        let chat = SessionId::new();
        let shown = |state| {
            tsumugi_model::testing::session("chat")
                .delegation(chat)
                .state(state)
                .build()
        };
        assert!(free(&bot, None, &[]), "no Home Chat runs");
        assert!(free(&bot, Some(chat), &[shown(State::Idle)]));
        assert!(!free(&bot, Some(chat), &[shown(State::Working)]));
        assert!(!free(&bot, Some(chat), &[shown(State::Awaiting)]));
        // A tidy that runs is a session the tree shows.
        std::fs::write(bot.memory(), "a\n").unwrap();
        let tidy = begin(&bot, SessionId::new(), 5, false).unwrap();
        let mut ticking = tsumugi_model::testing::session("tidy").build();
        ticking.delegation = Some(tidy.session.parse().unwrap());
        assert!(!free(&bot, None, &[ticking]), "another tidy runs");
        assert!(!free(&bot, None, &[]), "settle still owns the terminal");
    }

    #[tokio::test]
    async fn a_missing_tidy_stops_its_terminal_and_keeps_the_previous_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        begin(&bot, SessionId::new(), 1, false).unwrap();
        conclude(&bot, 2, true).unwrap();
        let mut noted = begin(&bot, SessionId::new(), 3, false).unwrap();
        noted.terminal = Some("ff".into());
        assert_eq!(
            stop_if_over(&noted, None, 4, |_| std::future::ready(false)).await,
            None,
            "keep following a terminal that may still run"
        );
        let mut stopped = None;
        assert_eq!(
            stop_if_over(&noted, None, 4, |id| {
                stopped = Some(id);
                std::future::ready(true)
            })
            .await,
            Some(false)
        );
        assert_eq!(stopped, Some(255));
        conclude(&bot, 4, false).unwrap();
        assert_eq!(last(&bot).unwrap().ended_ms, 2);
        assert!(folder(&bot).join("interrupted.json").exists());
        assert!(running(&bot).is_none());
    }

    #[test]
    fn a_tidy_keeps_the_memory_it_replaces_and_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.soul(), "Be terse.").unwrap();
        std::fs::write(bot.memory(), "a\nb\nc\n").unwrap();
        let session = SessionId::new();
        begin(&bot, session, 100, false).unwrap();
        std::fs::write(bot.memory(), "a\nc\nd\n").unwrap();
        let done = conclude(&bot, 200, true).unwrap();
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
    fn only_a_tidy_whose_turn_ended_ended_well() {
        assert!(ended_well(Some(&State::Idle)));
        assert!(ended_well(Some(&State::Done)));
        assert!(!ended_well(Some(&State::Failed)), "it failed");
        assert!(!ended_well(Some(&State::Working)), "it ran too long");
        assert!(!ended_well(None), "it was stopped or is gone");
    }

    #[test]
    fn tidy_and_end_survives_a_restart_and_only_acts_after_success() {
        use crate::bots::chat::Switch;
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        crate::bots::chat::set_after_tidy(&bot, false).unwrap();
        begin(&bot, SessionId::new(), 10, true).unwrap();
        let noted = running(&bot).unwrap();
        assert_eq!(
            noted.switch(&bot, true),
            Some(Switch::End { started_ms: 10 })
        );
        assert_eq!(noted.switch(&bot, false), None);
        let mut old = serde_json::to_value(noted).unwrap();
        old.as_object_mut().unwrap().remove("end_chat");
        write_json(&running_file(&bot), &old).unwrap();
        let noted = running(&bot).unwrap();
        assert_eq!(noted.switch(&bot, true), None);
        crate::bots::chat::set_after_tidy(&bot, true).unwrap();
        assert_eq!(noted.switch(&bot, true), Some(Switch::Reopen));
    }

    #[test]
    fn the_record_of_a_tidy_keeps_what_became_of_the_home_chat() {
        use crate::bots::chat::Outcome;
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.memory(), "a\n").unwrap();
        note_chat(&bot, Outcome::Switched, 5).unwrap();
        assert!(last(&bot).is_none(), "no tidy has ended yet");
        begin(&bot, SessionId::new(), 10, false).unwrap();
        conclude(&bot, 20, true).unwrap();
        let before = last(&bot).unwrap();
        assert_eq!((before.chat_switched_ms, before.chat_left), (None, false));
        note_chat(&bot, Outcome::Ended, 25).unwrap();
        assert!(last(&bot).unwrap().chat_ended);
        note_chat(&bot, Outcome::Left, 30).unwrap();
        assert!(last(&bot).unwrap().chat_left);
        note_chat(&bot, Outcome::Switched, 40).unwrap();
        let after = last(&bot).unwrap();
        assert_eq!(after.chat_switched_ms, Some(40));
        assert_eq!((after.started_ms, after.ended_ms), (10, 20));
        // A record written before the switch existed is read as left alone.
        std::fs::write(
            last_file(&bot),
            r#"{"started_ms":1,"ended_ms":2,"changed":true,"soul_restored":false}"#,
        )
        .unwrap();
        let old = last(&bot).unwrap();
        assert_eq!((old.chat_switched_ms, old.chat_left), (None, false));
    }

    #[test]
    fn a_tidy_that_changed_the_soul_has_it_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.soul(), "Be terse.").unwrap();
        std::fs::write(bot.memory(), "a\n").unwrap();
        begin(&bot, SessionId::new(), 1, false).unwrap();
        std::fs::write(bot.soul(), "Be chatty.").unwrap();
        let done = conclude(&bot, 2, true).unwrap();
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
            begin(&bot, SessionId::new(), n, false).unwrap();
            std::fs::write(bot.memory(), format!("a\n{n}\n")).unwrap();
            conclude(&bot, n + 1000, true).unwrap();
        }
        let kept = |n: u64| kept_memory(&bot, n).exists();
        assert!(!kept(1) && !kept(3) && kept(4) && kept(KEPT as u64 + 3));
        assert!(!kept_diff(&bot, 1).exists());
    }

    #[test]
    fn a_bot_is_tidied_nightly_between_three_and_eight_at_a_minute_its_id_picks() {
        let mut minutes = std::collections::BTreeSet::new();
        for id in ["a", "b1", "019ab7c2-1111", "019ab7c2-2222", "zzzz"] {
            let tsumugi_model::Cadence::Daily { hour, minute } = nightly(id) else {
                panic!("a nightly tidy is daily");
            };
            assert!((3..8).contains(&hour), "{id} at {hour}:{minute}");
            assert_eq!(nightly(id), nightly(id), "the same bot gets the same time");
            minutes.insert(u32::from(hour) * 60 + u32::from(minute));
        }
        assert!(minutes.len() > 1, "bots are spread over the night");
    }

    #[test]
    fn the_nightly_tidy_is_turned_off_and_on_without_a_second_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let mut store =
            crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
        let bot = bot(dir.path());
        schedule_nightly(&mut store, &bot, 1).unwrap();
        set_nightly(&mut store, &bot, false, 2).unwrap();
        assert!(!store.tidy_schedules("b1").unwrap()[0].enabled);
        set_nightly(&mut store, &bot, true, 3).unwrap();
        let schedules = store.tidy_schedules("b1").unwrap();
        assert!(schedules.len() == 1 && schedules[0].enabled);
        // Turned on after the user deleted its schedule, it is made again.
        store.delete_schedule(&schedules[0].id).unwrap();
        set_nightly(&mut store, &bot, true, 4).unwrap();
        assert_eq!(store.tidy_schedules("b1").unwrap().len(), 1);
    }

    #[test]
    fn the_tidy_of_a_bot_is_read_as_nightly_running_and_how_the_last_ended() {
        let dir = tempfile::tempdir().unwrap();
        let mut store =
            crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
        let bot = bot(dir.path());
        let before = read(&store, &bot).unwrap();
        assert_eq!(
            (before.nightly, before.running, before.last),
            (false, false, None)
        );
        assert!(before.new_chat, "the switch after a tidy is on by default");
        crate::bots::chat::set_after_tidy(&bot, false).unwrap();
        assert!(!read(&store, &bot).unwrap().new_chat);
        crate::bots::chat::set_after_tidy(&bot, true).unwrap();
        schedule_nightly(&mut store, &bot, 1).unwrap();
        assert!(read(&store, &bot).unwrap().nightly);
        set_nightly(&mut store, &bot, false, 2).unwrap();
        assert!(!read(&store, &bot).unwrap().nightly);
        begin(&bot, SessionId::new(), 10, false).unwrap();
        assert!(read(&store, &bot).unwrap().running);
        std::fs::write(bot.memory(), "changed\n").unwrap();
        conclude(&bot, 20, true).unwrap();
        let after = read(&store, &bot).unwrap();
        assert!(!after.running);
        let last = after.last.unwrap();
        assert_eq!(
            (last.started_ms, last.ended_ms, last.changed),
            (10, 20, true)
        );
        assert!(after.diff.contains("changed"), "{}", after.diff);
    }

    #[test]
    fn an_existing_nightly_tidy_catches_up_after_ten_hours_asleep_and_keeps_later_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut store =
            crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
        let bot = bot(dir.path());
        schedule_nightly(&mut store, &bot, 1).unwrap();
        store.create_project(&bot.project, "Project", "").unwrap();
        store
            .create_bot(&bot.id, &bot.project, &bot.name, "", None, None)
            .unwrap();
        let id = store.tidy_schedules(&bot.id).unwrap().remove(0).id;
        let old = tsumugi_model::ScheduleEdit {
            grace_minutes: Some(240),
            ..Default::default()
        };
        store.edit_schedule(&id, old.clone(), 2).unwrap();
        std::fs::write(folder(&bot).join("scheduled"), "").unwrap();
        schedule_nightly(&mut store, &bot, 3).unwrap();
        let run = store
            .settle_tidy(&id, Some(10), 10 + 36_000_000, &|_| Some(true))
            .unwrap()
            .unwrap();
        assert_eq!(run.outcome, tsumugi_model::RunOutcome::Delivered);
        retry_interrupted(&mut store, &bot.id, &id, &run, 10 + 36_001_000).unwrap();
        let retry = store
            .settle_tidy(&id, None, 10 + 36_001_000, &|_| Some(true))
            .unwrap()
            .unwrap();
        assert_eq!(retry.due_ms, 10);
        assert_eq!(retry.outcome, tsumugi_model::RunOutcome::Delivered);
        retry_interrupted(&mut store, &bot.id, &id, &retry, 10 + 43_200_001).unwrap();
        assert_eq!(store.tidy_schedules(&bot.id).unwrap()[0].held_ms, None);
        store.edit_schedule(&id, old, 4).unwrap();
        schedule_nightly(&mut store, &bot, 5).unwrap();
        assert_eq!(store.tidy_schedules(&bot.id).unwrap()[0].grace_minutes, 240);
    }

    #[test]
    fn a_bot_gets_its_nightly_tidy_once_and_a_schedule_the_user_removed_stays_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store =
            crate::delegation::store::tests::prepared_at(&dir.path().join("state.sqlite3"));
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let bot = bot(&home);
        assert!(schedule_nightly(&mut store, &bot, 1_000).unwrap());
        assert!(!schedule_nightly(&mut store, &bot, 2_000).unwrap(), "once");
        let made = store.tidy_schedules("b1").unwrap();
        assert_eq!(made.len(), 1);
        assert!(made[0].enabled, "a tidy is on by default");
        assert_eq!(made[0].dir, home);
        assert_eq!(made[0].grace_minutes, 720);
        store.delete_schedule(&made[0].id).unwrap();
        assert!(
            !schedule_nightly(&mut store, &bot, 3_000).unwrap(),
            "a deleted schedule is not made again"
        );
        assert!(store.tidy_schedules("b1").unwrap().is_empty());
    }
}
