//! The bots of each project: their records, the homes the work host keeps
//! their soul and memory in, what a session started as one is told, and
//! their Home Chats.
use std::path::{Path, PathBuf};

use tsumugi_model::bot::{self, Bot};
use tsumugi_model::project::Project;
use tsumugi_model::{AgentPermissions, SessionId};
use tsumugi_protocol::BotLatestReply;

use crate::delegation::app::{root, with_store};
use crate::delegation::store::{BotChange, Store};
use crate::delegation::{Code, Error, Session};
use crate::watch::Watched;

pub(crate) mod chat;
pub(crate) mod drawing;
mod external;
pub(crate) mod slack;
pub(crate) mod tidy;
pub(crate) use external::{
    Delivered, MAX_MESSAGE, accepts_external_prompt, draft, prompt, prompt_user,
};

/// `project` with each of its bots' homes filled in, under `projects`.
pub(crate) fn homed(project: &mut Project, projects: &Path) {
    for bot in &mut project.bots {
        bot.home = bot::home(projects, &bot.project, &bot.id);
    }
}

/// The bot of `id` with its home filled in.
pub(crate) async fn known(id: String) -> crate::delegation::Result<Bot> {
    with_store(&root(), move |store| store.bot(&id))
        .await
        .map(at_home)
}

fn at_home(mut bot: Bot) -> Bot {
    bot.home = bot::home(&crate::projects::projects_root(), &bot.project, &bot.id);
    bot
}

/// A bot whose project still allows a new Home Chat.
pub(crate) async fn active(id: String) -> crate::delegation::Result<Bot> {
    with_store(&root(), move |store| {
        let bot = store.bot(&id)?;
        if store.project(&bot.project)?.archived {
            return Err(Error::new(Code::Refused, "This bot's project is archived"));
        }
        Ok(bot)
    })
    .await
    .map(at_home)
}

/// The bot `selector` names in the project `project` names, homed.
pub(crate) async fn named(project: String, selector: String) -> crate::delegation::Result<Bot> {
    let found = with_store(&root(), move |store| store.bot_named(&project, &selector)).await?;
    known(found.id).await
}

/// Refuse `profile` when it names no profile this work host can start.
fn refuse_profile(profile: Option<&str>) -> crate::delegation::Result<()> {
    let Some(profile) = profile.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    let id = profile
        .parse::<tsumugi_model::profile::ProfileId>()
        .map_err(|e| Error::new(Code::Invalid, e.to_string()))?;
    crate::programs::starting(&crate::settings::current(), None, Some(&id))
        .map(|_| ())
        .map_err(|e| Error::new(Code::Invalid, e))
}

/// Keep a new bot of `id` in the project `project` names, and give it a home
/// holding a soul to fill in and an empty memory.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn create(
    watched: &Watched,
    id: String,
    project: String,
    name: String,
    description: String,
    role: Option<String>,
    profile: Option<String>,
    model: Option<String>,
    effort: Option<String>,
) -> crate::delegation::Result<Bot> {
    if id.parse::<SessionId>().is_err() {
        return Err(Error::new(Code::Invalid, "A bot needs an id Tsumugi made"));
    }
    refuse_profile(profile.as_deref())?;
    let description = bot::described(&description, role.as_deref());
    let made = with_store(&root(), move |store| {
        let project = store.project_named(&project)?;
        store.create_bot_as(
            &id,
            &project.id,
            &name,
            &description,
            role.as_deref(),
            profile.as_deref(),
            model.as_deref(),
            effort.as_deref(),
        )
    })
    .await?;
    let made = known(made.id).await?;
    if let Err(error) = furnish(&made) {
        tracing::warn!(%error, home = %made.home.display(), "cannot make the bot's home");
    }
    // Its memory is tidied each night unless the user turns that off.
    let tidied = made.clone();
    let now_ms = tsumugi_model::time::now_ms();
    if let Err(error) = with_store(&root(), move |store| {
        tidy::schedule_nightly(store, &tidied, now_ms)
    })
    .await
    {
        tracing::warn!(%error, bot = %made.name, "cannot schedule the bot's nightly tidy");
    }
    published(watched).await?;
    if let Err(error) = crate::schedules::publish(watched).await {
        tracing::warn!(%error, "cannot show the schedules");
    }
    Ok(made)
}

