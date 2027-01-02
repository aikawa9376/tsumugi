//! What the work host keeps read while windows show it, and the sessions
//! it lists whatever they show. Each fact is read on its own beat or when it
//! comes into sight, with one reading shared across windows that show it.
//! The watchers record what they read as changes of the work.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::watch;
use tsumugi_model::{Session, TerminalSession};
use tsumugi_protocol::{Change, Event, Sight};

use crate::work::{Host, Seen, Sent, WindowId};

pub(crate) mod auto_nudge;
pub(crate) mod behind;
mod branches;
pub(crate) mod budget;
mod commands;
mod config;
mod context;
pub(crate) mod conversation;
mod dialog;
mod entries;
mod files;
mod github;
mod history;
pub(crate) mod hold;
mod marks;
pub(crate) mod models;
mod offers;
mod owners;
mod past;
mod place;
mod processes;
mod repository;
mod search;
mod session_questions;
pub(crate) mod sessions;
mod standings;
pub(crate) mod stuck;
mod suggestions;
mod system;
mod task_overlaps;
pub(crate) mod task_usage;
mod timeline;
mod turn_snapshots;
mod usage;

pub(crate) use past::{PastKept, past_kept, preview as past_preview};
pub use sessions::read_sessions;
pub(crate) use usage::polled;

/// What tells a window an event; it never waits.
pub type Outbox = Arc<dyn Fn(WindowId, Event) + Send + Sync>;

/// What a watcher reaches the host through.
#[derive(Clone)]
pub struct Watched {
    pub(crate) slack: Arc<crate::bots::slack::Workers>,
    publications: Arc<AtomicU64>,
    host: Arc<Mutex<Host>>,
    events: Outbox,
    seen: watch::Receiver<Vec<Seen>>,
    again: watch::Receiver<u64>,
    relist: watch::Receiver<u64>,
    commands: watch::Receiver<u64>,
    inputs: watch::Receiver<BTreeMap<u128, u64>>,
    budgets: Arc<Mutex<crate::delegation::budget::Statuses>>,
    linked_pulls: Arc<Mutex<github::LinkedReads>>,
    github_changed: Arc<tokio::sync::Notify>,
    pull_request_comments: Arc<crate::pull_request_comments::Watch>,
    usage_readings: Arc<crate::usage_guard::Readings>,
}

impl Watched {
    pub fn new(host: Arc<Mutex<Host>>, events: Outbox) -> Self {
        let (
            seen,
            again,
            relist,
            commands,
            inputs,
            pull_request_comments,
            usage_readings,
            publications,
        ) = {
            let host = lock(&host);
            (
                host.seen(),
                host.again(),
                host.relist(),
                host.commands_wanted(),
                host.inputs(),
                host.pull_request_comments.clone(),
                host.usage_readings.clone(),
                host.publications.clone(),
            )
        };
        Self {
            host,
            slack: Arc::default(),
            publications,
            events,
            seen,
            again,
            relist,
            commands,
            inputs,
            budgets: Arc::default(),
            linked_pulls: Arc::default(),
            github_changed: Arc::default(),
            pull_request_comments,
            usage_readings,
        }
    }

    /// What is known of the accounts' usage, for the starts judged by it.
    pub(crate) fn usage_readings(&self) -> Arc<crate::usage_guard::Readings> {
        self.usage_readings.clone()
    }

    pub(crate) fn pull_request_comments(&self) -> &crate::pull_request_comments::Watch {
        &self.pull_request_comments
    }

    pub(crate) fn task_overlaps(
        &self,
        folder: &std::path::Path,
    ) -> Vec<tsumugi_protocol::TaskOverlap> {
        let host = self.host();
        let Some(warnings) = host.task_overlaps.get(folder) else {
            return Vec::new();
        };
        let active: std::collections::BTreeSet<_> = host
            .work()
            .tree()
            .local_issues
            .iter()
            .filter(|issue| task_overlaps::active(issue))
            .map(|issue| issue.number)
            .collect();
        warnings
            .iter()
            .filter(|warning| {
                warning
                    .sides
                    .iter()
                    .all(|side| active.contains(&side.number))
            })
            .cloned()
            .collect()
    }

