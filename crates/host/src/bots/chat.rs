//! Switching a bot to a new Home Chat: after a tidy that ended well, when
//! the bot reserves it from its Home Chat for the end of its turn, and when
//! someone asks for a new one by the row, the command line or a tool. The host
//! ends a conversation only when it neither works nor waits for the user, so
//! a switch never cuts what someone is in the middle of unless the user said
//! to.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tsumugi_model::bot::Bot;
use tsumugi_model::catch_up::PreviousReply;
use tsumugi_model::{SessionId, State, Wait};

use super::Chat;
use crate::delegation::app::{root, with_store};
use crate::delegation::{Code, Error, Session};
use crate::watch::Watched;

/// Present in a bot's tidy folder while the user has the switch after a tidy
/// off; absent, which is how every bot begins, it is on.
const OFF: &str = "keep-chat";
/// In a bot's tidy folder, the Home Chat records a switch set aside, one
/// session id a line. A Home Chat never resumes one of them, so the Home Chat
/// opened after a switch is a new one until a conversation of its own is
/// recorded, however its start went: a new Home Chat that ended before its
/// first prompt holds no conversation, and the last one resumed would be the
/// old one it replaced. A record made later, as when the user resumes the old
/// conversation from the history, is not set aside.
const ASIDE: &str = "set-aside";
/// How long a session must stand with its turn ended before a reserved switch
/// is made, so that the agent has written the end of its last message down.
const QUIET: Duration = Duration::from_secs(3);
/// How long a reservation waits for its turn to end.
const HOLD: Duration = Duration::from_secs(30 * 60);

/// Whether a tidy that ended well is followed by a switch of `bot`.
pub(crate) fn after_tidy(bot: &Bot) -> bool {
    !super::tidy::folder(bot).join(OFF).exists()
}

/// Turn the switch of `bot` after a tidy on or off.
pub(crate) fn set_after_tidy(bot: &Bot, on: bool) -> std::io::Result<()> {
    let marker = super::tidy::folder(bot).join(OFF);
    if on {
        match std::fs::remove_file(marker) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    } else {
        std::fs::create_dir_all(super::tidy::folder(bot))?;
        std::fs::write(marker, "")
    }
}

/// The ids of the records of `bot` a switch set aside.
pub(super) fn set_aside(bot: &Bot) -> Vec<String> {
    std::fs::read_to_string(super::tidy::folder(bot).join(ASIDE))
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Set aside every record of a Home Chat of `bot` among `records`, so that the
/// next one opened is a new one. Done before the Home Chat is
/// ended: a switch that fails after that leaves the old one set aside all
/// the same.
pub(super) fn put_aside(bot: &Bot, records: &[Session]) -> std::io::Result<()> {
    put_aside_for(bot, records, false)
}

const TIDIED: &str = "tidied-chat";

fn put_aside_for(bot: &Bot, records: &[Session], tidy: bool) -> std::io::Result<()> {
    let mut aside = set_aside(bot);
    let before = aside.len();
    for id in super::home_records(bot, records)
        .into_iter()
        .map(|s| s.id.to_string())
    {
        if !aside.contains(&id) {
            aside.push(id);
        }
    }
    if aside.len() == before {
        return Ok(());
    }
    std::fs::create_dir_all(super::tidy::folder(bot))?;
    if tidy
        && let Some(last) = super::home_records(bot, records)
            .into_iter()
            .filter(|s| s.conversation.is_some() && !aside[..before].contains(&s.id.to_string()))
            .max_by_key(|s| s.started_ms)
    {
        std::fs::write(super::tidy::folder(bot).join(TIDIED), last.id.to_string())?;
    }
    std::fs::write(
        super::tidy::folder(bot).join(ASIDE),
        aside.join("\n") + "\n",
    )
}

type Conversation = (SessionId, String);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Reading {
    Answered,
    Previous(String, u64),
}

#[derive(Default)]
struct ReplyCache {
    previous: Option<(Conversation, u64, Option<Reading>)>,
    answered: Option<Conversation>,
}

impl ReplyCache {
    fn read(
        &mut self,
        key: &Conversation,
        old: bool,
        reader: &mut dyn tsumugi_agents::ConversationReader,
    ) -> Option<Reading> {
        if !old && self.answered.as_ref() == Some(key) {
            return Some(Reading::Answered);
        }
        let stamp = reader.stamp();
        if old
            && let Some((conversation, seen, reply)) = &self.previous
            && conversation == key
            && stamp == Some(*seen)
        {
            return reply.clone();
        }
        reader.read();
        let messages = reader.messages();
        let said = crate::replies::last_message(&messages);
        if !old {
            said?;
            self.answered = stamp.map(|_| key.clone());
            return Some(Reading::Answered);
        }
        let reply = said.and_then(|m| Some(Reading::Previous(m.text.trim().into(), m.at_ms?)));
        self.previous = stamp.map(|stamp| (key.clone(), stamp, reply.clone()));
        reply
    }
}

// Serialize reads of the same bot on the blocking pool without making a
// large transcript hold up any other bot.
type ReplyCaches = BTreeMap<std::path::PathBuf, Arc<Mutex<ReplyCache>>>;
static REPLY_CACHES: Mutex<ReplyCaches> = Mutex::new(BTreeMap::new());

fn reply_cache(bot: &Bot) -> Arc<Mutex<ReplyCache>> {
    REPLY_CACHES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(bot.home.clone())
        .or_default()
        .clone()
}

pub(super) fn forget_replies(bot: &Bot) {
    REPLY_CACHES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&bot.home);
}

