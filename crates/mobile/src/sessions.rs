//! The sessions and selected details the phone reads from the host.

use std::collections::BTreeSet;

use tsumugi_model::conversation::Role;
use tsumugi_model::timeline::{Status, Task, Timeline};
use tsumugi_model::{Agent, Rest, Session, State, Wait};
use tsumugi_protocol::{
    ChoiceQuestion, CommandsSight, PermissionAnswer, PermissionRequest, QuestionReply,
    SessionState, TranscriptRead, WorkSnapshot,
};

use crate::bots::{BotAddress, BotFields};
use crate::conversation::{self, Conversation};
use crate::rollup::{self, TimelineRollup};

const SAID: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotProject {
    pub id: String,
    pub name: String,
    pub bots: Vec<BotEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotEntry {
    pub id: String,
    pub name: String,
    /// The name of the role the bot was made for; none for a bot without one.
    pub role: Option<String>,
    pub fields: BotFields,
    /// Whether the user lets it read how every project stands.
    #[uniffi(default = false)]
    pub cross_project_read: bool,
    /// The ids of the MCP servers for selected bots turned on for it.
    #[uniffi(default = [])]
    pub mcp_servers: Vec<String>,
    /// The events from outside it can be started on.
    #[uniffi(default = [])]
    pub triggers: Vec<crate::bots::BotTrigger>,
    /// The schedules that give it work; its nightly tidy is not among them.
    #[uniffi(default = [])]
    pub schedules: Vec<crate::bots::schedules::BotSchedule>,
    /// Absent on a host too old to take pictures.
    #[uniffi(default = None)]
    pub picture: Option<BotPicture>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotPicture {
    pub symbol: String,
    pub light: u32,
    pub dark: u32,
    pub hash: Option<String>,
    #[uniffi(default = false)]
    pub can_draw: bool,
    /// SVG path `d` strings in a 24×24 viewBox for the bot's role icon; empty when the bot shows its initial.
    #[uniffi(default = [])]
    pub paths: Vec<String>,
    /// Whether `paths` are filled (`true`) or stroked at width 2 (`false`).
    #[uniffi(default = false)]
    pub filled: bool,
}

impl From<&tsumugi_model::bot::Bot> for BotPicture {
    fn from(bot: &tsumugi_model::bot::Bot) -> Self {
        let auto = tsumugi_model::bot::automatic_picture(&bot.id, bot.role.as_deref(), &bot.name);
        let icon = bot
            .role
            .as_deref()
            .and_then(tsumugi_core::icons::RoleIcon::for_role);
        Self {
            symbol: auto.symbol.to_owned(),
            light: auto.colour.light,
            dark: auto.colour.dark,
            hash: bot.picture.clone(),
            can_draw: false,
            paths: icon
                .map(|icon| icon.paths().into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            filled: icon.is_some_and(tsumugi_core::icons::RoleIcon::filled),
        }
    }
}

pub fn bot_projects(work: &WorkSnapshot, version: tsumugi_protocol::Version) -> Vec<BotProject> {
    work.tree
        .projects
        .iter()
        .filter(|project| !project.archived && !project.bots.is_empty())
        .map(|project| BotProject {
            id: project.id.clone(),
            name: project.name.clone(),
            bots: project
                .bots
                .iter()
                .map(|bot| BotEntry {
                    id: bot.id.clone(),
                    name: bot.name.clone(),
                    fields: BotFields::from(bot),
                    picture: (version >= tsumugi_protocol::BOT_PICTURES).then(|| BotPicture {
                        can_draw: version >= tsumugi_protocol::BOT_DRAWING,
                        ..BotPicture::from(bot)
                    }),
                    cross_project_read: bot.cross_project_read,
                    mcp_servers: bot.mcp_servers.clone(),
                    triggers: crate::bots::triggers(project, &bot.id),
                    schedules: crate::bots::schedules::schedules(&work.tree.schedules, &bot.id),
                    role: bot
                        .role
                        .as_deref()
                        .and_then(tsumugi_model::bot::role)
                        .map(|role| role.name.to_owned()),
                })
                .collect(),
        })
        .collect()
}

pub(crate) fn has_bot(projects: &[BotProject], project: &str, bot: &str) -> bool {
    projects
        .iter()
        .any(|row| row.id == project && row.bots.iter().any(|entry| entry.id == bot))
}

/// The most options a dialog's own answer can still be numbered after: it
/// draws numbers 1 to 9.
const MOST_OPTIONS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QuestionOption {
    pub label: String,
    pub about: String,
}

/// A question with options that a session waits on and the phone can answer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PendingQuestion {
    pub header: String,
    pub text: String,
    pub options: Vec<QuestionOption>,
    /// The question takes several options rather than one.
    pub multiple: bool,
    /// The dialog accepts words of the user's own.
    pub allows_own: bool,
    pub secrets: Vec<String>,
}

/// The permission dialog a session of Claude Code waits on, which the phone
/// can answer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PendingPermission {
    /// The number the work host gave the request; an answer names it.
    pub request: u64,
    /// The tool the agent asks to run.
    pub tool: String,
    /// The command, the path or the address it acts on; empty where it names
    /// none.
    pub target: String,
    /// What else the call is given.
    pub text: String,
    /// The dialog offers to allow the same for the rest of the session.
    pub offers_session: bool,
    /// The work host judges the call destructive: it is confirmed twice and
    /// never allowed for the session.
    pub dangerous: bool,
}

/// How the user answers a permission dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PermissionChoice {
    Allow,
    AllowSession,
    Deny,
}

impl From<PermissionChoice> for PermissionAnswer {
    fn from(choice: PermissionChoice) -> Self {
        match choice {
            PermissionChoice::Allow => Self::Allow,
            PermissionChoice::AllowSession => Self::AllowSession,
            PermissionChoice::Deny => Self::Deny,
        }
    }
}

/// What the user chose for one question of the call a session waits on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QuestionChoice {
    /// The numbers of the options chosen, from 1: one where the question
    /// takes one option.
    pub picked: Vec<u32>,
    /// Words of their own, in place of the one option or besides the several.
    pub own: Option<String>,
}