/// Make `bot`'s home with its starter soul and memory, leaving a file there
/// already as it is.
pub(crate) fn furnish(bot: &Bot) -> std::io::Result<()> {
    std::fs::create_dir_all(bot.skills())?;
    std::fs::create_dir_all(bot.journal())?;
    for (path, text) in [
        (
            bot.soul(),
            bot::starter_soul(&bot.name, &bot.description, bot.role.as_deref()),
        ),
        (bot.memory(), bot::starter_memory(&bot.name)),
    ] {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => std::io::Write::write_all(&mut file, text.as_bytes())?,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Change the bot of `id` as `change` says.
pub(crate) async fn change(
    watched: &Watched,
    id: String,
    change: BotChange,
) -> crate::delegation::Result<Bot> {
    if let Some(profile) = &change.profile {
        refuse_profile(profile.as_deref())?;
    }
    let changed = with_store(&root(), move |store| store.change_bot(&id, change)).await?;
    published(watched).await?;
    known(changed.id).await
}

/// Save a bot from an editor, comparing the baseline inside the write.
pub(crate) async fn edit(
    watched: &Watched,
    id: String,
    after: tsumugi_protocol::BotBasics,
    was: Option<tsumugi_protocol::BotBasics>,
) -> crate::delegation::Result<()> {
    let change = BotChange {
        name: was
            .as_ref()
            .is_none_or(|b| b.name != after.name)
            .then_some(after.name),
        description: was
            .as_ref()
            .is_none_or(|b| b.description != after.description)
            .then_some(after.description),
        role: was
            .as_ref()
            .is_none_or(|b| b.role != after.role)
            .then_some(after.role),
        profile: was
            .as_ref()
            .is_none_or(|b| b.profile != after.profile)
            .then_some(after.profile),
        model: was
            .as_ref()
            .is_none_or(|b| b.model != after.model)
            .then_some(after.model),
        effort: was
            .as_ref()
            .is_none_or(|b| b.effort != after.effort)
            .then_some(after.effort),
        cross_project_read: None,
    };
    if was.is_none() {
        return self::change(watched, id, change).await.map(|_| ());
    }
    if let Some(profile) = &change.profile {
        refuse_profile(profile.as_deref())?;
    }
    with_store(&root(), move |store| {
        store.change_bot_checked(&id, change, was.as_ref())
    })
    .await?;
    if let Err(error) = published(watched).await {
        tracing::warn!(%error, "cannot publish the saved bot edit");
    }
    Ok(())
}

/// Keep the bot of `id` no more, and remove its home with its soul and its
/// memory.
pub(crate) async fn delete(watched: &Watched, id: String) -> crate::delegation::Result<Bot> {
    let bot = known(id.clone()).await?;
    with_store(&root(), move |store| store.delete_bot(&id)).await?;
    drawing::forget(&bot.id).await;
    chat::forget_replies(&bot);
    remove_home(&crate::projects::projects_root(), &bot);
    watched.slack.stop(&bot.id).await;
    crate::connectors::forget_bot(&crate::connectors::root(), &bot.id);
    published(watched).await?;
    if let Err(error) = crate::schedules::publish(watched).await {
        tracing::warn!(%error, "cannot show the schedules");
    }
    Ok(bot)
}

/// Remove `bot`'s home when it is where the work host keeps it under
/// `projects`, and nothing else.
fn remove_home(projects: &Path, bot: &Bot) {
    let home = bot::home(projects, &bot.project, &bot.id);
    if bot.home != home || bot.id.is_empty() {
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(&home)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, home = %home.display(), "cannot remove the bot's home");
    }
}

async fn published(watched: &Watched) -> crate::delegation::Result<()> {
    crate::projects::publish(watched)
        .await
        .map(|_| ())
        .map_err(Error::storage)
}

/// What a session started as `bot` is told first, from its soul and memory
/// as they are now. `writable` says whether it can write its home.
pub(crate) async fn persona(bot: &Bot, writable: bool) -> String {
    persona_with(bot, writable, None).await
}

/// `persona`, also telling of the bot's connectors; `connectors` says whether
/// the session has their tools, `None` when it is told nothing of them.
pub(crate) async fn persona_with(bot: &Bot, writable: bool, connectors: Option<bool>) -> String {
    let fellows = match fellows_of(bot).await {
        Ok(fellows) => fellows,
        Err(error) => {
            tracing::warn!(%error, bot = %bot.name, "cannot list the fellow bots to tell");
            Vec::new()
        }
    };
    told(bot, writable, connectors, &fellows)
}

/// What `persona_with` says, given the bots of `bot`'s project.
fn told(bot: &Bot, writable: bool, connectors: Option<bool>, project_bots: &[Bot]) -> String {
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    let mut told = bot::instructions(bot, &read(bot.soul()), &read(bot.memory()), writable);
    told.push_str(&bot::skills_note(bot, &skills_of(bot)));
    if let Some(given) = connectors {
        let note = bot::connectors_told(&bot.connectors, given);
        if !note.is_empty() {
            told.push_str("\n\n");
            told.push_str(&note);
        }
    }
    let projects = bot::projects_told(bot);
    if !projects.is_empty() {
        told.push_str("\n\n");
        told.push_str(projects);
    }
    let fellows = bot::fellows(bot, project_bots);
    if !fellows.is_empty() {
        told.push_str("\n\n");
        told.push_str(&fellows);
    }
    told
}

/// The skills in `bot`'s home, by name: each folder of its skills folder that
/// holds a SKILL.md.
fn skills_of(bot: &Bot) -> Vec<bot::Skill> {
    let Ok(folders) = std::fs::read_dir(bot.skills()) else {
        return Vec::new();
    };
    let mut skills: Vec<bot::Skill> = folders
        .filter_map(Result::ok)
        .filter_map(|folder| {
            let path = folder.path().join(bot::SKILL);
            bot::skill(&path, &std::fs::read_to_string(&path).ok()?)
        })
        .collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// The bots of `bot`'s project, homed.
async fn fellows_of(bot: &Bot) -> crate::delegation::Result<Vec<Bot>> {
    let project = bot.project.clone();
    let mut project = with_store(&root(), move |store| store.project(&project)).await?;
    homed(&mut project, &crate::projects::projects_root());
    Ok(project.bots)
}

/// Whether a session of `agent` kept read-only can write a bot's home: only
/// Claude Code's sandbox is let write one directory beside what it protects.
pub(crate) fn writes_home_read_only(agent: tsumugi_model::Agent) -> bool {
    agent == tsumugi_model::Agent::Claude
}

/// How the bot's Home Chat is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chat {
    /// It runs: there is nothing to start.
    Running(SessionId),
    /// Its last conversation is resumed, from the record that held it.
    Resume(Box<Session>),
    /// A new conversation is started.
    Start,
}

impl Chat {
    /// What an agent or a command is told of how it opened.
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Chat::Running(_) => "running",
            Chat::Resume(_) => "resumed",
            Chat::Start => "started",
        }
    }
}

