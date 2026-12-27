//! The window's and the command line's side of delegation: recording the
//! sessions the user starts, which the work host then serves like any other.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use tsumugi_model::{Agent, SessionId};

use super::{
    Message, Result,
    launch::Delegation,
    store::{Hints, LaunchAttributes, NewSession, Store},
};
use crate::{execution::StartRequest, settings::Settings};

/// Where the work host keeps delegation state and listens for sessions.
pub fn root() -> PathBuf {
    crate::paths::instance_state().join("delegation")
}

pub fn database(root: &Path) -> PathBuf {
    root.join("state.sqlite3")
}

pub(crate) async fn with_store<T: Send + 'static>(
    root: &Path,
    operation: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
) -> Result<T> {
    let path = database(root);
    crate::environment::spawn_blocking(move || Store::with_pooled(path, operation))
        .await
        .map_err(super::Error::storage)?
}

/// A session recorded before its program starts, to be told of its terminal.
#[derive(Debug, Clone)]
pub struct Recorded {
    _claim: std::sync::Arc<super::store::LaunchClaim>,
    root: PathBuf,
    pub id: SessionId,
    pub code: tsumugi_model::SessionCode,
}

impl Recorded {
    pub async fn attach(
        &self,
        daemon: &tsumugi_term::Daemon,
        terminal: u128,
    ) -> tsumugi_term::Result<()> {
        let id = self.id;
        let generation = daemon.generation();
        with_store(&self.root, move |store| {
            store.attach(id, terminal, generation)
        })
        .await
        .map_err(|error| tsumugi_term::Error::Protocol(error.to_string()))
    }

    /// Records that the program never started, so the session is not served.
    pub async fn failed(&self) {
        let id = self.id;
        let _ = with_store(&self.root, move |store| store.end(id)).await;
    }
}

/// Records the session `request` starts, started by `parent` or by the user,
/// and gives the request what it needs to reach other sessions.
async fn record(
    root: &Path,
    settings: &Settings,
    request: &mut StartRequest,
    parent: Option<SessionId>,
    bound: Option<crate::delegation::store::Bound>,
) -> std::result::Result<Recorded, String> {
    let context =
        crate::programs::starting(settings, Some(request.agent), request.profile.as_ref())?;
    request.profile = Some(context.profile.clone());
    if request.agent == Agent::Codex {
        request.developer_instructions = tsumugi_agents::adapter(request.agent)
            .developer_instructions(context.clone(), request.cwd.clone())
            .await?;
    }
    let attributes = LaunchAttributes {
        inherits_transcript: request.resume.is_some() || request.fork,
        effort: request.effort.clone(),
        home_chat: request.home_chat.clone(),
        started_as: request.started_as.clone(),
    };
    let new = NewSession {
        parent,
        agent: request.agent,
        profile: context.profile,
        home: context.home,
        name: request.name.clone(),
        cwd: request.cwd.clone(),
        launch: settings.clone(),
        model: request.model.clone(),
        permissions: request.permissions.clone(),
        started_ms: request.started_ms,
        name_given: request.name_given,
        code: request.code.clone(),
    };
    // A fork is a conversation of its own, and takes no code from the one it
    // copies.
    let resumes = request.resume.clone().filter(|_| !request.fork);
    let local_issue = request.local_issue.clone();
    let attempt = request.attempt;
    let limits = request.limits;
    let (id, token, code, claim) = with_store(root, move |store| {
        let new = match (&new.code, &resumes) {
            (None, Some(conversation)) => NewSession {
                code: store.code_of_conversation(conversation)?,
                ..new
            },
            _ => new,
        };
        let (id, token, claim) =
            store.register_launch(new, limits, local_issue.as_deref(), attempt, attributes)?;
        if let Some(bound) = &bound {
            store.join_run(id, bound, local_issue.is_some())?;
        }
        Ok((id, token, store.known(id)?.code, claim))
    })
    .await
    .map_err(|error| error.to_string())?;
    super::reach::started(id);
    let mut delegation = Delegation::new(id, parent, root.to_path_buf(), token);
    delegation.show = request.show;
    delegation.code = Some(code.clone());
    request.delegation = Some(delegation);
    Ok(Recorded {
        _claim: claim,
        root: root.to_path_buf(),
        id,
        code,
    })
}

