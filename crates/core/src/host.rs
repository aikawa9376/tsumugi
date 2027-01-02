//! What the window knows of each environment's work host: whether they
//! speak, and the work as that host last described it.

use std::collections::BTreeMap;

use tsumugi_model::{EnvironmentId, Session};
use tsumugi_protocol::{
    DetailsWork, Event, Request, SPOKEN, Sight, Told, Version, WorkPatch, WorkSnapshot,
};

use crate::chrome::status_line;
use crate::content::Tab;
use crate::effect::Effect;
use crate::settings::Settings;
use crate::state::ViewState;
use crate::tree::{self, Place, nav};

/// How the window stands with the work host.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Link {
    /// The window said hello and waits for the answer.
    #[default]
    Opening,
    /// They work together in `version`.
    Ready { version: Version },
    /// They share no version; the host speaks these.
    Refused { versions: Vec<Version> },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Host {
    pub link: Link,
    /// The work as of the last snapshot and the patches after it, or none
    /// before the first snapshot.
    pub work: Option<WorkSnapshot>,
    /// A snapshot was asked for and has not come yet.
    resyncing: bool,
    // A restarted host can reuse the last sequence number.
    snapshots: u64,
    /// How often the sessions and terminals were listed anew, which a patch of
    /// anything else leaves alone.
    listings: u64,
    pub(crate) settings: std::sync::Arc<Settings>,
    /// What the host was last asked to keep read.
    pub(crate) watched: Sight,
    /// What the environment is called, once the window is told.
    name: Option<String>,
    /// The environment is on a work machine, not this computer.
    remote: bool,
    /// The failure the host last told, said once until its work comes
    /// again: a link that cannot reach its host tells it at every try.
    failed: Option<String>,
    latest_pull_comments: BTreeMap<tsumugi_model::github::PullKey, u64>,
}

pub(crate) type Revision = (u64, tsumugi_protocol::Seq);

impl Host {
    pub(crate) fn failed(&self) -> bool {
        self.failed.is_some()
    }

    pub(crate) fn versioned_work(&self) -> Option<(Revision, &WorkSnapshot)> {
        self.work.as_ref().map(|w| ((self.snapshots, w.seq), w))
    }

    /// Changes as [`Self::versioned_work`]'s revision does, but only with
    /// what is listed.
    pub(crate) fn listing_revision(&self) -> u64 {
        self.listings
    }

    /// What the host was last asked to keep read.
    pub fn watched(&self) -> &Sight {
        &self.watched
    }

    /// The host with its work as [`WorkSnapshot::without_details`] has it.
    pub fn without_details(&self) -> Host {
        let Host {
            link,
            work,
            settings,
            snapshots,
            listings,
            resyncing,
            watched,
            name,
            remote,
            failed,
            latest_pull_comments,
        } = self;
        Host {
            link: link.clone(),
            work: work.as_ref().map(WorkSnapshot::without_details),
            settings: settings.clone(),
            snapshots: *snapshots,
            listings: *listings,
            resyncing: *resyncing,
            watched: watched.clone(),
            name: name.clone(),
            remote: *remote,
            failed: failed.clone(),
            latest_pull_comments: latest_pull_comments.clone(),
        }
    }

    /// Whether `held`, a copy made by [`Self::without_details`], still tells
    /// what this host does besides what it read for the details.
    pub fn same_but_details(&self, held: &Host) -> bool {
        let Host {
            link,
            work,
            settings,
            snapshots,
            listings,
            resyncing,
            watched,
            name,
            remote,
            failed,
            latest_pull_comments,
        } = self;
        *link == held.link
            && *snapshots == held.snapshots
            && *listings == held.listings
            && *settings == held.settings
            && match (work, &held.work) {
                (Some(work), Some(held)) => work.same_but_details(held),
                (None, None) => true,
                _ => false,
            }
            && *resyncing == held.resyncing
            && *watched == held.watched
            && *name == held.name
            && *remote == held.remote
            && *failed == held.failed
            && *latest_pull_comments == held.latest_pull_comments
    }
}