/// A Home Chat opened, and the session it is.
#[derive(Debug, Clone)]
pub(crate) struct Opened {
    pub(crate) chat: Chat,
    pub(crate) session: ChatSession,
}

/// The session of a Home Chat, as an agent names it.
#[derive(Debug, Clone)]
pub(crate) struct ChatSession {
    pub(crate) id: SessionId,
    pub(crate) code: tsumugi_model::SessionCode,
    pub(crate) name: String,
    pub(crate) terminal: Option<u128>,
}

fn addressed(store: &Store, project: &str, id: &str) -> crate::delegation::Result<Bot> {
    let bot = store.bot(id)?;
    if bot.project != project {
        return Err(Error::new(
            Code::NotFound,
            "The bot does not belong to the addressed project",
        ));
    }
    Ok(bot)
}

/// How the Home Chat at this address stands, and what its agent said last.
pub(crate) async fn latest_reply(
    watched: &Watched,
    project: String,
    id: String,
) -> crate::delegation::Result<BotLatestReply> {
    let bot = with_store(&root(), move |store| addressed(store, &project, &id)).await?;
    let (chat, session) = {
        let host = watched.host();
        let chat = host.home_chat_state(&bot.id);
        let session = chat
            .as_ref()
            .and_then(|chat| host.work().tree().tree().find(&chat.id))
            .map(|(_, _, session)| session.clone());
        (chat, session)
    };
    let reply = match &session {
        Some(session) => crate::replies::latest_reply(session).await,
        None => None,
    };
    let previous = if reply.is_none() {
        let records = with_store(&root(), |store| store.session_records()).await?;
        let checked = session
            .as_ref()
            .filter(|s| !s.session_id.is_empty())
            .and_then(|s| s.delegation);
        chat::previous(&at_home(bot), &records, session.as_ref(), checked).await
    } else {
        None
    };
    Ok(BotLatestReply {
        chat,
        reply,
        previous,
    })
}

/// Read an exact address from the bot editor.
pub(crate) async fn editor_bot(project: String, id: String) -> crate::delegation::Result<Bot> {
    with_store(&root(), move |store| addressed(store, &project, &id))
        .await
        .map(at_home)
}

/// External clients keep a stable address even when the Home Chat resumes.
pub(crate) async fn enter_chat(
    watched: &Watched,
    project: String,
    id: String,
) -> crate::delegation::Result<ChatSession> {
    let bot = with_store(&root(), move |store| addressed(store, &project, &id)).await?;
    let opened = open_chat(watched, bot.id.clone(), false, None).await?;
    if matches!(opened.chat, Chat::Running(_))
        && let Some(terminal) = opened.session.terminal
    {
        // A Home Chat from before this tag was kept gets its address when
        // the host returns it as the Home Chat the caller explicitly opened.
        let id = crate::sessions::hex(terminal);
        let tagged = watched
            .host()
            .work()
            .tree()
            .sessions()
            .iter()
            .any(|session| {
                session.id == id && session.home_chat.as_deref() == Some(bot.id.as_str())
            });
        if !tagged {
            match crate::daemon::daemon()
                .tag(
                    terminal,
                    crate::sessions::home_chat_tags(&bot.id),
                    Vec::new(),
                )
                .await
            {
                Ok(()) => watched.relist(),
                Err(error) => tracing::warn!(%error, "cannot keep the opened Home Chat's identity"),
            }
        }
    }
    Ok(opened.session)
}

// The Bots screen also opens chats from before launch tags were kept.
fn chat_record(bot: &Bot, record: &Session) -> bool {
    record.started_as.is_none()
        && record
            .home_chat
            .as_ref()
            .map_or_else(|| bot.is_home(record.started_dir()), |id| id == &bot.id)
}

/// The records among `records` that ran in `bot`'s home.
fn home_records<'a>(bot: &Bot, records: &'a [Session]) -> Vec<&'a Session> {
    records.iter().filter(|s| chat_record(bot, s)).collect()
}

/// Whether a schedule types its prompt into this Home Chat. Codex and
/// Antigravity need a conversation before the inbox can wake them.
pub(crate) fn scheduled_prompt_uses_terminal(chat: &Session) -> bool {
    use tsumugi_model::Agent;
    match chat.agent {
        Agent::OpenCode | Agent::Cursor | Agent::Generic => true,
        Agent::Codex | Agent::Antigravity => chat.conversation.is_none(),
        _ => false,
    }
}

/// The running Home Chat, if there is one.
pub(crate) fn running_chat(bot: &Bot, records: &[Session]) -> Option<SessionId> {
    records
        .iter()
        .find(|s| !s.ended && chat_record(bot, s))
        .map(|s| s.id)
}

