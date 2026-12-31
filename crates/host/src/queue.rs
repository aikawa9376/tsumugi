//! The prompts the user sent to sessions that were working, for agents whose
//! own queue Tsumugi cannot read: kept here until each session's turn ends,
//! then typed one a turn, or all at once when the user asks.
//!
//! They are kept in a file of the instance's state, not the database, so that
//! a restart of the host loses none of the user's words.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tsumugi_model::{Agent, Key, Session, State, host_queues_prompt};
use tsumugi_protocol::Answer;
use tsumugi_term::Input;

use crate::{daemon, sessions};

const FILE: &str = "queued-prompts.json";

/// How many prompts one session may have waiting.
const LIMIT: usize = 50;

/// How long a session is given to be seen working after a queued prompt was
/// typed, before the next one is: a command may start no turn at all, and a
/// short turn may end between two looks.
const TURN_START: Duration = Duration::from_secs(30);

/// How long an interrupted agent is given to show its prompt again.
const STOP_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Prompt {
    #[serde(default)]
    id: u64,
    text: String,
    images: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
struct Cut {
    index: usize,
    agent: Agent,
    prompt: Prompt,
}

// A drained queue leaves no counter on disk. Stay within the exact integer
// range of clients that read JSON numbers as doubles.
fn new_id() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    (RandomState::new().hash_one(()) >> 11).max(1)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Waiting {
    agent: Agent,
    prompts: VecDeque<Prompt>,
}

#[derive(Debug, Default)]
struct Queues {
    path: PathBuf,
    /// By the session's id in the terminal host.
    waiting: BTreeMap<String, Waiting>,
    /// The sessions a prompt is being typed into.
    claimed: HashSet<String>,
    held: HashMap<(String, u64), u64>,
    /// Prompts removed for typing that may still have to go back.
    in_flight: HashMap<String, usize>,
    /// The sessions a queued prompt was typed into whose turn has not been
    /// seen yet, with when.
    typed: HashMap<String, Instant>,
    /// The prompts taken out for a side chat being started, by session. The
    /// file keeps each in its place, so that a work host that stops
    /// meanwhile loses none.
    leaving: HashMap<String, Cut>,
}

impl Queues {
    fn open(directory: &Path) -> Self {
        let path = directory.join(FILE);
        let waiting = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, "cannot read the queued prompts; setting the file aside");
                if let Err(error) = std::fs::rename(&path, path.with_extension("json.bad")) {
                    tracing::warn!(%error, "cannot set the queued prompts aside");
                }
                BTreeMap::new()
            }),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(%error, "cannot read the queued prompts");
                }
                BTreeMap::new()
            }
        };
        let mut queues = Self {
            path,
            waiting,
            ..Self::default()
        };
        let mut migrated = false;
        for prompt in queues.waiting.values_mut().flat_map(|w| &mut w.prompts) {
            if prompt.id == 0 {
                prompt.id = new_id();
                migrated = true;
            }
        }
        if migrated {
            queues.keep_or_warn();
        }
        queues
    }

    fn keep(&self) -> Result<(), String> {
        let bytes = if self.leaving.is_empty() {
            serde_json::to_vec(&self.waiting)
        } else {
            let mut waiting = self.waiting.clone();
            for (session, cut) in &self.leaving {
                put_back(&mut waiting, session, cut.clone());
            }
            serde_json::to_vec(&waiting)
        }
        .map_err(|error| error.to_string())?;
        if let Some(directory) = self.path.parent() {
            std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        }
        tsumugi_sys::fs::replace(&self.path, bytes, 0o600)
            .map_err(|error| format!("cannot keep the queued prompts: {error}"))
    }

    fn keep_or_warn(&self) {
        if let Err(error) = self.keep() {
            tracing::warn!(%error);
        }
    }

    /// Whether a new prompt of `session` would overtake an earlier one.
    fn pending(&self, session: &str) -> bool {
        self.waiting.contains_key(session)
            || self.claimed.contains(session)
            || self.typed.contains_key(session)
    }

    fn push(&mut self, session: &str, agent: Agent, prompt: Prompt) -> Result<(), String> {
        let reserved = self.in_flight.get(session).copied().unwrap_or_default()
            + usize::from(self.leaving.contains_key(session));
        let queued = self.waiting.get(session).map_or(0, |w| w.prompts.len());
        if queued + reserved >= LIMIT {
            return Err(format!("{LIMIT} messages already wait for this session"));
        }
        let waiting = self
            .waiting
            .entry(session.into())
            .or_insert_with(|| Waiting {
                agent,
                prompts: VecDeque::new(),
            });
        waiting.prompts.push_back(prompt);
        // Words that cannot be stored are refused, so that the sender keeps
        // them.
        self.keep().inspect_err(|_| {
            if let Some(waiting) = self.waiting.get_mut(session) {
                waiting.prompts.pop_back();
            }
            self.waiting.retain(|_, w| !w.prompts.is_empty());
        })
    }

    fn ids(&self, session: &str) -> Vec<u64> {
        self.waiting
            .get(session)
            .into_iter()
            .flat_map(|w| &w.prompts)
            .map(|p| p.id)
            .collect()
    }

    fn hold(&mut self, session: &str, item: u64, owner: u64) -> Result<(), String> {
        if self.leaving.contains_key(session) {
            return Err("A side chat is starting".into());
        }
        if !self.ids(session).contains(&item) {
            return Err("This message was already sent or is no longer waiting".into());
        }
        if *self.held.entry((session.into(), item)).or_insert(owner) != owner {
            return Err("Someone else is editing this message".into());
        }
        Ok(())
    }

    fn disconnect(&mut self, owner: u64) {
        self.held.retain(|_, who| *who != owner);
    }

    fn edit(&mut self, session: &str, item: u64, owner: u64, text: String) -> Result<(), String> {
        let key = (session.to_owned(), item);
        if self.held.get(&key) != Some(&owner) {
            return Err(if self.ids(session).contains(&item) {
                "The edit is no longer active"
            } else {
                "This message was already sent or is no longer waiting"
            }
            .into());
        }
        self.held.remove(&key);
        let waiting = self
            .waiting
            .get_mut(session)
            .ok_or("This message is no longer waiting")?;
        let before = waiting.clone();
        let index = waiting
            .prompts
            .iter()
            .position(|p| p.id == item)
            .ok_or("This message is no longer waiting")?;
        if text.trim().is_empty() && waiting.prompts[index].images.is_empty() {
            waiting.prompts.remove(index);
            if waiting.prompts.is_empty() {
                self.waiting.remove(session);
            }
        } else {
            waiting.prompts[index].text = text;
        }
        self.keep().inspect_err(|_| {
            self.waiting.insert(session.into(), before);
        })
    }

    fn for_side_chat(&mut self, session: &str, item: u64) -> Result<Cut, String> {
        if self.held.keys().any(|(id, _)| id == session) {
            return Err("Finish editing queued messages first".into());
        }
        self.cut(session, item)
    }

    fn cut(&mut self, session: &str, item: u64) -> Result<Cut, String> {
        if self.held.contains_key(&(session.into(), item)) {
            return Err("This message is being edited".into());
        }
        if self.claimed.contains(session) {
            return Err("This queue is already being delivered".into());
        }
        let gone = "This message was already sent or is no longer waiting";
        let waiting = self.waiting.get_mut(session).ok_or(gone)?;
        let index = waiting
            .prompts
            .iter()
            .position(|p| p.id == item)
            .ok_or(gone)?;
        let prompt = waiting.prompts.remove(index).ok_or(gone)?;
        let cut = Cut {
            index,
            agent: waiting.agent,
            prompt,
        };
        if waiting.prompts.is_empty() {
            self.waiting.remove(session);
        }
        self.claim(session);
        self.leaving.insert(session.into(), cut.clone());
        Ok(cut)
    }

    fn withdraw(&mut self, session: &str, item: u64) -> Result<Prompt, String> {
        let cut = self.cut(session, item)?;
        // A side chat stays on disk until confirmed. Here the save itself confirms removal.
        self.leaving.remove(session);
        self.release(session);
        if let Err(error) = self.keep() {
            put_back(&mut self.waiting, session, cut);
            return Err(error);
        }
        Ok(cut.prompt)
    }

    fn finish(&mut self, session: &str, started: bool) {
        if let Some(cut) = self.leaving.remove(session)
            && !started
        {
            put_back(&mut self.waiting, session, cut);
        }
        self.keep_or_warn();
        self.release(session);
    }

    fn listed(&self, session: &str) -> Vec<String> {
        self.waiting
            .get(session)
            .into_iter()
            .flat_map(|waiting| &waiting.prompts)
            .map(|prompt| match prompt.text.trim() {
                "" => vec!["[Image]"; prompt.images.len()].join(" "),
                _ => prompt.text.clone(),
            })
            .collect()
    }

    /// Drop what waits for sessions that ended, and see which typed prompts
    /// started a turn, as `sessions`, all there are, stand at `now`.
    fn observe(&mut self, sessions: &[Session], now: Instant) {
        let found = |id: &str| sessions.iter().find(|s| s.id == id);
        let before = self.waiting.len();
        self.waiting
            .retain(|id, waiting| found(id).is_some_and(|s| s.agent == waiting.agent));
        if self.waiting.len() != before {
            self.keep_or_warn();
        }
        self.typed.retain(|id, at| {
            found(id).is_some_and(|s| turn_ended(&s.state)) && now.duration_since(*at) < TURN_START
        });
    }

    /// Claim each session of `sessions` whose turn ended with a prompt
    /// waiting.
    fn claim_due(&mut self, sessions: &[Session]) -> Vec<(String, Agent)> {
        let due: Vec<_> = sessions
            .iter()
            .filter(|s| {
                s.rest.is_none()
                    && turn_ended(&s.state)
                    && self
                        .waiting
                        .get(&s.id)
                        .and_then(|w| w.prompts.front())
                        .is_some_and(|p| !self.held.contains_key(&(s.id.clone(), p.id)))
                    && !self.claimed.contains(&s.id)
                    && !self.typed.contains_key(&s.id)
            })
            .map(|s| (s.id.clone(), s.agent))
            .collect();
        self.claimed.extend(due.iter().map(|(id, _)| id.clone()));
        due
    }

    fn claim(&mut self, session: &str) -> bool {
        self.claimed.insert(session.into())
    }

    fn release(&mut self, session: &str) {
        self.claimed.remove(session);
    }

    fn take_head(&mut self, session: &str) -> Result<Vec<Prompt>, String> {
        self.take(session, |_| 1)
    }

    /// The prompts to send at once: all up to the first shell or slash
    /// command, or that command alone, as words typed beside one would run
    /// with it.
    fn take_batch(&mut self, session: &str) -> Result<Vec<Prompt>, String> {
        self.take(session, |prompts| {
            prompts
                .iter()
                .position(|p| p.text.starts_with(['!', '/']))
                .map_or(prompts.len(), |at| at.max(1))
        })
    }

    fn take(
        &mut self,
        session: &str,
        count: impl FnOnce(&VecDeque<Prompt>) -> usize,
    ) -> Result<Vec<Prompt>, String> {
        let Some(waiting) = self.waiting.get_mut(session) else {
            return Ok(Vec::new());
        };
        let agent = waiting.agent;
        let limit = waiting
            .prompts
            .iter()
            .position(|p| self.held.contains_key(&(session.into(), p.id)))
            .unwrap_or(waiting.prompts.len());
        let count = count(&waiting.prompts).min(limit);
        if count == 0 {
            return Ok(Vec::new());
        }
        self.in_flight.insert(session.into(), count);
        let taken = waiting.prompts.drain(..count).collect();
        self.waiting.retain(|_, w| !w.prompts.is_empty());
        if let Err(error) = self.keep() {
            self.restore(session, agent, taken);
            return Err(error);
        }
        Ok(taken)
    }

    /// Put back at the head what was taken and then refused.
    fn restore(&mut self, session: &str, agent: Agent, taken: Vec<Prompt>) {
        self.in_flight.remove(session);
        let waiting = self
            .waiting
            .entry(session.into())
            .or_insert_with(|| Waiting {
                agent,
                prompts: VecDeque::new(),
            });
        for prompt in taken.into_iter().rev() {
            waiting.prompts.push_front(prompt);
        }
        self.keep_or_warn();
    }

    fn typed(&mut self, session: &str, now: Instant) {
        self.in_flight.remove(session);
        self.typed.insert(session.into(), now);
    }
}