/// How long a worker whose turn ended may stand with work behind it before
/// its supervisor is told the turn ended: a shell it left running, or a
/// subagent that never ends, would otherwise keep it busy for good.
const LINGER: Duration = Duration::from_secs(180);

/// When each worker last began to stand in the background, by its record.
static BACKGROUND: LazyLock<Mutex<HashMap<SessionId, Instant>>> = LazyLock::new(Default::default);

/// The workers among `sessions` that have stood in the background, without
/// a break, for `after` as of `now`, noted in `since`; one that stands
/// elsewhere is forgotten.
fn lingering(
    since: &mut HashMap<SessionId, Instant>,
    sessions: &[tsumugi_model::Session],
    now: Instant,
    after: Duration,
) -> HashSet<SessionId> {
    let behind: HashSet<SessionId> = sessions
        .iter()
        .filter(|s| s.state == tsumugi_model::State::Background)
        .filter_map(|s| s.delegation)
        .collect();
    since.retain(|worker, _| behind.contains(worker));
    behind
        .into_iter()
        .filter(|worker| now.duration_since(*since.entry(*worker).or_insert(now)) >= after)
        .collect()
}

/// What a supervisor is told of what a worker waits for besides that it
/// waits: the questions with options it put to the user, as its hooks told
/// the work host; when it asked none, such as at a permission prompt or a
/// dialog of its terminal, the last lines its screen shows.
pub(crate) fn waiting_detail(
    question: Option<(String, serde_json::Value)>,
    screen: &[String],
) -> Option<String> {
    let asked = question.and_then(|(call, input)| {
        tsumugi_agents::links::call_message(
            &call,
            tsumugi_agents::claude::ASKING_TOOL,
            &input,
            None,
        )
        .tool?
        .questions()
    });
    if let Some(asked) = asked {
        let mut told = Vec::new();
        for question in asked {
            let mut text = format!("question: {}", question.text);
            if !question.header.is_empty() {
                text = format!("{} ({})", text, question.header);
            }
            if !question.options.is_empty() {
                text.push_str(if question.multiple {
                    "\noptions (more than one may be chosen):"
                } else {
                    "\noptions:"
                });
                for (label, about) in question.options {
                    text.push_str(&format!("\n- {label}"));
                    if !about.is_empty() {
                        text.push_str(&format!(": {about}"));
                    }
                }
            }
            told.push(text);
        }
        return Some(told.join("\n"));
    }
    let shown = crate::explain::tail(screen);
    let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
    (!shown.iter().all(|row| row.trim().is_empty()))
        .then(|| format!("what its screen shows last:\n{}", shown.join("\n")))
}

/// What the workers among `sessions` that wait on the user wait for.
async fn waiting_details(sessions: &[tsumugi_model::Session]) -> HashMap<SessionId, String> {
    let waiting: Vec<(SessionId, u128)> = sessions
        .iter()
        .filter(|s| matches!(s.state, tsumugi_model::State::Waiting(_)))
        .filter_map(|s| Some((s.delegation?, tsumugi_model::daemon::id_of(&s.id)?)))
        .collect();
    let mut details = HashMap::new();
    if waiting.is_empty() {
        return details;
    }
    let daemon = crate::daemon::daemon();
    for (worker, terminal) in waiting {
        let question = crate::asked::pending(&tsumugi_model::daemon::hex(terminal));
        let screen = if question.is_some() {
            Vec::new()
        } else {
            daemon.visible(terminal).await.unwrap_or_default()
        };
        if let Some(detail) = waiting_detail(question, &screen) {
            details.insert(worker, detail);
        }
    }
    details
}