/// How `bot`'s Home Chat opens among the sessions `records`: the one that
/// runs in its home, else its last conversation, else a new one; `fresh`
/// starts a new one whatever ran before. A record a switch set aside is not
/// resumed, whatever conversation it holds.
pub(crate) fn chat_for(bot: &Bot, records: &[Session], fresh: bool) -> Chat {
    if let Some(running) = running_chat(bot, records) {
        return Chat::Running(running);
    }
    if fresh {
        return Chat::Start;
    }
    let aside = chat::set_aside(bot);
    match home_records(bot, records)
        .into_iter()
        .filter(|s| s.conversation.is_some() && !aside.contains(&s.id.to_string()))
        .max_by_key(|s| s.started_ms)
    {
        Some(last) => Chat::Resume(Box::new(last.clone())),
        None => Chat::Start,
    }
}

/// Whether the Home Chat of `bot` runs or would be resumed when its row is
/// opened, among the sessions `records`: opening it would not start a new one.
pub(crate) fn carries_chat(bot: &Bot, records: &[Session]) -> bool {
    !matches!(chat_for(bot, records, false), Chat::Start)
}

/// Whether the Home Chat of the bot of `id` runs or would be resumed.
pub(crate) async fn has_chat(id: String) -> crate::delegation::Result<bool> {
    let bot = known(id).await?;
    let records = with_store(&root(), |store| store.sessions()).await?;
    Ok(carries_chat(&bot, &records))
}

pub(crate) async fn as_home_chat(
    request: &mut crate::execution::StartRequest,
    bot: &Bot,
    new: bool,
) {
    request.home_chat = Some(bot.id.clone());
    let mut persona = persona_with(
        bot,
        true,
        Some(tsumugi_model::connector::taken_by(request.agent)),
    )
    .await;
    persona.push_str("\n\n");
    persona.push_str(&bot::home_chat_told(new));
    request.persona = Some(persona);
    request.connectors = connectors(bot);
    request.mcp_servers = bot.mcp_servers.clone();
}

fn side_request(
    bot: &Bot,
    agent: tsumugi_model::Agent,
    profile: tsumugi_model::profile::ProfileId,
    mut persona: String,
    text: String,
    images: Vec<PathBuf>,
) -> crate::execution::StartRequest {
    let line = text.trim().lines().next().unwrap_or("[Image]");
    let mut title: String = line.chars().take(40).collect();
    if title.len() < line.len() {
        title.push('…');
    }
    let mut request = crate::execution::StartRequest {
        name: format!("{} · {title}", bot.name),
        name_given: true,
        agent,
        profile: Some(profile),
        model: bot.model.clone(),
        effort: bot.effort.clone(),
        cwd: bot.home.clone(),
        prompt: text,
        images,
        permissions: AgentPermissions::Default,
        env: crate::daemon::agent_env(),
        started_ms: tsumugi_model::time::now_ms(),
        show: false,
        ..Default::default()
    };
    persona.push_str("\n\nThis side chat runs alongside the Home Chat, so do not edit MEMORY.md directly or call reset_home_chat_after_turn.");
    request.run_as(bot, persona);
    request
}

pub(crate) async fn side_chat(
    watched: &Watched,
    session: &str,
    text: String,
    images: Vec<PathBuf>,
) -> Result<tsumugi_protocol::Answer, String> {
    use crate::usage_guard::{self, Verdict};
    use tsumugi_protocol::Answer;

    if text.trim().is_empty() && images.is_empty() {
        return Err("A side chat needs a prompt or an image".into());
    }
    if images.iter().any(|path| !path.is_file()) {
        return Err("A prompt attachment is missing on the work machine".into());
    }
    let daemon = crate::daemon::daemon();
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let id = crate::sessions::agents(&listed)
        .find(|s| s.id == session && s.rest.is_none())
        .and_then(|s| s.home_chat.or(s.started_as))
        .ok_or("A side chat requires a running bot session")?;
    let bot = active(id).await.map_err(|e| e.message)?;
    let settings = crate::settings::current();
    let profile = bot
        .profile
        .as_deref()
        .map(str::parse::<tsumugi_model::profile::ProfileId>)
        .transpose()
        .map_err(|e| e.to_string())?;
    let context = crate::programs::starting(&settings, None, profile.as_ref())?;
    let root = root();
    let until = std::time::Instant::now() + usage_guard::REQUEST_PATIENCE;
    match usage_guard::settled(
        watched,
        &root,
        &settings,
        (&context.profile, bot.model.as_deref()),
        None,
        |_| false,
        until,
    )
    .await
    {
        Verdict::Go => {}
        Verdict::Unread => return Err("Cannot confirm remaining usage for this bot".into()),
        Verdict::Hold { short, .. } => return Err(short.says()),
        Verdict::Move(moved) => return Err(moved.from.says()),
    }
    furnish(&bot).map_err(|e| e.to_string())?;
    let agent = context.agent();
    let persona = persona_with(&bot, true, Some(tsumugi_model::connector::taken_by(agent))).await;
    let request = side_request(&bot, agent, context.profile, persona, text, images);
    let program = crate::work_host::tsumugi_program();
    let host = crate::starting::Host {
        daemon: &daemon,
        root: &root,
        program: &program,
    };
    let place = crate::starting::Place {
        dir: bot.home,
        worktree: false,
        base: None,
    };

    // Concurrent clicks must not both count the last free slot.
    let _opening = OPENING.lock().await;
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let limits = crate::governor::Limits::from(&settings.governor);
    if let Some(reason) = limits.admit(crate::governor::running(&listed)).refusal() {
        return Err(reason);
    }
    match crate::starting::start(host, &settings, None, place, request).await {
        Ok(started) => {
            watched.relist();
            Ok(Answer::BotChat {
                session: crate::sessions::hex(started.terminal),
            })
        }
        Err(e) if e.stage == crate::starting::Stage::MayHaveRun => {
            Ok(Answer::Unconfirmed { text: e.message })
        }
        Err(e) => Err(e.message),
    }
}