/// The widget ask has already checked its live conversation. Catch Up may
/// know a live conversation before the session record names it.
pub(crate) async fn previous(
    bot: &Bot,
    records: &[Session],
    live: Option<&tsumugi_model::Session>,
    checked: Option<SessionId>,
) -> Option<PreviousReply> {
    previous_with(bot, records, |record, old| {
        let cache = reply_cache(bot);
        let id = record.id;
        let session = live
            .filter(|s| s.delegation == Some(record.id) && !s.session_id.is_empty())
            .cloned()
            .unwrap_or_else(|| crate::watch::task_usage::recorded(record));
        async move {
            let key = (id, session.session_id.clone());
            if !old
                && cache
                    .try_lock()
                    .is_ok_and(|cache| cache.answered.as_ref() == Some(&key))
            {
                return Some(Reading::Answered);
            }
            if checked.is_some() && session.delegation == checked {
                return None;
            }
            let mut reader = crate::watch::conversation::reader_of(&session).await?;
            crate::environment::spawn_blocking(move || {
                cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .read(&key, old, reader.as_mut())
            })
            .await
            .ok()?
        }
    })
    .await
}

async fn previous_with<F: Future<Output = Option<Reading>>>(
    bot: &Bot,
    records: &[Session],
    read: impl Fn(&Session, bool) -> F,
) -> Option<PreviousReply> {
    let aside = set_aside(bot);
    if aside.is_empty() {
        return None;
    }
    let chats = super::home_records(bot, records);
    let old = chats
        .iter()
        .copied()
        .filter(|s| s.conversation.is_some() && aside.contains(&s.id.to_string()))
        .max_by_key(|s| s.started_ms)?;
    if let Some(current) = chats
        .iter()
        .copied()
        .filter(|s| !aside.contains(&s.id.to_string()) && (s.conversation.is_some() || !s.ended))
        .max_by_key(|s| s.started_ms)
        && read(current, false).await.is_some()
    {
        return None;
    }
    let Reading::Previous(text, at_ms) = read(old, true).await? else {
        return None;
    };
    let tidy = std::fs::read_to_string(super::tidy::folder(bot).join(TIDIED))
        .ok()
        .is_some_and(|id| id == old.id.to_string());
    Some(PreviousReply {
        bot: bot.name.clone(),
        at_ms,
        text,
        tidy,
        code: old.code.clone(),
    })
}

/// Whether a Home Chat that stands as `state` neither works nor waits: it
/// is not in a turn, and when its last turn ended it did not wait for the
/// user's reply (`awaits`).
pub(crate) fn settled(state: &State, awaits: bool) -> bool {
    standing(state, awaits) == Standing::Settled
}

/// How a running Home Chat stands to a request for a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It neither works nor waits.
    Settled,
    /// It is in the middle of a turn, or is not known to stand still.
    Busy,
    /// It waits for the user, for what this says.
    Waits(String),
}

/// How a Home Chat that stands as `state` stands, and whether its last turn
/// `awaits` the user's reply.
pub(crate) fn standing(state: &State, awaits: bool) -> Standing {
    match state {
        State::Waiting(Wait::Permission) => Standing::Waits("a permission".into()),
        State::Waiting(Wait::Input) => Standing::Waits("an answer to its question".into()),
        State::Waiting(Wait::Other(what)) => Standing::Waits(what.clone()),
        State::Awaiting => Standing::Waits("a message, in `wait`".into()),
        State::Idle | State::Done | State::Failed if awaits => Standing::Waits("your reply".into()),
        State::Idle | State::Done | State::Failed => Standing::Settled,
        State::Starting | State::Working | State::Background => Standing::Busy,
    }
}

/// What a switch comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Decision {
    /// End this session in this terminal.
    End(SessionId, Option<u128>),
    /// None runs: the next one opened is a new one.
    Mark,
    /// It works or waits, and is left as it is.
    Left,
}

/// What to do with `chat` of a bot, the session `state` it stands in among
/// those shown, and whether its last turn `awaits` the user's reply.
pub(crate) fn decide(
    chat: &Chat,
    records: &[Session],
    state: Option<&State>,
    awaits: bool,
) -> Decision {
    let Chat::Running(id) = chat else {
        return Decision::Mark;
    };
    match state {
        Some(state) if settled(state, awaits) => Decision::End(
            *id,
            records
                .iter()
                .find(|s| s.id == *id)
                .and_then(|s| s.terminal),
        ),
        _ => Decision::Left,
    }
}

/// What became of a switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The Home Chat was ended and a new one started.
    Switched,
    /// The Home Chat was ended without opening another.
    Ended,
    /// None ran: the next one opened is a new one.
    Marked,
    /// The Home Chat worked or waited, and was left.
    Left,
    /// The Home Chat the switch was for is not the one that runs.
    Gone,
}

