//! What the host carries out for a window that takes a while: ending a
//! session or a terminal, killing one of its processes, naming a session
//! anew, letting a held program go. Each is
//! carried out on its own, and the window that asked is told how it went.

use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;
use tsumugi_model::{Agent, Process, Session};
use tsumugi_protocol::{Answer, Event, Request, Told, Typing};

use crate::processes::Target;
use crate::sessions::{self, id_of};
use crate::watch::Watched;
use crate::work::WindowId;

/// Carry out each request `jobs` brings, for as long as the host lives.
pub(crate) async fn run(watched: Watched, mut jobs: UnboundedReceiver<(WindowId, Request)>) {
    while let Some((window, job)) = jobs.recv().await {
        let watched = watched.clone();
        crate::environment::spawn(async move {
            let _ = apply(&watched, window, job).await;
        });
    }
}

pub(crate) async fn apply(watched: &Watched, window: WindowId, mut job: Request) -> Answer {
    if let Request::RenameTerminal { id, name } = job {
        let result = rename_terminal(watched, id, name).await;
        return match result {
            Ok(()) => Answer::Done,
            Err(text) => {
                watched.tell(window, failure(text.clone()));
                if crate::remote::active() {
                    Answer::Unconfirmed { text }
                } else {
                    Answer::Failed { text }
                }
            }
        };
    }
    if let Request::SetTerminalFloating { id, floating } = job {
        return move_shell(watched, id, floating).await;
    }
    let target = match authorize(&mut job).await {
        Ok(target) => target,
        Err(text) => {
            if matches!(job, Request::EndIdleShell { .. }) {
                watched.tell(window, failure(text.clone()));
                watched.read_again();
            }
            return Answer::Failed { text };
        }
    };
    let uncertain_error = crate::remote::active()
        && matches!(
            &job,
            Request::Stop { .. }
                | Request::Rename { .. }
                | Request::EndIdleShell { .. }
                | Request::EndTerminal { .. }
        );
    let result = match job {
        Request::Stop { session } => stop(watched, window, *session).await,
        Request::Kill { process, .. } => match target {
            Some(target) => kill(watched, window, target, process).await,
            None => Err("the session no longer exists".into()),
        },
        Request::Rename {
            id,
            name,
            was,
            agent,
        } => rename(watched, window, id, name, was, agent).await,
        Request::HandBackName { id } => hand_back_name(id).await,
        Request::Release { id } => {
            crate::held::release(id).await;
            Ok(())
        }
        Request::EndIdleShell { id } | Request::EndTerminal { id } => {
            end_terminal(watched, id).await
        }
        Request::KeepWorkspace { dir, project } => {
            keep_workspace(watched, window, dir, project).await
        }
        Request::DropWorkspace {
            root,
            project: Some(project),
        } => leave_project(watched, window, root, project).await,
        Request::DropWorkspace {
            root,
            project: None,
        } => drop_workspace(watched, window, root).await,
        _ => Err("unsupported mutation request".into()),
    };
    match result {
        Ok(()) => Answer::Done,
        Err(text) if uncertain_error => Answer::Unconfirmed { text },
        Err(text) => Answer::Failed { text },
    }
}

pub(crate) async fn rename_terminal(
    watched: &Watched,
    id: u128,
    name: Option<String>,
) -> Result<(), String> {
    use tsumugi_term::tags;
    // Serialize the read and both writes when two windows edit one terminal.
    static NAMES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = NAMES.lock().await;
    let daemon = crate::daemon::daemon();
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let actual = listed
        .iter()
        .find(|s| s.id == id)
        .ok_or("the terminal no longer exists")?;
    if !matches!(sessions::read(actual), Some(sessions::Kept::Terminal(_))) {
        return Err("the target is not a terminal in this environment".into());
    }
    let name = name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned);
    let mut remove = tags::holding(&actual.tags, sessions::NAME_GIVEN);
    let mut add = Vec::new();
    if let Some(name) = &name {
        remove.extend(tags::holding(&actual.tags, sessions::NAME));
        add.extend(tags::tagged(sessions::NAME, name));
        add.extend(tags::tagged(sessions::NAME_GIVEN, "1"));
    }
    remove.retain(|tag| !add.contains(tag));
    add.retain(|tag| !actual.tags.contains(tag));
    if !add.is_empty() || !remove.is_empty() {
        daemon
            .tag(id, add, remove)
            .await
            .map_err(|e| e.to_string())?;
    }
    let saved = crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        store.set_terminal_name(id, name.as_deref())
    })
    .await;
    watched.relist();
    saved.map_err(|e| format!("Terminal renamed but its name could not be saved: {e}"))
}

