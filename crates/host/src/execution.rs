//! Launch preparation shared by the window, commands and control service.

use std::path::{Path, PathBuf};

use tsumugi_model::profile::ProfileId;
use tsumugi_model::{
    Agent, AgentPermissions, CustomPermissions, TerminalProgram, TerminalResourceId,
    TerminalSession,
};
use tsumugi_term::{Daemon, Palette, Pane, Size, Spawn};

use tsumugi_agents as agents;

use crate::{delegation::launch::Delegation, sessions, settings::Settings};

/// The size a program starts at, until a window shows it at its own.
pub(crate) const COLS: u16 = 120;
pub(crate) const ROWS: u16 = 40;

pub(crate) fn spawn_may_have_happened(error: &tsumugi_term::Error) -> bool {
    !matches!(
        error,
        tsumugi_term::Error::NotFound(_)
            | tsumugi_term::Error::OpenFolder(_)
            | tsumugi_term::Error::Forwarded(_)
            | tsumugi_term::Error::InputDisabled
    )
}

pub(crate) fn spawn_failure(error: &tsumugi_term::Error) -> String {
    if crate::remote::active() && spawn_may_have_happened(error) {
        format!(
            "terminal startup outcome is unknown; inspect the work before starting again: {error}"
        )
    } else {
        error.to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct StartRequest {
    /// The resolved limits of a supervised launch.
    pub limits: crate::delegation::budget::Limits,
    /// A local issue reserved for this session, linked before its program starts.
    pub local_issue: Option<String>,
    /// The attempt at `local_issue` it is, by its number; none when it
    /// works the issue where it is.
    pub attempt: Option<u32>,
    pub agent: Agent,
    /// The profile it starts from, which has to start `agent`; `agent`'s
    /// default profile when none is named.
    pub profile: Option<ProfileId>,
    pub model: Option<String>,
    /// The reasoning effort it starts at, under the name its agent gives it;
    /// its profile's own when none, and ignored by an agent with no effort
    /// option.
    pub effort: Option<String>,
    pub name: String,
    /// Whether a person gave the name, which the agent then never changes.
    pub name_given: bool,
    pub cwd: PathBuf,
    pub prompt: String,
    pub images: Vec<PathBuf>,
    pub permissions: AgentPermissions,
    /// How the session reaches other sessions; none for a launch Tsumugi
    /// keeps no record of.
    pub delegation: Option<Delegation>,
    /// Codex's own developer instructions, which Tsumugi's are added to.
    pub developer_instructions: Option<String>,
    pub env: Vec<(String, String)>,
    pub started_ms: u64,
    /// The conversation the session continues, by its id; a new one when
    /// none is given.
    pub resume: Option<String>,
    /// Whether it continues a copy of `resume`'s conversation, which stays
    /// as it was, under a code and an id of its own.
    pub fork: bool,
    /// The folder of a profile's own that keeps the conversation it
    /// continues, which it has to run in; none for its agent's own
    /// environment.
    pub home: Option<PathBuf>,
    /// Whether the session that opens it asks that it be shown to the user.
    pub show: bool,
    /// The code it had before, when it is brought back; one is found for a
    /// conversation it resumes, and drawn anew otherwise.
    pub code: Option<tsumugi_model::SessionCode>,
    /// What it is told to be before Tsumugi's own instructions: a bot's
    /// soul and memory. An agent that takes no instructions of a launch's
    /// own reads it at the head of its first prompt.
    pub persona: Option<String>,
    /// Directories it may write though it is kept read-only: a bot's home.
    pub writable: Vec<PathBuf>,
    /// The bot this launch opens a Home Chat for.
    pub home_chat: Option<String>,
    /// The bot ID selected by start_session.
    pub started_as: Option<String>,
    /// The connectors of the bot it starts as, whose servers it is given.
    pub connectors: Option<BotConnectors>,
    /// The ids of the user's MCP servers for selected bots turned on for the
    /// bot it starts as.
    pub mcp_servers: Vec<String>,
    /// Whether it is held to the work machine: it is given no server beside
    /// Tsumugi's own and no credential to reach a remote with.
    pub confined: bool,
}

impl StartRequest {
    pub(crate) fn run_as(&mut self, bot: &tsumugi_model::bot::Bot, persona: String) {
        self.started_as = Some(bot.id.clone());
        self.persona = Some(persona);
        self.connectors = crate::bots::connectors(bot);
        self.mcp_servers = bot.mcp_servers.clone();
        self.writable = vec![bot.home.clone()];
    }
}

/// The connectors turned on for a bot, by id, with the bot's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotConnectors {
    pub bot: String,
    pub ids: Vec<String>,
}

pub use tsumugi_model::ModelSource;

#[derive(Debug)]
pub struct ResolvedLaunch {
    pub agent: Agent,
    pub requested_model: Option<String>,
    /// The launch selection, not an observation of the provider's actual model.
    pub model: Option<String>,
    pub model_source: ModelSource,
    pub effort: Option<String>,
    pub conversation: String,
    pub spawn: Spawn,
}

#[derive(Debug, Clone, Default)]
pub struct TerminalStartRequest {
    pub name_given: bool,
    pub name: String,
    pub cwd: PathBuf,
    pub program: TerminalProgram,
    pub env: Vec<(String, String)>,
    /// The repository review to open after startup.
    pub diff: Option<tsumugi_model::repository::Spot>,
    /// The editor line, on the new side for a review.
    pub line: Option<u32>,
    /// The file to start Neovim on; a shell is started on none.
    pub file: Option<PathBuf>,
    /// The program and its arguments a command terminal runs.
    pub command: Vec<String>,
    /// The session that starts it, by Tsumugi's record of that session.
    pub opener: Option<tsumugi_model::SessionId>,
    /// Whether that session asks that it be shown to the user.
    pub show: bool,
    /// The daemon id of the interrupted terminal it is opened again for.
    pub restored_from: Option<String>,
    /// Whether it floats over the window instead of belonging to a worktree.
    pub floating: bool,
}

pub struct ResolvedTerminalLaunch {
    pub terminal: TerminalSession,
    pub spawn: Spawn,
}

pub fn resolve_terminal(
    settings: &Settings,
    request: TerminalStartRequest,
    login_shell: &str,
) -> ResolvedTerminalLaunch {
    let shell = settings.shell.program(login_shell);
    let resource_id = TerminalResourceId::new();
    let (program, args, env) = match request.program {
        TerminalProgram::Shell => {
            let (program, args) = settings.shell.command_line(login_shell);
            let env = [("SHELL".into(), program.clone())]
                .into_iter()
                .chain(settings.shell.env.clone())
                .collect::<Vec<_>>();
            (program, args, env)
        }
        TerminalProgram::Command => {
            // Through the shell, so the program finds what the user's startup
            // files set, as it would typed into a shell terminal.
            let launch = tsumugi_model::config::Launch {
                command: request.command.clone(),
                via_shell: true,
                env: settings.shell.env.clone(),
                follow_theme: false,
            };
            let (program, args) = launch.command_line("", &[], &shell);
            let (program, args) = crate::kept::kept(program, args);
            let env = [("SHELL".into(), shell.clone())]
                .into_iter()
                .chain(launch.env)
                .collect::<Vec<_>>();
            (program, args, env)
        }
        TerminalProgram::Neovim => {
            let mut file = Vec::from(tsumugi_nvim::startup(
                tsumugi_nvim::Role::Editor,
                settings.neovim.follow_theme,
            ));
            #[cfg(unix)]
            {
                let socket = tsumugi_model::paths::neovim_socket(tsumugi_sys::euid(), resource_id);
                file.extend(["--listen".into(), socket.to_string_lossy().into_owned()]);
            }
            if request.diff.is_some() {
                file.extend([
                    "-c".into(),
                    format!("lua {}", include_str!("../nvim/review.lua")),
                ]);
            }
            if let Some(path) = &request.file {
                if request.diff.is_none()
                    && let Some(line) = request.line
                {
                    file.push(format!("+{}", line.max(1)));
                }
                file.extend(["--".into(), path.to_string_lossy().into_owned()]);
            }
            let (program, args) = settings.neovim.command_line("nvim", &file, &shell);
            (
                program,
                args,
                settings.neovim.env.clone().into_iter().collect(),
            )
        }
    };
    let file = request
        .file
        .filter(|_| request.program == TerminalProgram::Neovim);
    let command = if request.program == TerminalProgram::Command {
        request.command
    } else {
        Vec::new()
    };
    let terminal = TerminalSession {
        resource_id,
        id: 0,
        name: request.name,
        cwd: request.cwd.clone(),
        program: request.program,
        file,
        command,
        state: None,
        opener: request.opener,
        show: request.show,
        exit: None,
        restored_from: request.restored_from,
        name_given: request.name_given,
        floating: request.floating,
    };
    let mut env = env;
    if let Some(spot) = request.diff {
        env.push((
            "TSUMUGI_REVIEW".into(),
            serde_json::to_string(&spot).expect("a repository spot serializes"),
        ));
        if let Some(line) = request.line {
            env.push(("TSUMUGI_REVIEW_LINE".into(), line.to_string()));
        }
    }
    let mut tags = sessions::terminal_tags(&terminal);
    tags.extend(crate::environment::tags());
    ResolvedTerminalLaunch {
        terminal,
        spawn: Spawn {
            program,
            args,
            cwd: request.cwd,
            env: request.env.into_iter().chain(env).collect(),
            tags,
            ..Spawn::default()
        },
    }
}

/// Prepare a private GUI socket directory before either held or CLI startup.
pub fn prepare_terminal(terminal: &TerminalSession) -> Result<(), String> {
    #[cfg(unix)]
    if terminal.program == TerminalProgram::Neovim {
        let socket = tsumugi_model::paths::neovim_socket(tsumugi_sys::euid(), terminal.resource_id);
        tsumugi_term::own_dir(&socket).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = terminal;
    Ok(())
}

pub async fn spawn_headless(
    daemon: &Daemon,
    spawn: Spawn,
    palette: &Palette,
) -> Result<u128, String> {
    spawn_headless_prepared(daemon, spawn, palette, |_| async { Ok(()) })
        .await
        .map_err(|error| spawn_failure(&error))
}

pub async fn spawn_headless_prepared<F>(
    daemon: &Daemon,
    spawn: Spawn,
    palette: &Palette,
    prepare: impl FnOnce(u128) -> F,
) -> tsumugi_term::Result<u128>
where
    F: std::future::Future<Output = tsumugi_term::Result<()>>,
{
    let size = Size::new(
        if spawn.cols == 0 { 120 } else { spawn.cols },
        if spawn.rows == 0 { 40 } else { spawn.rows },
    );
    let presence = Pane::start_unshown(daemon, spawn, size, palette, prepare).await?;
    let id = presence.id();
    crate::presences::keep(presence).await;
    Ok(id)
}

pub fn resolve(
    settings: &Settings,
    request: StartRequest,
    tsumugi_program: &Path,
) -> Result<ResolvedLaunch, String> {
    resolve_with(
        settings,
        request,
        tsumugi_program,
        &crate::mcp_servers::enabled_for,
    )
}

/// [`resolve`], given by `kept` the MCP servers the user keeps for an agent
/// and the ids of those for selected bots that the bot has on.
pub(crate) fn resolve_with(
    settings: &Settings,
    mut request: StartRequest,
    tsumugi_program: &Path,
    kept: &dyn Fn(Agent, &[String]) -> Vec<crate::mcp_servers::ResolvedServer>,
) -> Result<ResolvedLaunch, String> {
    let (mut context, target) = configured(settings, &request)?;
    let effort = if request.delegation.is_some() {
        request.effort.clone()
    } else {
        let catalog = crate::environment::models()
            .lock()
            .expect("the models' lock")
            .view();
        launch_effort(&mut context, &catalog)
    };
    context.tsumugi = tsumugi_program.to_path_buf();
    found(&context)?;
    if request.delegation.is_some()
        && let Some(options) = context.pi_mut()
        && options.tools.iter().any(|tool| !tool.trim().is_empty())
    {
        // Pi leaves an MCP tool its list does not name inactive, so a session
        // given its tools would lose those it reaches other sessions with.
        options.tools.push(crate::delegation::launch::TOOLS.into());
    }
    if let Some(id) = &request.resume
        && request.home != context.home
    {
        // Another login's program does not know the conversation, and would
        // run it under another login if it did.
        return Err(format!(
            "conversation {id} is kept in {}, which profile `{}` does not run in",
            request.home.as_ref().map_or_else(
                || "its agent's own environment".to_string(),
                |home| home.display().to_string()
            ),
            context.profile
        ));
    }
    let adapter = agents::adapter(request.agent);
    // Only the launches of agents that can take a connector's server are
    // given it; the persona told the others they have none.
    let given = request
        .connectors
        .take()
        .filter(|_| !request.confined)
        .filter(|c| !c.ids.is_empty() && tsumugi_model::connector::taken_by(request.agent));
    // A conversation Claude Code never wrote cannot be resumed: it ended
    // before its first prompt was sent. It is started again under its id.
    let unsaved = !request.fork
        && request.agent == Agent::Claude
        && request.resume.as_ref().is_some_and(|id| {
            !tsumugi_agents::claude::places::transcript(
                &context,
                &crate::paths::home(),
                &request.cwd,
                id,
            )
            .exists()
        });
    let forked = match (&request.resume, request.fork) {
        (Some(id), true) => Some(
            adapter
                .fork_args(&context, id)
                .ok_or_else(|| format!("{} cannot fork a conversation", request.agent.label()))?,
        ),
        _ => None,
    };
    let conversation = match &forked {
        Some(fork) => fork.conversation.clone(),
        None => request
            .resume
            .clone()
            .unwrap_or_else(|| adapter.conversation()),
    };
    let state = crate::paths::instance_state();
    let mut args = adapter.integration_args_for(&context, tsumugi_program, &state);
    let servers = if request.confined {
        // Only the servers named on its command line, not the user's own.
        if request.agent == Agent::Claude {
            args.push("--strict-mcp-config".into());
        }
        Vec::new()
    } else {
        kept(request.agent, &request.mcp_servers)
    };
    // Claude Code limits a tool call by its environment, not its launch.
    let longer_calls = request.agent == Agent::Claude
        && (given.is_some() || crate::mcp_servers::launch::longer_calls(&servers));
    if let Some(connectors) = given {
        let (bot, ids) = (&connectors.bot, &connectors.ids);
        let dir = crate::connectors::root();
        args.extend(match request.agent {
            Agent::Codex => crate::connectors::codex_args(tsumugi_program, &dir, bot, ids),
            Agent::OpenCode => crate::connectors::opencode_args(tsumugi_program, &dir, bot, ids),
            // Antigravity's plugin declares the proxies; it takes no flag.
            Agent::Antigravity => Vec::new(),
            _ => crate::connectors::claude_args(
                tsumugi_program,
                &dir,
                bot,
                ids,
                request.delegation.is_some(),
            ),
        });
    }
    // The servers the user keeps: their names are never a connector's or
    // Tsumugi's own, which saving refuses.
    args.extend(crate::mcp_servers::launch::args(
        request.agent,
        tsumugi_program,
        &crate::mcp_servers::root(),
        &servers,
        request.delegation.is_some(),
    ));
    if let Some(delegation) = &request.delegation {
        args.extend(delegation.args(request.agent, tsumugi_program));
        let scratch = crate::scratch::holds(
            &crate::settings::scratch_folder(settings, &crate::paths::home()),
            &request.cwd,
        );
        let mut told = crate::delegation::launch::instructions(
            tsumugi_program,
            scratch,
            settings.delegation.ask_opener,
        );
        told = settings.session_guidance(told);
        if settings.rename_sessions && !request.name_given {
            told = format!(
                "{told}\n\n{}",
                crate::delegation::launch::naming(&request.name)
            );
        }
        let instructions = match (&request.developer_instructions, request.agent) {
            (Some(base), Agent::Codex) => format!("{base}\n\n{told}"),
            _ => told,
        };
        let instructions = match &request.persona {
            Some(persona) => format!("{persona}\n\n{instructions}"),
            None => instructions,
        };
        let given = adapter.instruction_args(&instructions, &state);
        if given.is_empty() {
            request.prompt = with_persona(request.persona.as_deref(), &request.prompt);
        }
        args.extend(given);
    } else {
        request.prompt = with_persona(request.persona.as_deref(), &request.prompt);
    }
    match &request.resume {
        Some(_) if forked.is_some() => args.extend(forked.iter().flat_map(|f| f.args.clone())),
        Some(_) if unsaved => {
            args.extend(adapter.start_args(&context, &request.name, &conversation, &request.prompt))
        }
        Some(id) => {
            args.extend(adapter.resume_args(&context, id).ok_or_else(|| {
                format!("{} cannot resume a conversation", request.agent.label())
            })?);
            if request.agent == Agent::Claude && !request.prompt.is_empty() {
                args.extend(["--".into(), request.prompt.clone()]);
            }
        }
        None => {
            args.extend(adapter.image_args(&request.images));
            args.extend(adapter.start_args(
                &context,
                &request.name,
                &conversation,
                &adapter.image_prompt(&request.prompt, &request.images),
            ));
        }
    }
    let (program, args, mut env) = agents::launch_in(&context, args, request.env);
    // Pi takes no flag for a server: its extension registers the ones named.
    if request.agent == Agent::Pi
        && let Some((name, value)) =
            crate::mcp_servers::launch::pi_env(&crate::mcp_servers::root(), &servers)
    {
        env.retain(|(set, _)| *set != name);
        env.push((name, value));
    }
    if longer_calls {
        // The user's own limit, if they set one, stands.
        let (name, value) = crate::connectors::claude_env();
        if !env.iter().any(|(set, _)| *set == name) {
            env.push((name, value));
        }
    }
    if let Some(delegation) = &request.delegation {
        env.retain(|(name, _)| !crate::env::reserved_delegation(name));
        env.extend(delegation.environment());
    }
    if request.confined {
        env.retain(|(name, _)| !crate::triggers::CONFINED.iter().any(|(set, _)| set == name));
        env.extend(crate::triggers::confined_env());
    }
    env.retain(|(name, _)| name != crate::environment::ENV);
    if let Some(context) = crate::environment::current() {
        env.push((crate::environment::ENV.into(), context.id.clone()));
    }
    let started_ms = if request.started_ms == 0 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| format!("cannot determine the session start time: {error}"))?
            .as_millis() as u64
    } else {
        request.started_ms
    };
    let mut tags = sessions::agent_tags(
        request.agent,
        &request.name,
        &request.cwd,
        &conversation,
        &request.permissions,
        started_ms,
    );
    tags.extend(sessions::profile_tags(
        &context.profile,
        context.home.as_deref(),
    ));
    if let Some(level) = &effort {
        tags.extend(sessions::effort_tags(level));
    }
    if let Some(bot) = &request.home_chat {
        tags.extend(sessions::home_chat_tags(bot));
    }
    if let Some(bot) = &request.started_as {
        tags.extend(sessions::started_as_tags(bot));
    }
    tags.extend(sessions::editor_tags(&env));
    tags.extend(crate::environment::tags());
    if let Some(delegation) = &request.delegation {
        tags.extend(delegation.tags());
    }
    Ok(ResolvedLaunch {
        agent: request.agent,
        requested_model: request.model,
        model: target.model,
        model_source: target.model_source,
        effort,
        conversation,
        spawn: Spawn {
            program,
            args,
            env,
            cwd: request.cwd,
            tags,
            ..Spawn::default()
        },
    })
}

