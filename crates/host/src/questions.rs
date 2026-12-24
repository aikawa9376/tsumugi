//! The active choice the host can identify and answer in an agent's terminal.

mod antigravity;
mod codex;
pub(crate) mod form;
#[cfg(test)]
mod tests;

use std::time::Duration;

use tsumugi_model::conversation::{Message, Tool};
use tsumugi_model::{Agent, Session, State, Wait};
use tsumugi_protocol::{ChoiceOption, ChoiceQuestion, QuestionRead, QuestionReply, Typing};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    Form,
    ClaudeCall(String),
    CodexCall(String),
    CodexRateLimit,
    AntigravityCall(String),
    /// An approval a connector's proxy waits on, held by the work host; its
    /// answer goes to the proxy and no key is typed.
    ConnectorProxy(String, Vec<String>),
}

/// Selection can move without changing the question that owns the wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Active {
    pub source: Source,
    pub questions: Vec<ChoiceQuestion>,
}

impl Active {
    pub fn secrets(&self) -> Vec<String> {
        match &self.source {
            Source::ConnectorProxy(_, names) => names.clone(),
            _ => vec![],
        }
    }
}

pub(crate) struct Live {
    pub active: Active,
    selected: Option<u8>,
}

/// Whether a dialog of the agent can be read and answered in its terminal.
pub(crate) fn supported(agent: Agent) -> bool {
    matches!(agent, Agent::Claude | Agent::Codex | Agent::Antigravity)
}

/// Whether the questions of the agent's sessions are read: those it asks in
/// a terminal dialog, and the approvals of a connector's proxy, which every
/// agent that takes connectors may wait on.
pub(crate) fn reads(agent: Agent) -> bool {
    supported(agent) || tsumugi_model::connector::taken_by(agent)
}

fn find(agent: Agent, messages: &[Message], screen: &[String]) -> Option<Live> {
    // An agent may call another tool beside its question in the same turn.
    let asking = || tsumugi_model::conversation::asking_now(messages).filter(|t| !t.id.is_empty());
    match agent {
        Agent::Claude => {
            form::expanded(screen).or_else(|| from_call(asking()?, Source::ClaudeCall))
        }
        Agent::Codex => codex::find(asking(), screen),
        Agent::Antigravity => from_call(asking()?, Source::AntigravityCall),
        _ => None,
    }
}

/// The questions of an agent's question tool call, each with its listed
/// options, which the dialog numbers and follows with a row for the user's
/// own words.
fn from_call(tool: &Tool, source: fn(String) -> Source) -> Option<Live> {
    let questions = tool
        .questions()?
        .into_iter()
        .map(|question| {
            // The dialog reserves the ninth shortcut for the user's own words.
            (1..=8)
                .contains(&question.options.len())
                .then(|| ChoiceQuestion {
                    header: question.header,
                    text: question.text,
                    options: question
                        .options
                        .into_iter()
                        .map(|(label, about)| option(&label, &about))
                        .collect(),
                    multiple: question.multiple,
                    allows_own: true,
                })
        })
        .collect::<Option<_>>()?;
    Some(Live {
        active: Active {
            source: source(tool.id.clone()),
            questions,
        },
        selected: None,
    })
}

fn option(label: &str, about: &str) -> ChoiceOption {
    ChoiceOption {
        label: label.into(),
        about: about.into(),
    }
}

async fn visible(id: u128) -> Option<Vec<String>> {
    tokio::time::timeout(
        Duration::from_millis(300),
        crate::daemon::daemon().visible(id),
    )
    .await
    .ok()?
    .ok()
}

/// What a client watching the conversation can answer. A Codex local picker
/// can appear before the agent has a conversation to read.
pub(crate) async fn shown(session: &Session, messages: &[Message]) -> Option<QuestionRead> {
    let active = active(session, messages).await;
    crate::waits::observe_question(&session.id, active)
}