/// Only the Home Chat itself can reserve a switch that ignores a pending reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Switch {
    Reserved(SessionId),
    Reopen,
    End { started_ms: u64 },
}

impl Switch {
    fn tidy(self) -> bool {
        matches!(self, Self::Reopen | Self::End { .. })
    }
}

pub(crate) async fn switch(
    watched: &Watched,
    bot: &Bot,
    shown: &[tsumugi_model::Session],
    how: Switch,
) -> crate::delegation::Result<Outcome> {
    let records = with_store(&root(), |store| store.sessions()).await?;
    let chat = super::chat_for(bot, &records, false);
    if let Switch::Reserved(only) = how
        && chat != Chat::Running(only)
    {
        return Ok(Outcome::Gone);
    }
    let standing = match &chat {
        Chat::Running(id) => shown.iter().find(|s| s.delegation == Some(*id)),
        _ => None,
    };
    let reserved = matches!(how, Switch::Reserved(_));
    let awaits = match (how, standing) {
        (Switch::End { .. }, Some(s)) if s.state == State::Done => {
            crate::replies::holds_for_feedback(s).await
        }
        (Switch::Reopen | Switch::End { .. }, Some(s)) => crate::replies::awaits(&s.id),
        _ => false,
    };
    // A switch the bot reserved is made once its turn ended, though
    // work runs behind it or a call of `wait` is left open.
    let state = standing.map(|s| match reserved && turn_ended(&s.state) {
        true => State::Done,
        false => s.state.clone(),
    });
    match decide(&chat, &records, state.as_ref(), awaits) {
        Decision::Left => Ok(Outcome::Left),
        Decision::Mark => {
            put_aside_for(bot, &records, how.tidy())
                .map_err(|e| Error::new(Code::Refused, e.to_string()))?;
            Ok(Outcome::Marked)
        }
        Decision::End(old, terminal) => {
            if let Switch::End { started_ms } = how {
                // A prompt typed since the tidy began may still look idle.
                let latest =
                    terminal.and_then(|id| watched.host().inputs().borrow().get(&id).copied());
                if latest
                    .max(standing.and_then(|s| s.last_input_ms))
                    .is_some_and(|at| at >= started_ms)
                {
                    return Ok(Outcome::Left);
                }
                end(watched, bot, &records, old, terminal, how.tidy()).await?;
                Ok(Outcome::Ended)
            } else {
                end_and_open(watched, bot, &records, old, terminal, how.tidy()).await?;
                Ok(Outcome::Switched)
            }
        }
    }
}

/// End the Home Chat `old`, in `terminal`, and start a new one opened by it,
/// so that a window showing the old one shows the new one.
async fn end_and_open(
    watched: &Watched,
    bot: &Bot,
    records: &[Session],
    old: SessionId,
    terminal: Option<u128>,
    tidy: bool,
) -> crate::delegation::Result<super::Opened> {
    end(watched, bot, records, old, terminal, tidy).await?;
    super::open_chat(watched, bot.id.clone(), true, Some(old)).await
}

async fn end(
    watched: &Watched,
    bot: &Bot,
    records: &[Session],
    old: SessionId,
    terminal: Option<u128>,
    tidy: bool,
) -> crate::delegation::Result<()> {
    put_aside_for(bot, records, tidy).map_err(|e| Error::new(Code::Refused, e.to_string()))?;
    if let Some(chat) = watched
        .host()
        .work()
        .tree()
        .sessions()
        .iter()
        .find(|s| s.delegation == Some(old))
    {
        watched.slack.recent.remember(chat, Instant::now());
    }
    if let Some(terminal) = terminal
        && let Err(error) = crate::daemon::daemon().end(terminal).await
    {
        tracing::warn!(%error, bot = %bot.name, "cannot end the Home Chat to switch");
    }
    with_store(&root(), move |store| {
        store.end(old)?;
        // The terminal may have exited while the host was ending it.
        store.let_go(old)
    })
    .await
}

/// What a request for a new Home Chat came to.
#[derive(Debug, Clone)]
pub(crate) enum NewChat {
    /// A new one was opened: the old one, if it ran, was ended.
    Opened(super::Opened),
    /// The old one is in the middle of a turn, and is switched when it ends.
    Reserved,
    /// The old one waits for the user, for what this says, and was left.
    Waits(String),
}

/// Open a new Home Chat of the bot of `id` as someone asked for it: where
/// none runs, a new one; where one stands still, it is ended and a new one
/// opened in its place; where one is in a turn, the switch is reserved for
/// the turn's end; where one waits for the user, it is left and the caller
/// told for what, unless `force` says to end it anyway. `opener` opens a new
/// one where none ran.
pub(crate) async fn new_chat(
    watched: &Watched,
    id: String,
    opener: Option<SessionId>,
    force: bool,
) -> crate::delegation::Result<NewChat> {
    let bot = super::active(id).await?;
    let records = with_store(&root(), |store| store.sessions()).await?;
    let Chat::Running(old) = super::chat_for(&bot, &records, false) else {
        return super::open_chat(watched, bot.id, true, opener)
            .await
            .map(NewChat::Opened);
    };
    let shown = watched.host().work().tree().sessions().to_vec();
    let stands = shown.iter().find(|s| s.delegation == Some(old));
    // A running record the tree does not show is not known to work or wait.
    let standing = stands.map_or(Standing::Settled, |s| {
        standing(&s.state, crate::replies::awaits(&s.id))
    });
    match plan(standing, force) {
        Plan::Reserve => {
            reserve(&bot.id, old, Instant::now());
            Ok(NewChat::Reserved)
        }
        Plan::Refuse(what) => Ok(NewChat::Waits(what)),
        Plan::End => {
            let terminal = records
                .iter()
                .find(|s| s.id == old)
                .and_then(|s| s.terminal);
            end_and_open(watched, &bot, &records, old, terminal, false)
                .await
                .map(NewChat::Opened)
        }
    }
}