pub(crate) async fn move_shell(watched: &Watched, id: u128, floating: bool) -> Answer {
    // Two windows can move the same shell. Keep the writes in the same order.
    static MOVES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = MOVES.lock().await;
    let mut job = Request::SetTerminalFloating { id, floating };
    if let Err(text) = authorize(&mut job).await {
        return Answer::Failed { text };
    }
    let tag = tsumugi_term::tags::tagged(sessions::FLOATING, "1");
    let (add, remove) = if floating {
        (tag, vec![])
    } else {
        (vec![], tag)
    };
    if let Err(error) = crate::daemon::daemon().tag(id, add, remove).await {
        let text = error.to_string();
        return if crate::remote::active() {
            Answer::Unconfirmed { text }
        } else {
            Answer::Failed { text }
        };
    }
    let saved = crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        store.set_terminal_floating(id, floating)
    })
    .await;
    watched.relist();
    match saved {
        Ok(()) => Answer::Done,
        Err(error) => Answer::Unconfirmed {
            text: format!("Shell moved but its placement could not be saved: {error}"),
        },
    }
}

/// Whether `job` may be carried out on what the daemon holds now, with what
/// the process of a kill has to work for.
async fn authorize(job: &mut Request) -> Result<Option<Target>, String> {
    // No program runs for it, so the terminal host holds nothing to check.
    if matches!(job, Request::Stop { session } if session.rest.is_some()) {
        return Ok(None);
    }
    let id = match job {
        Request::Stop { session } | Request::Kill { session, .. } => {
            id_of(&session.id).ok_or("invalid session ID")?
        }
        Request::Rename { id, .. } | Request::HandBackName { id } => {
            id_of(id).ok_or("invalid session ID")?
        }
        Request::Release { id }
        | Request::EndIdleShell { id }
        | Request::EndTerminal { id }
        | Request::SetTerminalFloating { id, .. } => *id,
        _ => return Ok(None),
    };
    let listed = crate::daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let Some(actual) = listed.iter().find(|session| session.id == id) else {
        return if matches!(job, Request::Release { .. } | Request::EndTerminal { .. }) {
            Ok(None)
        } else {
            Err("the session no longer exists".into())
        };
    };
    if !crate::environment::owns(&actual.tags) {
        return Err("the session belongs to another working environment".into());
    }
    match job {
        Request::EndIdleShell { .. } | Request::SetTerminalFloating { .. } => {
            let Some(sessions::Kept::Terminal(terminal)) = sessions::read(actual) else {
                return Err("the target is not a terminal".into());
            };
            if terminal.program != tsumugi_model::TerminalProgram::Shell {
                return Err("the target is not a shell".into());
            }
            if matches!(job, Request::SetTerminalFloating { .. }) {
                return Ok(None);
            }
            // The user may have started a command since the last periodic sample.
            let target = Target::from(&terminal);
            let idle =
                crate::environment::spawn_blocking(move || crate::processes::idle_now(&target))
                    .await
                    .map_err(|e| e.to_string())?;
            if !idle {
                return Err("Cannot verify that the shell is idle. It was left running.".into());
            }
            Ok(None)
        }
        Request::Stop { session } => {
            let Some(sessions::Kept::Agent(actual)) = sessions::read(actual) else {
                return Err("the target is not an agent session".into());
            };
            **session = actual;
            Ok(None)
        }
        Request::Kill { .. } => match sessions::read(actual) {
            Some(sessions::Kept::Agent(session)) => Ok(Some((&session).into())),
            Some(sessions::Kept::Terminal(terminal)) => Ok(Some((&terminal).into())),
            None => Err("the target is neither a session nor a terminal".into()),
        },
        _ => Ok(None),
    }
}

/// Ask each Neovim `quits` brings to quit, for as long as the host lives.
/// One that refuses, holding an unsaved change, runs on; one that quits is
/// listed no more once the sessions are next listed.
pub(crate) async fn quit(mut quits: UnboundedReceiver<u128>) {
    while let Some(id) = quits.recv().await {
        crate::environment::spawn(async move {
            // One that ended already has nothing to lose.
            let _ = crate::terminals::quit_neovim(&crate::daemon::daemon(), id).await;
        });
    }
}