    /// What every window shows now, with the session each shows.
    pub(crate) fn seen(&self) -> Vec<Seen> {
        self.seen.borrow().clone()
    }

    fn budgets(&self) -> crate::delegation::budget::Statuses {
        lock(&self.budgets).clone()
    }

    fn set_budgets(&self, budgets: crate::delegation::budget::Statuses) {
        *lock(&self.budgets) = budgets;
    }

    /// What every window shows now.
    fn sights(&self) -> Vec<Sight> {
        self.seen.borrow().iter().map(|s| s.sight.clone()).collect()
    }

    /// When the user last typed into each session, by its terminal.
    fn inputs(&self) -> BTreeMap<u128, u64> {
        self.inputs.borrow().clone()
    }

    pub(crate) fn host(&self) -> MutexGuard<'_, Host> {
        lock(&self.host)
    }

    /// Hand `command` for the session working in `dir` to a window, which
    /// renders the browser pages, and wait for what it makes of it.
    pub(crate) async fn browse(
        &self,
        dir: std::path::PathBuf,
        command: tsumugi_protocol::BrowserCommand,
    ) -> Result<tsumugi_protocol::BrowserResult, String> {
        let (relay, window) = {
            let host = self.host();
            (host.browser(), host.command_window())
        };
        let wait = command.allowance(crate::browser::WAIT);
        relay
            .call(
                window,
                |window, event| self.tell(window, event),
                dir,
                command,
                wait,
            )
            .await
    }

    /// A window answered the browser command numbered `call`.
    pub(crate) fn browsed(&self, call: u64, result: tsumugi_protocol::BrowserResult) {
        let relay = self.host().browser();
        relay.answered(call, result);
    }

    /// Tell `window` `event`, which is not a change of the work.
    pub(crate) fn tell(&self, window: WindowId, event: Event) {
        (self.events)(window, event);
    }

    /// Send each window what is for it, while the host is still held.
    fn send(&self, sent: Vec<Sent>) {
        for (window, event) in sent {
            (self.events)(window, event);
        }
    }

    pub(crate) fn refresh_session_question(&self, session: &str) {
        self.host().refresh_session_question(session);
    }

    /// Place `terminal`, which was opened, in every window's tree.
    pub(crate) fn terminal_opened(&self, terminal: TerminalSession) {
        let mut host = self.host();
        let sent = host.terminal_opened(terminal);
        self.send(sent);
    }

    /// Leave the terminal `id`, which ended, out of every window's tree.
    pub(crate) fn terminal_closed(&self, id: u128) {
        let mut host = self.host();
        let sent = host.terminal_closed(id);
        self.send(sent);
    }

    /// Reuse the stage a pull request tab already read for any linked views.
    pub(crate) fn read_pull_thread(
        &self,
        repository: &std::path::Path,
        number: u64,
        thread: Option<&tsumugi_model::github::Thread>,
        started: std::time::Instant,
    ) {
        let Some(key) = self.pull_key(repository, number, thread) else {
            return;
        };
        let read = thread.and_then(|thread| {
            Some(tsumugi_model::github::LinkedPull {
                key: key.clone(),
                title: thread.item.title.clone(),
                url: thread.item.url.clone(),
                stage: Some(thread.pull_stage()?),
                stale: false,
            })
        });
        if let Some(link) = &read {
            self.pull_request_comments.sight(self, link);
        }
        lock(&self.linked_pulls).keep(key, read, started);
        self.github_changed.notify_one();
    }

    /// A GitHub state or reviewer write makes the shared reads due again.
    pub(crate) fn pull_changed(&self, repository: &std::path::Path, number: u64) {
        if let Some(key) = self.pull_key(repository, number, None) {
            if let Ok(normalized) =
                tsumugi_vcs::github::checked_pull_key(&key.repository, key.number)
            {
                self.pull_request_comments.hint(self, &normalized);
            }
            lock(&self.linked_pulls).invalidate(key);
        }
        self.github_changed.notify_one();
    }

    fn pull_key(
        &self,
        repository: &std::path::Path,
        number: u64,
        thread: Option<&tsumugi_model::github::Thread>,
    ) -> Option<tsumugi_model::github::PullKey> {
        use tsumugi_model::github::PullKey;
        let slug = thread
            .and_then(|thread| {
                let path = thread.item.url.strip_prefix("https://github.com/")?;
                let (slug, _) = path.split_once("/pull/")?;
                Some(slug.to_owned())
            })
            .or_else(|| {
                self.host()
                    .work()
                    .tree()
                    .github
                    .get(repository)
                    .map(|read| read.slug.clone())
            })?;
        Some(PullKey {
            repository: slug,
            number,
        })
    }

    /// List the sessions again now.
    pub(crate) fn relist(&self) {
        self.host().ask_relist();
    }

    /// Read again now what the windows show.
    pub(crate) fn read_again(&self) {
        self.host().ask_again();
    }

    /// A cached read is due again when this number changes.
    fn read_request(&self) -> u64 {
        *self.again.borrow()
    }

    pub(crate) fn publication_revision(&self) -> u64 {
        self.publications.load(Ordering::Acquire)
    }

    /// Tell each window what changed of what it shows of what was read.
    pub(crate) fn record<C: Into<Change>>(&self, changes: impl IntoIterator<Item = C>) {
        // Told while the host is held, so patches go out in the order they
        // were made, whichever watcher made them.
        let mut host = self.host();
        let sent = host.record(changes);
        self.send(sent);
    }

    /// As [`Watched::record`], for the windows whose sight `to` takes.
    fn record_to<C: Into<Change>>(
        &self,
        changes: impl IntoIterator<Item = C>,
        to: impl Fn(&Sight) -> bool,
    ) {
        let mut host = self.host();
        let sent = host.record_to(changes, to);
        self.send(sent);
    }

    /// As [`Watched::record_to`], with the sessions and terminals read since
    /// [`Host::begin_reading`].
    fn record_listed(&self, listed: tsumugi_protocol::Listed, to: impl Fn(&Sight) -> bool) {
        let mut host = self.host();
        let sent = host.record_listed(listed, to);
        self.send(sent);
    }

    /// Tell `window` what was read for what it alone asked.
    fn record_for<C: Into<Change>>(&self, window: WindowId, changes: impl IntoIterator<Item = C>) {
        let mut host = self.host();
        let sent = host.record_for(window, changes);
        self.send(sent.into_iter().collect());
    }

    /// Until what `part` takes of what the windows show changes.
    async fn sight_changes<T: PartialEq>(
        seen: &mut watch::Receiver<Vec<Seen>>,
        before: Option<T>,
        part: &impl Fn(&[Seen]) -> T,
    ) {
        let was = part(&seen.borrow_and_update());
        if before.is_some_and(|before| before != was) {
            return;
        }
        loop {
            if seen.changed().await.is_err() {
                // The host is gone; only the beat is left.
                std::future::pending::<()>().await;
            }
            if part(&seen.borrow_and_update()) != was {
                return;
            }
        }
    }

    /// Until `raised` is raised.
    async fn raised(raised: &mut watch::Receiver<u64>) {
        if raised.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    async fn wait_picker(&mut self, seen: &[Seen]) {
        self.wait_since(Duration::from_secs(300), seen, |windows| {
            windows.iter().map(|w| w.picker_sight).collect::<Vec<_>>()
        })
        .await;
    }

    /// Wait `every`, or less once what `part` takes of what the windows
    /// show changes or a window asks for everything read again.
    async fn wait<T: PartialEq>(&mut self, every: Duration, part: impl Fn(&[Seen]) -> T) {
        tokio::select! {
            _ = tokio::time::sleep(every) => {}
            _ = Self::sight_changes(&mut self.seen, None, &part) => {}
            _ = Self::raised(&mut self.again) => {}
        }
    }

    /// Also notice a sight that changed while this watcher was reading.
    async fn wait_since<T: PartialEq>(
        &mut self,
        every: Duration,
        seen: &[Seen],
        part: impl Fn(&[Seen]) -> T,
    ) {
        tokio::select! {
            _ = tokio::time::sleep(every) => {}
            _ = Self::sight_changes(&mut self.seen, Some(part(seen)), &part) => {}
            _ = Self::raised(&mut self.again) => {}
        }
    }

    /// Wait `every`, or less once what `part` takes of what the windows
    /// show changes or a window asks for the sessions listed again; whether
    /// one asked.
    async fn wait_listing<T: PartialEq>(
        &mut self,
        every: Duration,
        part: impl Fn(&[Seen]) -> T,
    ) -> bool {
        tokio::select! {
            _ = tokio::time::sleep(every) => false,
            _ = Self::sight_changes(&mut self.seen, None, &part) => false,
            _ = Self::raised(&mut self.relist) => true,
            _ = Self::raised(&mut self.again) => true,
        }
    }

    /// Wait until what `part` takes of what the windows show changes, or a
    /// window asks for the commands `/` offers again.
    async fn wait_commands<T: PartialEq>(&mut self, seen: &[Seen], part: impl Fn(&[Seen]) -> T) {
        tokio::select! {
            _ = Self::sight_changes(&mut self.seen, Some(part(seen)), &part) => {}
            _ = Self::raised(&mut self.commands) => {}
        }
    }
}