/// Why a command agent cannot start: its profile names no command, or the
/// program is not found where it is started. Other agents are not asked.
fn found(context: &tsumugi_agents::AgentContext) -> Result<(), String> {
    if context.agent() != Agent::Generic {
        return Ok(());
    }
    let Some(program) = tsumugi_agents::generic::program(context) else {
        return Err(format!(
            "profile `{}` starts a command agent and names no command: set `launch.command` in the profile",
            context.profile
        ));
    };
    let path = std::env::var_os("PATH");
    if tsumugi_agents::generic::standing(context, path.as_deref())
        == tsumugi_model::profile::LoginStanding::Missing
    {
        let homepage = tsumugi_model::catalog::entry_of(context.profile.as_str())
            .map(|entry| entry.homepage)
            .filter(|homepage| !homepage.is_empty())
            .map(|homepage| format!(" (see {homepage})"))
            .unwrap_or_default();
        return Err(format!(
            "`{program}`, which profile `{}` starts, is not found on this machine's PATH: install it{homepage}, or give its full path in `launch.command`",
            context.profile
        ));
    }
    Ok(())
}

/// `prompt` led by `persona`, for an agent that takes no instructions of a
/// launch's own: what it is to be is then the first thing it reads.
fn with_persona(persona: Option<&str>, prompt: &str) -> String {
    match persona {
        Some(persona) if prompt.is_empty() => persona.to_owned(),
        Some(persona) => format!("{persona}\n\n{prompt}"),
        None => prompt.to_owned(),
    }
}

