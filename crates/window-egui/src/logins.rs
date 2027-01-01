//! What the window knows of each profile's login, shared by every place that
//! shows one so that a login is asked once.
use crate::client::State;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tsumugi_model::{
    Agent, EnvironmentId,
    profile::{AgentProfile, LoginStanding, ProfileId},
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::{link::refusal, logins};

/// How long an answer stands before the login is asked again.
const FRESH: Duration = Duration::from_secs(60);

/// A login is asked by the profile and the folder it keeps its login in, so
/// that one whose login changes is asked anew.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    environment: EnvironmentId,
    profile: ProfileId,
    home: Option<PathBuf>,
}

impl Key {
    pub(crate) fn new(environment: &EnvironmentId, profile: &AgentProfile) -> Self {
        Self {
            environment: environment.clone(),
            profile: profile.id.clone(),
            home: profile.home.clone(),
        }
    }
}

/// What is known of one login.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Known {
    /// As its CLI last said, kept while it is asked again.
    pub standing: Option<LoginStanding>,
    /// Why the last ask, or opening its login terminal, did not work.
    pub failed: Option<String>,
    pub asking: bool,
    /// The login terminal waited for, while one is.
    pub terminal: Option<u128>,
}

impl Known {
    /// Whether an answer is on its way that a button should wait for.
    pub(crate) fn busy(&self) -> bool {
        self.terminal.is_none() && (self.asking || self.standing.is_none() && self.failed.is_none())
    }
}

#[derive(Default)]
struct Entry {
    known: Known,
    at: Option<Instant>,
    /// Whether the ask that waits for the login terminal to end was sent.
    followed: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Logins(Arc<Mutex<HashMap<Key, Entry>>>);

impl Logins {
    fn entries(&self) -> MutexGuard<'_, HashMap<Key, Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn known(&self, key: &Key) -> Known {
        self.entries()
            .get(key)
            .map(|e| e.known.clone())
            .unwrap_or_default()
    }

    /// The ask due of a login on screen at `now`, by the terminal it is to
    /// wait for; it counts as sent.
    fn due(&self, key: &Key, now: Instant) -> Option<Option<u128>> {
        let mut entries = self.entries();
        let entry = entries.entry(key.clone()).or_default();
        if let Some(terminal) = entry.known.terminal {
            return (!std::mem::replace(&mut entry.followed, true)).then_some(Some(terminal));
        }
        let fresh = entry
            .at
            .is_some_and(|at| now.saturating_duration_since(at) < FRESH);
        if entry.known.asking || fresh {
            return None;
        }
        entry.known.asking = true;
        entry.at = Some(now);
        Some(None)
    }

    /// Counts an ask the user made as sent.
    fn again(&self, key: &Key, now: Instant) {
        let mut entries = self.entries();
        let entry = entries.entry(key.clone()).or_default();
        entry.known.asking = true;
        entry.at = Some(now);
    }

    /// Takes in what the host answered to an ask that waited for `after`.
    fn answered(&self, key: &Key, after: Option<u128>, answer: Answer) {
        let mut entries = self.entries();
        // Forgotten while it was asked.
        let Some(entry) = entries.get_mut(key) else {
            return;
        };
        let known = &mut entry.known;
        if after.is_none() {
            known.asking = false;
        }
        let (standing, failed) = match answer {
            Answer::LoginStanding { standing } => (Some(standing), None),
            answer => (None, Some(refusal(answer))),
        };
        if logins::still_waited(known.terminal, after, standing).is_some() {
            known.standing = standing.or(known.standing);
            return;
        }
        known.terminal = None;
        (known.standing, known.failed) = (standing, failed);
    }