/// What the host read for the details of each environment's work, which the
/// window holds apart from the rest of the work: it changes every second or
/// two, the rest when the user does something.
pub type Readings = BTreeMap<EnvironmentId, DetailsWork>;

/// An environment's work and what was read for its details, as two parts
/// held apart, read together without copying either.
#[derive(Debug, Clone, Copy)]
pub struct Work<'a> {
    work: &'a WorkSnapshot,
    pub details: &'a DetailsWork,
}

impl<'a> Work<'a> {
    pub fn new(work: &'a WorkSnapshot, details: &'a DetailsWork) -> Self {
        Self { work, details }
    }

    /// `work` as it was told, with its details in it.
    pub fn whole(work: &'a WorkSnapshot) -> Self {
        Self::new(work, &work.details)
    }

    /// The work without its details, where they are not read.
    pub fn work(&self) -> &'a WorkSnapshot {
        self.work
    }
}

impl std::ops::Deref for Work<'_> {
    type Target = WorkSnapshot;

    fn deref(&self) -> &WorkSnapshot {
        self.work
    }
}

/// The host of each environment the window shows, held apart: the same
/// session id in two of them is two sessions.
#[derive(Debug, Clone, PartialEq)]
pub struct Hosts {
    /// The window's own environment, the one it was opened in: what it
    /// starts goes there, and its work heads the tree.
    pub environment: EnvironmentId,
    /// Ordered by environment, so whatever lists them lists them alike each
    /// time. Always holds the host of `environment`.
    each: BTreeMap<EnvironmentId, Host>,
}

impl Default for Hosts {
    fn default() -> Self {
        let environment = EnvironmentId::default();
        Self {
            each: BTreeMap::from([(environment.clone(), Host::default())]),
            environment,
        }
    }
}

impl Hosts {
    /// The host of the window's own environment.
    pub fn own(&self) -> &Host {
        &self.each[&self.environment]
    }

    pub(crate) fn own_mut(&mut self) -> &mut Host {
        self.each.entry(self.environment.clone()).or_default()
    }

    pub fn get(&self, environment: &EnvironmentId) -> Option<&Host> {
        self.each.get(environment)
    }