pub(crate) fn launch_effort(
    context: &mut tsumugi_agents::AgentContext,
    catalog: &[tsumugi_model::ProfileModels],
) -> Option<String> {
    let agent = context.agent();
    let model = context.options.model();
    if let Some(fixed) = tsumugi_model::fixed_effort(agent, model) {
        return Some(fixed.into());
    }
    let model = model.to_owned();
    let effort = context.options.effort_mut()?;
    let level = effort.trim();
    // Before the catalog arrives, as when sessions are restored at startup, a
    // level only the provider lists must not be dropped.
    let refused = catalog.iter().any(|entry| {
        entry.profile == context.profile && entry.agent == agent && entry.home == context.home
    }) && tsumugi_model::effort_refused(catalog, &context.profile, &model, level);
    if level.is_empty() || refused {
        effort.clear();
        return None;
    }
    *effort = level.to_owned();
    Some(effort.clone())
}

fn configured(
    settings: &Settings,
    request: &StartRequest,
) -> Result<(tsumugi_agents::AgentContext, tsumugi_model::TargetSelection), String> {
    let mut context =
        crate::programs::starting(settings, Some(request.agent), request.profile.as_ref())?;
    match (&request.permissions, request.agent) {
        (AgentPermissions::Default, _) => {}
        (AgentPermissions::ReadOnly, Agent::Codex) => {
            if let Some(options) = context.codex_mut() {
                options.sandbox_mode = "read-only".into();
            }
        }
        (AgentPermissions::ReadOnly, Agent::Pi) => {
            if let Some(options) = context.pi_mut() {
                options.tools = tsumugi_agents::pi::READ_ONLY_TOOLS
                    .map(String::from)
                    .to_vec();
            }
        }
        (AgentPermissions::ReadOnly, Agent::OpenCode) => {
            tsumugi_agents::opencode::read_only(&mut context);
        }
        (AgentPermissions::ReadOnly, Agent::Cursor) => {
            tsumugi_agents::cursor::read_only(&mut context);
        }
        (AgentPermissions::ReadOnly, Agent::Antigravity) => {
            tsumugi_agents::antigravity::read_only(&mut context);
        }
        (AgentPermissions::ReadOnly, Agent::Generic) => {
            return Err(
                "a command agent cannot be kept read-only: Tsumugi knows nothing of what its program can do"
                    .into(),
            );
        }
        (AgentPermissions::ReadOnly, Agent::Claude) => {
            let env: Vec<_> = context
                .launch
                .env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .chain(request.env.iter().cloned())
                .collect();
            let missing = tsumugi_agents::claude::ReadOnly::missing(&request.cwd, &env);
            if !missing.is_empty() {
                let names = missing.join(" and ");
                return Err(format!(
                    "a read-only Claude Code session runs its shell in Claude Code's sandbox, which needs {names} on this machine's PATH: install {names}"
                ));
            }
            if let Some(options) = context.claude_mut() {
                options.read_only = Some(
                    tsumugi_agents::claude::ReadOnly::for_dir(&request.cwd)
                        .protected()
                        .to_vec(),
                );
                options.writable = request.writable.clone();
            }
        }
        (AgentPermissions::Custom(profile), agent) => match (profile.as_ref(), agent) {
            (
                CustomPermissions::Claude {
                    permission_mode,
                    disallowed_tools,
                },
                Agent::Claude,
            ) => {
                if let Some(options) = context.claude_mut() {
                    options.permission_mode = permission_mode.clone();
                    options.disallowed_tools = disallowed_tools.clone();
                }
            }
            (
                CustomPermissions::Codex {
                    approval_policy,
                    sandbox_mode,
                },
                Agent::Codex,
            ) => {
                if let Some(options) = context.codex_mut() {
                    options.approval_policy = approval_policy.clone();
                    options.sandbox_mode = sandbox_mode.clone();
                }
            }
            (CustomPermissions::Pi { tools }, Agent::Pi) => {
                if let Some(options) = context.pi_mut() {
                    options.tools = tools.clone();
                }
            }
            (
                CustomPermissions::OpenCode {
                    primary,
                    permissions,
                    auto,
                },
                Agent::OpenCode,
            ) => {
                if let Some(options) = context.opencode_mut() {
                    options.agent = primary.clone();
                    options.permissions = permissions.clone();
                    options.auto = *auto;
                }
            }
            (CustomPermissions::Cursor { mode, sandbox }, Agent::Cursor) => {
                if let Some(options) = context.cursor_mut() {
                    options.mode = mode.clone();
                    options.sandbox = sandbox.clone();
                }
            }
            (CustomPermissions::Antigravity { mode, sandbox }, Agent::Antigravity) => {
                if let Some(options) = context.antigravity_mut() {
                    options.mode = mode.clone();
                    options.sandbox = *sandbox;
                }
            }
            _ => return Err("custom permissions belong to another agent".into()),
        },
    }
    let model = context.options.model_mut();
    let source = match &request.model {
        Some(given) => {
            if given.trim().is_empty() {
                return Err("the model is empty".into());
            }
            *model = given.trim().to_string();
            ModelSource::Explicit
        }
        None if model.trim().is_empty() => ModelSource::AgentDefault,
        None => ModelSource::Settings,
    };
    let model = (!model.trim().is_empty()).then(|| model.trim().to_string());
    if let Some(effort) = context.options.effort_mut() {
        let given = request.effort.as_deref().unwrap_or_default().trim();
        // Registration pins the launch choice, including a rejected profile default.
        if request.delegation.is_some() || !given.is_empty() {
            *effort = given.to_owned();
        }
    }
    let target = tsumugi_model::TargetSelection {
        agent: request.agent,
        requested_model: request.model.clone(),
        model,
        model_source: source,
        permissions: request.permissions.clone(),
    };
    Ok((context, target))
}