/// What a request for a new Home Chat does with one that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Plan {
    End,
    Reserve,
    Refuse(String),
}

/// What to do with a running Home Chat that stands as `standing`; `force`
/// ends one that waits for the user too.
fn plan(standing: Standing, force: bool) -> Plan {
    match standing {
        Standing::Settled => Plan::End,
        Standing::Busy => Plan::Reserve,
        Standing::Waits(_) if force => Plan::End,
        Standing::Waits(what) => Plan::Refuse(what),
    }
}

/// A switch the bot reserved for the end of the turn it is in.
#[derive(Debug, Clone)]
pub(crate) struct Reserved {
    bot: String,
    at: Instant,
    /// Since when the session has stood with its turn ended.
    ended: Option<Instant>,
}

/// What a reservation comes to as the session stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Hold,
    Switch,
    Drop,
}

impl Reserved {
    pub(crate) fn new(bot: &str, now: Instant) -> Self {
        Self {
            bot: bot.to_owned(),
            at: now,
            ended: None,
        }
    }

    /// Look at the session as it stands now: none when it is gone. The turn
    /// the reservation was made in has ended once the session has stood
    /// without one for [`QUIET`]; a turn that begins again starts the wait
    /// anew, and one that never ends drops the reservation.
    pub(crate) fn step(&mut self, state: Option<&State>, now: Instant) -> Step {
        let Some(state) = state else {
            return Step::Drop;
        };
        if now.duration_since(self.at) > HOLD {
            return Step::Drop;
        }
        if !turn_ended(state) {
            self.ended = None;
            return Step::Hold;
        }
        let since = *self.ended.get_or_insert(now);
        if now.duration_since(since) >= QUIET {
            Step::Switch
        } else {
            Step::Hold
        }
    }
}

/// Whether a Home Chat that stands as `state` is past the turn it reserved a
/// switch in. Work that runs behind the turn, or a call of `wait` it left
/// open, keeps it from standing still, but the bot itself asked for the
/// switch, so neither keeps the switch from being made.
fn turn_ended(state: &State) -> bool {
    matches!(
        state,
        State::Idle | State::Done | State::Failed | State::Background | State::Awaiting
    )
}

static RESERVED: Mutex<BTreeMap<SessionId, Reserved>> = Mutex::new(BTreeMap::new());

/// Reserve a switch of `bot` for when the turn of the Home Chat `session` is
/// in ends. Says whether it was not reserved already.
pub(crate) fn reserve(bot: &str, session: SessionId, now: Instant) -> bool {
    let mut reserved = RESERVED.lock().expect("the reservations' lock");
    if reserved.contains_key(&session) {
        return false;
    }
    reserved.insert(session, Reserved::new(bot, now));
    true
}

/// Whether `session` is the Home Chat of `bot` that runs among `records`.
pub(crate) fn is_home_chat(bot: &Bot, records: &[Session], session: SessionId) -> bool {
    super::chat_for(bot, records, false) == Chat::Running(session)
}