/// The replies that answer `questions` with `choices`, one for each, or why
/// they cannot be sent.
pub(crate) fn replies(
    questions: &[PendingQuestion],
    choices: &[QuestionChoice],
) -> Result<Vec<QuestionReply>, String> {
    if questions.is_empty() || questions.len() != choices.len() {
        return Err("the answer does not match the questions asked".into());
    }
    questions
        .iter()
        .zip(choices)
        .map(|(question, choice)| {
            let own = choice
                .own
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(String::from);
            if own.is_some() && !question.allows_own {
                return Err(format!("choose a listed option for \"{}\"", question.text));
            }
            let chosen = choice.picked.len() + usize::from(own.is_some());
            if chosen == 0 {
                return Err(format!("choose an answer to \"{}\"", question.text));
            }
            if !question.multiple && chosen > 1 {
                return Err(format!("\"{}\" takes one answer", question.text));
            }
            Ok(QuestionReply {
                multiple: question.multiple,
                options: u8::try_from(question.options.len()).map_err(|_| "too many options")?,
                picked: choice
                    .picked
                    .iter()
                    .map(|number| u8::try_from(*number).map_err(|_| "a number no dialog draws"))
                    .collect::<Result<_, _>>()?,
                own,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Prompt {
    Message,
    Reply {
        wait: u64,
    },
    /// The questions of a call, each with options, answered by choosing one
    /// or several or by writing an answer of one's own.
    Question {
        wait: u64,
        questions: Vec<PendingQuestion>,
    },
    /// The permission dialog of a session of Claude Code, allowed or denied
    /// as the request it asks about says.
    Permission {
        wait: u64,
        request: PendingPermission,
    },
    AtWindow {
        asks: String,
    },
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionEntry {
    pub auto_nudge_notice: Option<u64>,
    pub can_auto_nudge: bool,
    pub auto_nudge: Option<SessionAutoNudge>,
    pub working_since_ms: Option<u64>,
    pub session: String,
    pub name: String,
    pub workspace: String,
    pub agent: String,
    pub agent_key: String,
    pub state: String,
    pub wait: Option<u64>,
    pub prompt: Prompt,
    pub last_user: Option<String>,
    pub last_agent: Option<String>,
    /// The listed session to group under. For a Home Chat this is only
    /// the session consulting it during the current turn.
    pub parent: Option<String>,
    /// The name of that session.
    pub parent_name: Option<String>,
    /// For the leader of a task that a session queued: what its requester is
    /// called. Its `parent` is then the listed session that holds the reports
    /// of the task, and its turn that ends waits for the user when the host
    /// judges it so, as any session's does.
    pub requested_by: Option<String>,
    /// The code the user calls the session by; none for one started before
    /// codes were.
    pub code: Option<String>,
    /// The directory it works in; empty where the host does not say.
    pub cwd: String,
    /// Whether merge readiness is offered of that directory: it is in a
    /// repository or is a task's folder, as a bot's home is not.
    pub offers_readiness: bool,
    /// What its profile was called when it started; empty when not known.
    pub profile: String,
    /// The model it runs, worded as its name ("Opus 5.5"); none until the
    /// host has learned it.
    pub model: Option<String>,
    /// The launch effort while it still applies to the model.
    pub effort: Option<String>,
    /// The name of the bot the session runs as: the bot that leads its task,
    /// or whose Home Chat it is; none for a worker and any other session.
    pub bot: Option<String>,
    /// The stable address of a session explicitly opened as a Home Chat.
    pub home_chat: Option<BotAddress>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub project_archived: bool,
    #[uniffi(default = None)]
    pub bot_id: Option<String>,
    /// What will wake the session, its bot's schedules included when it is a
    /// Home Chat; what is wrong first.
    #[uniffi(default = [])]
    pub schedules: Vec<crate::bots::schedules::SessionSchedule>,
}

/// The model `id` as the model is called: a Claude model by its family and
/// version, anything else as it was given.
pub(crate) fn model_label(id: &str) -> String {
    let id = id.trim();
    // An agent may put its provider in front, and a context size behind.
    let given = id.rsplit('/').next().unwrap_or(id);
    let bare = given.split('[').next().unwrap_or(given).to_lowercase();
    let (named, rest) = match bare.strip_prefix("claude-") {
        Some(rest) => (true, rest),
        None => (false, bare.as_str()),
    };
    let parts: Vec<&str> = rest.split('-').collect();
    let family = parts
        .iter()
        .copied()
        .find(|part| ["opus", "sonnet", "haiku", "fable"].contains(part))
        .filter(|_| named || parts.len() == 1);
    let Some(family) = family else {
        return given.to_owned();
    };
    // A date such as 20250929 is no version: versions are one or two digits.
    let version: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    let mut name = family.to_owned();
    name[..1].make_ascii_uppercase();
    match version.is_empty() {
        true => name,
        false => format!("{name} {}", version.join(".")),
    }
}

/// The name of the model `id`, none while it is not known.
pub(crate) fn model_name(id: &str) -> Option<String> {
    (!id.trim().is_empty()).then(|| model_label(id))
}

fn work_start(session: &Session) -> Option<u64> {
    session.working_since_ms.filter(|_| {
        session.rest.is_none() && matches!(session.state, State::Working | State::Background)
    })
}

#[uniffi::export]
pub fn elapsed_work(since_ms: u64, now_ms: u64) -> String {
    tsumugi_model::work_elapsed(since_ms, now_ms)
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionAutoNudge {
    pub consecutive_nudges: u32,
    pub max_nudges: u32,
}

impl SessionEntry {
    pub(crate) fn accepts(&self, session: &str, agent: &str, wait: Option<u64>) -> bool {
        self.session == session
            && self.agent_key == agent
            && match self.prompt {
                Prompt::Message => wait.is_none(),
                Prompt::Reply { wait: number } => wait == Some(number),
                Prompt::Question { .. }
                | Prompt::Permission { .. }
                | Prompt::AtWindow { .. }
                | Prompt::Unavailable => false,
            }
    }

    /// The permission request this session asks in the wait `wait`, which an
    /// answer for that wait gives to.
    pub(crate) fn permitting(
        &self,
        session: &str,
        agent: &str,
        wait: u64,
    ) -> Option<&PendingPermission> {
        match &self.prompt {
            Prompt::Permission {
                wait: number,
                request,
            } if self.session == session && self.agent_key == agent && *number == wait => {
                Some(request)
            }
            _ => None,
        }
    }

    /// The questions this session asks in the wait `wait`, which a choice for
    /// that wait answers.
    pub(crate) fn asking(
        &self,
        session: &str,
        agent: &str,
        wait: u64,
    ) -> Option<&[PendingQuestion]> {
        match &self.prompt {
            Prompt::Question {
                wait: number,
                questions,
            } if self.session == session && self.agent_key == agent && *number == wait => {
                Some(questions)
            }
            _ => None,
        }
    }
}

/// The session entries for a snapshot without a negotiated protocol version.
pub fn sessions(work: &WorkSnapshot) -> Vec<SessionEntry> {
    sessions_with_questions(work, false)
}

pub(crate) fn sessions_with_questions(
    work: &WorkSnapshot,
    reads_questions: bool,
) -> Vec<SessionEntry> {
    let Some(listed) = &work.tree.listed else {
        return Vec::new();
    };
    let mut sessions: Vec<_> = listed
        .tree
        .sessions()
        .map(|(workspace, session)| {
            let held = work
                .tree
                .waits
                .get(&session.id)
                .copied()
                .filter(|_| session.rest.is_none());
            let reported = held.is_some()
                && !waits_for_reply(
                    &session.state,
                    work.tree.replies.as_ref().map(|r| r.contains(&session.id)),
                );
            let wait = held.filter(|_| !reported);
            let read = held.and_then(|_| transcript(work, session));
            let questions = wait
                .filter(|_| session.state == State::Waiting(Wait::Input))
                .and_then(|wait| {
                    if reads_questions {
                        let question = work.details.sessions.get(&session.id)?.question.as_ref()?;
                        (question.wait == wait && !question.questions.is_empty())
                            .then(|| host_questions(question))
                    } else if session.agent == Agent::Claude {
                        read.and_then(pending_questions)
                    } else {
                        None
                    }
                });
            let permission = held
                .filter(|_| session.agent == Agent::Claude)
                .and_then(|_| work.details.sessions.get(&session.id)?.permission.as_ref());
            // A task's leader is folded into the session that holds its
            // reports, and not into the one that opened it.
            let opener = if session.home_chat.is_some() {
                listed.tree.consulting_for(session)
            } else {
                listed.tree.reports_to(session)
            };
            let project = work.tree.project_of(session);
            let bot = tsumugi_model::bot::running_as(
                &work.tree.projects,
                &work.tree.local_issues,
                session,
            );
            SessionEntry {
                session: session.id.clone(),
                name: session.name.clone(),
                workspace: workspace.into(),
                agent: session.agent.label().into(),
                agent_key: session.agent.key().into(),
                working_since_ms: work_start(session),
                auto_nudge_notice: tsumugi_model::Notice::auto_nudge_id(
                    &work.tree.notices,
                    &session.id,
                ),
                can_auto_nudge: false,
                auto_nudge: session.auto_nudge.map(|a| SessionAutoNudge {
                    consecutive_nudges: a.consecutive_nudges,
                    max_nudges: a.max_nudges,
                }),
                state: status_word(&session.state, session.rest).into(),
                wait,
                prompt: prompt(
                    &session.state,
                    session.rest,
                    wait,
                    questions,
                    permission,
                    reported,
                ),
                last_user: read.and_then(|read| last(read, Role::User)),
                last_agent: read.and_then(|read| last(read, Role::Assistant)),
                parent: opener.map(|opener| opener.id.clone()),
                parent_name: opener.map(|opener| opener.name.clone()),
                requested_by: session.requester.as_ref().map(|r| r.name.clone()),
                code: session.code.as_ref().map(ToString::to_string),
                cwd: session.cwd.to_string_lossy().into_owned(),
                offers_readiness: listed
                    .tree
                    .find(&session.id)
                    .is_some_and(|(workspace, ..)| workspace.git)
                    || tsumugi_core::details::has_readiness(Some(work), &session.cwd),
                profile: session.profile_name.clone(),
                model: model_name(&session.model),
                effort: session
                    .launch_effort(conversation_stats(work, session))
                    .map(str::to_owned),
                bot: bot.map(|bot| bot.name.clone()),
                bot_id: session
                    .home_chat
                    .clone()
                    .or_else(|| bot.map(|bot| bot.id.clone())),
                home_chat: home_chat(work, session),
                project_id: project.map(|p| p.id.clone()),
                project_name: project.map(|p| p.name.clone()),
                project_archived: project.is_some_and(|p| p.archived),
                schedules: crate::bots::schedules::session_schedules(
                    &work.tree.schedules,
                    &work.tree.projects,
                    session,
                ),
            }
        })
        .collect();
    sessions.sort_by_key(|s| std::cmp::Reverse(s.wait));
    sessions
}

fn home_chat(work: &WorkSnapshot, session: &Session) -> Option<BotAddress> {
    let bot_id = session.home_chat.as_deref()?;
    work.tree
        .projects
        .iter()
        .filter(|project| !project.archived)
        .find_map(|project| {
            project
                .bots
                .iter()
                .find(|bot| bot.id == bot_id)
                .map(|bot| BotAddress {
                    project: project.id.clone(),
                    bot: bot.id.clone(),
                })
        })
}

/// Whether a session in `state` whose host judged its end of turn as
/// `judged` waits for the user's reply, as far as its turn ended: a host
/// that does not judge leaves every turn that ended waiting.
pub(crate) fn waits_for_reply(state: &State, judged: Option<bool>) -> bool {
    *state != State::Done || judged.unwrap_or(true)
}

/// Whether the turn of the session `entry` ended with a report that waits
/// for no reply.
fn reported(entry: &SessionState) -> bool {
    entry.wait.is_some() && !waits_for_reply(&entry.state, entry.reply)
}

pub fn notification_sessions(states: &[SessionState]) -> Vec<SessionEntry> {
    let opener = |entry: &SessionState| {
        let id = if entry.home_chat.is_some() {
            entry.consulting_for.as_deref()?
        } else {
            entry.parent.as_deref()?
        };
        states.iter().find(|other| other.id == id)
    };
    states
        .iter()
        .map(|entry| {
            let (agent, question) = entry
                .question_agent
                .zip(entry.question.as_ref())
                .filter(|(agent, question)| {
                    matches!(
                        agent,
                        Agent::Claude | Agent::Codex | Agent::OpenCode | Agent::Antigravity
                    ) && entry.state == State::Waiting(Wait::Input)
                        && entry.rest.is_none()
                        && !question.questions.is_empty()
                })
                .unzip();
            let wait = question
                .map(|q| q.wait)
                .or(entry.wait)
                .filter(|_| !reported(entry));
            SessionEntry {
                session: entry.id.clone(),
                name: entry.name.clone(),
                workspace: String::new(),
                agent: agent.map_or("", Agent::label).into(),
                agent_key: agent.map_or("", Agent::key).into(),
                working_since_ms: None,
                auto_nudge_notice: entry.auto_nudge_notice,
                can_auto_nudge: false,
                auto_nudge: None,
                state: status_word(&entry.state, entry.rest).into(),
                wait,
                prompt: prompt(
                    &entry.state,
                    entry.rest,
                    wait,
                    question.map(host_questions),
                    None,
                    reported(entry),
                ),
                last_user: None,
                last_agent: None,
                parent: opener(entry).map(|opener| opener.id.clone()),
                parent_name: opener(entry).map(|opener| opener.name.clone()),
                requested_by: entry.requester.as_ref().map(|r| r.name.clone()),
                code: None,
                cwd: String::new(),
                offers_readiness: false,
                profile: String::new(),
                model: None,
                effort: None,
                bot: None,
                bot_id: entry.home_chat.as_ref().map(|chat| chat.bot.clone()),
                home_chat: entry.home_chat.as_ref().map(|chat| BotAddress {
                    project: chat.project.clone(),
                    bot: chat.bot.clone(),
                }),
                project_id: None,
                project_name: None,
                project_archived: false,
                schedules: Vec::new(),
            }
        })
        .collect()
}

fn status_word(state: &State, rest: Option<Rest>) -> &'static str {
    match rest {
        Some(Rest::Exited) => "exited",
        Some(Rest::Hibernated) => "sleeping",
        None => state.word(),
    }
}

pub(crate) fn conversations(work: &WorkSnapshot) -> BTreeSet<String> {
    work.tree.waits.keys().cloned().collect()
}

fn prompt(
    state: &State,
    rest: Option<Rest>,
    wait: Option<u64>,
    questions: Option<Vec<PendingQuestion>>,
    permission: Option<&PermissionRequest>,
    reported: bool,
) -> Prompt {
    if rest.is_some() {
        return Prompt::Unavailable;
    }
    // Its turn ended with a report that waits for no reply: a message it
    // is sent is the next turn's, as any is to a session at rest.
    if reported {
        return Prompt::Message;
    }
    if let (State::Waiting(Wait::Permission), Some(number), Some(request)) =
        (state, wait, permission)
    {
        return Prompt::Permission {
            wait: number,
            request: pending_permission(request),
        };
    }
    match (state, wait) {
        (State::Waiting(Wait::Input), Some(number)) => match questions {
            Some(questions) => Prompt::Question {
                wait: number,
                questions,
            },
            None => Prompt::AtWindow {
                asks: Wait::Input.to_string(),
            },
        },
        (State::Waiting(wait), _) => Prompt::AtWindow {
            asks: wait.to_string(),
        },
        (State::Starting, _) => Prompt::Unavailable,
        (State::Done, Some(wait)) => Prompt::Reply { wait },
        // A Done listing can outlive its wait, already taken by a prompt.
        (State::Done, None) | (_, Some(_)) => Prompt::Unavailable,
        _ => Prompt::Message,
    }
}

fn host_questions(read: &tsumugi_protocol::QuestionRead) -> Vec<PendingQuestion> {
    read.questions
        .iter()
        .map(|question| {
            let mut pending = from_host_question(question);
            pending.secrets.clone_from(&read.secrets);
            pending
        })
        .collect()
}

#[uniffi::export]
pub fn secret_answer_ready(names: Vec<String>, typed: Vec<String>) -> bool {
    !names.is_empty() && typed.len() == names.len() && typed.iter().all(|value| !value.is_empty())
}

pub(crate) fn from_host_question(question: &ChoiceQuestion) -> PendingQuestion {
    PendingQuestion {
        secrets: Vec::new(),
        header: question.header.clone(),
        text: question.text.clone(),
        options: question
            .options
            .iter()
            .map(|item| QuestionOption {
                label: item.label.clone(),
                about: item.about.clone(),
            })
            .collect(),
        multiple: question.multiple,
        allows_own: question.allows_own,
    }
}

/// The questions of the call the conversation ends with, still without an
/// answer, when the options of each fit the numbers a dialog draws.
fn pending_questions(read: &TranscriptRead) -> Option<Vec<PendingQuestion>> {
    let tool = tsumugi_model::conversation::asking_now(&read.messages)?;
    tool.questions()?
        .into_iter()
        .map(|question| {
            (1..=MOST_OPTIONS)
                .contains(&question.options.len())
                .then(|| PendingQuestion {
                    secrets: Vec::new(),
                    header: question.header,
                    text: question.text,
                    options: question.options.into_iter().map(option).collect(),
                    multiple: question.multiple,
                    allows_own: true,
                })
        })
        .collect()
}

fn pending_permission(request: &PermissionRequest) -> PendingPermission {
    PendingPermission {
        request: request.id,
        tool: request.tool.clone(),
        target: request.target.clone(),
        text: request.text.clone(),
        offers_session: request.offers_session && !request.dangerous,
        dangerous: request.dangerous,
    }
}

pub(crate) fn option((label, about): (String, String)) -> QuestionOption {
    QuestionOption { label, about }
}

pub(crate) fn find<'a>(work: &'a WorkSnapshot, id: &str) -> Option<&'a Session> {
    work.tree.sessions().iter().find(|s| s.id == id)
}

pub(crate) fn command_sight(session: &Session) -> CommandsSight {
    CommandsSight {
        agent: session.agent,
        home: session.home.clone(),
        dir: session.cwd.clone(),
    }
}

/// How many messages to ask for to read further back than the last `held`: in
/// steps, so that a conversation going on meanwhile asks for the same.
fn further_back(held: usize) -> usize {
    let mut wanted = crate::link::TAIL;
    while wanted * 2 < held * 3 {
        wanted *= 2;
    }
    wanted
}

fn transcript<'a>(work: &'a WorkSnapshot, session: &Session) -> Option<&'a TranscriptRead> {
    work.details
        .sessions
        .get(&session.id)?
        .transcript
        .as_ref()
        .filter(|read| read.id == session.session_id)
}

fn last(read: &TranscriptRead, role: Role) -> Option<String> {
    read.messages
        .iter()
        .rev()
        .find(|m| m.role == role && !m.thinking && m.tool.is_none() && !m.text.trim().is_empty())
        .map(|m| short(&m.text))
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(SAID) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SessionDetail {
    pub ports: Vec<PreviewPort>,
    pub session: String,
    pub conversation: Option<Conversation>,
    pub timeline: Option<TimelineCards>,
    /// How the sessions it opened and the tasks it queued stand; none for a
    /// session with nothing below it, and from a host that does not tell.
    pub rollup: Option<TimelineRollup>,
    /// What the user typed that waits in the agent's queue to be taken in,
    /// oldest first.
    pub queued: Vec<String>,
    pub queued_ids: Vec<Option<u64>>,
    pub editable_ids: Vec<Option<u64>>,
    pub offers_side_chat: bool,
    /// The model its conversation reports, worded as its name; it can differ
    /// from the one the session was listed with when the user switched.
    pub model: Option<String>,
    /// The effort its conversation reports.
    pub effort: Option<String>,
    pub consumption: Option<crate::consumption::Consumption>,
    /// The prompts suggested for what the user says next, the agent's own
    /// first; none once the turn they are of has gone on.
    pub suggestions: Vec<String>,
    pub commands: Vec<PromptCommand>,
    /// The codes its conversation quotes that are of ended sessions.
    #[uniffi(default = [])]
    pub ended_codes: Vec<String>,
    #[uniffi(default = [])]
    pub subagents: Vec<crate::subagents::SubagentEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptCommand {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TimelineTask {
    pub symbol: String,
    pub id: String,
    pub title: String,
    pub depth: u32,
    pub status: String,
    pub percent: f64,
    pub description: Option<String>,
    pub note: Option<String>,
    pub history: Vec<TimelineChange>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TimelineChange {
    pub at_ms: u64,
    pub status: String,
    pub before_percent: f64,
    pub after_percent: f64,
    pub description: Option<String>,
    pub note: Option<String>,
}

fn timeline_task(
    timeline: &Timeline,
    task: &Task,
    depth: usize,
    status: Status,
    completed: f64,
) -> TimelineTask {
    TimelineTask {
        symbol: status.symbol().into(),
        id: task.id.clone(),
        title: task.title.clone(),
        depth: depth as u32,
        status: status.word().into(),
        percent: completed * 100.0,
        description: task.description.clone(),
        note: task.note.clone(),
        history: timeline
            .history(&task.id)
            .map(|change| TimelineChange {
                at_ms: change.at_ms,
                status: change.to.word().into(),
                before_percent: change.before * 100.0,
                after_percent: change.after * 100.0,
                description: change.description.clone(),
                note: change.note.clone(),
            })
            .collect(),
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TimelineCards {
    pub active: Vec<TimelineTree>,
    pub completed: Vec<TimelineTree>,
    pub recent: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CurrentStep {
    pub status: String,
    pub title: String,
    pub percent: u8,
}

impl From<tsumugi_model::timeline::display::CurrentStep> for CurrentStep {
    fn from(step: tsumugi_model::timeline::display::CurrentStep) -> Self {
        Self {
            status: step.status.word().into(),
            title: step.title,
            percent: step.percent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TimelineTree {
    pub top: TimelineTask,
    pub steps: Vec<TimelineTask>,
    pub progress_label: String,
    pub current: Option<CurrentStep>,
    pub open: bool,
}

pub(crate) fn steps(
    timeline: &Timeline,
    rows: &[tsumugi_model::timeline::Row],
) -> Vec<TimelineTask> {
    rows.iter()
        .map(|row| {
            timeline_task(
                timeline,
                &row.task,
                row.depth,
                row.status,
                row.shares.completed,
            )
        })
        .collect()
}

fn timeline_cards(timeline: &Timeline) -> TimelineCards {
    use tsumugi_model::timeline::display::{Card, RECENT};
    let cards = timeline.cards();
    let convert = |card: Card| {
        let tree = &card.tree;
        let top = timeline.task(&tree.id).expect("tree has a top task");
        TimelineTree {
            top: timeline_task(timeline, top, 0, tree.status, tree.shares.completed),
            steps: steps(timeline, &card.steps),
            open: card.open(),
            progress_label: card.progress.label(),
            current: card.progress.current.map(Into::into),
        }
    };
    TimelineCards {
        active: cards.active.into_iter().map(convert).collect(),
        completed: cards.completed.into_iter().map(convert).collect(),
        recent: RECENT as u32,
    }
}

/// The prompts suggested for the turn of `session` that last ended, the
/// agent's own first, none twice. They are of the conversation as it stands:
/// a session that went on since, or is not at the end of a turn, has none.
fn suggestions(work: &WorkSnapshot, session: &Session) -> Vec<String> {
    let Some(read) = work
        .details
        .sessions
        .get(&session.id)
        .and_then(|read| read.suggestions.as_ref())
    else {
        return Vec::new();
    };
    let held = transcript(work, session).map_or(0, TranscriptRead::total);
    if session.rest.is_some()
        || read.conversation != session.session_id
        || read.turn != held
        || matches!(
            session.state,
            State::Working | State::Starting | State::Background
        )
    {
        return Vec::new();
    }
    let mut found: Vec<String> = Vec::new();
    for text in read.own.iter().chain(&read.generated) {
        let text = text.trim();
        if !text.is_empty() && !found.iter().any(|f| f == text) {
            found.push(text.to_string());
        }
    }
    found
}

fn conversation_stats<'a>(
    work: &'a WorkSnapshot,
    session: &Session,
) -> Option<&'a tsumugi_model::ConversationStats> {
    work.details
        .sessions
        .get(&session.id)
        .and_then(|read| read.conversation.as_ref())
        .filter(|read| read.id == session.session_id)
        .map(|read| &read.stats)
}

pub(crate) fn offers_side_chat(session: &Session) -> bool {
    tsumugi_model::offers_bot_side_chat(
        &session.state,
        session.home_chat.is_some() || session.started_as.is_some(),
    )
}

/// What [`detail`] takes from how the session itself stands.
pub(crate) fn detail_standing(session: &Session) -> [bool; 3] {
    [
        offers_side_chat(session),
        session.lists_queue(),
        session.at_turn(),
    ]
}

pub(crate) fn editable_ids(work: &WorkSnapshot, id: &str, supported: bool) -> Vec<Option<u64>> {
    find(work, id)
        .filter(|s| {
            supported && s.lists_queue() && !matches!(s.agent, Agent::Claude | Agent::Generic)
        })
        .and_then(|s| transcript(work, s))
        .map(|read| read.queued_ids.clone())
        .unwrap_or_default()
}

pub(crate) fn detail(
    work: &WorkSnapshot,
    id: &str,
    side_chat_supported: bool,
) -> Option<SessionDetail> {
    let session = find(work, id)?;
    let current = work
        .details
        .sessions
        .get(id)
        .and_then(|read| tsumugi_core::details::current_stats(read, &session.session_id));
    let stats = current.as_ref();
    let offers_side_chat = side_chat_supported && offers_side_chat(session);
    let queue = transcript(work, session).filter(|_| session.lists_queue());
    Some(SessionDetail {
        subagents: work
            .details
            .sessions
            .get(id)
            .map(crate::subagents::entries)
            .unwrap_or_default(),
        ports: preview_ports(work, id),
        session: id.into(),
        conversation: transcript(work, session).map(|read| {
            let mut parts = conversation::read(&read.messages, session.at_turn());
            conversation::with_pictures(&mut parts, &read.pictures);
            conversation::placed(&mut parts, read.before);
            Conversation {
                id: read.id.clone(),
                parts,
                earlier: (read.before > 0).then(|| further_back(read.messages.len()) as u32),
            }
        }),
        offers_side_chat,
        queued: queue.map(|read| read.queued.clone()).unwrap_or_default(),
        editable_ids: Vec::new(),
        queued_ids: queue
            .map(|read| {
                (0..read.queued.len())
                    .map(|i| {
                        read.queued_ids
                            .get(i)
                            .copied()
                            .flatten()
                            .filter(|_| offers_side_chat)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        timeline: work
            .details
            .sessions
            .get(id)
            .and_then(|read| read.timeline.as_deref())
            .map(|entries| timeline_cards(&Timeline::replay(entries))),
        rollup: work
            .details
            .sessions
            .get(id)
            .and_then(|read| read.rollup.as_ref())
            .map(|read| {
                rollup::rollup(read, |id| {
                    work.tree
                        .sessions()
                        .iter()
                        .any(|s| s.id == id && s.state == State::Background)
                })
            }),
        effort: stats.and_then(|stats| stats.effort.clone()),
        model: stats
            .and_then(|stats| stats.model.as_deref())
            .and_then(model_name),
        consumption: stats.and_then(crate::consumption::Consumption::conversation),
        suggestions: suggestions(work, session),
        ended_codes: work
            .details
            .sessions
            .get(id)
            .map(|read| read.ended_codes.iter().map(ToString::to_string).collect())
            .unwrap_or_default(),
        commands: work
            .prompt
            .commands
            .as_ref()
            .filter(|read| read.is_for(&command_sight(session)))
            .map(|read| {
                read.commands
                    .iter()
                    .map(|command| PromptCommand {
                        name: command.name.clone(),
                        description: command.description.clone(),
                        argument_hint: command.argument_hint.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PreviewPort {
    pub number: u16,
    pub process: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct MachinePort {
    /// The daemon's id of the session or terminal it belongs to.
    pub session_id: String,
    pub session_name: String,
    pub number: u16,
    pub process: String,
    pub address: String,
    pub previewable: bool,
}

fn previewable(p: &tsumugi_model::Port) -> bool {
    matches!(p.host.as_str(), "localhost" | "127.0.0.1" | "::1") && p.port != 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalKind {
    Shell,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TerminalEntry {
    pub id: String,
    pub name: String,
    pub kind: TerminalKind,
    pub folder: String,
    /// The workspace name when no single project identifies the folder.
    pub project_name: Option<String>,
    pub floating: bool,
    pub running: bool,
    pub exit: Option<i32>,
    /// Remains true when the agent has left the listing.
    pub opened_by_agent: bool,
    /// Matches SessionEntry.session while that session is listed.
    pub opener_id: Option<String>,
    pub opener_name: Option<String>,
    pub project_ids: Vec<String>,
}

pub(crate) fn terminals(work: &WorkSnapshot) -> Vec<TerminalEntry> {
    use tsumugi_model::TerminalProgram;
    let tree = work.tree.tree();
    if work.tree.terminals().is_empty() {
        return Vec::new();
    }
    let memberships: Vec<_> = work
        .tree
        .projects
        .iter()
        .map(|p| (&p.id, crate::issues::Membership::new(work, p)))
        .collect();
    let openers: std::collections::HashMap<_, _> = work
        .tree
        .sessions()
        .iter()
        .filter_map(|s| s.delegation.map(|id| (id, s)))
        .collect();
    // Floating shells have no node in the workspace tree.
    let mut entries: Vec<_> = work
        .tree
        .terminals()
        .iter()
        .filter_map(|t| {
            let kind = match t.program {
                TerminalProgram::Shell => TerminalKind::Shell,
                TerminalProgram::Command => TerminalKind::Command,
                TerminalProgram::Neovim => return None,
            };
            let opener = t.opener.and_then(|id| openers.get(&id).copied());
            let workspace = tree
                .terminal(t.id)
                .map(|(ws, ..)| ws)
                .or_else(|| tree.workspace_of(&t.cwd));
            let mut projects = work.tree.projects.iter().filter(|p| {
                p.includes_workspace(&t.cwd)
                    || workspace.is_some_and(|ws| p.includes_workspace(&ws.root))
            });
            let project_name = match (projects.next(), projects.next()) {
                (Some(project), None) => Some(project.name.clone()),
                _ => workspace.map(|ws| ws.name.clone()),
            };
            let root = workspace.map(|ws| ws.root.as_path());
            let project_ids = memberships
                .iter()
                .filter(|(_, membership)| {
                    membership.contains(&t.cwd, root, None)
                        || root.is_some_and(|path| membership.contains(path, None, None))
                        || opener.is_some_and(|s| membership.session(work, s))
                })
                .map(|(id, _)| (*id).clone())
                .collect();
            Some(TerminalEntry {
                id: tsumugi_model::daemon::hex(t.id),
                name: t.name.clone(),
                kind,
                folder: t.cwd.to_string_lossy().into_owned(),
                project_name,
                floating: t.floating,
                running: t.running(),
                exit: t.exit,
                opened_by_agent: t.opener.is_some(),
                opener_id: opener.map(|s| s.id.clone()),
                opener_name: opener.map(|s| s.name.clone()),
                project_ids,
            })
        })
        .collect();
    entries.sort_by_key(|entry| match (entry.running, entry.opened_by_agent) {
        (true, true) => 0,
        (true, false) => 1,
        (false, _) => 2,
    });
    entries
}

/// The ports of every live session and running terminal, by their number.
pub(crate) fn machine_ports(work: &WorkSnapshot) -> Vec<MachinePort> {
    let sessions = work.tree.sessions().iter().filter(|s| s.rest.is_none());
    let terminals = work.tree.terminals().iter().filter(|t| t.running());
    let owners = sessions
        .map(|s| (s.id.clone(), &s.name))
        .chain(terminals.map(|t| (tsumugi_model::daemon::hex(t.id), &t.name)));
    let mut rows = Vec::new();
    for (id, name) in owners {
        if let Some(ports) = work
            .details
            .sessions
            .get(&id)
            .and_then(|r| r.ports.as_ref())
        {
            rows.extend(ports.iter().map(|p| MachinePort {
                session_id: id.clone(),
                session_name: name.clone(),
                number: p.port,
                process: p.process.name.clone(),
                address: p.address(),
                previewable: previewable(p),
            }));
        }
    }
    rows.sort_by_key(|p| p.number);
    rows
}

pub(crate) fn preview_ports(work: &WorkSnapshot, id: &str) -> Vec<PreviewPort> {
    if find(work, id).is_none_or(|session| session.rest.is_some()) {
        return vec![];
    }
    work.details
        .sessions
        .get(id)
        .and_then(|r| r.ports.as_ref())
        .into_iter()
        .flatten()
        .filter(|p| previewable(p))
        .map(|p| PreviewPort {
            number: p.port,
            process: p.process.name.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{ConversationPart, RunItem};
    use tsumugi_model::conversation::{Message, Tool};
    use tsumugi_model::testing::session;
    use tsumugi_model::timeline::{Entry, Op, Status};
    use tsumugi_model::{Rest, Wait};
    use tsumugi_protocol::testing::{listed, snapshot};
    use tsumugi_protocol::{SessionRead, TranscriptRead};

    #[test]
    fn the_phone_lists_bot_names_with_their_project_and_stable_address() {
        use tsumugi_model::testing::project;
        let work = snapshot()
            .with(|work| {
                work.tree.projects = vec![
                    project("empty", "Empty").build(),
                    project("api", "API")
                        .bot("a", "Reviewer", "/bots/a")
                        .build(),
                    project("web", "Web")
                        .bot("b", "Reviewer", "/bots/b")
                        .build(),
                ];
            })
            .build();
        let projects = bot_projects(&work, tsumugi_protocol::BOT_PICTURES);
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0].name, "API");
        assert_eq!(projects[0].bots[0].name, "Reviewer");
        assert!(has_bot(&projects, "api", "a"));
        assert!(has_bot(&projects, "web", "b"));
        assert!(!has_bot(&projects, "api", "b"));
        assert!(!has_bot(&projects, "API", "Reviewer"));
    }

    #[test]
    fn merge_readiness_is_offered_in_a_repository_or_a_task_s_folder_and_not_in_a_bot_s_home() {
        use tsumugi_protocol::testing::listed;
        let mut work = snapshot()
            .listed(
                listed()
                    .repo("/src/api")
                    .found("/bots/b", None)
                    .found("/tasks/one", None)
                    .sessions([
                        session("repo").cwd("/src/api"),
                        session("home").cwd("/bots/b"),
                        session("lead").cwd("/tasks/one"),
                    ]),
            )
            .build();
        let task = serde_json::json!({
            "id": "one", "number": 1, "dir": "/tasks/one", "title": "One", "body": "",
            "state": "running", "project": "p",
        });
        work.tree.local_issues = vec![serde_json::from_value(task).unwrap()];
        let offered: Vec<String> = sessions(&work)
            .into_iter()
            .filter(|entry| entry.offers_readiness)
            .map(|entry| entry.session)
            .collect();
        assert_eq!(offered, ["repo", "lead"]);
    }

    #[test]
    fn the_phone_is_told_which_bot_may_read_every_project() {
        use tsumugi_model::testing::project;
        let mut work = snapshot().build();
        let mut home = project("p", "Home")
            .bot("a", "Concierge", "/bots/a")
            .bot("b", "Writer", "/bots/b")
            .build();
        home.bots[0].cross_project_read = true;
        work.tree.projects = vec![home];
        let told: Vec<bool> = bot_projects(&work, tsumugi_protocol::BOT_PICTURES)[0]
            .bots
            .iter()
            .map(|bot| bot.cross_project_read)
            .collect();
        assert_eq!(told, [true, false]);
    }

    #[test]
    fn a_home_chat_address_uses_the_host_tag_even_when_two_bots_have_the_same_name() {
        use tsumugi_model::testing::project;
        let work = snapshot()
            .with(|work| {
                work.tree.projects = vec![
                    project("api", "API").bot("a", "Review", "/bots/a").build(),
                    project("web", "Web").bot("b", "Review", "/bots/b").build(),
                ];
            })
            .build();
        let mut entry = session("one").cwd("/bots/b").build();
        assert_eq!(
            home_chat(&work, &entry),
            None,
            "a directory alone has no bot"
        );
        entry.home_chat = Some("b".into());
        assert_eq!(
            home_chat(&work, &entry),
            Some(crate::bots::BotAddress {
                project: "web".into(),
                bot: "b".into()
            }),
        );
        entry.home_chat = Some("gone".into());
        assert_eq!(home_chat(&work, &entry), None);
    }

    #[test]
    fn bot_pictures_keep_the_desktop_symbol_and_colours_even_with_a_custom_hash() {
        let mut work = snapshot().build();
        let mut project = tsumugi_model::testing::project("p", "Project")
            .bot("a", "Review", "/a")
            .bot("b", "👩‍💻 Dev", "/b")
            .build();
        project.bots[0].role = Some("reviewer".into());
        project.bots[0].picture = Some("abc".into());
        work.tree.projects.push(project);
        for version in [97, 98, 99] {
            let projects = bot_projects(&work, tsumugi_protocol::Version(version));
            assert_eq!(
                projects[0].bots[0].picture.as_ref().unwrap().can_draw,
                version >= 99
            );
        }
        let listed = bot_projects(&work, tsumugi_protocol::BOT_PICTURES);
        for (entry, bot) in listed[0].bots.iter().zip(&work.tree.projects[0].bots) {
            let auto =
                tsumugi_model::bot::automatic_picture(&bot.id, bot.role.as_deref(), &bot.name);
            let icon = bot
                .role
                .as_deref()
                .and_then(tsumugi_core::icons::RoleIcon::for_role);
            let picture = entry.picture.as_ref().unwrap();
            assert_eq!(picture.symbol, auto.symbol);
            assert_eq!(
                (picture.light, picture.dark),
                (auto.colour.light, auto.colour.dark)
            );
            assert_eq!(picture.hash, bot.picture);
            assert_eq!(
                picture.paths,
                icon.map(|i| i.paths().into_iter().map(str::to_owned).collect::<Vec<_>>())
                    .unwrap_or_default()
            );
            assert_eq!(
                picture.filled,
                icon.is_some_and(tsumugi_core::icons::RoleIcon::filled)
            );
        }
        assert!(
            bot_projects(&work, tsumugi_protocol::Version(96))[0]
                .bots
                .iter()
                .all(|bot| bot.picture.is_none())
        );
    }

    #[test]
    fn bot_pictures_match_desktop_colours_and_shapes_for_every_role_and_without_one() {
        let mut builder = tsumugi_model::testing::project("p", "Project");
        for role in tsumugi_model::bot::roles() {
            builder = builder.bot(role.id, role.name, format!("/bots/{}", role.id));
        }
        builder = builder.bot("plain", "👩🏽‍💻 Dev", "/bots/plain").bot(
            "unknown",
            "Mystery",
            "/bots/unknown",
        );
        let mut project = builder.build();
        for (bot, role) in project.bots.iter_mut().zip(tsumugi_model::bot::roles()) {
            bot.role = Some(role.id.into());
        }
        let plain_index = tsumugi_model::bot::roles().len();
        project.bots[plain_index + 1].role = Some("from-a-newer-host".into());
        let work = snapshot()
            .with(|work| work.tree.projects = vec![project.clone()])
            .build();
        let listed = bot_projects(&work, tsumugi_protocol::BOT_PICTURES);
        for (entry, bot) in listed[0].bots.iter().zip(&project.bots) {
            let auto =
                tsumugi_model::bot::automatic_picture(&bot.id, bot.role.as_deref(), &bot.name);
            let icon = bot
                .role
                .as_deref()
                .and_then(tsumugi_core::icons::RoleIcon::for_role);
            let picture = entry.picture.as_ref().unwrap();
            assert_eq!(
                (picture.light, picture.dark),
                (auto.colour.light, auto.colour.dark),
                "{}",
                bot.id
            );
            assert_eq!(picture.symbol, auto.symbol, "{}", bot.id);
            match icon {
                Some(icon) => {
                    assert_eq!(
                        picture.paths,
                        icon.paths()
                            .into_iter()
                            .map(str::to_owned)
                            .collect::<Vec<_>>(),
                        "{}",
                        bot.id
                    );
                    assert_eq!(picture.filled, icon.filled(), "{}", bot.id);
                }
                None => {
                    assert!(picture.paths.is_empty(), "{}", bot.id);
                    assert!(!picture.filled, "{}", bot.id);
                }
            }
        }
    }

    #[test]
    fn the_phone_lists_each_bot_s_role_by_its_name_and_none_for_a_bot_without_one_or_with_one_it_does_not_know()
     {
        use tsumugi_model::testing::project;
        let mut project = project("api", "API")
            .bot("a", "Rev", "/bots/a")
            .bot("b", "Plain", "/bots/b")
            .bot("c", "Odd", "/bots/c")
            .build();
        project.bots[0].role = Some("reviewer".into());
        project.bots[2].role = Some("from-a-newer-host".into());
        let work = snapshot()
            .with(|work| work.tree.projects = vec![project])
            .build();
        let bots = &bot_projects(&work, tsumugi_protocol::BOT_PICTURES)[0].bots;
        let reviewer = tsumugi_model::bot::role("reviewer").unwrap();
        assert_eq!(bots[0].role.as_deref(), Some(reviewer.name));
        assert_eq!(bots[1].role, None);
        assert_eq!(bots[2].role, None);
    }

    #[test]
    fn auto_nudge_count_and_limit_follow_the_session() {
        let mut s = session("task").build();
        s.auto_nudge = Some(tsumugi_model::AutoNudge {
            consecutive_nudges: 1,
            max_nudges: 3,
        });
        let work = snapshot().listed(listed().sessions([s])).build();
        let entries = sessions(&work);
        assert_eq!(
            entries[0].auto_nudge,
            Some(SessionAutoNudge {
                consecutive_nudges: 1,
                max_nudges: 3
            })
        );
    }

    #[test]
    fn the_phone_lists_each_session_with_its_code_directory_profile_and_model_and_none_for_what_the_host_does_not_know()
     {
        let work = snapshot()
            .listed(
                listed().sessions([
                    session("known")
                        .code("29cf")
                        .cwd("/work/tsumugi")
                        .profile_name("Claude Work")
                        .model("claude-opus-5-5")
                        .effort("low"),
                    session("old"),
                ]),
            )
            .build();
        let entries = sessions(&work);
        let find = |id| entries.iter().find(|s| s.session == id).unwrap();
        let known = find("known");
        assert_eq!(known.code.as_deref(), Some("29cf"));
        assert_eq!(known.cwd, "/work/tsumugi");
        assert_eq!(known.profile, "Claude Work");
        assert_eq!(known.effort.as_deref(), Some("low"));
        assert_eq!(known.model.as_deref(), Some("Opus 5.5"));
        let old = find("old");
        assert_eq!((old.code.as_deref(), old.model.as_deref()), (None, None));
        assert_eq!(old.profile, "");
    }

    #[test]
    fn a_model_id_is_worded_as_the_model_s_name_a_claude_model_by_its_family_and_version_and_any_other_as_given()
     {
        let cases = [
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-sonnet-4-5-20250929", "Sonnet 4.5"),
            ("claude-3-5-haiku-20241022", "Haiku 3.5"),
            ("claude-opus-4-1[1m]", "Opus 4.1"),
            ("claude-fable-5-2", "Fable 5.2"),
            ("anthropic/claude-sonnet-5-5", "Sonnet 5.5"),
            ("opus", "Opus"),
            ("sonnet[1m]", "Sonnet"),
            (" haiku ", "Haiku"),
            ("gpt-5.1-codex", "gpt-5.1-codex"),
            ("gemini-4-neon-high", "gemini-4-neon-high"),
            ("openai/gpt-5", "gpt-5"),
            ("claude-unknown-9", "claude-unknown-9"),
        ];
        for (id, label) in cases {
            assert_eq!(model_label(id), label, "{id}");
        }
        assert_eq!(model_name(""), None);
        assert_eq!(model_name("  "), None);
        assert_eq!(model_name("opus").as_deref(), Some("Opus"));
    }

    #[test]
    fn consumption_uses_the_current_transcript_and_preserves_reported_zeroes() {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").session_id("now")]))
            .build();
        assert!(detail(&work, "a", false).unwrap().consumption.is_none());
        let mut changed = |read: tsumugi_protocol::ConversationRead| {
            work.details
                .sessions
                .entry("a".into())
                .or_default()
                .conversation = Some(read);
            detail(&work, "a", false).unwrap().consumption
        };
        let mut report = tsumugi_protocol::ConversationRead {
            id: "before".into(),
            stats: tsumugi_model::ConversationStats {
                model: Some("claude-opus-4-7".into()),
                tokens: Some(tsumugi_model::Tokens {
                    input: 1_000_000,
                    output: 0,
                    cached: None,
                    cache_write: Some(0),
                }),
                ..Default::default()
            },
            queued: Vec::new(),
            queued_ids: Vec::new(),
        };
        assert!(changed(report.clone()).is_none());
        report.id = "now".into();
        let usage = changed(report).unwrap();
        assert_eq!(usage.tokens.as_ref().unwrap().cache_write, Some(0));
        assert_eq!(usage.tokens.as_ref().unwrap().cache_read, None);
        assert_eq!(usage.estimated_cost.as_deref(), Some("$5.00"));
    }

    #[test]
    fn machine_ports_follow_live_sessions() {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").name("Web"), session("b").name("Api")]))
            .build();
        for (id, port) in [("a", 3000), ("b", 4000)] {
            work.details.sessions.entry(id.into()).or_default().ports =
                Some(vec![tsumugi_model::Port {
                    port,
                    host: "localhost".into(),
                    ..Default::default()
                }]);
        }
        let rows = machine_ports(&work);
        assert_eq!(
            rows.iter()
                .map(|p| (p.session_name.as_str(), p.number))
                .collect::<Vec<_>>(),
            [("Web", 3000), ("Api", 4000)]
        );
        work.tree = snapshot()
            .listed(listed().sessions([session("b")]))
            .build()
            .tree;
        assert_eq!(machine_ports(&work).len(), 1);
    }

    #[test]
    fn machine_ports_follow_running_terminals() {
        let mut shell = tsumugi_model::testing::shell(7, "/w");
        let id = tsumugi_model::daemon::hex(7);
        let listing = |shell: &tsumugi_model::TerminalSession| {
            snapshot()
                .listed(listed().sessions([session("a")]).terminal(shell.clone()))
                .build()
        };
        let mut work = listing(&shell);
        for (id, port) in [("a", 4000), (&*id, 3000)] {
            work.details.sessions.entry(id.into()).or_default().ports =
                Some(vec![tsumugi_model::Port {
                    port,
                    host: "localhost".into(),
                    ..Default::default()
                }]);
        }
        let rows = machine_ports(&work);
        assert_eq!(
            rows.iter()
                .map(|p| (p.session_id.as_str(), p.session_name.as_str(), p.number))
                .collect::<Vec<_>>(),
            [
                (&*id, "shell-7", 3000),
                ("a", rows[1].session_name.as_str(), 4000)
            ]
        );
        assert!(rows[0].previewable);
        shell.exit = Some(0);
        work.tree = listing(&shell).tree;
        let left: Vec<_> = machine_ports(&work).iter().map(|p| p.number).collect();
        assert_eq!(left, [4000]);
    }

    #[test]
    fn only_loopback_servers_are_offered() {
        let mut work = snapshot().listed(listed().sessions([session("a")])).build();
        work.details.sessions.entry("a".into()).or_default().ports = Some(vec![
            tsumugi_model::Port {
                port: 3000,
                host: "localhost".into(),
                ..Default::default()
            },
            tsumugi_model::Port {
                port: 4000,
                host: "other".into(),
                ..Default::default()
            },
        ]);
        assert_eq!(detail(&work, "a", false).unwrap().ports.len(), 1);
    }
    fn said(role: Role, text: impl Into<String>) -> Message {
        Message {
            role,
            text: text.into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        }
    }

    #[test]
    fn a_conversation_read_from_its_end_names_its_parts_by_their_place_in_the_whole() {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").session_id("now")]))
            .build();
        let mut read = |before| {
            work.details.sessions.insert(
                "a".into(),
                SessionRead {
                    transcript: Some(TranscriptRead {
                        id: "now".into(),
                        before,
                        messages: vec![said(Role::User, "look"), said(Role::Assistant, "done")],
                        pictures: vec![tsumugi_protocol::MessagePictures {
                            stamps: Default::default(),
                            message: 1,
                            paths: vec!["/p.png".into()],
                        }],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
            let read = detail(&work, "a", false).unwrap().conversation.unwrap();
            let places: Vec<_> = read
                .parts
                .iter()
                .map(|part| match part {
                    ConversationPart::Said {
                        index, pictures, ..
                    } => (*index, pictures.len()),
                    other => panic!("{other:?}"),
                })
                .collect();
            (places, read.earlier)
        };
        assert_eq!(read(0), (vec![(0, 0), (1, 1)], None));
        assert_eq!(read(40), (vec![(40, 0), (41, 1)], Some(200)));
        assert_eq!(
            [200, 201, 266, 267, 400].map(further_back),
            [400, 400, 400, 800, 800]
        );
    }

    #[test]
    fn the_session_detail_carries_the_model_its_conversation_reports() {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").session_id("now").model("opus").effort("low")]))
            .build();
        assert_eq!(detail(&work, "a", false).unwrap().model, None);
        work.details.sessions.insert(
            "a".into(),
            SessionRead {
                conversation: Some(tsumugi_protocol::ConversationRead {
                    id: "now".into(),
                    stats: tsumugi_model::ConversationStats {
                        model: Some("claude-sonnet-5-5".into()),
                        effort: Some("high".into()),
                        ..Default::default()
                    },
                    queued: Vec::new(),
                    queued_ids: Vec::new(),
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            detail(&work, "a", false).unwrap().effort.as_deref(),
            Some("high")
        );
        let mut changed = work.clone();
        changed
            .details
            .sessions
            .get_mut("a")
            .unwrap()
            .conversation
            .as_mut()
            .unwrap()
            .stats
            .note_model("other", None);
        assert_eq!(sessions(&changed)[0].effort, None);
        assert_eq!(detail(&changed, "a", false).unwrap().effort, None);
        assert_eq!(
            detail(&work, "a", false).unwrap().model.as_deref(),
            Some("Sonnet 5.5")
        );
        work.details
            .sessions
            .get_mut("a")
            .unwrap()
            .conversation
            .as_mut()
            .unwrap()
            .id = "before".into();
        assert_eq!(
            detail(&work, "a", false).unwrap().model,
            None,
            "a conversation the session left says nothing of it"
        );
    }

    #[test]
    fn a_home_chat_and_its_worker_keep_their_project_even_in_another_repository() {
        use tsumugi_model::{SessionId, testing::project};
        let lead = SessionId::new();
        let mut home = session("home").delegation(lead).cwd("/web").build();
        home.home_chat = Some("a".into());
        let work = snapshot()
            .with(|work| {
                work.tree.projects = vec![
                    project("api", "API")
                        .bot("a", "Planner", "/bots/a")
                        .repo("/shared")
                        .build(),
                    project("web", "Web").repo("/web").repo("/shared").build(),
                    project("old", "Old").repo("/web").archived().build(),
                ];
            })
            .listed(
                listed()
                    .sessions([
                        home,
                        session("worker").parent(lead).cwd("/web").build(),
                        session("shared").cwd("/shared").build(),
                        session("branch").cwd("/checkout").build(),
                    ])
                    .found("/web", None)
                    .found("/shared", None)
                    .found(
                        "/checkout",
                        Some(tsumugi_model::testing::worktree(
                            "/checkout",
                            "/web",
                            "branch",
                        )),
                    ),
            )
            .build();
        let entries = sessions(&work);
        assert_eq!(entries.len(), 4);
        let name = |id: &str| {
            entries
                .iter()
                .find(|s| s.session == id)
                .unwrap()
                .project_name
                .as_deref()
        };
        assert_eq!(name("home"), Some("API"));
        assert_eq!(name("worker"), Some("API"));
        assert_eq!(name("shared"), None);
        assert_eq!(name("branch"), Some("Web"));
    }

    #[test]
    fn a_session_names_the_bot_that_leads_its_task_or_whose_home_chat_it_is() {
        use tsumugi_model::testing::project;
        let task: tsumugi_model::LocalIssue = serde_json::from_value(serde_json::json!({
            "id": "t", "dir": "/tasks/t", "title": "t", "body": "", "state": "running",
            "record": null, "session": "leader", "error": null, "schedule": null,
            "project": "api", "bot": "a"
        }))
        .unwrap();
        let work = snapshot()
            .with(|work| {
                work.tree.projects = vec![
                    project("api", "API")
                        .bot("a", "Planner", "/bots/a")
                        .bot("b", "Reviewer", "/bots/b")
                        .build(),
                ];
                work.tree.local_issues = vec![task];
            })
            .listed(listed().sessions([
                session("leader").cwd("/tasks/t"),
                session("worker").cwd("/tasks/t/api"),
                session("home").name("Reviewer").cwd("/bots/b"),
            ]))
            .build();
        let entries = sessions(&work);
        assert_eq!(
            entries
                .iter()
                .find(|s| s.session == "leader")
                .unwrap()
                .project_id
                .as_deref(),
            Some("api")
        );
        let bot = |id: &str| {
            let entry = entries.iter().find(|entry| entry.session == id).unwrap();
            entry.bot.as_deref()
        };
        let id = |name: &str| {
            entries
                .iter()
                .find(|s| s.session == name)
                .unwrap()
                .bot_id
                .as_deref()
        };
        assert_eq!(id("leader"), Some("a"));
        assert_eq!(id("worker"), None);
        assert_eq!(id("home"), Some("b"));
        assert_eq!(bot("leader"), Some("Planner"));
        assert_eq!(bot("worker"), None);
        assert_eq!(bot("home"), Some("Reviewer"));
    }

    #[test]
    fn a_home_chat_uses_the_current_consultation_instead_of_its_launch_parent() {
        let lead = tsumugi_model::SessionId::new();
        for consulting in [false, true] {
            let mut chat = session("chat").parent(lead).state(State::Working).build();
            chat.home_chat = Some("bot".into());
            chat.consulting_for = consulting.then_some(lead);
            let work = snapshot()
                .listed(listed().sessions([session("lead").delegation(lead).build(), chat]))
                .build();
            let entries = sessions(&work);
            let chat = entries.iter().find(|e| e.session == "chat").unwrap();
            assert_eq!(chat.parent.as_deref(), consulting.then_some("lead"));
        }
    }

    #[test]
    fn a_session_names_the_listed_session_that_opened_it() {
        use tsumugi_model::SessionId;
        let (lead, gone) = (SessionId::new(), SessionId::new());
        let work = snapshot()
            .listed(listed().sessions([
                session("lead").name("Leader").delegation(lead),
                session("worker").name("Worker").parent(lead),
                session("stray").parent(gone),
            ]))
            .build();
        let entries = sessions(&work);
        let of = |id: &str| {
            let entry = entries.iter().find(|entry| entry.session == id).unwrap();
            (entry.parent.as_deref(), entry.parent_name.as_deref())
        };
        assert_eq!(of("lead"), (None, None));
        assert_eq!(of("worker"), (Some("lead"), Some("Leader")));
        assert_eq!(of("stray"), (None, None));
    }

    #[test]
    fn a_leader_is_folded_into_its_requester_s_holder_and_names_who_requested_its_task() {
        use tsumugi_model::SessionId;
        let (home, gone) = (SessionId::new(), SessionId::new());
        let work = snapshot()
            .listed(
                listed().sessions([
                    session("home").name("Reviewer").delegation(home),
                    session("leader")
                        .name("Task")
                        .requested_by("Reviewer", Some(home)),
                    session("orphan")
                        .name("Orphan")
                        .requested_by("Planner", None),
                    session("away")
                        .name("Away")
                        .requested_by("Planner", Some(gone)),
                    session("mine").name("Mine"),
                ]),
            )
            .build();
        let entries = sessions(&work);
        let of = |id: &str| {
            let entry = entries.iter().find(|entry| entry.session == id).unwrap();
            (
                entry.parent.as_deref(),
                entry.parent_name.as_deref(),
                entry.requested_by.as_deref(),
            )
        };
        assert_eq!(
            of("leader"),
            (Some("home"), Some("Reviewer"), Some("Reviewer"))
        );
        assert_eq!(of("orphan"), (None, None, Some("Planner")));
        assert_eq!(
            of("away"),
            (None, None, Some("Planner")),
            "a holder that is not listed leaves the leader a row of its own"
        );
        assert_eq!(of("mine"), (None, None, None));
    }

    #[test]
    fn a_leader_s_turn_that_ended_waits_for_the_user_only_when_the_host_judges_it_a_reply() {
        use tsumugi_model::SessionId;
        let home = SessionId::new();
        let work = |replies: Option<&[&str]>| {
            snapshot()
                .listed(
                    listed().sessions([
                        session("home").delegation(home),
                        session("asks")
                            .requested_by("Reviewer", Some(home))
                            .state(State::Done),
                        session("reports")
                            .requested_by("Reviewer", Some(home))
                            .state(State::Done),
                        session("worker").parent(home).state(State::Done),
                    ]),
                )
                .with(|work| {
                    work.tree.waits = [
                        ("asks".to_owned(), 1),
                        ("reports".to_owned(), 2),
                        ("worker".to_owned(), 3),
                    ]
                    .into();
                    work.tree.replies =
                        replies.map(|ids| ids.iter().map(|id| id.to_string()).collect());
                })
                .build()
        };
        let judged = sessions(&work(Some(&["asks"])));
        let find = |id| judged.iter().find(|s| s.session == id).unwrap();
        assert_eq!(find("asks").prompt, Prompt::Reply { wait: 1 });
        assert_eq!(find("asks").wait, Some(1));
        assert_eq!(
            (&find("reports").prompt, find("reports").wait),
            (&Prompt::Message, None),
            "a leader that only reported waits on no one"
        );
        assert_eq!(find("reports").parent.as_deref(), Some("home"));
        assert_eq!(
            (&find("worker").prompt, find("worker").wait),
            (&Prompt::Message, None),
            "a worker that reported still waits on no one"
        );

        // A host that does not judge leaves every turn that ended waiting.
        let unjudged = sessions(&work(None));
        let find = |id| unjudged.iter().find(|s| s.session == id).unwrap();
        assert_eq!(find("reports").prompt, Prompt::Reply { wait: 2 });

        let state = |reply| SessionState {
            auto_nudge_notice: None,
            id: "leader".into(),
            name: "Task".into(),
            state: State::Done,
            rest: None,
            wait: Some(1),
            reply,
            parent: Some("home".into()),
            requester: Some(tsumugi_model::Requester {
                session: SessionId::new(),
                bot: None,
                name: "Reviewer".into(),
                holder: Some(home),
            }),
            question: None,
            question_agent: None,
            consulting_for: None,
            home_chat: None,
            started_as: None,
        };
        let entries = notification_sessions(&[state(Some(true)), state(Some(false))]);
        assert_eq!(entries[0].prompt, Prompt::Reply { wait: 1 });
        assert_eq!(entries[0].requested_by.as_deref(), Some("Reviewer"));
        assert_eq!(
            (&entries[1].prompt, entries[1].wait),
            (&Prompt::Message, None),
            "the notification stream judges a leader as the list does"
        );
        assert_eq!(entries[1].requested_by.as_deref(), Some("Reviewer"));
    }

    #[test]
    fn the_notification_stream_names_the_opener_from_the_states_it_lists() {
        let state = |id: &str, name: &str, parent: Option<&str>| SessionState {
            auto_nudge_notice: None,
            id: id.into(),
            name: name.into(),
            state: State::Idle,
            rest: None,
            wait: None,
            reply: None,
            parent: parent.map(Into::into),
            requester: None,
            question: None,
            question_agent: None,
            consulting_for: None,
            home_chat: None,
            started_as: None,
        };
        let entries = notification_sessions(&[
            state("lead", "Leader", None),
            state("worker", "Worker", Some("lead")),
            state("lost", "Lost", Some("unlisted")),
        ]);
        let named: Vec<_> = entries
            .iter()
            .map(|entry| (entry.parent.as_deref(), entry.parent_name.as_deref()))
            .collect();
        assert_eq!(
            named,
            [(None, None), (Some("lead"), Some("Leader")), (None, None)]
        );
    }

    #[test]
    fn suggested_prompts_come_with_the_detail_of_the_turn_that_ended_the_agents_own_first() {
        let read = |state: State, turn: usize, conversation: &str| {
            let mut work = snapshot()
                .listed(listed().sessions([session("a").session_id("now").state(state)]))
                .build();
            work.details.sessions.insert(
                "a".into(),
                SessionRead {
                    transcript: Some(TranscriptRead {
                        id: "now".into(),
                        messages: vec![said(Role::Assistant, "one"), said(Role::Assistant, "two")],
                        ..Default::default()
                    }),
                    suggestions: Some(tsumugi_protocol::SuggestionsRead {
                        conversation: conversation.into(),
                        turn,
                        own: Some("Run the tests".into()),
                        generated: vec!["Commit it".into(), "Run the tests".into(), " ".into()],
                    }),
                    ..Default::default()
                },
            );
            detail(&work, "a", false).unwrap().suggestions
        };
        assert_eq!(read(State::Idle, 2, "now"), ["Run the tests", "Commit it"]);
        assert!(
            read(State::Idle, 1, "now").is_empty(),
            "the turn has gone on"
        );
        assert!(
            read(State::Idle, 2, "other").is_empty(),
            "another conversation"
        );
        assert!(
            read(State::Working, 2, "now").is_empty(),
            "the agent is working"
        );
    }

    #[test]
    fn side_chat_actions_follow_the_working_bot_and_host_queue_ids() {
        let read = |agent: Agent, state: State| {
            let mut work = snapshot()
                .listed(
                    listed().sessions([session("a").agent(agent).session_id("now").state(state)]),
                )
                .build();
            work.details.sessions.insert(
                "a".into(),
                SessionRead {
                    transcript: Some(TranscriptRead {
                        before: 0,
                        id: "now".into(),
                        messages: vec![said(Role::User, "[Image #1] look")],
                        pictures: vec![tsumugi_protocol::MessagePictures {
                            stamps: Default::default(),
                            message: 0,
                            paths: vec!["/p/a.png".into()],
                        }],
                        queued: vec!["next".into()],
                        queued_ids: if agent == Agent::Claude {
                            vec![]
                        } else {
                            vec![Some(42)]
                        },
                    }),
                    ..Default::default()
                },
            );
            assert!(!detail(&work, "a", true).unwrap().offers_side_chat);
            assert!(editable_ids(&work, "a", false).is_empty());
            assert_eq!(
                editable_ids(&work, "a", true),
                if agent == Agent::Claude {
                    vec![]
                } else {
                    vec![Some(42)]
                }
            );
            work.tree.listed.as_mut().unwrap().sessions[0].started_as = Some("bot".into());
            let old = detail(&work, "a", false).unwrap();
            assert!(!old.offers_side_chat);
            assert_eq!(old.queued_ids, vec![None; old.queued.len()]);
            detail(&work, "a", true).unwrap()
        };
        let bot = read(Agent::Codex, State::Working);
        assert!(bot.offers_side_chat);
        assert_eq!(bot.queued_ids, [Some(42)]);
        assert_eq!(read(Agent::Codex, State::Failed).queued_ids, [None]);
        let working = read(Agent::Claude, State::Working);
        assert!(matches!(
            &working.conversation.unwrap().parts[0],
            ConversationPart::Said { pictures, .. } if pictures == &["/p/a.png"]
        ));
        assert!(working.offers_side_chat);
        assert_eq!(working.queued_ids, [None]);
        assert_eq!(working.queued, ["next"]);
        // Once the turn is over what waited was taken in, whatever was read.
        assert!(read(Agent::Claude, State::Done).queued.is_empty());
        // What the host holds back waits still, whatever its session's state.
        assert_eq!(read(Agent::Codex, State::Failed).queued, ["next"]);
    }

    #[test]
    fn previews_use_the_current_conversation_and_last_spoken_words() {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").session_id("now").state(State::Done)]))
            .with(|work| {
                work.tree.waits.insert("a".into(), 1);
            })
            .build();
        work.details.sessions.insert(
            "a".into(),
            SessionRead {
                transcript: Some(TranscriptRead {
                    before: 0,
                    id: "now".into(),
                    messages: vec![
                        said(Role::User, "fix   the\nbuild"),
                        said(Role::Assistant, "hello"),
                        Message {
                            thinking: true,
                            ..said(Role::Assistant, "pondering")
                        },
                    ],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let listed = sessions(&work);
        assert_eq!(listed[0].last_user.as_deref(), Some("fix the build"));
        assert_eq!(listed[0].last_agent.as_deref(), Some("hello"));
        work.details
            .sessions
            .get_mut("a")
            .unwrap()
            .transcript
            .as_mut()
            .unwrap()
            .id = "before".into();
        assert!(sessions(&work)[0].last_user.is_none());
        assert_eq!(short(&"word ".repeat(200)).chars().count(), SAID + 1);
    }

    #[test]
    fn elapsed_time_uses_the_hosts_work_start_only_for_live_work() {
        let mut row = session("a").state(State::Working).build();
        assert_eq!(work_start(&row), None);
        row.working_since_ms = Some(10);
        assert_eq!(work_start(&row), Some(10));
        assert_eq!(elapsed_work(10, 4_320_010), "1h12m");
        row.state = State::Idle;
        assert_eq!(work_start(&row), None);
    }

    #[test]
    fn all_listed_sessions_are_browsable_with_waits_first_and_only_live_prompts_writable() {
        let work = snapshot()
            .listed(listed().sessions([
                session("idle").state(State::Idle),
                session("done").state(State::Done),
                session("question").state(State::Waiting(Wait::Input)),
                session("working").state(State::Working),
                session("starting").state(State::Starting),
                session("sleep").state(State::Done).rest(Rest::Hibernated),
            ]))
            .with(|w| {
                w.tree
                    .waits
                    .extend([("done".into(), 1), ("question".into(), 2)])
            })
            .build();

        let entries = sessions(&work);

        assert_eq!(
            entries
                .iter()
                .map(|s| s.session.as_str())
                .take(2)
                .collect::<Vec<_>>(),
            ["question", "done"]
        );
        let prompt = |id| &entries.iter().find(|s| s.session == id).unwrap().prompt;
        assert!(matches!(prompt("question"), Prompt::AtWindow { .. }));
        assert_eq!(prompt("done"), &Prompt::Reply { wait: 1 });
        assert_eq!(prompt("idle"), &Prompt::Message);
        assert_eq!(prompt("working"), &Prompt::Message);
        assert_eq!(prompt("starting"), &Prompt::Unavailable);
        assert_eq!(prompt("sleep"), &Prompt::Unavailable);
    }

    #[test]
    fn a_turn_that_only_reported_is_a_message_to_send_and_waits_on_no_one() {
        let work = |replies: Option<&[&str]>| {
            snapshot()
                .listed(listed().sessions([
                    session("asks").state(State::Done),
                    session("reports").state(State::Done),
                ]))
                .with(|w| {
                    w.tree
                        .waits
                        .extend([("asks".into(), 1), ("reports".into(), 2)]);
                    w.tree.replies =
                        replies.map(|ids| ids.iter().map(|id| id.to_string()).collect());
                })
                .build()
        };
        let judged = sessions(&work(Some(&["asks"])));
        let find = |id| judged.iter().find(|s| s.session == id).unwrap();
        assert_eq!(
            (&find("asks").prompt, find("asks").wait),
            (&Prompt::Reply { wait: 1 }, Some(1))
        );
        assert_eq!(
            (&find("reports").prompt, find("reports").wait),
            (&Prompt::Message, None)
        );
        assert_eq!(find("reports").state, "done");

        // A host that does not judge leaves every turn that ended waiting.
        let unjudged = sessions(&work(None));
        assert!(
            unjudged
                .iter()
                .all(|s| matches!(s.prompt, Prompt::Reply { .. }) && s.wait.is_some())
        );
    }

    #[test]
    fn the_notification_stream_tells_a_turn_that_only_reported_from_one_that_waits_for_a_reply() {
        let state = |id: &str, wait, reply| SessionState {
            auto_nudge_notice: None,
            id: id.into(),
            name: id.into(),
            state: State::Done,
            rest: None,
            wait,
            reply,
            parent: None,
            requester: None,
            question: None,
            question_agent: None,
            consulting_for: None,
            home_chat: None,
            started_as: None,
        };
        let entries = notification_sessions(&[
            state("asks", Some(1), Some(true)),
            state("reports", Some(2), Some(false)),
            state("unjudged", Some(3), None),
            state("answered", None, Some(true)),
        ]);
        let find = |id| entries.iter().find(|s| s.session == id).unwrap();
        assert_eq!(find("asks").prompt, Prompt::Reply { wait: 1 });
        assert_eq!(
            (&find("reports").prompt, find("reports").wait),
            (&Prompt::Message, None)
        );
        assert_eq!(find("unjudged").prompt, Prompt::Reply { wait: 3 });
        assert_eq!(find("answered").prompt, Prompt::Unavailable);
    }

    #[test]
    fn a_notification_session_carries_the_question_and_its_agent() {
        let state: SessionState = serde_json::from_value(serde_json::json!({
            "id": "a",
            "name": "A",
            "state": {"Waiting": "Input"},
            "rest": null,
            "wait": 5,
            "question_agent": "codex",
            "question": {
                "wait": 6,
                "questions": [{
                    "header": "Plan",
                    "text": "Which way?",
                    "options": [{"label": "Fast", "about": ""}],
                    "multiple": false,
                    "allows_own": true
                }]
            }
        }))
        .unwrap();
        let entries = notification_sessions(&[state]);
        let entry = &entries[0];
        let questions = entry.asking("a", "codex", 6).unwrap();
        assert_eq!(entry.wait, Some(6));
        assert_eq!(questions[0].text, "Which way?");
        assert_eq!(questions[0].options[0].label, "Fast");
        assert!(questions[0].allows_own);
        assert!(entry.asking("a", "codex", 5).is_none());
    }

    #[test]
    fn details_keep_the_full_host_transcript_in_order_and_replay_recorded_task_progress() {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").session_id("current")]))
            .build();
        let message = |role, text: String| Message {
            at_ms: Some(1),
            ..said(role, text)
        };
        let full = "Hello\n".repeat(1000);
        let mut tool = message(Role::Assistant, String::new());
        tool.tool = Some(Tool {
            id: "tool".into(),
            name: "Read".into(),
            summary: "read".into(),
            input: "input".into(),
            output: Some("output".into()),
            failed: false,
            lines: None,
        });
        let mut thinking = message(Role::Assistant, "thinking".into());
        thinking.thinking = true;
        let add = |id: &str, parent: Option<&str>, weight, progress| Op::Add {
            id: id.into(),
            parent: parent.map(str::to_owned),
            title: id.into(),
            weight: Some(weight),
            progress: Some(progress),
            description: None,
            note: None,
            status: Some(Status::InProgress),
        };
        work.details.sessions.insert(
            "a".into(),
            SessionRead {
                transcript: Some(TranscriptRead {
                    id: "current".into(),
                    messages: vec![
                        message(Role::User, full.clone()),
                        thinking,
                        tool,
                        message(Role::Assistant, "done".into()),
                    ],
                    ..Default::default()
                }),
                timeline: Some(vec![Entry {
                    order: None,
                    at_ms: 42,
                    ops: vec![
                        add("plan", None, 1.0, 0.0),
                        add("build", Some("plan"), 3.0, 40.0),
                        add("verify", Some("plan"), 1.0, 0.0),
                    ],
                }]),
                ..Default::default()
            },
        );

        let detail = detail(&work, "a", false).unwrap();
        let parts = detail.conversation.unwrap().parts;
        assert!(
            matches!(&parts[0], ConversationPart::Said { user: true, text, .. } if *text == full)
        );
        let ConversationPart::Work { items, heading, .. } = &parts[1] else {
            panic!("the thinking and the call are one run");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(heading.as_ref().unwrap().text, "Thought, read 1 file");
        let RunItem::Call { call } = &items[1] else {
            panic!("the call follows the thinking");
        };
        assert_eq!(call.output.as_ref().unwrap().text, "output");
        assert!(
            matches!(&parts[2], ConversationPart::Said { user: false, text, .. } if text == "done")
        );
        let tasks = detail.timeline.unwrap();
        assert!((tasks.active[0].top.percent - 30.0).abs() < 1e-9);
        assert_eq!(tasks.active[0].steps[0].depth, 0);
        assert_eq!(tasks.active[0].steps[0].history[0].at_ms, 42);

        work.details
            .sessions
            .get_mut("a")
            .unwrap()
            .transcript
            .as_mut()
            .unwrap()
            .id = "previous".into();
        assert!(
            super::detail(&work, "a", false)
                .unwrap()
                .conversation
                .is_none()
        );
        assert!(super::detail(&work, "elsewhere", false).is_none());
    }

    fn asking(input: &str, output: Option<&str>) -> Message {
        Message {
            tool: Some(Tool {
                id: "q".into(),
                name: "AskUserQuestion".into(),
                summary: String::new(),
                input: input.into(),
                output: output.map(Into::into),
                failed: false,
                lines: None,
            }),
            ..said(Role::Assistant, "")
        }
    }

    const WAY: &str = r#"{"questions":[{"header":"Way","question":"Which way?","multiSelect":false,
        "options":[{"label":"Fast","description":"quick"},{"label":"Slow","description":""}]}]}"#;

    fn waiting_on(state: State, last: Message) -> Vec<SessionEntry> {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").session_id("now").state(state)]))
            .with(|work| {
                work.tree.waits.insert("a".into(), 5);
            })
            .build();
        work.details.sessions.insert(
            "a".into(),
            SessionRead {
                transcript: Some(TranscriptRead {
                    id: "now".into(),
                    messages: vec![last],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        sessions(&work)
    }

    const SEVERAL: &str = r#"{"questions":[
        {"header":"Way","question":"Which way?","multiSelect":false,
         "options":[{"label":"Fast","description":"quick"},{"label":"Slow","description":""}]},
        {"header":"Extras","question":"Which extras?","multiSelect":true,
         "options":[{"label":"A","description":""},{"label":"B","description":""},{"label":"C","description":""}]}]}"#;

    #[test]
    fn a_question_waiting_on_the_user_is_offered_with_its_options_one_question_or_several() {
        let entries = waiting_on(State::Waiting(Wait::Input), asking(SEVERAL, None));
        let Prompt::Question { questions, .. } = &entries[0].prompt else {
            panic!("{:?}", entries[0].prompt);
        };
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[1].text, "Which extras?");
        assert!(!questions[0].multiple && questions[1].multiple);
        assert_eq!(questions[1].options.len(), 3);

        let entries = waiting_on(State::Waiting(Wait::Input), asking(WAY, None));
        let Prompt::Question { wait, questions } = &entries[0].prompt else {
            panic!("{:?}", entries[0].prompt);
        };
        let [question] = questions.as_slice() else {
            panic!("{questions:?}");
        };
        assert_eq!(*wait, 5);
        assert_eq!(question.text, "Which way?");
        assert_eq!(question.options[1].label, "Slow");
        assert!(entries[0].asking("a", "claude", 5).is_some());
        assert!(entries[0].asking("a", "claude", 6).is_none());
        assert!(entries[0].asking("b", "claude", 5).is_none());
        assert!(!entries[0].accepts("a", "claude", Some(5)));
    }

    #[test]
    fn a_question_the_phone_cannot_press_is_left_to_a_window() {
        let many = format!(
            r#"{{"questions":[{{"question":"?","options":[{}]}}]}}"#,
            (1..=9)
                .map(|n| format!(r#"{{"label":"{n}"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        let cases = [
            ("one of several questions without options", r#"{"questions":[{"question":"a","options":[{"label":"x"}]},{"question":"b","options":[]}]}"#.to_string()),
            ("one of several questions with too many", SEVERAL.replace(r#"{"label":"C","description":""}"#, &(1..=8).map(|n| format!(r#"{{"label":"{n}"}}"#)).collect::<Vec<_>>().join(","))),
            ("more options than numbers", many),
            ("no options", r#"{"questions":[{"question":"?","options":[]}]}"#.into()),
        ];
        for (why, input) in cases {
            let entries = waiting_on(State::Waiting(Wait::Input), asking(&input, None));
            assert!(
                matches!(entries[0].prompt, Prompt::AtWindow { .. }),
                "{why}"
            );
        }
        let permission = waiting_on(State::Waiting(Wait::Permission), asking(WAY, None));
        assert!(matches!(permission[0].prompt, Prompt::AtWindow { .. }));
        let answered = waiting_on(
            State::Waiting(Wait::Input),
            asking(WAY, Some(r#""Which way?"="Fast""#)),
        );
        assert!(matches!(answered[0].prompt, Prompt::AtWindow { .. }));
    }

    fn permission_request(dangerous: bool, offers_session: bool) -> PermissionRequest {
        PermissionRequest {
            id: 9,
            tool: "Bash".into(),
            target: "rm -rf build".into(),
            text: "description: clean".into(),
            offers_session,
            dangerous,
        }
    }

    fn permitting(
        agent: Agent,
        state: State,
        request: Option<PermissionRequest>,
    ) -> Vec<SessionEntry> {
        let mut work = snapshot()
            .listed(listed().sessions([session("a").agent(agent).state(state)]))
            .with(|work| {
                work.tree.waits.insert("a".into(), 5);
            })
            .build();
        work.details.sessions.insert(
            "a".into(),
            SessionRead {
                permission: request,
                ..Default::default()
            },
        );
        sessions(&work)
    }

    #[test]
    fn a_session_waiting_on_a_permission_shows_the_request_and_the_answers_it_offers() {
        let waiting = State::Waiting(Wait::Permission);
        let entries = permitting(
            Agent::Claude,
            waiting,
            Some(permission_request(false, true)),
        );
        let Prompt::Permission { wait, request } = &entries[0].prompt else {
            panic!("{:?}", entries[0].prompt);
        };
        assert_eq!(*wait, 5);
        assert_eq!(
            (
                request.request,
                request.tool.as_str(),
                request.target.as_str()
            ),
            (9, "Bash", "rm -rf build")
        );
        assert_eq!(request.text, "description: clean");
        assert!(request.offers_session && !request.dangerous);
        assert!(entries[0].permitting("a", "claude", 5).is_some());
        assert!(entries[0].permitting("a", "claude", 6).is_none());
        assert!(entries[0].permitting("b", "claude", 5).is_none());
        assert!(!entries[0].accepts("a", "claude", Some(5)));
    }

    #[test]
    fn a_permission_request_offers_the_session_only_where_the_dialog_does_and_never_for_a_dangerous_one()
     {
        let waiting = State::Waiting(Wait::Permission);
        let asks = |dangerous, offers| {
            let entries = permitting(
                Agent::Claude,
                waiting.clone(),
                Some(permission_request(dangerous, offers)),
            );
            let Prompt::Permission { request, .. } = entries[0].prompt.clone() else {
                panic!("{:?}", entries[0].prompt);
            };
            (request.offers_session, request.dangerous)
        };
        assert_eq!(asks(false, false), (false, false));
        assert_eq!(asks(false, true), (true, false));
        assert_eq!(asks(true, true), (false, true));
    }

    #[test]
    fn a_permission_dialog_the_phone_cannot_answer_is_left_to_a_window() {
        let waiting = State::Waiting(Wait::Permission);
        // Codex's dialog, and one the host told nothing of.
        let codex = permitting(
            Agent::Codex,
            waiting.clone(),
            Some(permission_request(false, true)),
        );
        assert!(matches!(codex[0].prompt, Prompt::AtWindow { .. }));
        let none = permitting(Agent::Claude, waiting, None);
        assert!(matches!(none[0].prompt, Prompt::AtWindow { .. }));
        // A request left from a dialog the session has moved on from.
        let working = permitting(
            Agent::Claude,
            State::Working,
            Some(permission_request(false, true)),
        );
        assert!(!matches!(working[0].prompt, Prompt::Permission { .. }));
    }

    fn pending(multiple: bool, options: usize) -> PendingQuestion {
        PendingQuestion {
            secrets: Vec::new(),
            header: String::new(),
            text: "?".into(),
            options: (0..options)
                .map(|n| QuestionOption {
                    label: n.to_string(),
                    about: String::new(),
                })
                .collect(),
            multiple,
            allows_own: true,
        }
    }

    fn chose(picked: &[u32], own: Option<&str>) -> QuestionChoice {
        QuestionChoice {
            picked: picked.to_vec(),
            own: own.map(Into::into),
        }
    }

    #[test]
    fn the_answers_sent_say_how_each_question_takes_its_options_and_what_was_chosen_for_it() {
        let asked = [pending(false, 2), pending(true, 3)];
        let replies =
            replies(&asked, &[chose(&[2], None), chose(&[1, 3], Some(" teal "))]).unwrap();
        assert_eq!(
            replies,
            [
                QuestionReply {
                    multiple: false,
                    options: 2,
                    picked: vec![2],
                    own: None
                },
                QuestionReply {
                    multiple: true,
                    options: 3,
                    picked: vec![1, 3],
                    own: Some("teal".into())
                },
            ]
        );
    }

    #[test]
    fn a_question_left_unanswered_or_answered_with_nothing_is_not_sent() {
        let asked = [pending(false, 2), pending(true, 3)];
        assert!(replies(&asked, &[chose(&[2], None)]).is_err());
        assert!(replies(&asked, &[chose(&[2], None), chose(&[], None)]).is_err());
        assert!(replies(&asked, &[chose(&[], Some("  ")), chose(&[1], None)]).is_err());
        assert!(replies(&asked, &[chose(&[1, 2], None), chose(&[1], None)]).is_err());
        assert!(replies(&[], &[]).is_err());
    }

    #[test]
    fn the_phone_uses_the_question_the_work_host_read_for_the_same_wait() {
        use tsumugi_model::testing::session;
        use tsumugi_protocol::testing::{listed, snapshot};
        use tsumugi_protocol::{ChoiceOption, ChoiceQuestion, QuestionRead};

        let mut work = snapshot()
            .listed(
                listed().sessions([session("a")
                    .agent(Agent::Codex)
                    .state(State::Waiting(Wait::Input))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        let ask = |wait| tsumugi_protocol::SessionRead {
            question: Some(QuestionRead {
                wait,
                questions: vec![ChoiceQuestion {
                    header: "Rate limit".into(),
                    text: "Switch?".into(),
                    options: vec![ChoiceOption {
                        label: "Keep".into(),
                        about: String::new(),
                    }],
                    multiple: false,
                    allows_own: false,
                }],
                secrets: vec!["TOKEN".into()],
            }),
            ..Default::default()
        };
        work.details.sessions.insert("a".into(), ask(2));
        assert!(matches!(
            sessions_with_questions(&work, true)[0].prompt,
            Prompt::AtWindow { .. }
        ));
        work.details.sessions.insert("a".into(), ask(3));
        let Prompt::Question { wait, questions } = &sessions_with_questions(&work, true)[0].prompt
        else {
            panic!("expected the host's question");
        };
        assert_eq!(*wait, 3);
        assert_eq!(questions[0].secrets, ["TOKEN"]);
        let typed = vec!["private-text".to_owned()];
        assert!(secret_answer_ready(
            questions[0].secrets.clone(),
            typed.clone()
        ));
        let ask = tsumugi_core::project_secrets::answer("a", *wait, &questions[0].secrets, &typed)
            .unwrap();
        assert!(!ask.mutates());
        assert!(crate::link::check_direct(tsumugi_protocol::Version(1), &ask).is_ok());
        assert!(!format!("{ask:?} {questions:?}").contains("private-text"));
        assert!(!questions[0].allows_own);
        assert!(
            replies(
                questions,
                &[QuestionChoice {
                    picked: vec![],
                    own: Some("other".into())
                }]
            )
            .is_err()
        );
    }

    #[test]
    fn a_work_machine_without_question_details_leaves_another_agents_dialog_at_the_window() {
        use tsumugi_model::testing::session;
        use tsumugi_protocol::testing::{listed, snapshot};

        let work = snapshot()
            .listed(
                listed().sessions([session("a")
                    .agent(Agent::Codex)
                    .state(State::Waiting(Wait::Input))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        assert!(matches!(sessions(&work)[0].prompt, Prompt::AtWindow { .. }));
    }

    #[test]
    fn a_question_left_over_from_an_earlier_wait_or_state_is_not_offered() {
        use tsumugi_model::testing::session;
        use tsumugi_protocol::testing::{listed, snapshot};
        use tsumugi_protocol::{ChoiceOption, ChoiceQuestion, QuestionRead};

        let mut work = snapshot()
            .listed(
                listed().sessions([session("a")
                    .agent(Agent::Codex)
                    .state(State::Waiting(Wait::Permission))]),
            )
            .with(|w| {
                w.tree.waits.insert("a".into(), 3);
            })
            .build();
        work.details.sessions.insert(
            "a".into(),
            tsumugi_protocol::SessionRead {
                question: Some(QuestionRead {
                    wait: 3,
                    questions: vec![ChoiceQuestion {
                        header: String::new(),
                        text: "Switch?".into(),
                        options: vec![ChoiceOption {
                            label: "Keep".into(),
                            about: String::new(),
                        }],
                        multiple: false,
                        allows_own: false,
                    }],
                    secrets: Vec::new(),
                }),
                ..Default::default()
            },
        );
        assert!(!matches!(
            sessions_with_questions(&work, true)[0].prompt,
            Prompt::Question { .. }
        ));
    }
    #[test]
    fn a_home_chat_notification_ignores_a_legacy_parent_and_follows_a_consult() {
        let mut states: Vec<SessionState> = serde_json::from_value(serde_json::json!([
            {"id":"lead", "name":"Lead", "state":"Working", "rest":null, "wait":null},
            {"id":"chat", "name":"Chat", "state":"Working", "rest":null, "wait":null,
             "parent":"lead", "home_chat":{"project":"p", "bot":"b"}}
        ]))
        .unwrap();
        assert_eq!(notification_sessions(&states)[1].parent, None);
        states[1].consulting_for = Some("lead".into());
        assert_eq!(
            notification_sessions(&states)[1].parent.as_deref(),
            Some("lead")
        );
    }

    #[test]
    fn a_notification_entry_names_the_bot_of_a_home_chat() {
        let state: SessionState = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "A", "state": "Idle", "rest": null, "wait": null,
            "home_chat": {"project": "p1", "bot": "b1"},
        }))
        .unwrap();
        assert_eq!(
            notification_sessions(&[state])[0].home_chat,
            Some(BotAddress {
                project: "p1".into(),
                bot: "b1".into()
            })
        );
    }
}