// Restoring and opening from the Bots screen must agree on which chat runs.
pub(crate) static OPENING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Open the Home Chat of the bot of `id`, shown to the user as it starts:
/// the one running is left as it is, its last conversation is resumed, or a
/// new one is started; `fresh` starts a new one and leaves the last in the
/// conversation history. A running one is not ended for `fresh`: it is
/// handed back, for the user to end first. One started is opened by
/// `opener`, the user's when none.
pub(crate) async fn open_chat(
    watched: &Watched,
    id: String,
    fresh: bool,
    opener: Option<SessionId>,
) -> crate::delegation::Result<Opened> {
    let _opening = OPENING.lock().await;
    let bot = if fresh {
        active(id).await?
    } else {
        known(id).await?
    };
    if let Err(error) = furnish(&bot) {
        return Err(Error::new(
            Code::Refused,
            format!("cannot make {}: {error}", bot.home.display()),
        ));
    }
    let records = with_store(&root(), |store| store.sessions()).await?;
    let chat = chat_for(&bot, &records, fresh);
    // A new Home Chat set the conversations aside before it starts, so that
    // one that ends before its first prompt is not followed by a resume of
    // the conversation it replaced.
    if fresh && !matches!(chat, Chat::Running(_)) {
        chat::put_aside(&bot, &records).map_err(|e| Error::new(Code::Refused, e.to_string()))?;
    }
    let earlier = records
        .iter()
        .any(|s| chat_record(&bot, s) && s.conversation.is_some());
    let settings = crate::settings::current();
    let mut request = match &chat {
        Chat::Running(id) => {
            let running = records
                .iter()
                .find(|s| s.id == *id)
                .expect("the Home Chat running is among the records");
            let session = ChatSession {
                id: running.id,
                code: running.code.clone(),
                name: running.name.clone(),
                terminal: running.terminal,
            };
            return Ok(Opened { chat, session });
        }
        Chat::Resume(last) => crate::execution::StartRequest {
            agent: last.agent,
            profile: Some(last.profile.clone()),
            model: last.model.clone(),
            resume: last.conversation.clone(),
            home: last.home.clone(),
            code: Some(last.code.clone()),
            ..Default::default()
        },
        Chat::Start => {
            let profile = bot
                .profile
                .as_deref()
                .map(str::parse::<tsumugi_model::profile::ProfileId>)
                .transpose()
                .map_err(|e| Error::new(Code::Invalid, e.to_string()))?;
            let context = crate::programs::starting(&settings, None, profile.as_ref())
                .map_err(|e| Error::new(Code::Refused, e))?;
            crate::execution::StartRequest {
                agent: context.agent(),
                profile: Some(context.profile),
                model: bot.model.clone(),
                effort: bot.effort.clone(),
                ..Default::default()
            }
        }
    };
    request.name = bot.name.clone();
    request.name_given = true;
    as_home_chat(&mut request, &bot, matches!(chat, Chat::Start) && earlier).await;
    request.permissions = AgentPermissions::Default;
    request.env = crate::daemon::agent_env();
    request.started_ms = tsumugi_model::time::now_ms();
    request.show = true;
    let daemon = crate::daemon::daemon();
    let program = crate::work_host::tsumugi_program();
    let root = root();
    let host = crate::starting::Host {
        daemon: &daemon,
        root: &root,
        program: &program,
    };
    let place = crate::starting::Place {
        dir: bot.home.clone(),
        worktree: false,
        base: None,
    };
    let started = crate::starting::start(host, &settings, opener, place, request)
        .await
        .map_err(|failure| {
            let code = if failure.stage == crate::starting::Stage::MayHaveRun {
                Code::Unconfirmed
            } else {
                Code::Refused
            };
            Error::new(code, failure.message)
        })?;
    if let Chat::Resume(old) = &chat
        && (old.rest.is_some() || old.interrupted)
    {
        let (old, by) = (old.id, started.recorded.id);
        with_store(&root, move |store| store.brought_back(old, by)).await?;
    }
    watched.relist();
    let session = ChatSession {
        id: started.recorded.id,
        code: started.recorded.code,
        name: started.name,
        terminal: Some(started.terminal),
    };
    Ok(Opened { chat, session })
}

/// The agent a bot's sessions start from, when its profile can start one.
pub(crate) fn agent_of(bot: &Bot) -> Option<tsumugi_model::Agent> {
    let profile = bot
        .profile
        .as_deref()
        .map(str::parse::<tsumugi_model::profile::ProfileId>)
        .transpose()
        .ok()?;
    crate::programs::starting(&crate::settings::current(), None, profile.as_ref())
        .ok()
        .map(|context| context.agent())
}

/// The connectors of `bot` for a session started as it; none when it has
/// none turned on.
pub(crate) fn connectors(bot: &Bot) -> Option<crate::execution::BotConnectors> {
    (!bot.connectors.is_empty()).then(|| crate::execution::BotConnectors {
        bot: bot.id.clone(),
        ids: bot.connectors.clone(),
    })
}