/// Make the switches reserved whose turns have ended, and drop those whose
/// sessions are gone. `shown` is the sessions the tree shows.
pub(crate) async fn follow(watched: &Watched, shown: &[tsumugi_model::Session]) {
    let now = Instant::now();
    let due: Vec<(SessionId, String, Step)> = {
        let mut reserved = RESERVED.lock().expect("the reservations' lock");
        let mut due = Vec::new();
        for (id, held) in reserved.iter_mut() {
            let state = shown
                .iter()
                .find(|s| s.delegation == Some(*id))
                .map(|s| &s.state);
            match held.step(state, now) {
                Step::Hold => {}
                step => due.push((*id, held.bot.clone(), step)),
            }
        }
        for (id, ..) in &due {
            reserved.remove(id);
        }
        due
    };
    for (id, bot, step) in due {
        if step == Step::Drop {
            continue;
        }
        let switched = match super::known(bot).await {
            Ok(bot) => switch(watched, &bot, shown, Switch::Reserved(id))
                .await
                .map(|outcome| (bot.name, outcome)),
            Err(error) => Err(error),
        };
        match switched {
            Ok((bot, outcome)) => {
                tracing::info!(%bot, ?outcome, "switched a Home Chat as it asked")
            }
            Err(error) => {
                tracing::warn!(error = %error.message, "cannot switch a Home Chat as it asked")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(home: &std::path::Path) -> Bot {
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

    #[test]
    fn a_home_chat_that_works_or_waits_is_not_settled() {
        for state in [State::Idle, State::Done, State::Failed] {
            assert!(settled(&state, false), "{state:?}");
            assert!(!settled(&state, true), "{state:?} waits for a reply");
        }
        for state in [
            State::Starting,
            State::Working,
            State::Background,
            State::Awaiting,
            State::Waiting(tsumugi_model::Wait::Input),
        ] {
            assert!(!settled(&state, false), "{state:?}");
        }
    }

    #[test]
    fn a_switch_ends_a_settled_home_chat_leaves_one_that_works_and_marks_where_none_runs() {
        let record = crate::testing::record("Reviewer").terminal(7).build();
        let records = std::slice::from_ref(&record);
        let running = Chat::Running(record.id);
        assert_eq!(
            decide(&running, records, Some(&State::Idle), false),
            Decision::End(record.id, Some(7))
        );
        assert_eq!(
            decide(&running, records, Some(&State::Working), false),
            Decision::Left
        );
        assert_eq!(
            decide(&running, records, Some(&State::Done), true),
            Decision::Left,
            "a turn that waits for the user's reply is left"
        );
        assert_eq!(
            decide(&running, records, None, false),
            Decision::Left,
            "a session the tree does not show is not known to be settled"
        );
        assert_eq!(decide(&Chat::Start, &[], None, false), Decision::Mark);
        assert_eq!(
            decide(&Chat::Resume(Box::new(record)), &[], None, false),
            Decision::Mark
        );
    }

    #[test]
    fn a_home_chat_stands_settled_busy_or_waiting_for_something() {
        use tsumugi_model::Wait;
        for state in [State::Idle, State::Done, State::Failed] {
            assert_eq!(standing(&state, false), Standing::Settled, "{state:?}");
            assert_eq!(
                standing(&state, true),
                Standing::Waits("your reply".into()),
                "{state:?} waits for a reply"
            );
        }
        for state in [State::Starting, State::Working, State::Background] {
            assert_eq!(standing(&state, false), Standing::Busy, "{state:?}");
        }
        assert_eq!(
            standing(&State::Waiting(Wait::Permission), false),
            Standing::Waits("a permission".into())
        );
        assert_eq!(
            standing(&State::Waiting(Wait::Input), false),
            Standing::Waits("an answer to its question".into())
        );
        assert!(matches!(
            standing(&State::Awaiting, false),
            Standing::Waits(_)
        ));
    }

    #[test]
    fn a_request_for_a_new_home_chat_ends_what_stands_still_and_reserves_what_works() {
        assert_eq!(plan(Standing::Settled, false), Plan::End);
        assert_eq!(plan(Standing::Busy, false), Plan::Reserve);
        assert_eq!(
            plan(Standing::Busy, true),
            Plan::Reserve,
            "a turn is never cut, even when forced"
        );
    }

    #[test]
    fn a_request_for_a_new_home_chat_leaves_what_waits_for_the_user_unless_forced() {
        let waits = || Standing::Waits("a permission".into());
        assert_eq!(plan(waits(), false), Plan::Refuse("a permission".into()));
        assert_eq!(plan(waits(), true), Plan::End);
    }

    #[test]
    fn the_switch_after_a_tidy_is_on_until_the_user_turns_it_off() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        assert!(after_tidy(&bot), "on for a bot that was never asked");
        set_after_tidy(&bot, false).unwrap();
        assert!(!after_tidy(&bot));
        set_after_tidy(&bot, true).unwrap();
        assert!(after_tidy(&bot));
        set_after_tidy(&bot, true).unwrap();
        assert!(after_tidy(&bot), "turning it on twice changes nothing");
    }

    fn chat_record(home: &std::path::Path, at: u64) -> crate::testing::RecordBuilder {
        crate::testing::record("Reviewer")
            .cwd(home)
            .started_ms(at)
            .terminal(at as u128)
    }

    #[test]
    fn previous_reply_checks_the_stamp_and_remembers_only_that_the_current_chat_answered() {
        use tsumugi_model::conversation::{Message, Role};
        struct Count {
            reads: u64,
            stamp: Option<u64>,
        }
        impl tsumugi_agents::ConversationReader for Count {
            fn read(&mut self) -> tsumugi_agents::links::Links {
                self.reads += 1;
                Default::default()
            }
            fn stamp(&self) -> Option<u64> {
                self.stamp
            }
            fn messages(&self) -> Vec<Message> {
                vec![Message {
                    role: Role::Assistant,
                    text: self.reads.to_string(),
                    at_ms: Some(self.reads),
                    thinking: false,
                    incoming: None,
                    turn_error: false,
                    narration: false,
                    tool: None,
                }]
            }
        }
        let mut reader = Count {
            reads: 0,
            stamp: Some(1),
        };
        let mut cache = ReplyCache::default();
        let id = SessionId::new();
        let key = (id, "old".to_owned());
        for _ in 0..2 {
            assert_eq!(
                cache.read(&key, true, &mut reader),
                Some(Reading::Previous("1".into(), 1))
            );
        }
        assert_eq!(reader.reads, 1);
        reader.stamp = Some(2);
        assert_eq!(
            cache.read(&key, true, &mut reader),
            Some(Reading::Previous("2".into(), 2))
        );
        assert_eq!(reader.reads, 2);
        reader.stamp = None;
        for _ in 0..2 {
            assert!(cache.read(&key, true, &mut reader).is_some());
        }
        assert_eq!(reader.reads, 4);
        reader.stamp = Some(3);
        let current = (SessionId::new(), "current".into());
        assert_eq!(
            cache.read(&current, false, &mut reader),
            Some(Reading::Answered)
        );
        reader.stamp = Some(4);
        assert_eq!(
            cache.read(&current, false, &mut reader),
            Some(Reading::Answered)
        );
        assert_eq!(reader.reads, 5);
        let next = (current.0, "next".into());
        assert_eq!(
            cache.read(&next, false, &mut reader),
            Some(Reading::Answered)
        );
        assert_eq!(reader.reads, 6);
        assert!(matches!(
            cache.read(&next, true, &mut reader),
            Some(Reading::Previous(_, 7))
        ));
    }

    #[tokio::test]
    async fn previous_reply_reads_the_saved_time_and_disappears_with_the_transcript() {
        use tsumugi_model::Agent;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let bot = bot(home);
        let records = [chat_record(home, 1).conversation("saved").ended().build()];
        put_aside(&bot, &records).unwrap();
        let mut context = tsumugi_agents::AgentContext::builtin(Agent::Claude);
        context.home = Some(home.into());
        let path = tsumugi_agents::claude::places::transcript(&context, home, home, "saved");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let line = serde_json::json!({"type":"assistant","timestamp":"2026-10-20T00:00:00Z",
            "message":{"role":"assistant","content":[{"type":"text","text":"Done"}]}});
        std::fs::write(&path, format!("{line}\n")).unwrap();
        let read = |record: &Session, old: bool| {
            let session = crate::watch::task_usage::recorded(record);
            let mut reader = tsumugi_agents::adapter(Agent::Claude)
                .transcript(&context, home, &session)
                .unwrap();
            std::future::ready(reply_cache(&bot).lock().unwrap().read(
                &(record.id, session.session_id),
                old,
                reader.as_mut(),
            ))
        };
        let found = previous_with(&bot, &records, read).await.unwrap();
        assert_eq!(found.text, "Done");
        assert_eq!(
            Some(found.at_ms),
            tsumugi_model::time::parse_utc("2026-10-20T00:00:00Z")
        );
        assert_eq!(found.code, records[0].code);
        std::fs::remove_file(path).unwrap();
        assert!(previous_with(&bot, &records, read).await.is_none());
    }

    #[tokio::test]
    async fn previous_reply_after_tidy_manual_switch_and_tidy_and_end_only_reads_the_home_chat() {
        for (how, tidy) in [
            (Switch::Reopen, true),
            (Switch::Reserved(SessionId::new()), false),
            (Switch::End { started_ms: 3 }, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let bot = bot(dir.path());
            let home = chat_record(dir.path(), 1)
                .conversation("home")
                .ended()
                .build();
            let report = chat_record(&dir.path().join("tidy"), 2)
                .conversation("report")
                .ended()
                .build();
            let mut records = vec![home, report];
            put_aside_for(&bot, &records, how.tidy()).unwrap();
            let read = |s: &Session, old: bool| {
                std::future::ready(Some(if old {
                    Reading::Previous(s.conversation.clone().unwrap(), 42)
                } else {
                    Reading::Answered
                }))
            };
            let reply = previous_with(&bot, &records, read).await.unwrap();
            assert_eq!(
                (reply.text.as_str(), reply.at_ms, reply.tidy),
                ("home", 42, tidy)
            );
            assert!(
                previous_with(&bot, &records, |_, _| std::future::ready(None))
                    .await
                    .is_none()
            );
            records.push(chat_record(dir.path(), 3).conversation("new").build());
            assert!(
                previous_with(&bot, &records, |s, _| std::future::ready(
                    (s.conversation.as_deref() == Some("home"))
                        .then(|| Reading::Previous("before".into(), 42))
                ))
                .await
                .is_some()
            );
            assert!(previous_with(&bot, &records, read).await.is_none());
        }
    }

    #[tokio::test]
    async fn tidy_and_end_leaves_work_and_questions_then_retires_a_settled_chat_without_restore() {
        use crate::delegation::store::{LaunchAttributes, NewSession};
        use tsumugi_model::{Agent, profile::ProfileId};
        let dir = tempfile::tempdir().unwrap();
        let env = crate::environment::Environment::at("test", dir.path()).unwrap();
        crate::environment::run(Some(env), async {
            let bot = bot(dir.path());
            let home_chat = Some(bot.id.clone());
            let id = with_store(&root(), move |store| {
                let (id, _, _) = store.register_launch(
                    NewSession {
                        parent: None,
                        agent: Agent::Claude,
                        profile: ProfileId::builtin(Agent::Claude),
                        home: None,
                        name: "Reviewer".into(),
                        cwd: "/old-home".into(),
                        launch: Default::default(),
                        model: None,
                        permissions: Default::default(),
                        started_ms: 1,
                        name_given: false,
                        code: None,
                    },
                    Default::default(),
                    None,
                    None,
                    LaunchAttributes {
                        home_chat,
                        ..Default::default()
                    },
                )?;
                store.learn_conversation(id, "thread")?;
                Ok(id)
            })
            .await
            .unwrap();
            let watched = Watched::new(
                Arc::new(Mutex::new(crate::work::Host::default())),
                Arc::new(|_, _| {}),
            );
            let shown = |state| {
                tsumugi_model::testing::session("chat")
                    .delegation(id)
                    .state(state)
                    .build()
            };
            let how = Switch::End { started_ms: 10 };
            for state in [State::Working, State::Waiting(Wait::Input), State::Awaiting] {
                assert_eq!(
                    switch(&watched, &bot, &[shown(state)], how).await.unwrap(),
                    Outcome::Left
                );
                assert!(set_aside(&bot).is_empty());
            }
            let mut typed = shown(State::Idle);
            typed.last_input_ms = Some(11);
            assert_eq!(
                switch(&watched, &bot, &[typed], how).await.unwrap(),
                Outcome::Left
            );
            assert!(set_aside(&bot).is_empty());
            assert_eq!(
                switch(&watched, &bot, &[shown(State::Done)], how)
                    .await
                    .unwrap(),
                Outcome::Ended
            );
            let records = with_store(&root(), move |store| {
                store.interrupt(id)?;
                assert!(store.interrupted()?.is_empty());
                store.sessions()
            })
            .await
            .unwrap();
            assert_eq!(records.len(), 1);
            assert!(records[0].ended);
            let mut old = records[0].clone();
            assert_eq!(old.home_chat.as_deref(), Some(bot.id.as_str()));
            // Supply a terminal id to exercise restore without a real terminal.
            old.terminal = Some(7);
            assert!(
                crate::restore::plan(&[crate::sessions::hex(7)], &[old], &[], &[], |_| true)
                    .is_empty()
            );
            assert_eq!(set_aside(&bot), [id.to_string()]);
            assert_eq!(crate::bots::chat_for(&bot, &records, false), Chat::Start);
            assert_eq!(
                switch(&watched, &bot, &[], how).await.unwrap(),
                Outcome::Marked
            );
        })
        .await;
    }

    #[test]
    fn where_none_runs_the_next_home_chat_is_new_until_a_conversation_of_its_own_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        let old = chat_record(dir.path(), 1)
            .conversation("c1")
            .ended()
            .build();
        let mut records = vec![old.clone()];
        assert_eq!(
            crate::bots::chat_for(&bot, &records, false),
            Chat::Resume(Box::new(old.clone()))
        );
        put_aside(&bot, &records).unwrap();
        assert_eq!(crate::bots::chat_for(&bot, &records, false), Chat::Start);
        // A Home Chat started and ended before its first prompt holds no
        // conversation, and opening again still starts a new one.
        records.push(chat_record(dir.path(), 2).ended().build());
        assert_eq!(crate::bots::chat_for(&bot, &records, false), Chat::Start);
        // Once it holds a conversation of its own, that one is resumed.
        let own = chat_record(dir.path(), 3)
            .conversation("c3")
            .ended()
            .build();
        records.push(own.clone());
        assert_eq!(
            crate::bots::chat_for(&bot, &records, false),
            Chat::Resume(Box::new(own))
        );
    }

    #[test]
    fn a_conversation_the_user_resumes_from_the_history_is_resumed_after_a_switch() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        let old = chat_record(dir.path(), 1)
            .conversation("c1")
            .ended()
            .build();
        let mut records = vec![old];
        put_aside(&bot, &records).unwrap();
        let again = chat_record(dir.path(), 5)
            .conversation("c1")
            .ended()
            .build();
        records.push(again.clone());
        assert_eq!(
            crate::bots::chat_for(&bot, &records, false),
            Chat::Resume(Box::new(again))
        );
    }

    #[test]
    fn setting_aside_keeps_each_record_once_and_nothing_where_there_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        let elsewhere = crate::testing::record("Other").cwd("/repo").build();
        put_aside(&bot, std::slice::from_ref(&elsewhere)).unwrap();
        assert!(set_aside(&bot).is_empty(), "not a Home Chat of the bot");
        let one = chat_record(dir.path(), 1).conversation("c1").build();
        put_aside(&bot, std::slice::from_ref(&one)).unwrap();
        put_aside(&bot, std::slice::from_ref(&one)).unwrap();
        assert_eq!(set_aside(&bot), vec![one.id.to_string()]);
    }

    #[test]
    fn a_reserved_switch_that_opens_a_chat_which_ends_unprompted_is_not_followed_by_a_resume() {
        // reserve -> the turn ends -> the switch is due -> the old Home Chat is
        // ended and a new one started with no first prompt -> that one ends ->
        // the bot is opened again: a new Home Chat, not the old conversation.
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        let old = chat_record(dir.path(), 1).conversation("c1").build();
        let mut records = vec![old.clone()];
        let at = Instant::now();
        let mut held = Reserved::new("b1", at);
        assert_eq!(held.step(Some(&State::Working), at), Step::Hold);
        assert_eq!(held.step(Some(&State::Done), at), Step::Hold);
        let later = at + QUIET;
        assert_eq!(held.step(Some(&State::Done), later), Step::Switch);
        let chat = crate::bots::chat_for(&bot, &records, false);
        assert_eq!(chat, Chat::Running(old.id));
        assert_eq!(
            decide(&chat, &records, Some(&State::Done), false),
            Decision::End(old.id, old.terminal)
        );
        // end_and_open sets the records aside before it ends the old one.
        put_aside(&bot, &records).unwrap();
        records[0].ended = true;
        assert_eq!(crate::bots::chat_for(&bot, &records, true), Chat::Start);
        records.push(chat_record(dir.path(), 2).build());
        assert_eq!(
            crate::bots::chat_for(&bot, &records, false),
            Chat::Running(records[1].id)
        );
        records[1].ended = true;
        assert_eq!(
            crate::bots::chat_for(&bot, &records, false),
            Chat::Start,
            "opened from the phone, it is a new Home Chat"
        );
    }

    #[test]
    fn only_the_home_chat_that_runs_can_reserve_a_switch() {
        let home = std::path::Path::new("/data/projects/p1/bots/b1");
        let bot = bot(home);
        let chat = crate::testing::record("Reviewer")
            .cwd("/data/projects/p1/bots/b1")
            .build();
        let other = crate::testing::record("Worker").cwd("/repo").build();
        let ended = crate::testing::record("Old")
            .cwd("/data/projects/p1/bots/b1")
            .ended()
            .build();
        let records = vec![chat.clone(), other.clone(), ended.clone()];
        assert!(is_home_chat(&bot, &records, chat.id));
        assert!(
            !is_home_chat(&bot, &records, other.id),
            "not in the bot's home"
        );
        assert!(
            !is_home_chat(&bot, &records, ended.id),
            "an ended one does not run"
        );
    }

    #[test]
    fn a_reservation_waits_for_its_turn_to_end_and_for_the_session_to_stand_still() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut held = Reserved::new("b1", start);
        assert_eq!(held.step(Some(&State::Working), at(1)), Step::Hold);
        assert_eq!(
            held.step(Some(&State::Done), at(2)),
            Step::Hold,
            "just ended"
        );
        assert_eq!(held.step(Some(&State::Done), at(4)), Step::Hold);
        assert_eq!(held.step(Some(&State::Done), at(5)), Step::Switch);
    }

    #[test]
    fn work_running_behind_the_turn_or_a_wait_left_open_does_not_keep_a_reservation() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        for behind in [State::Background, State::Awaiting] {
            let mut held = Reserved::new("b1", start);
            assert_eq!(held.step(Some(&State::Working), at(1)), Step::Hold);
            assert_eq!(held.step(Some(&behind), at(2)), Step::Hold, "{behind:?}");
            assert_eq!(held.step(Some(&behind), at(5)), Step::Switch, "{behind:?}");
        }
        let mut held = Reserved::new("b1", start);
        for state in [
            State::Starting,
            State::Waiting(tsumugi_model::Wait::Permission),
            State::Waiting(tsumugi_model::Wait::Input),
        ] {
            assert_eq!(held.step(Some(&state), at(10)), Step::Hold, "{state:?}");
            assert_eq!(held.step(Some(&state), at(20)), Step::Hold, "{state:?}");
        }
    }

    #[test]
    fn a_reservation_ends_a_home_chat_with_work_behind_it_which_a_plain_switch_leaves() {
        let record = crate::testing::record("Reviewer").terminal(7).build();
        let records = std::slice::from_ref(&record);
        let running = Chat::Running(record.id);
        for behind in [State::Background, State::Awaiting] {
            assert!(turn_ended(&behind));
            assert_eq!(
                decide(&running, records, Some(&behind), false),
                Decision::Left,
                "{behind:?}"
            );
        }
        assert!(!turn_ended(&State::Working));
    }

    #[test]
    fn a_turn_that_begins_again_starts_the_wait_anew() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut held = Reserved::new("b1", start);
        assert_eq!(held.step(Some(&State::Idle), at(2)), Step::Hold);
        assert_eq!(held.step(Some(&State::Working), at(3)), Step::Hold);
        assert_eq!(held.step(Some(&State::Idle), at(4)), Step::Hold);
        assert_eq!(held.step(Some(&State::Idle), at(7)), Step::Switch);
    }

    #[test]
    fn a_reservation_of_a_session_that_is_gone_or_a_turn_that_never_ends_is_dropped() {
        let start = Instant::now();
        let mut held = Reserved::new("b1", start);
        assert_eq!(held.step(None, start), Step::Drop);
        let late = start + HOLD + Duration::from_secs(1);
        assert_eq!(held.step(Some(&State::Working), late), Step::Drop);
        assert_eq!(held.step(Some(&State::Idle), late), Step::Drop);
    }

    #[test]
    fn a_switch_is_reserved_once_for_a_turn() {
        let id = SessionId::new();
        assert!(reserve("b1", id, Instant::now()));
        assert!(
            !reserve("b1", id, Instant::now()),
            "the second call changes nothing"
        );
        RESERVED.lock().unwrap().remove(&id);
    }
}