async fn active(session: &Session, messages: &[Message]) -> Option<Active> {
    if session.rest.is_none() && session.state == State::Waiting(Wait::Input) {
        if let Some(approval) = crate::approvals::active(&session.id) {
            return Some(approval);
        }
        let screen = if matches!(session.agent, Agent::Codex | Agent::Claude) {
            visible(crate::sessions::id_of(&session.id)?)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if session.agent == Agent::Claude
            && let Some(a) = form::show(crate::sessions::id_of(&session.id)?, &screen).await
        {
            return Some(a);
        }
        find(session.agent, messages, &screen).map(|live| live.active)
    } else {
        None
    }
}

/// Read just what identifies the question for a session-state subscriber.
pub(crate) async fn read(session: &Session) -> Option<Active> {
    if let Some(approval) = crate::approvals::active(&session.id)
        && session.rest.is_none()
        && session.state == State::Waiting(Wait::Input)
    {
        return Some(approval);
    }
    let mut messages = messages(session).await;
    if session.agent == Agent::Claude {
        crate::asked::complete(session, &mut messages);
    }
    active(session, &messages).await
}

/// Read the conversation and terminal afresh before reserving its wait.
pub(crate) async fn confirm(mut session: Session, id: u128) -> Option<Live> {
    // The proxy's own request is what waits, not a dialog on the screen, and
    // the listing this session was read from may not show its wait yet.
    if session.rest.is_none()
        && let Some(active) = crate::approvals::active(&session.id)
    {
        return Some(Live {
            active,
            selected: None,
        });
    }
    if session.rest.is_some() || !supported(session.agent) {
        return None;
    }
    if session.agent == Agent::Claude && session.state != State::Waiting(Wait::Input) {
        return None;
    }
    let mut messages = messages(&session).await;
    if session.agent == Agent::Claude {
        crate::asked::complete(&session, &mut messages);
    }
    let screen = visible(id).await?;
    // Codex's own picker and Antigravity's dialog do not report their wait
    // through the terminal tags.
    if matches!(session.agent, Agent::Codex | Agent::Antigravity) {
        session.state = tsumugi_agents::adapter(session.agent).screen_state(&screen)?;
    }
    if session.state != State::Waiting(Wait::Input) {
        return None;
    }
    let live = find(session.agent, &messages, &screen)?;
    if session.agent == Agent::Claude
        && live.active.source != Source::Form
        && !claude_visible(&live, &screen)
    {
        return None;
    }
    if session.agent == Agent::Antigravity
        && !antigravity::shows(&live.active.questions, 0, &screen)
    {
        return None;
    }
    Some(live)
}

fn claude_visible(live: &Live, screen: &[String]) -> bool {
    let adapter = tsumugi_agents::adapter(Agent::Claude);
    if !adapter.dialog_open(screen) {
        return false;
    }
    let Some(first) = live.active.questions.first() else {
        return false;
    };
    let judged = adapter.judge_state(screen);
    let Some(footer) = judged.verdict.evidence.iter().map(|row| row.row).max() else {
        return false;
    };
    let preceding = &screen[..footer];
    let start = preceding
        .iter()
        .rposition(|line| line.starts_with("───────────────────"))
        .map_or(preceding.len().saturating_sub(30), |at| at + 1);
    // Claude Code wraps a long question wherever the row ends, inside a word
    // when the text has no spaces (Japanese), so rows are compared with every
    // space taken out rather than joined with one.
    let normalized = |text: &str| text.split_whitespace().collect::<String>();
    // Claude Code 2.1.341 draws the question behind a `│` quote bar.
    let body = preceding[start..]
        .iter()
        .map(|line| {
            let line = line.trim_start();
            normalized(line.strip_prefix('│').unwrap_or(line))
        })
        .collect::<String>();
    let prompt = normalized(&first.text);
    if prompt.is_empty() {
        return false;
    }
    let Some((_, tail)) = body.split_once(&prompt) else {
        return false;
    };
    first
        .options
        .iter()
        .try_fold(tail, |remaining, option| {
            let label = normalized(&option.label);
            (!label.is_empty()).then_some(())?;
            remaining.split_once(&label).map(|(_, rest)| rest)
        })
        .is_some()
}

async fn messages(session: &Session) -> Vec<Message> {
    if session.session_id.is_empty() {
        return Vec::new();
    }
    let Ok(started) = crate::programs::of_session(session).await else {
        return Vec::new();
    };
    let Some(mut reader) =
        tsumugi_agents::adapter(session.agent).transcript(&started, &crate::paths::home(), session)
    else {
        return Vec::new();
    };
    crate::environment::spawn_blocking(move || {
        reader.read();
        reader.messages()
    })
    .await
    .unwrap_or_default()
}

fn key(name: &str) -> Typing {
    Typing::Key { name: name.into() }
}

impl Live {
    pub(crate) fn validate(&self, replies: &[QuestionReply]) -> Result<(), String> {
        let questions = &self.active.questions;
        if replies.len() != questions.len() || questions.is_empty() {
            return Err("the answer does not match the questions asked".into());
        }
        for (reply, question) in replies.iter().zip(questions) {
            if reply.multiple != question.multiple
                || usize::from(reply.options) != question.options.len()
            {
                return Err("the answer does not match the options drawn".into());
            }
            if reply.own.is_some() && !question.allows_own {
                return Err("the question takes only a listed option".into());
            }
        }
        Ok(())
    }

    /// The number of the option the reply picks in an approval, and the id of
    /// the question that holds it.
    pub(crate) fn approval_pick(&self, replies: &[QuestionReply]) -> Result<(String, u8), String> {
        let Source::ConnectorProxy(id, _) = &self.active.source else {
            return Err("this is not a connector's approval".into());
        };
        self.validate(replies)?;
        match replies[0].picked.as_slice() {
            [number] if (1..=replies[0].options).contains(number) => Ok((id.clone(), *number)),
            _ => Err("choose one answer the question offers".into()),
        }
    }

    pub(crate) fn codex_typing(&self, replies: &[QuestionReply]) -> Result<Vec<Typing>, String> {
        typing(self, replies)
    }
}

fn codex_pick(reply: &QuestionReply) -> Result<u8, String> {
    match (reply.picked.as_slice(), reply.own.as_deref()) {
        ([number], None) if (1..=reply.options).contains(number) => Ok(*number),
        ([], Some(text)) if !text.trim().is_empty() => Ok(reply.options + 1),
        _ => Err("choose one answer the dialog offers".into()),
    }
}

fn typing(live: &Live, replies: &[QuestionReply]) -> Result<Vec<Typing>, String> {
    live.validate(replies)?;
    for reply in replies {
        codex_pick(reply)?;
    }
    let reply = &replies[0];
    match live.active.source {
        Source::CodexRateLimit => Ok(vec![key(&codex_pick(reply)?.to_string())]),
        Source::CodexCall(_) => {
            let selected = live.selected.ok_or("the dialog shows no selected option")?;
            codex_typing(selected, reply)
        }
        Source::Form
        | Source::ClaudeCall(_)
        | Source::AntigravityCall(_)
        | Source::ConnectorProxy(..) => Err("this is not a Codex question".into()),
    }
}

fn codex_typing(selected: u8, reply: &QuestionReply) -> Result<Vec<Typing>, String> {
    let pick = codex_pick(reply)?;
    let arrow = if selected > pick {
        "ArrowUp"
    } else {
        "ArrowDown"
    };
    let mut steps = vec![key(arrow); usize::from(selected.abs_diff(pick))];
    steps.push(key("Enter"));
    if let Some(text) = &reply.own {
        steps.extend([
            Typing::Pause { ms: 400 },
            Typing::Paste { text: text.clone() },
            key("Enter"),
        ]);
    }
    Ok(steps)
}

/// Enter advances the tool dialog to the next question. Check what appeared
/// before using its controls, since a desktop user can also leave the dialog.
pub(crate) async fn codex_next(
    id: u128,
    live: &Live,
    at: usize,
    reply: &QuestionReply,
) -> Result<Vec<Typing>, String> {
    for _ in 0..6 {
        if let Some(screen) = visible(id).await
            && let Some(selected) = codex::page(&live.active.questions, at, &screen)
        {
            return codex_typing(selected, reply);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err("the next question was not confirmed; finish answering at a window".into())
}

/// Each question of the dialog is drawn in turn. Check the page the agent
/// moved on to before pressing its keys, since a desktop user can also leave
/// the dialog or answer it.
pub(crate) async fn antigravity_next(id: u128, live: &Live, at: usize) -> Result<(), String> {
    for _ in 0..20 {
        if let Some(screen) = visible(id).await
            && antigravity::shows(&live.active.questions, at, &screen)
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err("the next question was not confirmed; finish answering at a window".into())
}
