//! Switching a bot to a new Home Chat: after a tidy that ended well, or when
//! the bot reserves it from its Home Chat for the end of its turn. The host
//! ends a conversation only when it neither works nor waits for the user, so
//! a switch never cuts what someone is in the middle of.
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tsumugi_model::bot::Bot;
use tsumugi_model::{SessionId, State};

use super::Chat;
use crate::delegation::app::{root, with_store};
use crate::delegation::{Code, Error, Session};
use crate::watch::Watched;

/// Present in a bot's tidy folder while the user has the switch after a tidy
/// off; absent, which is how every bot begins, it is on.
const OFF: &str = "keep-chat";
/// Present in a bot's tidy folder while its next Home Chat opened is a new
/// one, as a switch was due when none ran.
const FRESH: &str = "fresh";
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

/// Whether the next Home Chat of `bot` opened is a new one.
pub(super) fn fresh_next(bot: &Bot) -> bool {
    super::tidy::folder(bot).join(FRESH).exists()
}

fn mark_fresh(bot: &Bot) -> std::io::Result<()> {
    std::fs::create_dir_all(super::tidy::folder(bot))?;
    std::fs::write(super::tidy::folder(bot).join(FRESH), "")
}

/// Note that a Home Chat of `bot` was started, new or not.
pub(super) fn started(bot: &Bot) {
    let _ = std::fs::remove_file(super::tidy::folder(bot).join(FRESH));
}

/// Whether a Home Chat that stands as `state` neither works nor waits: it
/// is not in a turn, and when its last turn ended it did not wait for the
/// user's reply (`awaits`).
pub(crate) fn settled(state: &State, awaits: bool) -> bool {
    matches!(state, State::Idle | State::Done | State::Failed) && !awaits
}

/// What a switch comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Decision {
    /// The Home Chat of this session, in this terminal, is ended and a new one
    /// started.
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
    /// None ran: the next one opened is a new one.
    Marked,
    /// The Home Chat worked or waited, and was left.
    Left,
    /// The Home Chat the switch was for is not the one that runs.
    Gone,
}

/// Switch `bot` to a new Home Chat when its Home Chat, among the sessions
/// `shown`, neither works nor waits. `only` names the session whose Home Chat
/// it must be; `reply_waits` says whether a turn that waits for the user's
/// reply keeps it.
pub(crate) async fn switch(
    watched: &Watched,
    bot: &Bot,
    shown: &[tsumugi_model::Session],
    only: Option<SessionId>,
    reply_waits: bool,
) -> crate::delegation::Result<Outcome> {
    let records = with_store(&root(), |store| store.sessions()).await?;
    let chat = super::chat_for(bot, &records, false);
    if let Some(only) = only
        && chat != Chat::Running(only)
    {
        return Ok(Outcome::Gone);
    }
    let standing = match &chat {
        Chat::Running(id) => shown.iter().find(|s| s.delegation == Some(*id)),
        _ => None,
    };
    let awaits = reply_waits && standing.is_some_and(|s| crate::replies::awaits(&s.id));
    match decide(&chat, &records, standing.map(|s| &s.state), awaits) {
        Decision::Left => Ok(Outcome::Left),
        Decision::Mark => {
            mark_fresh(bot).map_err(|e| Error::new(Code::Refused, e.to_string()))?;
            Ok(Outcome::Marked)
        }
        Decision::End(old, terminal) => {
            if let Some(terminal) = terminal
                && let Err(error) = crate::daemon::daemon().end(terminal).await
            {
                tracing::warn!(%error, bot = %bot.name, "cannot end the Home Chat to switch");
            }
            with_store(&root(), move |store| store.end(old)).await?;
            super::open_chat(watched, bot.id.clone(), true, Some(old)).await?;
            Ok(Outcome::Switched)
        }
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
        if !matches!(state, State::Idle | State::Done | State::Failed) {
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
            Ok(bot) => switch(watched, &bot, shown, Some(id), false)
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
            role: None,
            connectors: Vec::new(),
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

    #[test]
    fn where_none_runs_the_next_home_chat_is_new_until_one_starts() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        assert!(!fresh_next(&bot));
        mark_fresh(&bot).unwrap();
        assert!(fresh_next(&bot));
        started(&bot);
        assert!(!fresh_next(&bot));
        started(&bot);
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