    /// Takes in what became of opening a login terminal for `profile`.
    pub(crate) fn opened(&self, environment: &EnvironmentId, profile: &ProfileId, answer: &Answer) {
        let mut entries = self.entries();
        let of = entries
            .iter_mut()
            .filter(|(k, _)| k.environment == *environment && k.profile == *profile);
        for (_, entry) in of {
            match answer {
                Answer::Terminal { terminal } => {
                    entry.known.terminal = Some(terminal.id);
                    entry.known.failed = None;
                    entry.followed = false;
                }
                answer => entry.known.failed = Some(refusal(answer.clone())),
            }
        }
    }

    fn forget(&self, environment: &EnvironmentId) {
        self.entries().retain(|k, _| k.environment != *environment);
    }
}

/// What is known of `profile`'s login in `environment`, asking what is due.
/// Call it only for a login on screen.
pub(crate) fn watch(state: &State, environment: &EnvironmentId, profile: &AgentProfile) -> Known {
    let key = Key::new(environment, profile);
    // What a lost connection was told no longer holds.
    if !state.connected_in(environment) {
        state.logins.forget(environment);
        return Known::default();
    }
    if let Some(after) = state.logins.due(&key, Instant::now()) {
        send(state, key.clone(), after);
    }
    state.logins.known(&key)
}

pub(crate) fn check(state: &State, environment: &EnvironmentId, profile: &AgentProfile) {
    let key = Key::new(environment, profile);
    state.logins.again(&key, Instant::now());
    send(state, key, None);
}

fn send(state: &State, key: Key, after: Option<u128>) {
    let logins = state.logins.clone();
    let environment = key.environment.clone();
    let ask = Ask::LoginStanding {
        profile: key.profile.clone(),
        after,
    };
    state.ask_in(&environment, ask, move |answer| {
        logins.answered(&key, after, answer);
        Vec::new()
    });
}

/// The line a new session's form shows of its profile's login.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Notice {
    Waiting(u128),
    /// What is said, and whether the login terminal can be opened here.
    LoggedOut(String, bool),
    Missing(String),
}