fn put_back(waiting: &mut BTreeMap<String, Waiting>, session: &str, cut: Cut) {
    let waiting = waiting.entry(session.into()).or_insert_with(|| Waiting {
        agent: cut.agent,
        prompts: VecDeque::new(),
    });
    waiting
        .prompts
        .insert(cut.index.min(waiting.prompts.len()), cut.prompt);
}

/// Whether a session in `state` ended its turn well. Work left running behind
/// it, as a server, may never end and holds nothing back.
fn turn_ended(state: &State) -> bool {
    matches!(state, State::Idle | State::Done | State::Background)
}

/// The words and images of `prompts` as one prompt.
fn joined(prompts: &[Prompt]) -> (String, Vec<PathBuf>) {
    let text: Vec<&str> = prompts
        .iter()
        .map(|p| p.text.as_str())
        .filter(|t| !t.trim().is_empty())
        .collect();
    let images = prompts.iter().flat_map(|p| p.images.clone()).collect();
    (text.join("\n\n"), images)
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Type,
    Steer(Key),
    Interrupt,
    Refuse(&'static str),
}

/// What sending now does for a session reported in `reported` whose screen
/// reads `seen`, with `dialog` holding it. An agent already at its prompt is
/// sent no key: a second Escape clears or rewinds some.
fn step(reported: &State, seen: Option<&State>, dialog: bool, submit: Option<Key>) -> Step {
    if dialog || matches!(reported, State::Waiting(_)) || matches!(seen, Some(State::Waiting(_))) {
        Step::Refuse("a dialog of the agent holds the keys; answer it first")
    } else if at_prompt(seen, dialog) {
        Step::Type
    } else if matches!(reported, State::Starting | State::Working) && seen == Some(&State::Working)
    {
        submit.map_or(Step::Interrupt, Step::Steer)
    } else if *reported == State::Working || seen == Some(&State::Working) {
        Step::Interrupt
    } else {
        Step::Refuse("the session is not ready for a prompt")
    }
}

fn steer(
    agent: Agent,
    home: Option<&Path>,
    screen: &[String],
    prompts: &VecDeque<Prompt>,
) -> Option<Key> {
    let mut batch = prompts
        .iter()
        .take_while(|p| !p.text.starts_with(['!', '/']))
        .peekable();
    batch.peek()?;
    if batch.any(|p| {
        !p.images.is_empty()
            || p.text.trim().is_empty()
            || p.text.trim_start().starts_with(['!', '/'])
    }) {
        return None;
    }
    let mut foot = screen
        .iter()
        .rev()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
        .take(10);
    match agent {
        Agent::Codex if foot.any(|row| row.starts_with('›')) => Some(Key::new("Enter")),
        Agent::Pi
            if foot
                .by_ref()
                .filter(|row| row.starts_with("────") || row.starts_with("── "))
                .count()
                >= 2 =>
        {
            Some(Key::new("Enter"))
        }
        Agent::OpenCode if foot.any(|row| row.starts_with('╹') && row.contains('▀')) => {
            Some(Key::new("Enter"))
        }
        Agent::Antigravity if foot.any(|row| row.starts_with(['>', '❯', '›'])) => {
            let home = home.map(Path::to_owned).unwrap_or_else(crate::paths::home);
            tsumugi_agents::antigravity::steer_key(&home)
        }
        _ => None,
    }
}

fn at_prompt(seen: Option<&State>, dialog: bool) -> bool {
    !dialog && seen.is_some_and(crate::bots::accepts_external_prompt)
}

fn read_screen(agent: Agent, screen: &[String]) -> (Option<State>, bool) {
    let adapter = tsumugi_agents::adapter(agent);
    (adapter.screen_state(screen), adapter.dialog_open(screen))
}

static QUEUES: Mutex<BTreeMap<PathBuf, Queues>> = Mutex::new(BTreeMap::new());

fn with<T>(work: impl FnOnce(&mut Queues) -> T) -> T {
    let directory = crate::paths::instance_state();
    let mut held = QUEUES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    work(
        held.entry(directory)
            .or_insert_with_key(|dir| Queues::open(dir)),
    )
}

pub(crate) fn pending(session: &str) -> bool {
    with(|q| q.pending(session))
}

/// What waits here for `session`, oldest first.
pub(crate) fn listed(session: &str) -> (Vec<String>, Vec<u64>) {
    with(|q| (q.listed(session), q.ids(session)))
}

#[derive(Default)]
pub(crate) struct Edits {
    owner: Option<(PathBuf, u64)>,
}

impl Edits {
    pub(crate) fn apply(&mut self, ask: tsumugi_protocol::Ask) -> Result<Answer, String> {
        use tsumugi_protocol::Ask;
        let owner = self
            .owner
            .get_or_insert_with(|| (crate::paths::instance_state(), new_id()))
            .1;
        with(|q| match ask {
            Ask::HoldQueued { session, item } => q.hold(&session, item, owner),
            Ask::EditQueued {
                session,
                item,
                text,
            } => q.edit(&session, item, owner, text),
            Ask::ReleaseQueued { session, item } => {
                let key = (session, item);
                if q.held.get(&key) == Some(&owner) {
                    q.held.remove(&key);
                }
                Ok(())
            }
            _ => unreachable!(),
        })?;
        Ok(Answer::Done)
    }
}

impl Drop for Edits {
    fn drop(&mut self) {
        if let Some((path, owner)) = &self.owner
            && let Some(q) = QUEUES
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get_mut(path)
        {
            q.disconnect(*owner);
        }
    }
}

pub(crate) fn withdraw(session: &str, item: u64) -> Result<Answer, String> {
    let Prompt { text, images, .. } = with(|q| q.withdraw(session, item))?;
    Ok(Answer::QueuedTaken { text, images })
}

pub(crate) async fn side_chat(
    watched: &crate::watch::Watched,
    session: &str,
    item: u64,
) -> Result<Answer, String> {
    // A remote mutation can time out while the terminal host is replying.
    // Keep the claim until we know whether to restore the prompt.
    let watched = watched.clone();
    let session = session.to_owned();
    crate::environment::spawn(async move {
        let session = session.as_str();
        let cut = with(|q| q.for_side_chat(session, item))?;
        let result = crate::bots::side_chat(
            &watched,
            session,
            cut.prompt.text.clone(),
            cut.prompt.images.clone(),
        )
        .await;
        // An unconfirmed remote start may already have consumed the prompt.
        with(|q| q.finish(session, result.is_ok()));
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Take a prompt the user sends: queued while the session works, typed at
/// once otherwise.
pub(crate) async fn submit(
    session: &str,
    agent: Agent,
    text: &str,
    images: &[PathBuf],
    wait: Option<u64>,
) -> Result<Answer, String> {
    let listed = daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let target =
        sessions::agents(&listed).find(|s| s.id == session && s.agent == agent && s.rest.is_none());
    let clear = || {
        if let Some(id) = target.as_ref().and_then(|s| s.delegation) {
            crate::delegation::store::clear_consult(id);
        }
    };
    let queues_it = target.as_ref().is_some_and(|s| {
        with(|q| host_queues_prompt(agent, &s.state, wait.is_some(), q.pending(session)))
    });
    if !queues_it {
        let answer = crate::asks::submit_prompt(session, agent, text, images, wait, false).await?;
        clear();
        return Ok(answer);
    }
    if images.iter().any(|path| !path.is_file()) {
        return Err("a prompt attachment is missing on the work machine".into());
    }
    let prompt = Prompt {
        id: new_id(),
        text: text.into(),
        images: images.to_vec(),
    };
    with(|queues| queues.push(session, agent, prompt))?;
    clear();
    Ok(Answer::Done)
}

/// Type the next queued prompt into each session whose turn ended, as
/// `sessions`, all there are, were just listed.
pub(crate) fn tick(sessions: &[Session]) {
    let due = with(|queues| {
        queues.observe(sessions, Instant::now());
        queues.claim_due(sessions)
    });
    for (session, agent) in due {
        crate::environment::spawn(async move {
            if let Err(error) = deliver(&session, agent).await {
                tracing::debug!(%error, %session, "a queued prompt is still waiting");
            }
            with(|queues| queues.release(&session));
        });
    }
}

async fn deliver(session: &str, agent: Agent) -> Result<(), String> {
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let screen = daemon::daemon()
        .visible(id)
        .await
        .map_err(|e| e.to_string())?;
    let (seen, dialog) = read_screen(agent, &screen);
    if !at_prompt(seen.as_ref(), dialog) {
        return Ok(());
    }
    let taken = with(|queues| queues.take_head(session))?;
    type_taken(session, agent, taken).await.map(drop)
}

/// Type `taken` as one prompt: put back if refused before anything was
/// typed, and never typed again once it may have been.
async fn type_taken(session: &str, agent: Agent, taken: Vec<Prompt>) -> Result<Answer, String> {
    if taken.is_empty() {
        return Err("no message waits in the queue any more".into());
    }
    let (text, images) = joined(&taken);
    match crate::asks::submit_at_prompt(session, agent, &text, &images).await {
        Ok(answer) => {
            if let Answer::Unconfirmed { text } = &answer {
                tracing::warn!(error = %text, %session, "a queued prompt may not have been typed");
            }
            with(|queues| queues.typed(session, Instant::now()));
            Ok(answer)
        }
        Err(error) => {
            with(|queues| queues.restore(session, agent, taken));
            Err(error)
        }
    }
}

/// Send a batch without interrupting a turn when possible.
pub(crate) async fn send_now(session: &str, agent: Agent) -> Result<Answer, String> {
    if with(|queues| queues.listed(session)).is_empty() {
        return Err("no message waits in the queue any more".into());
    }
    let Some(key) = agent.interrupt_key() else {
        return Err(format!(
            "{} has no key that only stops a turn; the messages are sent as its turns end",
            agent.label()
        ));
    };
    if !with(|queues| {
        if queues.held.keys().any(|(id, _)| id == session) {
            return Err("Finish editing queued messages first");
        }
        Ok(queues.claim(session))
    })? {
        return Err("a queued message is being typed now; try again".into());
    }
    let sent = stop_and_type(session, agent, key).await;
    with(|queues| queues.release(session));
    sent
}

async fn stop_and_type(
    session: &str,
    agent: Agent,
    key: tsumugi_model::Key,
) -> Result<Answer, String> {
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let daemon = daemon::daemon();
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session && s.rest.is_none())
        .ok_or("the session no longer exists")?;
    if actual.agent != agent {
        return Err("the session's agent does not match".into());
    }
    let visible = || async { daemon.visible(id).await.map_err(|e| e.to_string()) };
    let screen = visible().await?;
    let (seen, dialog) = read_screen(agent, &screen);
    let mut checked = 0;
    let submit = if seen == Some(State::Working) && !dialog {
        let prompts = with(|q| q.waiting.get(session).map(|w| w.prompts.clone()))
            .ok_or("the queue is empty")?;
        checked = prompts.len();
        steer(agent, actual.home.as_deref(), &screen, &prompts)
    } else {
        None
    };
    match step(&actual.state, seen.as_ref(), dialog, submit) {
        Step::Steer(submit) => {
            // Another window can append an attachment while we read settings.
            let taken = with(|q| {
                if q.waiting.get(session)?.prompts.len() != checked {
                    return None;
                }
                Some(q.take_batch(session))
            })
            .transpose()?
            .ok_or("the queue changed; try again")?;
            if taken.is_empty() {
                return Err("the queue is empty".into());
            }
            let (text, _) = joined(&taken);
            let input = crate::compose::compose_with_submit(agent, &text, submit);
            crate::waits::answered(session);
            let result = daemon.input(id, &input).await;
            with(|q| q.typed(session, Instant::now()));
            return Ok(match result {
                Ok(()) => Answer::Done,
                Err(error) => Answer::Unconfirmed {
                    text: error.to_string(),
                },
            });
        }
        Step::Refuse(reason) => return Err(reason.into()),
        Step::Type => {}
        Step::Interrupt => {
            daemon
                .input(id, &[Input::Key(key)])
                .await
                .map_err(|e| format!("could not stop the agent: {e}"))?;
            let until = Instant::now() + STOP_WAIT;
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let (seen, dialog) = read_screen(agent, &visible().await?);
                if at_prompt(seen.as_ref(), dialog) {
                    break;
                }
                if Instant::now() >= until {
                    return Err("the agent did not stop in time; the messages stay queued".into());
                }
            }
        }
    }
    let taken = with(|queues| queues.take_batch(session))?;
    type_taken(session, agent, taken).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_working_screen_can_steer_before_the_first_status_report() {
        let home = tempfile::tempdir().unwrap();
        let prompts = VecDeque::from([prompt("hello")]);
        let screen = ["────", ">", "────", "esc to cancel    auto · Gemini"].map(String::from);
        let key = steer(Agent::Antigravity, Some(home.path()), &screen, &prompts);
        assert_eq!(
            step(&State::Starting, Some(&State::Working), false, key),
            Step::Steer(Key::new("m").alt())
        );
    }

    #[test]
    fn blank_rows_below_the_input_do_not_interrupt_a_working_turn() {
        let home = tempfile::tempdir().unwrap();
        let prompts = VecDeque::from([prompt("hello")]);
        for (agent, screen, expected) in [
            (Agent::Codex, "• Working\n› ", Key::new("Enter")),
            (
                Agent::Pi,
                include_str!("../../agents/tests/screens/pi-working.txt"),
                Key::new("Enter"),
            ),
            (
                Agent::OpenCode,
                include_str!("../../agents/tests/screens/opencode-working.txt"),
                Key::new("Enter"),
            ),
            (
                Agent::Antigravity,
                "────\n>\n────\nesc to cancel",
                Key::new("m").alt(),
            ),
        ] {
            let decide = |rows: &[String]| {
                step(
                    &State::Working,
                    Some(&State::Working),
                    false,
                    steer(agent, Some(home.path()), rows, &prompts),
                )
            };
            let mut rows: Vec<_> = screen.lines().map(String::from).collect();
            let end = rows.len();
            rows.resize(end + 25, String::new());
            assert_eq!(decide(&rows), Step::Steer(expected));
            assert_eq!(decide(&rows[end..]), Step::Interrupt);
        }
    }

    #[test]
    fn ordinary_text_steers_only_at_a_working_input() {
        use tsumugi_model::Key;
        let enter = Key::new("Enter");
        for (agent, screen) in [
            (Agent::Codex, "• Working (2s • esc to interrupt)\n› "),
            (
                Agent::Pi,
                include_str!("../../agents/tests/screens/pi-working.txt"),
            ),
            (
                Agent::OpenCode,
                include_str!("../../agents/tests/screens/opencode-working.txt"),
            ),
        ] {
            let rows: Vec<_> = screen.lines().map(String::from).collect();
            let decide = |text: &str, dialog, screen: &[String]| {
                let prompts = VecDeque::from([prompt(text)]);
                step(
                    &State::Working,
                    Some(&State::Working),
                    dialog,
                    steer(agent, None, screen, &prompts),
                )
            };
            assert_eq!(decide("hello", false, &rows), Step::Steer(enter.clone()));
            assert!(matches!(decide("hello", true, &rows), Step::Refuse(_)));
            assert_eq!(decide("hello", false, &[]), Step::Interrupt);
            for command in ["!ls", "/help"] {
                assert_eq!(decide(command, false, &rows), Step::Interrupt);
            }
        }
    }

    use super::*;
    use tsumugi_model::testing::session;
    use tsumugi_model::{Rest, Wait};

    fn texts(prompts: Vec<Prompt>) -> Vec<String> {
        prompts.into_iter().map(|p| p.text).collect()
    }

    fn prompt(text: &str) -> Prompt {
        Prompt {
            id: new_id(),
            text: text.into(),
            images: Vec::new(),
        }
    }

    fn queues(directory: &Path, texts: &[&str]) -> Queues {
        let mut queues = Queues::open(directory);
        for text in texts {
            queues.push("a", Agent::Codex, prompt(text)).unwrap();
        }
        queues
    }

    fn codex(state: State) -> Session {
        session("a").agent(Agent::Codex).state(state).build()
    }

    #[test]
    fn queued_edit_refuses_side_chat_and_rolls_back_a_failed_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["one", "two"]);
        let ids = q.ids("a");
        q.hold("a", ids[1], 1).unwrap();
        assert!(q.for_side_chat("a", ids[0]).is_err());
        assert!(q.withdraw("a", ids[0]).is_ok());
        q.path = dir.path().into();
        assert!(q.edit("a", ids[1], 1, "edited".into()).is_err());
        assert_eq!(q.listed("a"), ["two"]);
        assert!(q.held.is_empty());
        assert_eq!(Queues::open(dir.path()).listed("a"), ["two"]);
    }

    #[tokio::test]
    async fn dropping_the_edit_connection_unblocks_the_head() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::environment::Environment::at("personal", dir.path()).unwrap();
        crate::environment::run(Some(env), async {
            with(|q| q.push("a", Agent::Codex, prompt("one"))).unwrap();
            let item = listed("a").1[0];
            let mut edits = Edits::default();
            edits
                .apply(tsumugi_protocol::Ask::HoldQueued {
                    session: "a".into(),
                    item,
                })
                .unwrap();
            assert!(with(|q| q.take_head("a")).unwrap().is_empty());
            drop(edits);
            assert_eq!(texts(with(|q| q.take_head("a")).unwrap()), ["one"]);
        })
        .await;
    }

    #[test]
    fn queued_edit_blocks_at_its_position_and_persists_with_images() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["one", "two", "three"]);
        let id = q.ids("a")[1];
        q.waiting.get_mut("a").unwrap().prompts[1]
            .images
            .push("x.png".into());
        q.hold("a", id, 1).unwrap();
        assert!(q.hold("a", id, 2).is_err());
        assert!(q.withdraw("a", id).is_err());
        assert_eq!(texts(q.take_batch("a").unwrap()), ["one"]);
        assert!(q.take_head("a").unwrap().is_empty());
        assert!(q.edit("a", id, 2, "wrong".into()).is_err());
        q.edit("a", id, 1, "new".into()).unwrap();
        let mut loaded = Queues::open(dir.path());
        let batch = loaded.take_batch("a").unwrap();
        assert_eq!(batch[0].images, [PathBuf::from("x.png")]);
        assert_eq!(texts(batch), ["new", "three"]);
        assert!(
            loaded
                .hold("a", id, 1)
                .unwrap_err()
                .contains("already sent")
        );
    }

    #[test]
    fn queued_edit_disconnect_and_empty_save_unblock_delivery() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["one", "two", "three"]);
        let ids = q.ids("a");
        q.hold("a", ids[0], 1).unwrap();
        q.hold("a", ids[1], 2).unwrap();
        q.disconnect(1);
        assert_eq!(texts(q.take_batch("a").unwrap()), ["one"]);
        q.edit("a", ids[1], 2, String::new()).unwrap();
        assert_eq!(texts(q.take_batch("a").unwrap()), ["three"]);
    }

    #[test]
    fn taking_one_queued_prompt_survives_reload_and_excludes_delivery() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["one", "two", "three"]);
        let id = q.ids("a")[1];
        q.waiting.get_mut("a").unwrap().prompts[1]
            .images
            .push("a.png".into());
        assert!(q.claim("a"));
        assert!(q.withdraw("a", id).is_err());
        q.release("a");
        q.cut("a", id).unwrap();
        assert!(q.withdraw("a", id).is_err());
        q.finish("a", false);
        let taken = q.withdraw("a", id).unwrap();
        assert_eq!(taken.text, "two");
        assert_eq!(taken.images, [PathBuf::from("a.png")]);
        let mut loaded = Queues::open(dir.path());
        assert!(
            loaded
                .withdraw("a", id)
                .unwrap_err()
                .contains("already sent")
        );
        assert_eq!(texts(loaded.take_batch("a").unwrap()), ["one", "three"]);
    }

    #[test]
    fn taking_a_queued_prompt_restores_its_position_on_save_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["one", "two", "three"]);
        let ids = q.ids("a");
        q.path = dir.path().to_owned();
        assert!(q.withdraw("a", ids[1]).is_err());
        assert_eq!(q.ids("a"), ids);
        assert_eq!(Queues::open(dir.path()).ids("a"), ids);
        assert!(q.claim("a"));
    }

    #[test]
    fn side_chat_claim_excludes_delivery_and_restores_the_same_position_on_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["one", "two", "three"]);
        q.waiting.get_mut("a").unwrap().prompts[1]
            .images
            .push("a.png".into());
        let id = q.waiting["a"].prompts[1].id;
        assert!(q.claim("a"));
        assert!(q.cut("a", id).is_err());
        q.release("a");
        let cut = q.cut("a", id).unwrap();
        assert_eq!(cut.prompt.images, [PathBuf::from("a.png")]);
        assert_eq!(cut.prompt.text, "two");
        assert!(q.claim_due(&[codex(State::Done)]).is_empty());
        assert_eq!(q.listed("a"), ["one", "three"]);
        q.push("b", Agent::Codex, prompt("other")).unwrap();
        // A work host that stops now finds the message again.
        assert_eq!(
            Queues::open(dir.path()).listed("a"),
            ["one", "two", "three"]
        );
        q.finish("a", false);
        assert_eq!(
            Queues::open(dir.path()).listed("a"),
            ["one", "two", "three"]
        );
        q.cut("a", id).unwrap();
        q.finish("a", true);
        assert_eq!(Queues::open(dir.path()).listed("a"), ["one", "three"]);
        assert!(q.cut("a", id).is_err());
        let first = q.take_head("a").unwrap();
        assert!(q.cut("a", first[0].id).is_err());
        assert_eq!(q.listed("a"), ["three"]);
    }

    #[test]
    fn side_chat_ids_survive_migration_of_identical_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let q = queues(dir.path(), &["same", "same"]);
        let mut old = serde_json::to_value(&q.waiting).unwrap();
        for entry in old["a"]["prompts"].as_array_mut().unwrap() {
            entry.as_object_mut().unwrap().remove("id");
        }
        std::fs::write(dir.path().join(FILE), serde_json::to_vec(&old).unwrap()).unwrap();
        let ids = || Queues::open(dir.path()).ids("a");
        let first = ids();
        assert_ne!(first[0], first[1]);
        assert_eq!(ids(), first);
    }

    #[test]
    fn queued_prompts_outlast_a_restart_in_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        queues(dir.path(), &["one", "two"]);

        assert_eq!(Queues::open(dir.path()).listed("a"), ["one", "two"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[tokio::test]
    async fn another_environments_listing_cannot_drop_queued_prompts() {
        use crate::environment::{Environment, run};

        let dir = tempfile::tempdir().unwrap();
        let a = Environment::at("personal", dir.path()).unwrap();
        let b = Environment::at("work", dir.path()).unwrap();
        run(Some(a.clone()), async {
            with(|q| q.push("a", Agent::Codex, prompt("one"))).unwrap();
        })
        .await;
        run(Some(b), async {
            tick(&[]);
            assert!(listed("a").0.is_empty());
        })
        .await;
        run(Some(a), async {
            assert_eq!(listed("a").0, ["one"]);
            assert_eq!(
                Queues::open(&crate::paths::instance_state()).listed("a"),
                ["one"]
            );
        })
        .await;
    }

    #[test]
    fn an_unreadable_queue_file_is_set_aside_rather_than_written_over() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{").unwrap();

        assert!(Queues::open(dir.path()).listed("a").is_empty());
        assert!(dir.path().join("queued-prompts.json.bad").exists());
    }

    #[test]
    fn a_prompt_of_images_alone_is_listed_by_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = Queues::open(dir.path());
        let images = vec!["/a.png".into(), "/b.png".into()];
        let text = String::new();
        queues
            .push(
                "a",
                Agent::Codex,
                Prompt {
                    id: new_id(),
                    text,
                    images,
                },
            )
            .unwrap();

        assert_eq!(queues.listed("a"), ["[Image] [Image]"]);
    }

    #[test]
    fn a_session_takes_only_so_many_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["x"; LIMIT]);

        assert!(queues.push("a", Agent::Codex, prompt("more")).is_err());
        assert_eq!(queues.listed("a").len(), LIMIT);
    }

    #[test]
    fn a_batch_in_flight_counts_toward_the_queue_limit_until_typed() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["x"; LIMIT - 1]);
        assert!(q.claim("a"));
        let taken = q.take_batch("a").unwrap();
        q.push("a", Agent::Codex, prompt("last")).unwrap();
        assert!(q.push("a", Agent::Codex, prompt("extra")).is_err());
        q.restore("a", Agent::Codex, taken);
        q.release("a");
        assert_eq!(q.listed("a").len(), LIMIT);

        assert!(q.claim("a"));
        q.take_head("a").unwrap();
        assert!(q.push("a", Agent::Codex, prompt("extra")).is_err());
        q.typed("a", Instant::now());
        q.release("a");
        q.push("a", Agent::Codex, prompt("next")).unwrap();
    }

    #[test]
    fn a_side_chat_keeps_its_place_within_the_queue_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queues(dir.path(), &["x"; LIMIT]);
        let id = q.ids("a")[0];
        q.cut("a", id).unwrap();
        assert!(q.push("a", Agent::Codex, prompt("extra")).is_err());
        q.finish("a", false);
        assert_eq!(q.listed("a").len(), LIMIT);
    }

    #[test]
    fn a_session_is_due_only_once_its_turn_ended_and_it_is_not_at_rest() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["one"]);

        for state in [State::Working, State::Waiting(Wait::Input), State::Failed] {
            assert!(queues.claim_due(&[codex(state)]).is_empty());
        }
        let resting = session("a")
            .agent(Agent::Codex)
            .state(State::Done)
            .rest(Rest::Hibernated)
            .build();
        assert!(queues.claim_due(&[resting]).is_empty());
        for state in [State::Background, State::Done] {
            assert_eq!(
                queues.claim_due(&[codex(state)]),
                [("a".to_string(), Agent::Codex)]
            );
            queues.release("a");
        }
        queues.claim("a");
        assert!(queues.claim_due(&[codex(State::Done)]).is_empty());
    }

    #[test]
    fn prompts_go_first_in_first_out_one_a_turn() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["one", "two"]);
        let start = Instant::now();
        let done = [codex(State::Done)];

        assert_eq!(queues.claim_due(&done).len(), 1);
        assert_eq!(texts(queues.take_head("a").unwrap()), ["one"]);
        queues.typed("a", start);
        queues.release("a");

        queues.observe(&done, start + Duration::from_secs(2));
        assert!(queues.claim_due(&done).is_empty(), "no turn seen yet");

        queues.observe(&[codex(State::Working)], start + Duration::from_secs(4));
        assert_eq!(queues.claim_due(&done).len(), 1);
        assert_eq!(texts(queues.take_head("a").unwrap()), ["two"]);
        assert!(queues.listed("a").is_empty());
    }

    #[test]
    fn a_prompt_that_started_no_turn_holds_the_next_back_only_so_long() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["two"]);
        let start = Instant::now();
        queues.typed("a", start);

        queues.observe(&[codex(State::Done)], start + TURN_START);

        assert_eq!(queues.claim_due(&[codex(State::Done)]).len(), 1);
    }

    #[test]
    fn a_new_prompt_does_not_overtake_one_being_taken_in() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["one"]);
        assert!(queues.pending("a"));
        queues.claim("a");
        queues.take_head("a").unwrap();
        assert!(queues.pending("a"));
        queues.typed("a", Instant::now());
        queues.release("a");
        assert!(queues.pending("a"));
        assert!(!queues.pending("b"));
    }

    #[test]
    fn a_failed_save_blocks_delivery_until_the_queue_can_be_saved() {
        for batch in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut q = queues(dir.path(), &["one", "two", "/command"]);
            let ids = q.ids("a");
            let take = |q: &mut Queues| {
                if batch {
                    q.take_batch("a")
                } else {
                    q.take_head("a")
                }
            };
            let path = q.path.clone();
            q.path = dir.path().to_owned();
            assert!(take(&mut q).is_err());
            assert_eq!(q.ids("a"), ids);
            assert!(!q.in_flight.contains_key("a"));
            assert_eq!(Queues::open(dir.path()).ids("a"), ids);
            q.path = path;
            let sent = texts(take(&mut q).unwrap());
            let count = if batch { 2 } else { 1 };
            assert_eq!(sent, &["one", "two"][..count]);
            assert_eq!(Queues::open(dir.path()).ids("a"), ids[count..]);
        }
    }

    #[test]
    fn what_was_refused_goes_back_to_the_head() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["one", "two", "three"]);
        let taken = queues.take_batch("a").unwrap();
        queues.push("a", Agent::Codex, prompt("four")).unwrap();

        queues.restore("a", Agent::Codex, taken);

        assert_eq!(queues.listed("a"), ["one", "two", "three", "four"]);
    }

    #[test]
    fn what_waits_for_a_session_that_ended_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["one"]);

        queues.observe(&[], Instant::now());

        assert!(Queues::open(dir.path()).listed("a").is_empty());
    }

    #[test]
    fn sending_now_takes_all_but_sends_a_command_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut queues = queues(dir.path(), &["one", "two", "!ls", "/compact", "three"]);

        assert_eq!(texts(queues.take_batch("a").unwrap()), ["one", "two"]);
        assert_eq!(texts(queues.take_batch("a").unwrap()), ["!ls"]);
        assert_eq!(texts(queues.take_batch("a").unwrap()), ["/compact"]);
        assert_eq!(texts(queues.take_batch("a").unwrap()), ["three"]);
    }

    #[test]
    fn prompts_sent_at_once_are_parted_by_a_blank_line_with_every_image() {
        let image = |text: &str, path: &str| Prompt {
            id: new_id(),
            text: text.into(),
            images: vec![path.into()],
        };

        let (text, images) = joined(&[image("one", "/a.png"), image("", "/b.png"), prompt("two")]);

        assert_eq!(text, "one\n\ntwo");
        assert_eq!(images, [PathBuf::from("/a.png"), PathBuf::from("/b.png")]);
    }

    #[test]
    fn an_agent_at_its_prompt_is_sent_no_key_and_a_dialog_takes_none() {
        let step =
            |reported: &State, seen: Option<&State>, dialog| step(reported, seen, dialog, None);
        assert_eq!(
            step(&State::Working, Some(&State::Idle), false),
            Step::Type,
            "a second Escape clears or rewinds"
        );
        assert_eq!(
            step(&State::Working, Some(&State::Working), false),
            Step::Interrupt
        );
        assert_eq!(step(&State::Working, None, false), Step::Interrupt);
        assert!(matches!(
            step(&State::Working, Some(&State::Working), true),
            Step::Refuse(_)
        ));
        assert!(matches!(
            step(&State::Waiting(Wait::Permission), None, false),
            Step::Refuse(_)
        ));
        assert!(matches!(step(&State::Done, None, false), Step::Refuse(_)));
    }
}