    /// Keep the window's overrides for its own environment only.
    pub fn settings<'a>(
        &'a self,
        environment: &EnvironmentId,
        local: &'a Settings,
    ) -> &'a Settings {
        if environment == &self.environment {
            local
        } else {
            static DEFAULT: std::sync::LazyLock<Settings> =
                std::sync::LazyLock::new(Settings::default);
            self.get(environment)
                .map_or(&*DEFAULT, |host| host.settings.as_ref())
        }
    }

    /// The work of `environment`'s host, none before its first snapshot or
    /// for an environment the window has not heard from.
    pub fn work(&self, environment: &EnvironmentId) -> Option<&WorkSnapshot> {
        self.get(environment).and_then(|h| h.work.as_ref())
    }

    /// The work of the window's own environment, as `whole` has it.
    pub fn own_work(&self) -> Option<Work<'_>> {
        self.own().work.as_ref().map(Work::whole)
    }

    /// The work of `environment` with its details in it as told, for
    /// whatever holds the work whole.
    pub fn whole(&self, environment: &EnvironmentId) -> Option<Work<'_>> {
        self.work(environment).map(Work::whole)
    }

    /// The work of `environment` read with `readings`, what was read for
    /// its details, where the window holds them apart.
    pub fn joined<'a>(
        &'a self,
        environment: &EnvironmentId,
        readings: &'a Readings,
    ) -> Option<Work<'a>> {
        static NONE: std::sync::OnceLock<DetailsWork> = std::sync::OnceLock::new();
        let work = self.work(environment)?;
        let details = readings
            .get(environment)
            .unwrap_or_else(|| NONE.get_or_init(DetailsWork::default));
        Some(Work::new(work, details))
    }

    /// These hosts without what they read for the details, to hold apart
    /// from [`Self::readings`].
    pub fn without_details(&self) -> Hosts {
        Hosts {
            environment: self.environment.clone(),
            each: self
                .each
                .iter()
                .map(|(environment, host)| (environment.clone(), host.without_details()))
                .collect(),
        }
    }

    /// Whether `held`, a copy made by [`Self::without_details`], still tells
    /// all of these hosts but what they read for the details, with nothing
    /// copied to find out.
    pub fn same_but_details(&self, held: &Hosts) -> bool {
        self.environment == held.environment
            && self.each.len() == held.each.len()
            && self
                .each
                .iter()
                .zip(&held.each)
                .all(|((a, host), (b, held))| a == b && host.same_but_details(held))
    }

    /// What each environment's host read for the details.
    pub fn readings(&self) -> Readings {
        self.each
            .iter()
            .filter_map(|(environment, host)| {
                let work = host.work.as_ref()?;
                Some((environment.clone(), work.details.clone()))
            })
            .collect()
    }

    /// Whether `held`, made by [`Self::readings`], is what each environment's
    /// host read for the details, with nothing copied to find out.
    pub fn same_readings(&self, held: &Readings) -> bool {
        let mut each = self.each.iter().filter_map(|(environment, host)| {
            host.work.as_ref().map(|work| (environment, &work.details))
        });
        let mut held = held.iter();
        loop {
            match (each.next(), held.next()) {
                (None, None) => return true,
                (Some((a, details)), Some((b, held))) if a == b && details == held => {}
                _ => return false,
            }
        }
    }

    /// The session by `id` in `environment`, with the worktree it runs in.
    pub fn session(&self, environment: &EnvironmentId, id: &str) -> Option<(Place, &Session)> {
        nav::find(tree::listed(self.work(environment)), id)
            .map(|(p, s)| (Place::at(environment, p), s))
    }

    pub fn can_dismiss_reply(&self, environment: &EnvironmentId, id: &str) -> bool {
        matches!(self.get(environment).map(|h| &h.link), Some(Link::Ready { version }) if *version >= tsumugi_protocol::REPLY_WAIT_DISMISS)
            && self.session(environment, id).is_some_and(|(_, session)| {
                crate::standing::dismissible(session, tree::replies(self.work(environment)))
            })
    }

    /// The environment of what `tab` shows, the window's own with nothing
    /// open.
    pub fn environment_of<'a>(&'a self, tab: Option<&'a Tab>) -> &'a EnvironmentId {
        tab.map_or(&self.environment, Tab::environment)
    }

    /// Every environment the window shows with its host, its own first and
    /// the others in the order of their ids, so whatever lists them lists
    /// them alike each time.
    pub fn each(&self) -> impl Iterator<Item = (&EnvironmentId, &Host)> {
        let own = (&self.environment, self.own());
        std::iter::once(own).chain(self.each.iter().filter(|(e, _)| **e != self.environment))
    }

    pub(crate) fn each_mut(&mut self) -> impl Iterator<Item = (&EnvironmentId, &mut Host)> {
        self.each.iter_mut()
    }

    /// What `environment` is called: the name the window was told, or else
    /// its id.
    pub fn name(&self, environment: &EnvironmentId) -> String {
        let told = self.get(environment).and_then(|h| h.name.clone());
        match told {
            Some(name) => name,
            None if environment.is_unbound() => "This environment".into(),
            None => environment.to_string(),
        }
    }

    /// The window shows `environment`, called `name`. A host it had not
    /// heard from is greeted; the window's own was greeted when it opened.
    pub(crate) fn add(&mut self, environment: EnvironmentId, name: String) -> Vec<Effect> {
        let new = !self.each.contains_key(&environment);
        self.each.entry(environment.clone()).or_default().name = Some(name);
        if new {
            vec![hello(environment)]
        } else {
            Vec::new()
        }
    }

    /// Whether `environment`'s files are on this computer's disk, for the
    /// window's viewers to read: those of any environment the window was not
    /// told is on a work machine.
    pub fn is_local(&self, environment: &EnvironmentId) -> bool {
        !self.get(environment).is_some_and(|h| h.remote)
    }

    /// `environment`, one the window shows, is on a work machine.
    pub(crate) fn on_work_machine(&mut self, environment: &EnvironmentId) {
        if let Some(host) = self.each.get_mut(environment) {
            host.remote = true;
        }
    }

    /// `request` sent to the host of every environment the window shows.
    pub(crate) fn ask_each(&self, request: Request) -> Vec<Effect> {
        self.each()
            .map(|(environment, _)| Effect::Host {
                environment: environment.clone(),
                request: request.clone(),
            })
            .collect()
    }

    /// The window is opened in `environment`; its host until then, which
    /// has heard nothing yet, becomes that environment's.
    pub(crate) fn open(&mut self, environment: EnvironmentId) {
        let host = self.each.remove(&self.environment).unwrap_or_default();
        // Even an empty window must announce that it carries commands.
        self.each
            .entry(environment.clone())
            .or_insert(host)
            .watched
            .carries = false;
        self.environment = environment;
    }
}