pub fn select_target(
    settings: &Settings,
    agent: Agent,
    model: Option<String>,
    permissions: AgentPermissions,
) -> Result<tsumugi_model::TargetSelection, String> {
    configured(
        settings,
        &StartRequest {
            agent,
            model,
            permissions,
            ..Default::default()
        },
    )
    .map(|(_, target)| target)
}

pub use tsumugi_agents::{DeliveryFailure, DeliveryFuture};

/// Submit to a native queue without touching the TUI's input buffer.
pub fn deliver(
    context: tsumugi_agents::AgentContext,
    cwd: PathBuf,
    conversation: String,
    envelope: String,
) -> DeliveryFuture {
    agents::adapter(context.agent()).deliver(context, cwd, conversation, envelope)
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_agent_without_instructions_of_a_launch_reads_its_persona_first_in_its_prompt() {
        assert_eq!(super::with_persona(None, "Fix it"), "Fix it");
        assert_eq!(super::with_persona(Some("You are R."), ""), "You are R.");
        assert_eq!(
            super::with_persona(Some("You are R."), "Fix it"),
            "You are R.\n\nFix it"
        );
    }

    use super::*;

    #[test]
    fn the_launch_effort_respects_the_profile_and_model() {
        let mut settings = Settings::default();
        *settings
            .profile_of_mut(Agent::Claude)
            .options
            .effort_mut()
            .unwrap() = "medium".into();
        let request = StartRequest {
            agent: Agent::Claude,
            ..Default::default()
        };
        let (mut context, _) = configured(&settings, &request).unwrap();
        assert_eq!(launch_effort(&mut context, &[]).as_deref(), Some("medium"));
        let catalog = [tsumugi_model::ProfileModels {
            profile: context.profile.clone(),
            agent: Agent::Claude,
            home: None,
            default: true,
            models: Some(vec![tsumugi_model::ProviderModel {
                id: "default".into(),
                ..Default::default()
            }]),
        }];
        assert_eq!(launch_effort(&mut context, &catalog), None);
        assert_eq!(context.options.effort_mut().unwrap(), "");
        let mut custom = catalog;
        custom[0].models.as_mut().unwrap()[0]
            .efforts
            .push("ultra".into());
        *context.options.effort_mut().unwrap() = "ultra".into();
        assert_eq!(
            launch_effort(&mut context, &custom).as_deref(),
            Some("ultra")
        );
        for unanswered in [None, Some(Vec::new())] {
            custom[0].models = unanswered;
            assert_eq!(
                launch_effort(&mut context, &custom).as_deref(),
                Some("ultra"),
                "a model not described yet keeps the level it was given"
            );
        }
        assert_eq!(launch_effort(&mut context, &[]).as_deref(), Some("ultra"));
        let fixed = StartRequest {
            agent: Agent::Antigravity,
            model: Some("gemini-high".into()),
            effort: Some("low".into()),
            ..Default::default()
        };
        let (mut context, _) = configured(&settings, &fixed).unwrap();
        assert_eq!(launch_effort(&mut context, &[]).as_deref(), Some("high"));
    }

    #[test]
    fn an_effort_replaces_the_one_the_profile_has_under_the_agent_s_own_name() {
        let settings = Settings::default();
        let effort = |agent: Agent, given: Option<&str>| {
            let request = StartRequest {
                agent,
                effort: given.map(Into::into),
                ..Default::default()
            };
            let (mut context, _) = configured(&settings, &request).unwrap();
            context.options.effort_mut().map(|e| e.clone())
        };
        for agent in [Agent::Claude, Agent::Codex, Agent::Pi, Agent::Antigravity] {
            assert_eq!(
                effort(agent, Some(" high ")),
                Some("high".into()),
                "{agent:?}"
            );
            assert_eq!(effort(agent, None), Some(String::new()), "{agent:?}");
        }
        // An agent with no effort option of its own starts all the same.
        for agent in [Agent::OpenCode, Agent::Cursor, Agent::Generic] {
            assert_eq!(effort(agent, Some("high")), None, "{agent:?}");
        }
    }

    #[test]
    fn stopping_a_failed_start_does_not_prove_its_expired_gate_never_ran_the_program() {
        use tsumugi_term::Error;
        assert!(!spawn_may_have_happened(&Error::NotFound("missing".into())));
        assert!(!spawn_may_have_happened(&Error::InputDisabled));
        assert!(spawn_may_have_happened(&Error::Io(std::io::Error::other(
            "lost reply"
        ))));
        assert!(spawn_may_have_happened(&Error::PreparationAborted {
            session: 7,
            reason: "recording failed after the gate expired".into()
        }));
    }
}