/// End `asked`; its agent keeps its conversation.
async fn stop(watched: &Watched, window: WindowId, asked: Session) -> Result<(), String> {
    let Some(id) = id_of(&asked.id) else {
        return Err("invalid session ID".into());
    };
    if asked.rest.is_some() {
        return put_away(watched, window, &asked).await;
    }
    let result = match crate::daemon::daemon().end(id).await {
        Ok(()) => {
            watched.tell(window, notice(format!("ended {}", asked.name)));
            if let Some(record) = asked.delegation {
                let root = crate::delegation::app::root();
                if let Err(error) = crate::delegation::app::ended(&root, record).await {
                    watched.tell(
                        window,
                        failure(format!(
                            "ended {}, but cannot record its exit: {error}",
                            asked.name
                        )),
                    );
                }
            }
            Ok(())
        }
        Err(e) => {
            watched.tell(window, failure(format!("cannot end {}: {e}", asked.name)));
            Err(e.to_string())
        }
    };
    watched.relist();
    result
}

/// End a session whose program exited, which the terminal host holds no
/// more: list it no more; its agent keeps its conversation.
async fn put_away(watched: &Watched, window: WindowId, asked: &Session) -> Result<(), String> {
    let result = match asked.delegation {
        Some(record) => crate::delegation::app::let_go(&crate::delegation::app::root(), record)
            .await
            .map_err(|error| error.to_string()),
        None => Ok(()),
    };
    match &result {
        Ok(()) => watched.tell(window, notice(format!("ended {}", asked.name))),
        Err(error) => watched.tell(
            window,
            failure(format!("cannot end {}: {error}", asked.name)),
        ),
    }
    watched.relist();
    result
}

/// End the terminal `id`, and list it no more.
async fn end_terminal(watched: &Watched, id: u128) -> Result<(), String> {
    let daemon = crate::daemon::daemon();
    if let Err(error) = daemon.end(id).await {
        // A terminal confirmed absent is ended already. A lost RPC answer
        // alone cannot confirm that the program stopped.
        let absent = daemon
            .sessions()
            .await
            .is_ok_and(|sessions| sessions.iter().all(|session| session.id != id));
        if !absent {
            return Err(error.to_string());
        }
    }
    watched.terminal_closed(id);
    Ok(())
}

/// Keep the workspace holding `dir` in the tree: its repository's when git
/// holds it, the scratch folder's for one below it, or else the directory.
async fn keep_workspace(
    watched: &Watched,
    window: WindowId,
    dir: PathBuf,
    project: Option<String>,
) -> Result<(), String> {
    if !dir.is_dir() {
        let text = format!("{} is not a directory", dir.display());
        watched.tell(window, failure(text.clone()));
        return Err(text);
    }
    let root = crate::workspaces::root_of(&dir).await;
    let state = crate::paths::instance_state();
    let kept =
        crate::environment::spawn_blocking(move || crate::workspaces::keep(&state, [root])).await;
    let result = kept.map_err(|e| e.to_string()).and_then(|kept| kept);
    if let Err(error) = &result {
        watched.tell(window, failure(format!("cannot add to the tree: {error}")));
    }
    // What the project refuses, a directory outside git among it, stays in
    // the tree under Personal.
    if result.is_ok()
        && let Some(project) = project
        && let Err(error) =
            crate::projects::add_repository(watched, project, &dir, None, None).await
    {
        watched.tell(
            window,
            failure(format!("Added to Personal: {}", error.message)),
        );
    }
    watched.relist();
    result.map(|_| ())
}

/// Keep the workspace `root` in the tree no more.
async fn drop_workspace(watched: &Watched, window: WindowId, root: PathBuf) -> Result<(), String> {
    let state = crate::paths::instance_state();
    let forgot =
        crate::environment::spawn_blocking(move || crate::workspaces::forget(&state, &root)).await;
    let result = forgot.map_err(|e| e.to_string()).and_then(|forgot| forgot);
    if let Err(error) = &result {
        watched.tell(
            window,
            failure(format!("cannot remove from the tree: {error}")),
        );
    }
    watched.relist();
    result.map(|_| ())
}

/// Take the repository at `root` out of `project`, leaving it in the tree.
async fn leave_project(
    watched: &Watched,
    window: WindowId,
    root: PathBuf,
    project: String,
) -> Result<(), String> {
    let result = crate::projects::change(watched, project, move |store, id| {
        let project = store.project(id)?;
        let Some(member) = project.repositories.iter().find(|m| m.path == root) else {
            return Ok(project);
        };
        store.remove_project_repository(id, &member.alias.clone())
    })
    .await
    .map(|_| ())
    .map_err(|error| error.message);
    if let Err(error) = &result {
        watched.tell(
            window,
            failure(format!("cannot take it out of the project: {error}")),
        );
    }
    watched.relist();
    result
}