/// The window stops listing `environment`: its host and the windows showing
/// its work go, and the window is told to drop its link. Its sessions run
/// on; the environment the window was started in stays.
pub(crate) fn close(state: &mut ViewState, environment: &EnvironmentId) -> Vec<Effect> {
    if *environment == state.hosts.environment || state.hosts.each.remove(environment).is_none() {
        return Vec::new();
    }
    crate::content::forget_environment(&mut state.content, environment);
    crate::overlay::forget_daemon(state, environment);
    if state
        .tree
        .selected
        .as_ref()
        .is_some_and(|row| row.environment() == environment)
    {
        state.tree.selected = None;
    }
    vec![Effect::EnvironmentClosed(environment.clone())]
}

/// The first request a window sends, to the host of `environment`.
pub(crate) fn hello(environment: EnvironmentId) -> Effect {
    Effect::Host {
        environment,
        request: Request::Hello {
            versions: SPOKEN.to_vec(),
        },
    }
}

/// The host of `environment` told the window `event`.
fn receive(environment: &EnvironmentId, host: &mut Host, event: Event) -> Vec<Effect> {
    match event {
        Event::Welcome { version } if SPOKEN.contains(&version) => {
            host.link = Link::Ready { version };
            host.failed = None;
        }
        Event::Welcome { version } => {
            host.link = Link::Refused {
                versions: vec![version],
            };
        }
        Event::Refused { versions } => host.link = Link::Refused { versions },
        Event::Snapshot(snapshot) => {
            host.snapshots += 1;
            host.listings += 1;
            host.settings = crate::config::Config::of_work(&snapshot.config)
                .settings
                .into();
            host.work = Some(*snapshot);
            host.resyncing = false;
            host.failed = None;
        }
        Event::Patch(patch) => {
            host.failed = None;
            return patched(environment, host, patch);
        }
        // Told the window as a whole, not its link; an answer goes to
        // what asked.
        Event::Told(_)
        | Event::Type { .. }
        | Event::Answer { .. }
        | Event::Browser(_)
        | Event::Layout { .. }
        | Event::SessionStates { .. }
        | Event::PullRequestCommentStates { .. }
        | Event::WatchBarrierAck { .. }
        | Event::Pong => {}
    }
    Vec::new()
}