/// Tells the sessions that supervise workers how the workers stand, as the
/// tree shows them.
pub(crate) async fn follow_workers(
    sessions: &[tsumugi_model::Session],
) -> Result<super::budget::Statuses> {
    let lingering = lingering(
        &mut BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()),
        sessions,
        Instant::now(),
        LINGER,
    );
    let hints = Hints {
        waiting: waiting_details(sessions).await,
        mcp: sessions
            .iter()
            .filter_map(|s| {
                let worker = s.delegation?;
                Some((worker, super::reach::lacking(worker, s.agent)?))
            })
            .collect(),
    };
    let sessions = sessions.to_vec();
    with_store(&root(), move |store| {
        store.follow_workers_with(&sessions, &lingering, &hints)?;
        store.guarded_sessions()
    })
    .await
}

/// Records that the user ended `id`.
pub async fn ended(root: &Path, id: SessionId) -> Result<()> {
    with_store(root, move |store| store.end(id)).await
}

/// Records that `id`, whose program exited, is listed no more.
pub async fn let_go(root: &Path, id: SessionId) -> Result<()> {
    with_store(root, move |store| store.let_go(id)).await
}

/// The settings `id` was started with, as Tsumugi recorded them.
pub async fn launch_of(root: &Path, id: SessionId) -> Result<Option<Settings>> {
    with_store(root, move |store| store.launch(id)).await
}

/// The folder of its own the session `id` was recorded as running in, none
/// for its agent's own environment; none at all for a session not recorded.
pub async fn home_of(root: &Path, id: SessionId) -> Result<Option<Option<PathBuf>>> {
    with_store(root, move |store| {
        store.session(id).map(|s| s.map(|s| s.home))
    })
    .await
}

/// Every session Tsumugi keeps a record of, ended ones included.
pub async fn sessions(root: &Path) -> Result<Vec<super::Session>> {
    with_store(root, |store| store.sessions()).await
}