/// The picture `hash` names as a data URL, none when no bot has it.
pub(crate) async fn picture(hash: String) -> crate::delegation::Result<Option<String>> {
    with_store(&root(), move |store| store.bot_picture(&hash)).await
}

/// Give the bot of `id` the picture of the base64 `data`, or its automatic
/// one again.
pub(crate) async fn set_picture(
    watched: &Watched,
    id: String,
    data: Option<String>,
) -> crate::delegation::Result<()> {
    with_store(&root(), move |store| {
        store.set_bot_picture(&id, data.as_deref())
    })
    .await?;
    published(watched).await
}

/// Turn the connector `connector` on or off for the bot of `id`.
pub(crate) async fn set_connector(
    watched: &Watched,
    id: String,
    connector: String,
    on: bool,
) -> crate::delegation::Result<Bot> {
    let changed = with_store(&root(), move |store| {
        store.set_bot_connector(&id, &connector, on)
    })
    .await?;
    published(watched).await?;
    known(changed.id).await
}

/// Turn the user's MCP server `server` on or off for the bot of `id`. Only a
/// server for selected bots can be turned on; turning one off always works.
pub(crate) async fn set_mcp_server(
    watched: &Watched,
    id: String,
    server: String,
    on: bool,
) -> crate::delegation::Result<Bot> {
    let changed = with_store(&root(), move |store| {
        // A save must not revoke the selection between validation and insertion.
        let _lock = if on {
            Some(
                crate::mcp_servers::grantable(&crate::mcp_servers::root(), &server)
                    .map_err(|why| Error::new(Code::Invalid, why))?,
            )
        } else {
            None
        };
        store.set_bot_mcp_server(&id, &server, on)
    })
    .await?;
    published(watched).await?;
    known(changed.id).await
}

/// Turn the nightly tidy of the bot of `id` on or off, and show the change.
pub(crate) async fn set_nightly_tidy(
    watched: &Watched,
    id: String,
    on: bool,
) -> crate::delegation::Result<()> {
    let bot = known(id).await?;
    with_store(&root(), move |store| {
        tidy::set_nightly(store, &bot, on, tsumugi_model::time::now_ms())
    })
    .await?;
    crate::schedules::publish(watched)
        .await
        .map_err(Error::storage)
}

/// Turn the switch of the bot of `id` to a new Home Chat after a tidy on or
/// off.
pub(crate) async fn set_new_chat(id: String, on: bool) -> crate::delegation::Result<()> {
    let bot = known(id).await?;
    chat::set_after_tidy(&bot, on).map_err(|e| {
        Error::new(
            Code::Refused,
            format!("cannot change {}: {e}", bot.home.display()),
        )
    })
}

/// How the memory of the bot of `id` is tidied.
pub(crate) async fn tidy_state(id: String) -> crate::delegation::Result<tsumugi_protocol::BotTidy> {
    let bot = known(id).await?;
    with_store(&root(), move |store| tidy::read(store, &bot)).await
}

/// What a bot says of itself to a command or an agent.
pub(crate) fn view(bot: &Bot) -> serde_json::Value {
    view_in(bot, &crate::connectors::root())
}

/// [`view`], with the sign-ins kept in `dir`.
fn view_in(bot: &Bot, dir: &Path) -> serde_json::Value {
    let mut view = view_of(bot);
    if !bot.mcp_servers.is_empty() {
        view["mcp_servers"] = bot.mcp_servers.clone().into();
    }
    if !bot.connectors.is_empty() {
        view["connectors"] = bot
            .connectors
            .iter()
            .map(|id| {
                let status = crate::connectors::status(dir, &bot.id, id);
                serde_json::json!({"id": id, "signed_in": status.signed_in})
            })
            .collect();
    }
    if bot.cross_project_read {
        view["cross_project_read"] = true.into();
    }
    view
}