/// The host of `environment` told the window `event`: how a request it
/// carried out went, said in the status line, named after its environment
/// while the window shows several, and what to type into one of its
/// sessions, typed into its pane; anything else changes that host's work as
/// [`receive`] says.
pub(crate) fn told(state: &mut ViewState, environment: EnvironmentId, event: Event) -> Vec<Effect> {
    let named = |hosts: &Hosts, text: String| {
        if hosts.each.len() > 1 {
            format!("{}: {text}", hosts.name(&environment))
        } else {
            text
        }
    };
    let status = &mut state.chrome.status;
    match event {
        Event::Told(Told::Notice { text }) => {
            status_line::notice(status, named(&state.hosts, text))
        }
        Event::Told(Told::Failure { text }) => {
            let host = state.hosts.each.entry(environment.clone()).or_default();
            if host.failed.as_ref() == Some(&text) {
                return Vec::new();
            }
            host.failed = Some(text.clone());
            status_line::set(status, Some(named(&state.hosts, text)))
        }
        Event::Layout {
            call,
            terminal,
            action,
        } => crate::content::terminal_layout::run(state, environment, call, terminal, action),
        Event::Browser(call) => vec![Effect::Browser { environment, call }],
        Event::Type { session, typing } => vec![Effect::TypeInto {
            tab: Tab::Session(environment, session),
            typing,
        }],
        event => {
            let had_shell = state.floating.open
                && crate::floating::environment(state) == environment
                && crate::floating::shown(state).is_some();
            let before = listed_ids(&state.hosts, &environment);
            let is_patch = matches!(event, Event::Patch(_));
            // A host is known from the first word it says, whether or not the
            // window was told it shows that environment.
            let host = state.hosts.each.entry(environment.clone()).or_default();
            let inbox_changed = match &event {
                Event::Snapshot(_) => true,
                Event::Patch(patch) => host.work.as_ref().is_some_and(|work| {
                    patch.seq == work.seq.next()
                        && patch.changes.iter().any(|change| {
                            matches!(change, tsumugi_protocol::Change::PullRequestInbox(_))
                        })
                }),
                _ => false,
            };
            let answers_again = match &event {
                Event::Welcome { .. } => host.failed.clone(),
                _ => None,
            };
            let mut effects = receive(&environment, host, event);
            if inbox_changed {
                let arrivals = pull_comment_arrivals(host);
                if is_patch && !arrivals.is_empty() {
                    let text = named(
                        &state.hosts,
                        format!("New pull request feedback on {}", arrivals.join(", ")),
                    );
                    effects.extend(status_line::notice(&mut state.chrome.status, text));
                }
            }
            if had_shell
                && crate::floating::shown(state).is_none()
                && state
                    .hosts
                    .work(&environment)
                    .is_some_and(|w| w.tree.listed.is_some())
            {
                crate::floating::close(state);
            }
            if let Some(text) = answers_again {
                let said = named(&state.hosts, text);
                let status = &mut state.chrome.status;
                effects.extend(status_line::failing(status, Some(&said), None));
            }
            // A snapshot is the work as a window first finds it, not sessions
            // appearing while the user looks on.
            if is_patch {
                effects.extend(show_asked(state, &environment, &before));
            }
            effects.extend(crate::notices::heard(state, &environment));
            effects.extend(crate::notices::usage::heard(state, &environment));
            effects.extend(crate::notices::held::heard(state, &environment));
            effects
        }
    }
}

fn pull_comment_arrivals(host: &mut Host) -> Vec<String> {
    let mut arrivals = Vec::new();
    if let Some(work) = &host.work {
        for row in &work.pull_request_inbox {
            let key = &row.pull.key;
            let seen = host.latest_pull_comments.entry(key.clone()).or_default();
            if row.latest > *seen && row.pending > 0 {
                arrivals.push(format!(
                    "{}#{} · {}",
                    key.repository,
                    key.number,
                    if row.failed_checks.is_empty() {
                        row.pull.title.clone()
                    } else {
                        format!("CI failed · {}", row.failed_checks.join(", "))
                    }
                ));
            }
            *seen = (*seen).max(row.latest);
        }
    }
    arrivals
}

/// The sessions and terminals of an environment, by their ids, as listed
/// before a patch.
struct Listed {
    sessions: Vec<String>,
    terminals: Vec<u128>,
}

fn listed_ids(hosts: &Hosts, environment: &EnvironmentId) -> Listed {
    let work = hosts.work(environment);
    Listed {
        sessions: work
            .map(|work| work.tree.sessions().iter().map(|s| s.id.clone()).collect())
            .unwrap_or_default(),
        terminals: tree::terminals(work).iter().map(|t| t.id).collect(),
    }
}

/// The Home Chat running that the user asked to start from its bot, while they
/// stay where they asked from. It is awaited no longer.
fn awaited_chat(state: &mut ViewState, environment: &EnvironmentId) -> Option<String> {
    let work = state.hosts.work(environment);
    let content = &mut state.content;
    let (nav::Item::Bot(at, project, id), tab, focus) = content.awaited.as_ref()? else {
        return None;
    };
    if at != environment {
        return None;
    }
    let bot = tree::listed_bot(work, project, id)?;
    let chat = nav::home_chats(tree::listed(work), bot)
        .into_iter()
        .next()?;
    let stayed = content.active() == tab.as_ref() && content.focus == *focus;
    content.awaited = None;
    stayed.then_some(chat)
}