/// The run an event started that `request`, opened by `parent`, is part of,
/// with the request narrowed to what the run may do. Every start and every
/// resume is asked, so a session of a run stays held to it whoever brings it
/// back.
async fn hold_to_run(
    root: &Path,
    request: &mut StartRequest,
    parent: Option<SessionId>,
    origin: Option<SessionId>,
) -> std::result::Result<Option<crate::delegation::store::Bound>, String> {
    let (issue, resumed) = (request.local_issue.clone(), request.resume.clone());
    let bound = with_store(root, move |store| {
        if let Some(origin) = origin
            && let Some(bound) = store.run_of(origin)?
        {
            return Ok(Some(bound));
        }
        store.run_joined(issue.as_deref(), parent, resumed.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?;
    if let Some(bound) = &bound {
        crate::triggers::hold(request, bound.mode);
    }
    Ok(bound)
}

/// Records the session `request` starts and resolves how to launch it.
pub async fn prepare(
    root: &Path,
    settings: &Settings,
    request: StartRequest,
    parent: Option<SessionId>,
    program: &Path,
    made: Option<&tsumugi_vcs::worktree::Worktree>,
) -> std::result::Result<(crate::execution::ResolvedLaunch, Recorded), String> {
    prepare_with_origin(root, settings, request, parent, program, made, None).await
}

pub(crate) async fn prepare_with_origin(
    root: &Path,
    settings: &Settings,
    mut request: StartRequest,
    parent: Option<SessionId>,
    program: &Path,
    made: Option<&tsumugi_vcs::worktree::Worktree>,
    origin: Option<SessionId>,
) -> std::result::Result<(crate::execution::ResolvedLaunch, Recorded), String> {
    let bound = hold_to_run(root, &mut request, parent, origin).await?;
    // Refused before anything is recorded or asked of the agent, so a start
    // that cannot run leaves nothing behind.
    request.effort = crate::execution::resolve(settings, request.clone(), program)?.effort;
    let context =
        crate::programs::starting(settings, Some(request.agent), request.profile.as_ref())?;
    crate::programs::ready(&context, &request.cwd, &request.env)?;
    trust_start_folder(&context, &tsumugi_model::paths::home(), &request.cwd, made);
    // Only once Cursor is found, so a missing one writes nothing of Tsumugi's
    // into the user's files. A session it cannot be written for still starts,
    // without Tsumugi's tools.
    if request.agent == Agent::Cursor
        && let Err(error) =
            tsumugi_agents::cursor::mcp::register(&tsumugi_model::paths::home(), program)
    {
        tracing::warn!(%error, "Cursor was not given Tsumugi's MCP server");
    }
    if request.agent == Agent::Antigravity
        && let Err(error) = tsumugi_agents::antigravity::plugin::install(
            &tsumugi_model::paths::home(),
            program,
            &crate::mcp_servers::launch::antigravity_servers(
                &crate::mcp_servers::root(),
                &crate::mcp_servers::declared_for(Agent::Antigravity),
            ),
        )
    {
        tracing::warn!(%error, "Antigravity was not given Tsumugi's plugin");
    }
    let asked = tsumugi_agents::AgentContext {
        tsumugi: program.to_path_buf(),
        ..context
    };
    if let Some(refused) = tsumugi_agents::adapter(request.agent)
        .refusal(asked, request.cwd.clone())
        .await
    {
        return Err(refused);
    }
    let recorded = record(root, settings, &mut request, parent, bound).await?;
    let cwd = request.cwd.clone();
    match crate::execution::resolve(settings, request, program) {
        Ok(resolved) => {
            // Known from the start for an agent whose conversation Tsumugi
            // names, so a session the terminal host takes at once can still
            // be brought back.
            if !resolved.conversation.is_empty() {
                let (id, conversation) = (recorded.id, resolved.conversation.clone());
                with_store(root, move |store| {
                    store.learn_conversation(id, &conversation)
                })
                .await
                .map_err(|error| error.to_string())?;
            }
            if let Err(error) = crate::turn_snapshots::prepare(root, recorded.id, &cwd).await {
                tracing::warn!(%error, dir = %cwd.display(), "cannot save the starting worktree");
            }
            Ok((resolved, recorded))
        }
        Err(error) => {
            recorded.failed().await;
            Err(error)
        }
    }
}

/// The sessions `record` messaged or heard from, the most recent first, by
/// the names they go by in `sessions`.
pub fn peers(
    record: SessionId,
    sessions: &[super::Session],
    messages: &[Message],
) -> Vec<tsumugi_agents::claude::links::Peer> {
    let mut out: Vec<tsumugi_agents::claude::links::Peer> = Vec::new();
    for message in messages {
        let (other, sent) = if message.sender == Some(record) {
            (message.recipient, true)
        } else if let Some(sender) = message.sender {
            (sender, false)
        } else {
            continue;
        };
        let Some(name) = sessions
            .iter()
            .find(|s| s.id == other)
            .map(|s| s.name.clone())
        else {
            continue;
        };
        let at = match out.iter().position(|p| p.name == name) {
            Some(at) => at,
            None => {
                out.push(tsumugi_agents::claude::links::Peer {
                    name,
                    sent: false,
                    received: false,
                });
                out.len() - 1
            }
        };
        if sent {
            out[at].sent = true;
        } else {
            out[at].received = true;
        }
    }
    out
}

/// [`peers`] read from the record at `root`.
pub async fn peers_at(root: &Path, record: SessionId) -> Vec<tsumugi_agents::claude::links::Peer> {
    with_store(root, move |store| {
        Ok(peers(
            record,
            &store.session_records()?,
            &store.messages_of(record)?,
        ))
    })
    .await
    .unwrap_or_default()
}

/// What `record` sent and received, newest first, as the overview lists it.
pub fn notes(
    record: SessionId,
    sessions: &[super::Session],
    messages: &[Message],
) -> Vec<crate::details::Note> {
    let name = |id: SessionId| {
        sessions
            .iter()
            .find(|s| s.id == id)
            .map_or_else(|| id.to_string(), |s| s.name.clone())
    };
    messages
        .iter()
        .map(|message| {
            let outgoing = message.sender == Some(record);
            crate::details::Note {
                id: message.id.to_string(),
                outgoing,
                other: match message.sender {
                    _ if outgoing => name(message.recipient),
                    Some(sender) => name(sender),
                    None => "Schedule".to_owned(),
                },
                body: message.body.clone(),
                sent_ms: message.sent_ms,
            }
        })
        .collect()
}

/// [`notes`] read from the record at `root`.
pub async fn notes_at(root: &Path, record: SessionId) -> Vec<crate::details::Note> {
    with_store(root, move |store| {
        Ok(notes(
            record,
            &store.session_records()?,
            &store.messages_of(record)?,
        ))
    })
    .await
    .unwrap_or_default()
}

/// The journal of the session with `code`, oldest call first.
pub async fn timeline_at(
    root: &Path,
    code: tsumugi_model::SessionCode,
) -> Result<Vec<tsumugi_model::timeline::Entry>> {
    with_store(root, move |store| store.timeline_of(&code)).await
}

/// How the journals, the sessions and the tasks stand in the record at
/// `root`.
pub async fn stamp_at(root: &Path) -> Result<super::store::Stamp> {
    with_store(root, |store| store.stamp()).await
}

/// What is below each of the sessions recorded as `roots`, read from the
/// record at `root` and from how the sessions that run stand now.
pub async fn rollups_at(
    root: &Path,
    roots: Vec<SessionId>,
    live: std::collections::HashMap<SessionId, crate::rollup::Live>,
) -> Result<Vec<Option<tsumugi_model::timeline::rollup::Rollup>>> {
    with_store(root, move |store| {
        let sessions = store.rollup_records()?;
        let issues = store.local_issue_records()?;
        let facts = crate::rollup::Facts {
            sessions: &sessions,
            issues: &issues,
            live: &live,
        };
        let mut failed = None;
        let rollups = roots
            .into_iter()
            .map(|record| {
                crate::rollup::build(record, &facts, &mut |code| {
                    store.timeline_of(code).unwrap_or_else(|error| {
                        failed.get_or_insert(error);
                        Vec::new()
                    })
                })
            })
            .collect();
        match failed {
            Some(error) => Err(error),
            None => Ok(rollups),
        }
    })
    .await
}

fn trust_start_folder(
    context: &tsumugi_agents::AgentContext,
    home: &Path,
    cwd: &Path,
    made: Option<&tsumugi_vcs::worktree::Worktree>,
) {
    // A folder the host keeps is new to the agent, which would ask whether to
    // trust it before it reads the request, whoever asked for the session.
    if (crate::projects::keeps(cwd) || made.is_some_and(|tree| tree.path == cwd))
        && let Err(error) = tsumugi_agents::trust_folder(context, home, cwd)
    {
        tracing::warn!(%error, dir = %cwd.display(), "could not mark the folder trusted");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::record as recorded;

    #[tokio::test]
    async fn antigravity_trusts_only_the_worktree_made_for_the_start() {
        let home = tempfile::tempdir().unwrap();
        let repo = crate::testing::repository(home.path());
        let made = tsumugi_vcs::worktree::create(&repo, "review", None)
            .await
            .unwrap();
        let context = tsumugi_agents::AgentContext::builtin(Agent::Antigravity);
        let settings = home.path().join(".gemini/antigravity-cli/settings.json");
        trust_start_folder(&context, home.path(), &repo, None);
        trust_start_folder(&context, home.path(), &made.path, None);
        assert!(!settings.exists());
        trust_start_folder(&context, home.path(), &made.path, Some(&made));
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(settings).unwrap()).unwrap();
        assert_eq!(
            value["trustedWorkspaces"],
            serde_json::json!([tsumugi_sys::fs::canonicalize(&made.path).unwrap()])
        );
    }

    /// Tsumugi's record of a session called `name` that has ended.
    fn session(name: &str) -> super::super::Session {
        recorded(name).ended().build()
    }

    /// A message delivered from `from` to `to`.
    fn message(from: SessionId, to: SessionId) -> Message {
        crate::testing::message(from, to).delivered().build()
    }

    fn asking() -> (String, serde_json::Value) {
        (
            "toolu_q".into(),
            serde_json::json!({"questions": [{
                "header": "Profile",
                "question": "Which profile do I use?",
                "multiSelect": false,
                "options": [
                    {"label": "fast", "description": "the light one"},
                    {"label": "slow", "description": ""},
                ],
            }]}),
        )
    }

    #[test]
    fn what_a_worker_waits_for_is_the_question_and_choices_it_put_to_the_user() {
        let told = waiting_detail(Some(asking()), &["ignored".into()]).unwrap();

        assert_eq!(
            told,
            "question: Which profile do I use? (Profile)\noptions:\n- fast: the light one\n- slow"
        );
    }

    #[test]
    fn a_worker_that_asked_nothing_structured_is_told_by_the_last_lines_of_its_screen() {
        let screen: Vec<String> = ["", "Allow Bash(rm -rf x)?", "  1. Yes", "  2. No", "", ""]
            .map(Into::into)
            .into();

        let told = waiting_detail(None, &screen).unwrap();

        assert!(told.starts_with("what its screen shows last:\n"), "{told}");
        assert!(
            told.contains("Allow Bash(rm -rf x)?\n  1. Yes\n  2. No"),
            "{told}"
        );
        assert_eq!(waiting_detail(None, &["".into()]), None);
        assert_eq!(waiting_detail(None, &[]), None);
    }

    #[test]
    fn a_question_that_is_no_choice_of_the_asking_tool_falls_back_to_the_screen() {
        let odd = ("toolu_q".to_owned(), serde_json::json!({"nothing": 1}));

        let told = waiting_detail(Some(odd), &["Pick a file".into()]).unwrap();

        assert!(told.contains("Pick a file"), "{told}");
    }

    #[test]
    fn a_worker_is_lingering_once_it_has_stood_in_the_background_without_a_break() {
        let worker = SessionId::new();
        let mut shown = tsumugi_model::testing::session("a").build();
        shown.delegation = Some(worker);
        shown.state = tsumugi_model::State::Background;
        let (mut since, start) = (HashMap::new(), Instant::now());
        let after = Duration::from_secs(60);
        let at = |s| start + Duration::from_secs(s);

        let held =
            |since: &mut HashMap<_, _>, sessions: &[_], s| lingering(since, sessions, at(s), after);
        assert!(held(&mut since, &[shown.clone()], 0).is_empty());
        assert!(held(&mut since, &[shown.clone()], 59).is_empty());
        assert!(held(&mut since, &[shown.clone()], 60).contains(&worker));

        shown.state = tsumugi_model::State::Working;
        assert!(held(&mut since, &[shown.clone()], 90).is_empty());
        shown.state = tsumugi_model::State::Background;
        assert!(
            held(&mut since, &[shown], 100).is_empty(),
            "a break starts the time anew"
        );
    }

    #[test]
    fn the_sessions_a_session_talked_with_are_named_once_each_newest_first_ended_ones_too() {
        let (shown, api, web) = (session("fix"), session("api"), session("web"));
        let all = [shown.clone(), api.clone(), web.clone()];
        let newest_first = [
            message(web.id, shown.id),
            message(shown.id, api.id),
            message(api.id, shown.id),
        ];
        let got = peers(shown.id, &all, &newest_first);
        let got: Vec<_> = got
            .iter()
            .map(|p| (p.name.as_str(), p.sent, p.received))
            .collect();
        assert_eq!(got, [("web", false, true), ("api", true, true)]);
    }

    #[test]
    fn a_message_is_listed_with_the_session_on_the_other_end() {
        let (shown, api) = (session("fix"), session("api"));
        let all = [shown.clone(), api.clone()];
        let listed = notes(
            shown.id,
            &all,
            &[message(shown.id, api.id), message(api.id, shown.id)],
        );
        let listed: Vec<_> = listed
            .iter()
            .map(|n| (n.outgoing, n.other.as_str()))
            .collect();
        assert_eq!(listed, [(true, "api"), (false, "api")]);
    }

    #[tokio::test]
    async fn issue_start_303_three_concurrent_starts_survive_a_terminal_listing() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let barrier = tokio::sync::Barrier::new(3);
        let start = |title: &'static str| {
            let barrier = &barrier;
            async move {
                let ((_, issue), _guard) = with_store(root, move |store| {
                    let id = SessionId::new().to_string();
                    store.add_local_issue(tsumugi_model::NewLocalIssue {
                        id: id.clone(),
                        dir: std::env::temp_dir(),
                        title: title.into(),
                        body: "work".into(),
                        project: None,
                        priority: Default::default(),
                        after: vec![],
                        bot: None,
                    })?;
                    store.begin_issue_launch(id)
                })
                .await
                .unwrap();
                if barrier.wait().await.is_leader() {
                    with_store(root, |store| store.follow_local_issues(&[]))
                        .await
                        .unwrap();
                }
                barrier.wait().await;
                let mut request = StartRequest {
                    agent: Agent::Claude,
                    name: title.into(),
                    cwd: std::env::temp_dir(),
                    local_issue: Some(issue.id),
                    show: false,
                    ..Default::default()
                };
                record(root, &Settings::default(), &mut request, None, None)
                    .await
                    .unwrap();
            }
        };
        tokio::join!(start("one"), start("two"), start("three"));
        assert_eq!(sessions(root).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn every_start_and_resume_of_a_run_is_held_to_it_and_the_users_own_is_not() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let issue = with_store(root, |store| {
            store.create_project("p", "Shop", "")?;
            store.create_bot("b", "p", "Ops", "", None, None)?;
            let source = tsumugi_model::TriggerSource::GithubCheckFailed;
            store.set_trigger(&tsumugi_model::Trigger {
                enabled: true,
                ..tsumugi_model::Trigger::new("p", source, "b")
            })?;
            let happened = crate::delegation::store::Happened {
                source,
                subject: "o/r#1".into(),
                url: "https://github.com/o/r/pull/1".into(),
                events: vec![("check:a:build".into(), "build".into())],
                repository: None,
                base: None,
            };
            let events = ["check:a:build".to_owned()];
            let run = store.queue_trigger_run("p", &happened, &events, ("t", "b".into()), 1)?;
            store.claim_local_issues()?;
            Ok(run.unwrap())
        })
        .await
        .unwrap();
        let start = |issue: Option<String>, parent, resume: Option<&str>, origin| {
            let mut request = StartRequest {
                agent: Agent::Claude,
                name: "one".into(),
                cwd: std::env::temp_dir(),
                local_issue: issue,
                resume: resume.map(str::to_owned),
                ..Default::default()
            };
            async move {
                let bound = hold_to_run(root, &mut request, parent, origin)
                    .await
                    .unwrap();
                let held = bound.is_some();
                assert_eq!(request.confined, held);
                assert_eq!(
                    request.permissions == tsumugi_model::AgentPermissions::ReadOnly,
                    held
                );
                let recorded = record(root, &Settings::default(), &mut request, parent, bound)
                    .await
                    .unwrap();
                let id = recorded.id;
                let run = with_store(root, move |store| store.run_of(id))
                    .await
                    .unwrap();
                assert_eq!(run.is_some(), held);
                (id, held)
            }
        };
        let (leader, held) = start(Some(issue), None, None, None).await;
        assert!(held);
        with_store(root, move |store| store.exit(leader, None))
            .await
            .unwrap();
        let (restarted, held) = start(None, None, None, Some(leader)).await;
        assert!(held);
        with_store(root, move |store| {
            store.learn_conversation(restarted, "talk")
        })
        .await
        .unwrap();
        let (worker, held) = start(None, Some(restarted), None, None).await;
        assert!(held);
        assert!(start(None, Some(worker), None, None).await.1);
        assert!(start(None, None, Some("talk"), None).await.1);
        assert!(!start(None, None, None, None).await.1);
    }

    #[tokio::test]
    async fn issue_start_303_a_refused_attachment_leaves_no_session() {
        let root = tempfile::tempdir().unwrap();
        let mut request = StartRequest {
            agent: Agent::Claude,
            name: "child".into(),
            cwd: std::env::temp_dir(),
            local_issue: Some("missing".into()),
            show: false,
            ..Default::default()
        };
        assert!(
            record(root.path(), &Settings::default(), &mut request, None, None)
                .await
                .is_err()
        );
        assert!(sessions(root.path()).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn bot_launches_survive_registration_and_listing_after_sleep_or_exit() {
        let root = tempfile::tempdir().unwrap();
        for (chat, worker) in [
            (Some("planner"), None),
            (None, Some("helper")),
            (None, None),
        ] {
            let mut request = StartRequest {
                agent: Agent::Claude,
                name: "review".into(),
                cwd: "/bots/planner".into(),
                home_chat: chat.map(String::from),
                started_as: worker.map(String::from),
                effort: Some("medium".into()),
                ..Default::default()
            };
            let id = record(root.path(), &Settings::default(), &mut request, None, None)
                .await
                .unwrap()
                .id;
            let kept = with_store(root.path(), move |store| {
                store.attach(id, 1, Some("daemon".into()))?;
                if worker.is_some() {
                    store.exit(id, None)?;
                } else {
                    store.hibernate(id)?;
                }
                store.known(id)
            })
            .await
            .unwrap();
            let listed = crate::restore::resting(&[kept]);
            assert_eq!(listed[0].home_chat.as_deref(), chat);
            assert_eq!(listed[0].started_as.as_deref(), worker);
            assert_eq!(listed[0].effort.as_deref(), Some("medium"));
        }
    }

    #[tokio::test]
    async fn a_session_is_recorded_with_the_profile_it_starts_from_and_that_profile_s_login() {
        let root = tempfile::tempdir().unwrap();
        let settings =
            Settings::parse("[[profiles]]\nid = \"mine\"\nagent = \"claude\"\n").unwrap();
        let mut request = crate::execution::StartRequest {
            agent: Agent::Claude,
            name: "fix".into(),
            cwd: "/repo".into(),
            ..Default::default()
        };

        record(root.path(), &settings, &mut request, None, None)
            .await
            .unwrap();

        let kept = sessions(root.path()).await.unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            (kept[0].profile.as_str(), kept[0].home.as_deref()),
            ("mine", None)
        );
    }
    #[tokio::test]
    async fn a_resumed_conversation_keeps_its_code_and_a_fork_of_it_gets_a_code_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let settings = &Settings::default();
        let held = {
            let mut request = crate::execution::StartRequest {
                agent: Agent::Claude,
                name: "first".into(),
                cwd: "/repo".into(),
                ..Default::default()
            };
            let recorded = record(root.path(), settings, &mut request, None, None)
                .await
                .unwrap();
            let id = recorded.id;
            with_store(root.path(), move |store| {
                store.learn_conversation(id, "conv")
            })
            .await
            .unwrap();
            recorded.code
        };
        let dir = root.path();
        let started = |fork| async move {
            let mut request = crate::execution::StartRequest {
                agent: Agent::Claude,
                name: "again".into(),
                cwd: "/repo".into(),
                resume: Some("conv".into()),
                fork,
                ..Default::default()
            };
            record(dir, settings, &mut request, None, None)
                .await
                .unwrap()
                .code
        };
        assert_eq!(started(false).await, held);
        assert_ne!(started(true).await, held);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "fakes the agent with a shell script")]
    async fn a_start_that_is_refused_records_nothing_and_runs_no_agent() {
        let root = tempfile::tempdir().unwrap();
        let ran = root.path().join("ran");
        let script = root.path().join("codex.sh");
        std::fs::write(&script, format!("touch '{}'\n", ran.display())).unwrap();
        let settings = Settings::parse(&format!(
            "[[profiles]]\nid = \"codex\"\nagent = \"codex\"\n[profiles.launch]\ncommand = [\"/bin/sh\", \"{}\"]\n\n[[profiles]]\nid = \"old\"\nagent = \"codex\"\narchived = true\n",
            script.display()
        ))
        .unwrap();
        for (profile, model, why) in [
            ("gone", None, "profile `gone` is not defined"),
            ("claude", None, "starts Claude Code, not Codex"),
            ("old", None, "profile `old` is not defined"),
            ("codex", Some(" "), "the model is empty"),
        ] {
            let request = crate::execution::StartRequest {
                agent: Agent::Codex,
                profile: Some(profile.parse().unwrap()),
                model: model.map(String::from),
                name: "fix".into(),
                cwd: root.path().into(),
                ..Default::default()
            };
            let error = prepare(
                root.path(),
                &settings,
                request,
                None,
                Path::new("/tsumugi"),
                None,
            )
            .await
            .unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        assert!(sessions(root.path()).await.unwrap().is_empty());
        assert!(!ran.exists(), "Codex was asked for its instructions");
    }
}