/// Each distinct value `part` takes of `sights`, in the order first seen.
fn distinct<S, T: PartialEq>(sights: &[S], part: impl Fn(&S) -> Option<T>) -> Vec<T> {
    let mut found = Vec::new();
    for value in sights.iter().filter_map(part) {
        if !found.contains(&value) {
            found.push(value);
        }
    }
    found
}

/// Each session a window whose sight `wants` takes shows, once, with
/// whether one of the windows showing it is on its overview.
fn shown_sessions(seen: &[Seen], wants: impl Fn(&Sight) -> bool) -> Vec<(Session, bool)> {
    let mut found: Vec<(Session, bool)> = Vec::new();
    for s in seen.iter().filter(|s| wants(&s.sight)) {
        let Some(session) = &s.session else {
            continue;
        };
        match found.iter_mut().find(|(f, _)| f.id == session.id) {
            Some((_, overview)) => *overview |= s.sight.overview,
            None => found.push((session.clone(), s.sight.overview)),
        }
    }
    found
}

/// The context to ask `agent` in the login kept in `home`, none for its own
/// environment, through: a shown session's, as it was started, when one runs
/// there; else that of a profile the settings in force run there; none when
/// no profile does.
async fn asked_in(
    seen: &[Seen],
    agent: tsumugi_model::Agent,
    home: Option<&std::path::Path>,
) -> Option<tsumugi_agents::AgentContext> {
    let shown = seen
        .iter()
        .filter_map(|s| s.session.as_ref())
        .filter(|s| s.agent == agent && s.home.as_deref() == home);
    for session in shown {
        if let Ok(context) = crate::programs::of_session(session).await {
            return Some(context);
        }
    }
    crate::programs::logins(&crate::settings::current())
        .into_iter()
        .find(|c| c.agent() == agent && c.home.as_deref() == home)
}

