//! The sheet that sums up an ended session, and the session codes a
//! conversation may link.

use tsumugi_model::ended::{EndedSession, Resumable};
use tsumugi_model::{EnvironmentId, KnownCodes, SessionCode};
use tsumugi_protocol::{Answer, ENDED_SESSIONS, WorkSnapshot};

use crate::actions::Action;
use crate::content::{self, Tab};
use crate::effect::Effect;
use crate::host::{Hosts, Link, Readings};
use crate::msg::Msg;
use crate::state::ViewState;
use crate::viewers::Scroll;
use crate::{tree, update};

#[derive(Debug, Clone, PartialEq)]
pub struct EndedSheet {
    pub environment: EnvironmentId,
    pub code: SessionCode,
    pub read: Read,
    /// Which ask the sheet waits for, so an answer to one before is dropped.
    asked: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    Asked,
    Told(Box<EndedSession>),
    Failed(String),
}

impl EndedSheet {
    pub fn told(&self) -> Option<&EndedSession> {
        match &self.read {
            Read::Told(session) => Some(session),
            Read::Asked | Read::Failed(_) => None,
        }
    }

    pub fn can_resume(&self) -> bool {
        self.told()
            .is_some_and(|session| matches!(session.resume, Resumable::Ready { .. }))
    }
}

/// The sessions a code said in the conversation of `tab` may lead to.
pub fn known(hosts: &Hosts, readings: &Readings, tab: &Tab) -> KnownCodes {
    let Tab::Session(environment, id) = tab else {
        return KnownCodes::default();
    };
    KnownCodes {
        running: tree::listed(hosts.work(environment))
            .sessions()
            .filter_map(|(_, session)| session.code.clone())
            .collect(),
        ended: hosts
            .joined(environment, readings)
            .and_then(|work| work.details.sessions.get(id))
            .map(|read| read.ended_codes.clone())
            .unwrap_or_default(),
    }
}

/// The session listed under `code`, by its id.
pub(crate) fn running(work: Option<&WorkSnapshot>, code: &SessionCode) -> Option<String> {
    tree::listed(work)
        .sessions()
        .find(|(_, session)| session.code.as_ref() == Some(code))
        .map(|(_, session)| session.id.clone())
}

/// Show the session with `code` while it is listed, or else the sheet that
/// sums it up.
pub(crate) fn show(
    state: &mut ViewState,
    environment: EnvironmentId,
    code: SessionCode,
) -> Vec<Effect> {
    if let Some(id) = running(state.hosts.work(&environment), &code) {
        state.overlays.ended = None;
        return content::show_session(state, environment, id);
    }
    let supported = matches!(
        state.hosts.get(&environment).map(|host| &host.link),
        Some(Link::Ready { version }) if *version >= ENDED_SESSIONS
    );
    if !supported {
        return vec![Effect::Notice(
            "This work machine does not tell of ended sessions; update Tsumugi there".into(),
        )];
    }
    state.overlays.menu = None;
    state.overlays.ended_asked += 1;
    let asked = state.overlays.ended_asked;
    state.overlays.ended = Some(EndedSheet {
        environment: environment.clone(),
        code: code.clone(),
        read: Read::Asked,
        asked,
    });
    vec![Effect::AskEnded {
        environment,
        code,
        asked,
    }]
}

pub(crate) fn answered(state: &mut ViewState, asked: u64, answer: Answer) {
    let Some(sheet) = state.overlays.ended.as_mut().filter(|s| s.asked == asked) else {
        return;
    };
    sheet.read = match answer {
        Answer::EndedSession(session) => Read::Told(session),
        Answer::Failed { text } | Answer::Unconfirmed { text } => Read::Failed(text),
        _ => Read::Failed("The work host returned an unexpected reply".into()),
    };
}

/// Ask again for what the sheet could not read, or show the session when it
/// runs by now.
pub(crate) fn retry(state: &mut ViewState) -> Vec<Effect> {
    match state.overlays.ended.clone() {
        Some(EndedSheet {
            environment,
            code,
            read: Read::Failed(_),
            ..
        }) => show(state, environment, code),
        _ => Vec::new(),
    }
}

/// Go on with the conversation in a new session, putting the sheet away.
pub(crate) fn resume(state: &mut ViewState) -> Vec<Effect> {
    let Some(sheet) = state.overlays.ended.clone() else {
        return Vec::new();
    };
    let Some(EndedSession {
        resume: Resumable::Ready { past },
        ..
    }) = sheet.told()
    else {
        return Vec::new();
    };
    state.overlays.ended = None;
    let work = state.hosts.work(&sheet.environment);
    // It may have been resumed elsewhere since the sheet was read.
    let holder = running(work, &sheet.code).or_else(|| {
        tree::listed(work)
            .sessions()
            .find(|(_, s)| s.agent == past.agent && s.session_id == past.id)
            .map(|(_, s)| s.id.clone())
    });
    match holder {
        Some(id) => content::show_session(state, sheet.environment.clone(), id),
        None => vec![Effect::Resume {
            environment: sheet.environment.clone(),
            past: (**past).clone(),
        }],
    }
}

/// The issue the session shown worked on, while it exists.
pub fn issue<'a>(
    sheet: &'a EndedSheet,
    hosts: &Hosts,
) -> Option<&'a tsumugi_model::ended::EndedIssue> {
    let issue = sheet.told()?.issue.as_ref()?;
    tree::listed_issues(hosts.work(&sheet.environment))
        .iter()
        .any(|listed| listed.id == issue.id)
        .then_some(issue)
}

/// Put the sheet away for the issue its session worked on.
pub(crate) fn show_issue(state: &mut ViewState) -> Vec<Effect> {
    let Some(sheet) = state.overlays.ended.clone() else {
        return Vec::new();
    };
    let Some(issue) = issue(&sheet, &state.hosts) else {
        return Vec::new();
    };
    state.overlays.ended = None;
    update::step(
        state,
        Msg::LocalIssueShow(sheet.environment.clone(), issue.id.clone()),
    )
}

/// A key while the sheet is open.
pub(crate) fn act(state: &mut ViewState, action: Option<Action>) -> Vec<Effect> {
    let scroll = |scroll| vec![Effect::ScrollEnded(scroll)];
    match action {
        Some(Action::OverlayClose) => {
            state.overlays.ended = None;
            Vec::new()
        }
        Some(Action::OverlayChoose) => match state.overlays.ended.as_ref().map(|s| &s.read) {
            Some(Read::Failed(_)) => retry(state),
            _ => resume(state),
        },
        Some(Action::OverlayDown) => scroll(Scroll::Lines(1)),
        Some(Action::OverlayUp) => scroll(Scroll::Lines(-1)),
        Some(Action::ScrollHalfDown) => scroll(Scroll::HalfPages(1)),
        Some(Action::ScrollHalfUp) => scroll(Scroll::HalfPages(-1)),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