/// Kill `process`, which works for `target`.
async fn kill(
    watched: &Watched,
    window: WindowId,
    target: Target,
    process: Process,
) -> Result<(), String> {
    let pid = process.pid;
    let killed =
        crate::environment::spawn_blocking(move || crate::processes::kill(&target, &process)).await;
    let result = killed.map_err(|e| e.to_string()).and_then(|result| result);
    watched.tell(
        window,
        notice(match &result {
            Ok(()) => format!("Killed process {pid}"),
            Err(e) => e.clone(),
        }),
    );
    watched.read_again();
    result
}

/// Name the session `id` anew: in its tags, which the tree shows, and to
/// its agent with its own command, so its interface says the same.
async fn rename(
    watched: &Watched,
    window: WindowId,
    id: String,
    name: String,
    was: String,
    agent: Agent,
) -> Result<(), String> {
    let Some(terminal) = id_of(&id) else {
        return Err("invalid session ID".into());
    };
    let daemon = crate::daemon::daemon();
    let held = daemon
        .sessions()
        .await
        .ok()
        .and_then(|all| all.into_iter().find(|s| s.id == terminal))
        .map(|s| tsumugi_term::tags::holding(&s.tags, sessions::NAME))
        .unwrap_or_default();
    let named = tsumugi_term::tags::tagged(sessions::NAME, &name);
    if let Err(e) = daemon.tag(terminal, named, held).await {
        watched.tell(window, failure(format!("cannot rename {was}: {e}")));
        return Err(e.to_string());
    }
    let given = name.clone();
    let kept = crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        store.rename_terminal(terminal, &given, true)
    })
    .await;
    if let Err(e) = kept {
        tracing::warn!(%name, %was, error = %e, "cannot keep a terminal's name");
    }
    watched.relist();
    if let Some(command) = tsumugi_agents::adapter(agent).rename_command(&name) {
        // Its Enter would answer a dialog, not name the conversation.
        let screen = daemon.visible(terminal).await.map_err(|e| e.to_string());
        if !screen.is_ok_and(|screen| takes_command(agent, &screen)) {
            watched.tell(
                window,
                notice(format!(
                    "Renamed {was} in Tsumugi only: its agent is asking something"
                )),
            );
            return Ok(());
        }
        if crate::remote::active() {
            return crate::asks::type_prompt(terminal, &typing_of(command)).await;
        }
        watched.tell(
            window,
            Event::Type {
                session: id,
                typing: typing_of(command),
            },
        );
    }
    Ok(())
}

/// Whether a command typed on `screen` reaches the agent's input.
fn takes_command(agent: Agent, screen: &[String]) -> bool {
    !tsumugi_agents::adapter(agent).dialog_open(screen)
}

/// Let the agent of the session `id` name it again. Its name stays as it is
/// until the agent gives another, so the tree has nothing new to show.
async fn hand_back_name(id: String) -> Result<(), String> {
    let terminal = id_of(&id).ok_or("invalid session ID")?;
    crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
        store.hand_back_name_of_terminal(terminal)
    })
    .await
    .map_err(|e| e.to_string())
}

/// How long a program is left after the command before Enter.
const SETTLE: Duration = Duration::from_millis(40);

/// The steps that run `command` in a session's input.
fn typing_of(command: String) -> Vec<Typing> {
    vec![
        Typing::Paste { text: command },
        Typing::Pause {
            ms: SETTLE.as_millis() as u64,
        },
        Typing::Key {
            name: "Enter".into(),
        },
    ]
}

fn notice(text: String) -> Event {
    Event::Told(Told::Notice { text })
}

fn failure(text: String) -> Event {
    Event::Told(Told::Failure { text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_is_not_typed_into_a_dialog() {
        let screen = |name: &str| -> Vec<String> {
            let path = format!(
                "{}/../agents/tests/screens/{name}.txt",
                env!("CARGO_MANIFEST_DIR")
            );
            let text = std::fs::read_to_string(path).unwrap();
            text.lines().map(str::to_owned).collect()
        };
        assert!(!takes_command(Agent::Claude, &screen("model")));
        assert!(takes_command(Agent::Claude, &screen("input")));
    }

    #[test]
    fn a_command_is_pasted_and_entered_after_a_moment() {
        assert_eq!(
            typing_of("/rename fixer".into()),
            [
                Typing::Paste {
                    text: "/rename fixer".into()
                },
                Typing::Pause { ms: 40 },
                Typing::Key {
                    name: "Enter".into()
                },
            ]
        );
    }
}