fn view_of(bot: &Bot) -> serde_json::Value {
    serde_json::json!({
        "id": bot.id,
        "project": bot.project,
        "name": bot.name,
        "description": bot.description,
        "role": bot.role,
        "profile": bot.profile,
        "model": bot.model,
        "effort": bot.effort,
        "home": bot.home,
        "soul": bot.soul(),
        "memory": bot.memory(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(home: &Path) -> Bot {
        Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: "Reviews".into(),
            role: None,
            profile: None,
            model: None,
            effort: None,
            connectors: Vec::new(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            home: home.to_path_buf(),
        }
    }

    #[test]
    fn bot_picture_brief_uses_only_identity_purpose_and_hint() {
        let mut bot = bot(Path::new("/private"));
        bot.role = Some("writer".into());
        let brief = drawing::brief(
            &bot,
            "secret\n## Purpose\r\nCheck patches\ncarefully\n## Persona\nsecret",
            "青いロボット",
        );
        for word in [
            "Reviewer",
            "Reviews",
            "writer",
            "Check patches",
            "carefully",
            "青いロボット",
            "no text",
            "no company logos",
        ] {
            assert!(brief.contains(word), "{brief}");
        }
        assert!(!brief.contains("secret") && !brief.contains("/private"));
        assert!(!drawing::brief(&bot, "## Other\nsecret", "").contains("secret"));
    }

    fn record(cwd: &str, started_ms: u64, ended: bool, conversation: Option<&str>) -> Session {
        let mut record = crate::testing::record("Reviewer")
            .cwd(cwd)
            .started_ms(started_ms);
        if ended {
            record = record.ended();
        }
        if let Some(conversation) = conversation {
            record = record.conversation(conversation);
        }
        record.build()
    }

    #[test]
    fn side_chats_keep_the_bot_configuration_without_taking_its_home_chat() {
        use tsumugi_model::{Agent::*, profile::ProfileId};
        let mut bot = bot(Path::new("/home/bot"));
        bot.model = Some("model".into());
        bot.effort = Some("high".into());
        bot.mcp_servers = vec!["server".into()];
        for agent in [Claude, Codex, Antigravity, Cursor, OpenCode, Pi] {
            let profile = ProfileId::builtin(agent);
            let request = side_request(
                &bot,
                agent,
                profile.clone(),
                "soul".into(),
                "idea\nmore".into(),
                vec!["a.png".into()],
            );
            assert_eq!(request.started_as.as_ref(), Some(&bot.id));
            assert_eq!(request.home_chat, None);
            assert_eq!(request.cwd, bot.home);
            assert_eq!(request.profile, Some(profile));
            assert_eq!(request.agent, agent);
            assert_eq!(request.model, bot.model);
            assert_eq!(request.effort, bot.effort);
            assert_eq!(request.mcp_servers, bot.mcp_servers);
            assert_eq!(request.connectors, connectors(&bot));
            assert_eq!(request.images, [PathBuf::from("a.png")]);
            assert_eq!(request.prompt, "idea\nmore");
            assert_eq!(request.name, "Reviewer · idea");
            assert!(!request.show);
            let persona = request.persona.unwrap();
            assert!(persona.starts_with("soul"));
            assert!(
                persona.contains("MEMORY.md") && persona.contains("reset_home_chat_after_turn")
            );
            let mut side = record("/home/bot", 2, false, None);
            side.started_as = request.started_as;
            let home = record("/home/bot", 1, false, None);
            let records = [side.clone(), home.clone()];
            assert!(chat::is_home_chat(&bot, &records, home.id));
            assert!(!chat::is_home_chat(&bot, &records, side.id));
            let working = tsumugi_model::testing::session("side")
                .delegation(side.id)
                .state(tsumugi_model::State::Working)
                .build();
            assert!(tidy::free(&bot, running_chat(&bot, &records), &[working]));
        }
    }

    #[test]
    fn a_new_bot_s_home_holds_a_soul_and_a_memory_and_keeps_them_when_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(&dir.path().join("p1/bots/b1"));
        furnish(&bot).unwrap();
        let soul = std::fs::read_to_string(bot.soul()).unwrap();
        assert!(soul.contains("# Reviewer") && soul.contains("Reviews"));
        assert!(bot.memory().is_file());
        assert!(
            bot.journal().is_dir(),
            "the memory's details have their folders"
        );
        std::fs::write(bot.memory(), "kept").unwrap();
        furnish(&bot).unwrap();
        assert_eq!(std::fs::read_to_string(bot.memory()).unwrap(), "kept");
    }

    #[test]
    fn a_new_bot_with_a_role_starts_from_its_template_s_soul_and_description() {
        let dir = tempfile::tempdir().unwrap();
        let bot = Bot {
            role: Some("reviewer".into()),
            description: bot::described("", Some("reviewer")),
            ..bot(&dir.path().join("p1/bots/b1"))
        };
        furnish(&bot).unwrap();
        let soul = std::fs::read_to_string(bot.soul()).unwrap();
        assert!(soul.contains("# Reviewer") && soul.contains("Review changes before they land"));
        assert!(!soul.contains('<'), "no blank to fill: {soul}");
        assert_eq!(view(&bot)["role"], "reviewer");
        assert!(view(&Bot { role: None, ..bot })["role"].is_null());
    }

    #[test]
    fn a_bot_is_told_its_soul_memory_skills_connectors_projects_then_fellows_in_that_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut bot = bot(&dir.path().join("p1/bots/b1"));
        bot.connectors = vec!["slack".into()];
        bot.cross_project_read = true;
        furnish(&bot).unwrap();
        let release = bot.skills().join("release");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(
            release.join("SKILL.md"),
            "---\nname: release\ndescription: Cuts a release\n---\nSteps",
        )
        .unwrap();
        let fellow = Bot {
            id: "b2".into(),
            name: "Docs".into(),
            ..bot.clone()
        };
        let told = told(&bot, true, Some(true), &[bot.clone(), fellow]);
        let at = |said: &str| {
            told.find(said)
                .unwrap_or_else(|| panic!("{said} in {told}"))
        };
        assert!(
            at("SOUL.md") < at("MEMORY.md")
                && at("MEMORY.md") < at("skills of your own")
                && at("skills of your own") < at("turned on these connectors")
                && at("turned on these connectors") < at("`projects_summary`")
                && at("`projects_summary`") < at("Your fellow bots")
        );
        assert!(!told.contains("turned on these connectors") || told.contains("Slack"));
        assert!(!super::told(&bot, true, None, &[]).contains("connectors"));
        let without = super::told(&bot, true, Some(false), &[]);
        assert!(
            without.contains("tools are not available here"),
            "{without}"
        );
    }

    #[test]
    fn a_bot_is_shown_to_read_every_project_only_while_it_may() {
        let mut bot = bot(Path::new("/home"));
        assert!(view(&bot).get("cross_project_read").is_none());
        bot.cross_project_read = true;
        assert_eq!(view(&bot)["cross_project_read"], true);
    }

    #[test]
    fn a_session_as_a_bot_is_told_its_own_skills_from_its_home() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(&dir.path().join("p1/bots/b1"));
        furnish(&bot).unwrap();
        assert!(
            bot.skills().is_dir(),
            "a new home has an empty skills folder"
        );
        assert!(!told(&bot, true, None, &[]).contains("skills of your own"));
        let release = bot.skills().join("release");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(
            release.join("SKILL.md"),
            "---\nname: release\ndescription: Cuts a release\n---\nSteps",
        )
        .unwrap();
        std::fs::create_dir_all(bot.skills().join("empty")).unwrap();
        std::fs::write(bot.skills().join("stray.md"), "x").unwrap();
        let told = told(&bot, true, None, &[]);
        assert!(told.contains("release: Cuts a release"), "{told}");
        assert!(!told.contains("empty") && !told.contains("stray"));
    }

    #[test]
    fn deleting_a_bot_removes_its_home_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let projects = dir.path();
        let kept = bot(&bot::home(projects, "p1", "b1"));
        furnish(&kept).unwrap();
        let elsewhere = bot(&dir.path().join("elsewhere"));
        furnish(&elsewhere).unwrap();
        remove_home(projects, &elsewhere);
        assert!(elsewhere.home.exists(), "a home elsewhere is not the bot's");
        remove_home(projects, &kept);
        assert!(!kept.home.exists());
        assert!(projects.join("p1/bots").exists());
    }

    #[test]
    fn a_session_as_a_bot_is_told_its_soul_and_memory_as_they_are_now() {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        std::fs::write(bot.soul(), "Be terse.").unwrap();
        std::fs::write(bot.memory(), "Tabs, not spaces.").unwrap();
        let told = told(&bot, true, None, &[]);
        assert!(told.find("Be terse.").unwrap() < told.find("Tabs, not spaces.").unwrap());
    }

    #[test]
    fn a_home_chat_opens_the_one_running_else_resumes_the_last_else_starts() {
        let bot = bot(Path::new("/data/projects/p1/bots/b1"));
        let home = "/data/projects/p1/bots/b1";
        assert_eq!(chat_for(&bot, &[], false), Chat::Start);
        let old = record(home, 1, true, Some("c1"));
        let last = record(home, 2, true, Some("c2"));
        let unsaved = record(home, 3, true, None);
        let elsewhere = record("/src/api", 4, false, Some("c4"));
        let records = [old, last.clone(), unsaved, elsewhere];
        assert_eq!(
            chat_for(&bot, &records, false),
            Chat::Resume(Box::new(last))
        );
        assert_eq!(chat_for(&bot, &records, true), Chat::Start);
        let running = record(home, 5, false, Some("c5"));
        let mut with_running = records.to_vec();
        with_running.push(running.clone());
        assert_eq!(
            chat_for(&bot, &with_running, true),
            Chat::Running(running.id),
            "a running Home Chat is never started beside"
        );
    }

    #[test]
    fn a_bot_s_home_chat_that_runs_or_would_be_resumed_is_told_apart_from_one_set_aside_or_never_held()
     {
        let dir = tempfile::tempdir().unwrap();
        let bot = bot(dir.path());
        let home = dir.path().to_str().unwrap();
        assert!(!carries_chat(&bot, &[]), "no Home Chat yet");
        let unsaved = record(home, 1, true, None);
        assert!(!carries_chat(&bot, &[unsaved]), "no conversation to resume");
        let elsewhere = record("/src/api", 2, true, Some("c2"));
        assert!(!carries_chat(&bot, &[elsewhere]), "not the bot's home");
        let past = record(home, 3, true, Some("c3"));
        assert!(carries_chat(&bot, std::slice::from_ref(&past)), "resumed");
        let running = record(home, 4, false, None);
        assert!(carries_chat(&bot, &[running]), "running");
        chat::put_aside(&bot, std::slice::from_ref(&past)).unwrap();
        assert!(!carries_chat(&bot, &[past]), "set aside by a switch");
    }

    #[test]
    fn an_external_address_requires_the_full_ids_of_a_bot_and_its_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("test.sqlite3")).unwrap();
        store.create_project("project-id", "API", "").unwrap();
        store.create_project("other-id", "Web", "").unwrap();
        store
            .create_bot("bot-id", "project-id", "Reviewer", "", None, None)
            .unwrap();
        assert_eq!(
            addressed(&store, "project-id", "bot-id").unwrap().id,
            "bot-id"
        );
        for (project, bot) in [
            ("API", "bot-id"),
            ("project-id", "bot"),
            ("project-id", "Reviewer"),
            ("other-id", "bot-id"),
        ] {
            assert!(addressed(&store, project, bot).is_err());
        }
    }

    #[test]
    fn the_connectors_of_a_bot_are_listed_with_their_sign_in_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut bot = bot(Path::new("/home"));
        assert!(view_in(&bot, dir.path()).get("connectors").is_none());
        bot.connectors = vec!["slack".into(), "google".into()];
        crate::connectors::set_client(dir.path(), &bot.id, "google", "i", "s").unwrap();
        let listed = view_in(&bot, dir.path());
        assert_eq!(
            listed["connectors"],
            serde_json::json!([
                {"id": "slack", "signed_in": false},
                {"id": "google", "signed_in": false},
            ])
        );
        assert!(
            !listed.to_string().contains("\"s\""),
            "no secret in {listed}"
        );
    }
}