fn lock<T>(host: &Mutex<T>) -> MutexGuard<'_, T> {
    host.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The watcher of the configuration, which the windows work by from the
/// first, run in the background for as long as the process lives.
pub fn start_config(watched: Watched) {
    crate::environment::spawn(config::watch(watched));
}

/// Every watcher, run in the background for as long as the process lives.
pub fn start(watched: Watched) {
    let (jobs, histories, redraws, quits) = {
        let mut host = watched.host();
        (
            host.take_jobs(),
            host.take_histories(),
            host.take_redraws(),
            host.take_quits(),
        )
    };
    if let Some(jobs) = jobs {
        crate::environment::spawn(crate::jobs::run(watched.clone(), jobs));
    }
    if let Some(histories) = histories {
        crate::environment::spawn(history::watch(watched.clone(), histories));
    }
    if let Some(redraws) = redraws {
        crate::environment::spawn(dialog::watch(watched.clone(), redraws));
    }
    if let Some(quits) = quits {
        crate::environment::spawn(crate::jobs::quit(quits));
    }
    crate::environment::spawn(sessions::watch(watched.clone()));
    crate::environment::spawn(task_overlaps::watch(watched.clone()));
    crate::environment::spawn(marks::watch(watched.clone()));
    crate::environment::spawn(standings::watch(watched.clone()));
    crate::environment::spawn(past::watch(watched.clone()));
    crate::environment::spawn(offers::watch(watched.clone()));
    crate::environment::spawn(owners::watch(watched.clone()));
    crate::environment::spawn(files::watch(watched.clone()));
    crate::environment::spawn(branches::watch(watched.clone()));
    crate::environment::spawn(search::watch(watched.clone()));
    crate::environment::spawn(commands::watch(watched.clone()));
    crate::environment::spawn(place::watch(watched.clone()));
    crate::environment::spawn(entries::watch(watched.clone()));
    crate::environment::spawn(github::watch(watched.clone()));
    crate::environment::spawn(crate::pull_request_comments::watch(watched.clone()));
    crate::environment::spawn(repository::watch(watched.clone()));
    crate::environment::spawn(conversation::watch(watched.clone()));
    crate::environment::spawn(task_usage::watch(watched.clone()));
    crate::environment::spawn(session_questions::watch(watched.clone()));
    crate::environment::spawn(context::watch(watched.clone()));
    crate::environment::spawn(usage::watch(watched.clone()));
    crate::environment::spawn(processes::watch(watched.clone()));
    crate::environment::spawn(timeline::watch(watched.clone()));
    crate::environment::spawn(turn_snapshots::watch(watched.clone()));
    crate::environment::spawn(turn_snapshots::retire());
    crate::environment::spawn(suggestions::watch(watched.clone()));
    crate::environment::spawn(system::watch(watched));
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    use tsumugi_protocol::{CommandsSight, HostPath, Request};

    async fn switch_during_read(first: Sight, next: Sight, run: impl AsyncFnOnce(Watched)) {
        let mut host = Host::default();
        host.handle(WindowId(1), Request::Watch(Box::new(first.clone())));
        host.handle(WindowId(2), Request::Watch(Box::new(next.clone())));
        // Both windows accept results, but the watcher sees only the first
        // until it sends that result, just before it starts waiting.
        let (shown, seen) = watch::channel(vec![Seen {
            sight: first,
            ..Default::default()
        }]);
        let (sent, mut received) = tokio::sync::mpsc::unbounded_channel();
        let mut watched = Watched::new(
            Arc::new(Mutex::new(host)),
            Arc::new(move |window, _| {
                if window == WindowId(1) {
                    shown.send_replace(vec![Seen {
                        sight: next.clone(),
                        ..Default::default()
                    }]);
                }
                sent.send(window).unwrap();
            }),
        );
        watched.seen = seen;
        tokio::select! {
            _ = run(watched) => panic!("watcher stopped"),
            _ = tokio::time::sleep(Duration::from_secs(5)) => panic!("missed the switch"),
            _ = async {
                assert_eq!(received.recv().await, Some(WindowId(1)));
                assert_eq!(received.recv().await, Some(WindowId(2)));
            } => {}
        }
    }

    #[tokio::test]
    async fn place_notices_a_switch_during_read() {
        let dir = tempfile::tempdir().unwrap();
        let place = |name: &str| Sight {
            place: Some(HostPath::local(dir.path().join(name))),
            ..Default::default()
        };
        switch_during_read(place("a"), place("b"), place::watch).await;
    }

    #[tokio::test]
    async fn commands_notice_a_switch_during_read() {
        let commands = |dir: &str| Sight {
            commands: Some(CommandsSight {
                agent: tsumugi_model::Agent::Generic,
                home: None,
                dir: dir.into(),
            }),
            ..Default::default()
        };
        switch_during_read(commands("/a"), commands("/b"), commands::watch).await;
    }
}