/// The line for a login known as `known` of a profile of `agent`, on a work
/// machine when `remote`; none for one that is fine or unknown.
pub(crate) fn notice(known: &Known, agent: Agent, remote: bool) -> Option<Notice> {
    if let Some(terminal) = known.terminal {
        return Some(Notice::Waiting(terminal));
    }
    match known.standing? {
        LoginStanding::LoggedOut => {
            let mut said = "Not logged in".to_owned();
            if let Some(needless) = logins::without_login(agent) {
                said = format!("{said}. {needless}");
            }
            let opens = logins::login_terminal(remote).is_ok();
            if !opens {
                let stop = if said.ends_with('.') { "" } else { "." };
                said = format!("{said}{stop} Log in on the work machine.");
            }
            Some(Notice::LoggedOut(said, opens))
        }
        LoginStanding::Missing => Some(Notice::Missing(format!(
            "{} isn't installed. Install it, or set this profile's launch command in Settings → Agents.",
            agent.label()
        ))),
        LoginStanding::LoggedIn | LoginStanding::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::TerminalSession;

    fn key(environment: &str) -> Key {
        Key {
            environment: EnvironmentId::new(environment),
            profile: "claude".parse().unwrap(),
            home: None,
        }
    }

    fn standing(standing: LoginStanding) -> Answer {
        Answer::LoginStanding { standing }
    }

    fn open(logins: &Logins, id: u128) {
        let terminal = TerminalSession {
            id,
            ..Default::default()
        };
        let profile = "claude".parse().unwrap();
        logins.opened(
            &EnvironmentId::new("a"),
            &profile,
            &Answer::Terminal { terminal },
        );
    }

    #[test]
    fn a_login_on_screen_is_asked_once_and_again_after_one_minute() {
        let (logins, key, at) = (Logins::default(), key("a"), Instant::now());
        assert_eq!(logins.due(&key, at), Some(None));
        assert_eq!(logins.due(&key, at + FRESH), None, "still in flight");
        logins.answered(&key, None, standing(LoginStanding::LoggedIn));
        assert_eq!(logins.due(&key, at + Duration::from_secs(59)), None);
        assert_eq!(logins.due(&key, at + FRESH), Some(None));
        let known = logins.known(&key);
        assert_eq!(known.standing, Some(LoginStanding::LoggedIn));
    }

    #[test]
    fn a_login_terminal_is_waited_for_and_asked_about_once_it_ends() {
        let (logins, key, at) = (Logins::default(), key("a"), Instant::now());
        logins.due(&key, at);
        logins.answered(&key, None, standing(LoginStanding::LoggedOut));
        open(&logins, 7);
        assert_eq!(logins.known(&key).terminal, Some(7));
        assert_eq!(logins.due(&key, at), Some(Some(7)));
        assert_eq!(logins.due(&key, at + FRESH), None);

        logins.again(&key, at);
        logins.answered(&key, None, standing(LoginStanding::LoggedOut));
        assert_eq!(logins.known(&key).terminal, Some(7));

        logins.answered(&key, Some(7), standing(LoginStanding::LoggedIn));
        let known = logins.known(&key);
        assert_eq!(
            (known.terminal, known.standing),
            (None, Some(LoginStanding::LoggedIn))
        );
    }

    #[test]
    fn checking_again_ends_the_wait_once_logged_in() {
        let (logins, key, at) = (Logins::default(), key("a"), Instant::now());
        logins.due(&key, at);
        open(&logins, 7);
        logins.again(&key, at);
        logins.answered(&key, None, standing(LoginStanding::LoggedIn));
        assert_eq!(logins.known(&key).terminal, None);
    }

    #[test]
    fn a_login_terminal_refused_says_why_and_keeps_the_standing() {
        let (logins, key, at) = (Logins::default(), key("a"), Instant::now());
        logins.due(&key, at);
        logins.answered(&key, None, standing(LoginStanding::LoggedOut));
        let failed = Answer::Failed { text: "no".into() };
        logins.opened(&EnvironmentId::new("a"), &key.profile, &failed);
        let known = logins.known(&key);
        assert_eq!(known.standing, Some(LoginStanding::LoggedOut));
        assert!(known.failed.is_some());
    }

    #[test]
    fn a_login_is_known_apart_in_each_environment_and_forgotten_with_it() {
        let (logins, a, b) = (Logins::default(), key("a"), key("b"));
        let at = Instant::now();
        logins.due(&a, at);
        logins.due(&b, at);
        logins.forget(&a.environment);
        assert_eq!(logins.due(&a, at), Some(None));
        assert_eq!(logins.due(&b, at), None);
    }

    #[test]
    fn the_form_says_only_what_stops_a_session() {
        let known = |standing| Known {
            standing,
            ..Default::default()
        };
        for fine in [
            None,
            Some(LoginStanding::LoggedIn),
            Some(LoginStanding::Unknown),
        ] {
            assert_eq!(notice(&known(fine), Agent::Claude, false), None, "{fine:?}");
        }
        let out = known(Some(LoginStanding::LoggedOut));
        assert_eq!(
            notice(&out, Agent::Claude, false),
            Some(Notice::LoggedOut("Not logged in".into(), true))
        );
        assert_eq!(
            notice(&out, Agent::Claude, true),
            Some(Notice::LoggedOut(
                "Not logged in. Log in on the work machine.".into(),
                false
            ))
        );
        assert_eq!(
            notice(&out, Agent::OpenCode, false),
            Some(Notice::LoggedOut(
                "Not logged in. Free and local models need no login.".into(),
                true
            ))
        );
        assert!(matches!(
            notice(&known(Some(LoginStanding::Missing)), Agent::Claude, false),
            Some(Notice::Missing(_))
        ));
        let waiting = Known {
            terminal: Some(7),
            ..Default::default()
        };
        assert_eq!(
            notice(&waiting, Agent::Claude, false),
            Some(Notice::Waiting(7))
        );
    }
}