/// Open each session or terminal of `environment` not among `before` that was
/// not started in the background and is not shown already. A session may take the keys from its
/// opener, or from where the user asked for a bot's Home Chat; a terminal only changes the tab, and waits behind it while the
/// input has focus.
fn show_asked(state: &mut ViewState, environment: &EnvironmentId, before: &Listed) -> Vec<Effect> {
    let Some(work) = state.hosts.work(environment) else {
        return Vec::new();
    };
    let sessions = work.tree.sessions();
    let looked_at = match state.content.windows.focused() {
        Some(Tab::Session(at, id)) if at == environment => sessions
            .iter()
            .find(|s| &s.id == id)
            .and_then(|s| s.delegation),
        _ => None,
    };
    let appeared: Vec<_> = sessions
        .iter()
        .filter(|s| s.show && !before.sessions.contains(&s.id))
        .map(|s| {
            (
                Tab::Session(environment.clone(), s.id.clone()),
                s.parent,
                None,
            )
        })
        .chain(
            tree::terminals(Some(work))
                .iter()
                .filter(|t| t.show && !t.floating && !before.terminals.contains(&t.id))
                .map(|t| {
                    let tab = Tab::Terminal(environment.clone(), t.id);
                    (tab, t.opener, Some(t.cwd.clone()))
                }),
        )
        .collect();
    let awaited = awaited_chat(state, environment);
    // One shown already, as a bot's Home Chat is again after its host comes
    // back, keeps its tab rather than gain another.
    let appeared: Vec<_> = appeared
        .into_iter()
        .filter(|(tab, _, _)| !state.content.shows_in_any_layout(tab))
        .collect();
    let mut effects = Vec::new();
    let mut tab_shown = false;
    for (tab, opener, cwd) in appeared {
        let awaited = matches!(&tab, Tab::Session(_, id) if awaited.as_ref() == Some(id));
        let writing =
            matches!(tab, Tab::Terminal(..)) && state.content.focus == crate::content::Area::Prompt;
        let asked = awaited || (looked_at.is_some() && opener == looked_at);
        if tab_shown || writing || !asked {
            state.content.windows.open_behind(tab);
            continue;
        }
        tab_shown = true;
        match (tab, cwd) {
            (Tab::Session(_, id), _) => {
                effects.extend(crate::content::show_session(state, environment.clone(), id));
                state.content.focus = crate::content::Area::Prompt;
            }
            (tab, cwd) => {
                let content = &mut state.content;
                content.place = cwd.map(|cwd| Place::at(environment, cwd));
                content.windows.open(tab);
            }
        }
    }
    effects
}

/// A patch is applied only on top of the one before it. One the window
/// already holds is dropped; one past a gap means patches were lost, and
/// the window asks the host of `environment` for the whole work again, once.
fn patched(environment: &EnvironmentId, host: &mut Host, patch: WorkPatch) -> Vec<Effect> {
    let Some(work) = host.work.as_mut() else {
        return Vec::new();
    };
    if patch.seq == work.seq.next() {
        let applied = apply(work, patch);
        if applied.config {
            host.settings = crate::config::Config::of_work(&work.config).settings.into();
        }
        host.listings += u64::from(applied.listing);
        return Vec::new();
    }
    if patch.seq <= work.seq || host.resyncing {
        return Vec::new();
    }
    host.resyncing = true;
    vec![Effect::Host {
        environment: environment.clone(),
        request: Request::Snapshot,
    }]
}

/// What a patch changed that more than the work itself follows.
#[derive(Default)]
struct Applied {
    config: bool,
    listing: bool,
}

fn apply(work: &mut WorkSnapshot, patch: WorkPatch) -> Applied {
    use tsumugi_protocol::{Change, TreeChange};
    let mut applied = Applied::default();
    for change in patch.changes {
        let config = matches!(change, Change::Config(_));
        let listing = matches!(change, Change::Tree(TreeChange::Listed { .. }));
        let changed = work.apply(change);
        applied.config |= changed && config;
        applied.listing |= changed && listing;
    }
    work.seq = patch.seq;
    applied
}

#[cfg(test)]
mod tests;
