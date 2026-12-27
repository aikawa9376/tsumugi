//! The picker keeps the host and the snapshot for each review.

use tsumugi_model::catch_up::{Group, QuestionKind, Snapshot};
use tsumugi_model::github::LinkedPull;
use tsumugi_model::{EnvironmentId, State};
use tsumugi_protocol::{Answer, Ask, HeldStart, WorkSnapshot};

use crate::content::{self, Area, Opening, Tab};
use crate::effect::Effect;
use crate::msg::Msg;
use crate::picker::{ListState, Picking};
use crate::state::ViewState;
use crate::{picker, tree, update};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    pub epoch: u64,
    pub supported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirmation {
    pub view: u64,
    pub epoch: u64,
    pub through: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Read,
    Acknowledge(u64),
}

impl Operation {
    pub fn ask(self) -> Ask {
        match self {
            Self::Read => Ask::ReadCatchUp,
            Self::Acknowledge(through) => Ask::AcknowledgeCatchUp { through },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Initial,
    Loading,
    Ready,
    Unsupported,
    Stale,
    Failed(String),
    Acknowledging(u64),
    Acknowledged { more: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cached {
    snapshot: Snapshot,
    fetched_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    pub list: ListState,
    pub environment: EnvironmentId,
    pub view: u64,
    pub connection: Option<Connection>,
    pub snapshot: Option<Snapshot>,
    pub last_fetch_ms: Option<u64>,
    pub status: Status,
    pub expanded: Option<tsumugi_model::SessionCode>,
    attempted: bool,
    held: Option<(usize, Destination)>,
}

impl Listing {
    fn new(environment: EnvironmentId, view: u64) -> Self {
        Self {
            environment,
            view,
            list: ListState::default(),
            connection: None,
            snapshot: None,
            last_fetch_ms: None,
            status: Status::Initial,
            expanded: None,
            attempted: false,
            held: None,
        }
    }

    fn connected(&mut self, connection: Option<Connection>) -> Option<Operation> {
        if connection == self.connection {
            return None;
        }
        self.connection = connection;
        if matches!(self.status, Status::Acknowledging(_)) {
            self.status =
                Status::Failed("The connection changed before acknowledgment was confirmed".into());
        } else if connection.is_some_and(|link| !link.supported) {
            self.status = Status::Unsupported;
        } else if connection.is_some() && !self.attempted {
            return self.refresh();
        } else if !matches!(self.status, Status::Failed(_)) {
            self.status = Status::Stale;
        }
        None
    }

    pub fn can_refresh(&self) -> bool {
        self.connection.is_some_and(|link| link.supported)
            && !matches!(self.status, Status::Loading | Status::Acknowledging(_))
    }

    pub fn confirmation(&self) -> Option<Confirmation> {
        let link = self.connection?;
        let snapshot = self.snapshot.as_ref()?;
        (link.supported && self.status == Status::Ready && snapshot.through > snapshot.checkpoint)
            .then_some(Confirmation {
                view: self.view,
                epoch: link.epoch,
                through: snapshot.through,
            })
    }

    fn refresh(&mut self) -> Option<Operation> {
        self.can_refresh().then(|| {
            self.attempted = true;
            self.status = Status::Loading;
            Operation::Read
        })
    }

    fn acknowledge(&mut self, shown: Confirmation) -> Option<Operation> {
        if self.confirmation() != Some(shown) {
            return None;
        }
        self.status = Status::Acknowledging(shown.through);
        Some(Operation::Acknowledge(shown.through))
    }

    fn complete(&mut self, epoch: u64, operation: Operation, answer: Answer, at_ms: u64) {
        if self.connection.is_none_or(|link| link.epoch != epoch)
            || self.status
                != match operation {
                    Operation::Read => Status::Loading,
                    Operation::Acknowledge(through) => Status::Acknowledging(through),
                }
        {
            return;
        }
        self.status = match (operation, answer) {
            (Operation::Read, Answer::CatchUp(snapshot)) => {
                self.snapshot = Some(snapshot);
                self.last_fetch_ms = Some(at_ms);
                self.list.cursor = 0;
                self.held = None;
                self.expanded = None;
                Status::Ready
            }
            (Operation::Acknowledge(through), Answer::CatchUpAcknowledged(ack))
                if ack.checkpoint >= through =>
            {
                if let Some(snapshot) = &mut self.snapshot {
                    for group in &mut snapshot.projects {
                        group.previous_replies.clear();
                        group.events.retain(|event| event.sequence > ack.checkpoint);
                        group
                            .reports
                            .retain(|report| report.sequence > ack.checkpoint);
                    }
                    snapshot.lost_through = None;
                }
                self.list.cursor = 0;
                self.held = None;
                self.expanded = None;
                Status::Acknowledged {
                    more: ack.through > ack.checkpoint,
                }
            }
            (_, Answer::Failed { text } | Answer::Unconfirmed { text }) => Status::Failed(text),
            _ => Status::Failed("The work host returned an unexpected Catch Up reply".into()),
        };
    }

    /// Update questions already in the snapshot from the session list. The
    /// snapshot still owns which projects and activity are shown.
    pub fn groups(&self, work: Option<&WorkSnapshot>) -> Vec<Group> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let mut groups = snapshot.projects.clone();
        if self.connection.is_some()
            && let Some(work) = work
            && work.tree.failing.is_none()
            && work.tree.listed.is_some()
        {
            for group in &mut groups {
                group.questions.retain_mut(|question| {
                    // A held start is no session: it asks while it is held.
                    if HeldStart::is_id(&question.session) {
                        return work
                            .tree
                            .held_starts
                            .iter()
                            .any(|held| held.id == question.session && !held.paused);
                    }
                    let Some((_, session)) =
                        tree::nav::find(tree::listed(Some(work)), &question.session)
                    else {
                        return false;
                    };
                    if session.rest.is_some() {
                        return false;
                    }
                    question.kind = match &session.state {
                        State::Waiting(wait) => QuestionKind::Dialog { wait: wait.clone() },
                        State::Done
                            if !session.is_worker()
                                && work
                                    .tree
                                    .replies
                                    .as_ref()
                                    .is_some_and(|replies| replies.contains(&session.id)) =>
                        {
                            QuestionKind::Reply
                        }
                        _ => return false,
                    };
                    question.name.clone_from(&session.name);
                    true
                });
            }
        }
        groups.retain(|group| {
            !group.questions.is_empty()
                || !group.lessons.is_empty()
                || !group.reports.is_empty()
                || !group.previous_replies.is_empty()
                || !group.events.is_empty()
        });
        groups
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Question(String),
    /// A lesson candidate, opened to be reworded and settled.
    Lesson(Box<tsumugi_model::Lesson>),
    Report(Box<tsumugi_model::Report>),
    Previous(tsumugi_model::SessionCode, Box<tsumugi_model::Past>),
    Issue(String),
    Session(String),
    /// An ended session, by the code it keeps.
    Ended(tsumugi_model::SessionCode),
    Pull(LinkedPull),
}

pub fn event_destination(
    event: &tsumugi_model::catch_up::Event,
    work: Option<&WorkSnapshot>,
) -> Option<Destination> {
    if let Some(issue) = &event.issue {
        return tree::listed_issues(work)
            .iter()
            .any(|i| i.id == issue.id)
            .then(|| Destination::Issue(issue.id.clone()));
    }
    if let Some(session) = &event.session {
        if tree::nav::find(tree::listed(work), &session.id).is_some() {
            return Some(Destination::Session(session.id.clone()));
        }
        // One that runs again does under the same code.
        let code = session.code.as_ref()?;
        return Some(
            crate::ended::running(work, code)
                .map_or_else(|| Destination::Ended(code.clone()), Destination::Session),
        );
    }
    event.pull.as_ref().map(|pull| {
        Destination::Pull(LinkedPull {
            key: pull.key.clone(),
            title: pull.title.clone(),
            url: pull.url.clone(),
            stage: pull.current_stage,
            stale: matches!(
                pull.freshness,
                tsumugi_model::catch_up::PullFreshness::Failed { .. }
            ),
        })
    })
}

/// The pull request on which the event of `run` happened.
pub fn run_destination(run: &tsumugi_model::TriggerRun) -> Destination {
    let (repository, number) = run.subject.rsplit_once('#').unwrap_or((&run.subject, ""));
    Destination::Pull(LinkedPull {
        key: tsumugi_model::github::PullKey {
            repository: repository.into(),
            number: number.parse().unwrap_or_default(),
        },
        title: run.subject.clone(),
        url: run.url.clone(),
        stage: None,
        stale: false,
    })
}

fn destinations(view: &Listing, work: Option<&WorkSnapshot>) -> impl Iterator<Item = Destination> {
    view.groups(work).into_iter().flat_map(move |group| {
        group
            .questions
            .into_iter()
            .map(|question| Destination::Question(question.session))
            .chain(
                group
                    .lessons
                    .into_iter()
                    .map(|lesson| Destination::Lesson(Box::new(lesson))),
            )
            .chain(
                group
                    .reports
                    .into_iter()
                    .map(|report| Destination::Report(Box::new(report))),
            )
            .chain(
                group
                    .previous_replies
                    .into_iter()
                    .map(|reply| Destination::Previous(reply.code, Box::new(reply.past))),
            )
            .chain(
                group
                    .events
                    .into_iter()
                    .filter_map(move |event| event_destination(&event, work)),
            )
    })
}

/// Leave the lesson `id` out of what `environment`'s Catch Up shows and keeps.
pub(crate) fn drop_lesson(state: &mut ViewState, environment: &EnvironmentId, id: u64) {
    let drop = |snapshot: &mut Snapshot| {
        for group in &mut snapshot.projects {
            group.lessons.retain(|lesson| lesson.id != id);
        }
    };
    if let Some(Picking::CatchUp(view)) = &mut state.picker.open
        && view.environment == *environment
        && let Some(snapshot) = &mut view.snapshot
    {
        drop(snapshot);
    }
    if let Some(cache) = state.picker.catch_up_cache.get_mut(environment) {
        drop(&mut cache.snapshot);
    }
}

pub(crate) fn rows_len(view: &Listing, work: Option<&WorkSnapshot>) -> usize {
    destinations(view, work).count()
}

pub(crate) fn keep_cursor(view: &mut Listing, work: Option<&WorkSnapshot>) {
    let rows: Vec<_> = destinations(view, work).collect();
    if let Some((at, held)) = &view.held
        && *at == view.list.cursor
        && rows.get(*at) != Some(held)
    {
        view.list.cursor = rows.iter().position(|row| row == held).unwrap_or(0);
    }
    view.held = rows
        .get(view.list.cursor)
        .map(|row| (view.list.cursor, row.clone()));
}

pub(crate) fn open(state: &mut ViewState) -> Vec<Effect> {
    state.picker.catch_up_view += 1;
    let environment = content::focused_environment(state);
    let mut listing = Listing::new(environment.clone(), state.picker.catch_up_view);
    if let Some(cache) = state.picker.catch_up_cache.get(&environment) {
        listing.snapshot = Some(cache.snapshot.clone());
        listing.last_fetch_ms = Some(cache.fetched_at_ms);
        listing.status = Status::Stale;
    }
    state.picker.open = Some(Picking::CatchUp(listing));
    Vec::new()
}

fn listing(state: &mut ViewState) -> Option<&mut Listing> {
    match &mut state.picker.open {
        Some(Picking::CatchUp(view)) => Some(view),
        _ => None,
    }
}

fn ask(view: &Listing, operation: Option<Operation>) -> Vec<Effect> {
    match (view.connection, operation) {
        (Some(link), Some(operation)) => vec![Effect::CatchUpAsk {
            view: view.view,
            environment: view.environment.clone(),
            epoch: link.epoch,
            operation,
        }],
        _ => Vec::new(),
    }
}

pub(crate) fn connected(
    state: &mut ViewState,
    view: u64,
    connection: Option<Connection>,
) -> Vec<Effect> {
    let Some(listing) = listing(state).filter(|listing| listing.view == view) else {
        return Vec::new();
    };
    let operation = listing.connected(connection);
    ask(listing, operation)
}

pub(crate) fn requested(state: &mut ViewState, confirmation: Option<Confirmation>) -> Vec<Effect> {
    let Some(view) = listing(state) else {
        return Vec::new();
    };
    let operation = match confirmation {
        Some(shown) => view.acknowledge(shown),
        None => view.refresh(),
    };
    ask(view, operation)
}

pub(crate) fn completed(
    state: &mut ViewState,
    view: u64,
    epoch: u64,
    operation: Operation,
    answer: Answer,
    at_ms: u64,
) -> Vec<Effect> {
    let Some(listing) = listing(state).filter(|listing| listing.view == view) else {
        return Vec::new();
    };
    listing.complete(epoch, operation, answer, at_ms);
    if let (Some(snapshot), Some(fetched_at_ms)) = (&listing.snapshot, listing.last_fetch_ms) {
        let environment = listing.environment.clone();
        let cache = Cached {
            snapshot: snapshot.clone(),
            fetched_at_ms,
        };
        state.picker.catch_up_cache.insert(environment, cache);
    }
    Vec::new()
}

pub(crate) fn choose(state: &mut ViewState, at: usize) -> Vec<Effect> {
    let Some(Picking::CatchUp(view)) = &state.picker.open else {
        return Vec::new();
    };
    let destination = destinations(view, state.hosts.work(&view.environment)).nth(at);
    destination.map_or_else(Vec::new, |destination| open_destination(state, destination))
}

pub(crate) fn open_destination(state: &mut ViewState, destination: Destination) -> Vec<Effect> {
    let Some(Picking::CatchUp(view)) = &state.picker.open else {
        return Vec::new();
    };
    let environment = view.environment.clone();
    let work = state.hosts.work(&environment);
    let Some(at) = destinations(view, work).position(|row| row == destination) else {
        return Vec::new();
    };
    if let Destination::Previous(code, _) = &destination
        && view.expanded.as_ref() != Some(code)
    {
        if let Some(view) = listing(state) {
            view.list.cursor = at;
            view.expanded = Some(code.clone());
        }
        return Vec::new();
    }
    let pull_tab = match &destination {
        Destination::Pull(pull) => tree::linked_pull_tab(work, &environment, pull),
        _ => None,
    };
    let destination = match destination {
        Destination::Question(id) if HeldStart::is_id(&id) => {
            let held = work.and_then(|work| {
                work.tree
                    .held_starts
                    .iter()
                    .find(|held| held.id == id)
                    .map(|held| (held.issue.clone(), held.opener.clone()))
            });
            match held {
                Some((Some(issue), _)) => Destination::Issue(issue),
                Some((None, Some(opener))) => Destination::Session(opener),
                _ => return Vec::new(),
            }
        }
        other => other,
    };
    picker::close(&mut state.picker);
    match destination {
        Destination::Question(id) => {
            let mut effects = content::show_session(state, environment.clone(), id.clone());
            effects.extend(update::step(
                state,
                Msg::SessionConversation {
                    tab: Tab::Session(environment, id),
                    shown: true,
                },
            ));
            effects
        }
        Destination::Previous(_, past) => vec![Effect::Resume {
            environment,
            past: *past,
        }],
        Destination::Report(report) => {
            crate::report::open(state, environment, *report);
            Vec::new()
        }
        Destination::Lesson(lesson) => {
            crate::lesson::open(state, environment, *lesson);
            Vec::new()
        }
        Destination::Session(id) => content::show_session(state, environment, id),
        Destination::Ended(code) => crate::ended::show(state, environment, code),
        Destination::Issue(id) => update::step(state, Msg::LocalIssueShow(environment, id)),
        Destination::Pull(pull) => match pull_tab {
            Some(thing) => {
                let mut effects = update::step(
                    state,
                    Msg::Show {
                        thing,
                        place: None,
                        how: Some(Opening::Existing),
                    },
                );
                effects.extend(update::step(state, Msg::Focus(Area::Console)));
                effects
            }
            None => update::step(
                state,
                Msg::OpenLink {
                    environment,
                    url: pull.url,
                    modifier: false,
                },
            ),
        },
    }
}
