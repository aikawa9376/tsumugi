//! Bringing back the sessions and terminals a terminal host took with it:
//! telling them from those that ended, and what bringing a chosen few back
//! starts or refuses.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tsumugi_model::{BroughtBack, Interrupted, InterruptedKind, SessionId};

use crate::delegation::app::with_store;
use crate::delegation::{Session, store::KeptTerminal};

/// How a session or terminal Tsumugi keeps a record of stands, by what the
/// terminal host lists now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// The terminal host holds it still.
    Runs,
    /// Its program exited, or it was let go, in the terminal host it ran in.
    Ended,
    /// The terminal host it ran in is gone, and took it along.
    Interrupted,
    /// Which terminal host runs now cannot be told, so neither can its fate.
    Unknown,
}

/// The fate of what ran in the terminal host `ran_in` names, listed as
/// `listed` says (whether its program exited, none when it is not listed),
/// while the terminal host `now` names runs. One recorded before terminal
/// hosts were told apart ran in none, and ended when it is gone.
pub fn fate(listed: Option<bool>, ran_in: Option<&str>, now: Option<&str>) -> Fate {
    match (listed, ran_in, now) {
        (Some(false), ..) => Fate::Runs,
        (Some(true), ..) | (None, None, _) => Fate::Ended,
        (None, Some(_), None) => Fate::Unknown,
        (None, Some(ran_in), Some(now)) if ran_in == now => Fate::Ended,
        (None, Some(_), Some(_)) => Fate::Interrupted,
    }
}

/// `told`, given whether the terminal host now running drains toward its
/// stop, none when that cannot be told. What ends while it drains, it takes
/// down itself, so that waits for the terminal host after it to be told
/// interrupted rather than ended.
pub fn settled(told: Fate, draining: Option<bool>) -> Fate {
    match (told, draining) {
        (Fate::Ended, Some(false)) => Fate::Ended,
        (Fate::Ended, _) => Fate::Unknown,
        (told, _) => told,
    }
}

// A tidy belongs to its running record. A replacement would have a new
// session and terminal that the bot cannot settle.
fn restorable(record: &Session) -> bool {
    let dir = record.started_in.as_ref().unwrap_or(&record.cwd);
    let root = crate::projects::projects_root();
    let Ok(relative) = dir.strip_prefix(root) else {
        return true;
    };
    let mut parts = relative.iter();
    !matches!((parts.next(), parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(_), Some(kind), Some(_), Some(folder), None) if kind == "bots" && folder == "tidy")
}

/// What the window lists of what waits to be brought back, sessions first.
pub fn listed(sessions: &[Session], terminals: &[KeptTerminal]) -> Vec<Interrupted> {
    let sessions = sessions
        .iter()
        .filter(|r| restorable(r))
        .filter_map(|record| {
            Some(Interrupted {
                id: crate::sessions::hex(record.terminal?),
                name: record.name.clone(),
                cwd: record.cwd.clone(),
                started_ms: record.started_ms,
                what: InterruptedKind::Session {
                    agent: record.agent,
                    profile: record.profile.clone(),
                    conversation: record.conversation.clone().filter(|c| !c.is_empty()),
                },
            })
        });
    let terminals = terminals.iter().map(|kept| Interrupted {
        id: crate::sessions::hex(kept.terminal.id),
        name: kept.terminal.name.clone(),
        cwd: kept.terminal.cwd.clone(),
        started_ms: kept.started_ms,
        what: InterruptedKind::Terminal {
            program: kept.terminal.program,
            file: kept.terminal.file.clone(),
        },
    });
    sessions.chain(terminals).collect()
}

/// Whether a program that `listed` says exited, as the terminal host lists
/// it, ended on its own, rather than being ended from Tsumugi, which is not
/// listed once it is. Only the first leaves the session to be restarted.
pub fn exited_on_its_own(listed: Option<bool>) -> bool {
    listed == Some(true)
}

/// The sessions of `records` that are listed with no program running, as the
/// daemon id they ran as names them.
pub fn resting(records: &[Session]) -> Vec<tsumugi_model::Session> {
    records
        .iter()
        .filter(|r| restorable(r))
        .filter_map(|record| {
            Some(tsumugi_model::Session {
                delegation: Some(record.id),
                code: Some(record.code.clone()),
                parent: record.parent,
                agent: record.agent,
                profile: record.profile.clone(),
                home: record.home.clone(),
                home_chat: record.home_chat.clone(),
                started_as: record.started_as.clone(),
                effort: record.effort.clone(),
                id: crate::sessions::hex(record.terminal?),
                session_id: record.conversation.clone().unwrap_or_default(),
                name: record.name.clone(),
                cwd: record.cwd.clone(),
                started_in: record.started_in.clone(),
                state: tsumugi_model::State::Idle,
                started_ms: Some(record.started_ms),
                permissions: record.permissions.clone(),
                rest: Some(record.rest?),
                exit: record.exit.clone(),
                ..Default::default()
            })
        })
        .collect()
}

/// What waits to be brought back as `daemon` lists its sessions now: what
/// was recorded as interrupted, and what is about to be, so a window never
/// takes what the terminal host took for what ended in the moment between.
pub async fn waiting(daemon: &tsumugi_term::Daemon) -> Result<Vec<Interrupted>, String> {
    let native = daemon.sessions().await.map_err(|e| e.to_string())?;
    let now = daemon.generation();
    let root = crate::delegation::app::root();
    let (records, terminals, running) = with_store(&root, |store| {
        Ok((
            store.session_records()?,
            store.interrupted_terminals()?,
            store.terminals()?,
        ))
    })
    .await
    .map_err(|e| e.to_string())?;
    let taken = |terminal: u128, ran_in: Option<&str>| {
        let listed = native.iter().find(|n| n.id == terminal).map(|n| n.exited);
        fate(listed, ran_in, now.as_deref()) == Fate::Interrupted
    };
    let sessions: Vec<Session> = records
        .iter()
        .filter(|r| {
            r.interrupted
                || (!r.ended
                    && r.terminal
                        .is_some_and(|t| taken(t, r.generation.as_deref())))
        })
        .cloned()
        .collect();
    let terminals: Vec<KeptTerminal> = terminals
        .into_iter()
        .chain(
            running
                .into_iter()
                .filter(|k| taken(k.terminal.id, k.generation.as_deref())),
        )
        .collect();
    Ok(listed(&sessions, &terminals))
}

/// One thing bringing back the chosen does.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Resume `record`'s conversation in a new session, opened by what
    /// stands for `parent`, the session that opened it, which was or is
    /// being brought back.
    Resume {
        record: Box<Session>,
        parent: Option<SessionId>,
    },
    /// Open a terminal again as `kept` was.
    Reopen(KeptTerminal),
    /// Bring back nothing for the interrupted `id`, for `why`; `held_by`
    /// names the session that holds its conversation already.
    Refuse {
        id: String,
        name: String,
        why: String,
        held_by: Option<SessionId>,
    },
}

fn latest(mut id: SessionId, successor: impl Fn(SessionId) -> Option<SessionId>) -> SessionId {
    let mut seen = HashSet::new();
    while let Some(by) = successor(id) {
        if !seen.insert(id) {
            break;
        }
        id = by;
    }
    id
}

// A replacement opener may have been registered after its children.
fn in_opening_order<'a>(
    records: &'a [Session],
    chosen: &[String],
) -> Vec<(&'a Session, Option<SessionId>)> {
    let by_id: HashMap<_, _> = records.iter().map(|r| (r.id, r)).collect();
    let mut pending: HashMap<_, _> = records
        .iter()
        .filter(|r| (r.interrupted || r.rest.is_some()) && restorable(r))
        .filter(|r| {
            r.terminal
                .is_some_and(|t| chosen.contains(&crate::sessions::hex(t)))
        })
        .map(|r| (r.id, r))
        .collect();
    let mut ordered = Vec::new();
    for record in records {
        let start = ordered.len();
        let mut next = Some(record.id);
        while let Some(r) = next.and_then(|id| pending.remove(&id)) {
            next = r.parent.map(|parent| {
                latest(parent, |id| {
                    by_id
                        .get(&id)?
                        .brought_back_by
                        .filter(|by| by_id.contains_key(by))
                })
            });
            ordered.push((r, next));
        }
        ordered[start..].reverse();
    }
    ordered
}

/// What bringing back `chosen`, by the daemon ids they ran as, does: in an
/// order where a session that opened another is brought
/// back first and opens it again. `records` are every session Tsumugi keeps,
/// `running` the sessions the terminal host holds now, and `exists` says
/// whether a directory is there still.
pub fn plan(
    chosen: &[String],
    records: &[Session],
    terminals: &[KeptTerminal],
    running: &[tsumugi_model::Session],
    exists: impl Fn(&Path) -> bool,
) -> Vec<Step> {
    let is_chosen = |id: &str| chosen.iter().any(|c| c == id);
    let mut steps = Vec::new();
    let mut held: HashMap<(tsumugi_model::Agent, String), Option<SessionId>> = running
        .iter()
        .filter(|s| !s.session_id.is_empty())
        .map(|s| ((s.agent, s.session_id.clone()), s.delegation))
        .collect();
    let mut chats: HashSet<_> = running
        .iter()
        .filter_map(|s| s.home_chat.as_deref())
        .collect();
    let mut resumed: HashSet<SessionId> = records
        .iter()
        .filter_map(|r| r.brought_back_by.map(|by| [r.id, by]))
        .flatten()
        .collect();
    for (record, opener) in in_opening_order(records, chosen) {
        let Some(id) = record.terminal.map(crate::sessions::hex) else {
            continue;
        };
        let refuse = |why: String, held_by| Step::Refuse {
            id: id.clone(),
            name: record.name.clone(),
            why,
            held_by,
        };
        // A session whose program exited before its agent told the
        // conversation starts afresh; one the terminal host took cannot.
        let conversation = record.conversation.clone().filter(|c| !c.is_empty());
        if conversation.is_none() && record.rest.is_none() {
            steps.push(refuse(
                format!(
                    "{} never told which conversation it held",
                    record.agent.label()
                ),
                None,
            ));
            continue;
        }
        // A Home Chat may have moved. Its current home is resolved at launch.
        if record.home_chat.is_none() && !exists(record.started_dir()) {
            steps.push(refuse(
                format!("{} is not there any more", record.started_dir().display()),
                None,
            ));
            continue;
        }
        if let Some(conversation) = &conversation
            && let Some(by) = held.get(&(record.agent, conversation.clone()))
        {
            steps.push(refuse("its conversation runs already".into(), *by));
            continue;
        }
        if let Some(bot) = record.home_chat.as_deref()
            && !chats.insert(bot)
        {
            steps.push(refuse("its Home Chat runs already".into(), None));
            continue;
        }
        if let Some(conversation) = conversation {
            held.insert((record.agent, conversation), None);
        }
        resumed.insert(record.id);
        // A session that rested is opened still by the session that opened it,
        // which runs on or was itself brought back; one the terminal host took
        // is opened by what stands for its opener, if that is brought back.
        let parent = opener.filter(|parent| record.rest.is_some() || resumed.contains(parent));
        steps.push(Step::Resume {
            record: Box::new(record.clone()),
            parent,
        });
    }
    for kept in terminals {
        let id = crate::sessions::hex(kept.terminal.id);
        if !is_chosen(&id) {
            continue;
        }
        if exists(&kept.terminal.cwd) {
            steps.push(Step::Reopen(kept.clone()));
        } else {
            steps.push(Step::Refuse {
                id,
                name: kept.terminal.name.clone(),
                why: format!("{} is not there any more", kept.terminal.cwd.display()),
                held_by: None,
            });
        }
    }
    steps
}

/// Bring `id`, a session whose program exited or that sleeps, back to run, as
/// restarting it does, and the record of the session that now stands for it.
pub async fn restart(id: SessionId) -> Result<Session, String> {
    let root = crate::delegation::app::root();
    let old = with_store(&root, move |store| store.known(id))
        .await
        .map_err(|e| e.to_string())?;
    // Another ask woke it first: what stands for it now is what was asked.
    let by = |old: &Session| old.brought_back_by;
    let standing = |root: std::path::PathBuf, by: SessionId| async move {
        with_store(&root, move |store| store.known(by))
            .await
            .map_err(|e| e.to_string())
    };
    if let Some(woken) = by(&old) {
        return standing(root, woken).await;
    }
    let terminal = old
        .terminal
        .filter(|_| old.rest.is_some())
        .ok_or_else(|| format!("{} rests no more", old.name))?;
    let outcomes = bring_back(vec![crate::sessions::hex(terminal)]).await?;
    let Some(outcome) = outcomes.into_iter().next() else {
        // Brought back by another ask while this one waited its turn.
        let now = with_store(&root, move |store| store.known(id))
            .await
            .map_err(|e| e.to_string())?;
        return match by(&now) {
            Some(woken) => standing(root, woken).await,
            None => Err(format!("{} cannot be brought back", old.name)),
        };
    };
    if let Some(why) = outcome.refused {
        return Err(format!("{} cannot be brought back: {why}", old.name));
    }
    let by = outcome.by.and_then(|by| crate::sessions::id_of(&by));
    with_store(&root, move |store| {
        Ok(store
            .sessions()?
            .into_iter()
            .rev()
            .find(|s| s.terminal.is_some() && s.terminal == by))
    })
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("{} was brought back, but its record is not found", old.name))
}

/// How long bringing back waits between one start and the next, so the
/// agents do not all start at once.
const STAGGER: std::time::Duration = std::time::Duration::from_millis(200);

// The window can see a lost terminal host before the watcher records its losses.
fn check_selection<'a>(
    chosen: &[String],
    records: impl Iterator<Item = &'a Session>,
    terminals: &[KeptTerminal],
) -> crate::delegation::Result<()> {
    let available: HashSet<_> = records
        .filter_map(|r| r.terminal)
        .chain(terminals.iter().map(|k| k.terminal.id))
        .map(crate::sessions::hex)
        .collect();
    if chosen.iter().any(|id| !available.contains(id)) {
        return Err(crate::delegation::Error::new(
            crate::delegation::Code::Refused,
            "The selection is not ready. Please try again.",
        ));
    }
    Ok(())
}

/// Refuse what the user chose while a loss among it is not recorded yet. What
/// the host settles by itself is not checked: it chooses from the records, and
/// one settled meanwhile must not keep the others waiting.
async fn ready(chosen: &[String]) -> Result<(), String> {
    let chosen = chosen.to_vec();
    with_store(&crate::delegation::app::root(), move |store| {
        let records = store.sessions()?;
        // A concurrent restart may already have woken the session.
        let settled = records
            .iter()
            .filter(|r| r.interrupted || r.rest.is_some() || r.brought_back_by.is_some());
        check_selection(&chosen, settled, &store.interrupted_terminals()?)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Bring back what the user chose, as [`bring_back_listed`] does, once every
/// loss among it is recorded.
pub async fn bring_back(chosen: Vec<String>) -> Result<Vec<BroughtBack>, String> {
    ready(&chosen).await?;
    bring_back_listed(chosen).await
}

/// Bring back `chosen`, by the daemon ids they ran as, as [`plan`] says,
/// recording what stands for each; what is refused waits no more.
pub(crate) async fn bring_back_listed(chosen: Vec<String>) -> Result<Vec<BroughtBack>, String> {
    // One at a time: a session being brought back is still recorded as
    // interrupted, and its new session not yet listed, until it has started,
    // so a second run beside it would start it again.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ONE_AT_A_TIME.lock().await;
    let root = crate::delegation::app::root();
    let settings = crate::settings::current();
    let daemon = crate::daemon::daemon();
    let (records, terminals) = with_store(&root, |store| {
        Ok((store.sessions()?, store.interrupted_terminals()?))
    })
    .await
    .map_err(|e| e.to_string())?;
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let running: Vec<_> = crate::sessions::agents(&listed).collect();
    let steps = plan(&chosen, &records, &terminals, &running, Path::is_dir);
    let mut out = Vec::new();
    let mut started = false;
    for step in steps {
        if !matches!(step, Step::Refuse { .. }) && std::mem::replace(&mut started, true) {
            tokio::time::sleep(STAGGER).await;
        }
        out.push(match step {
            Step::Resume { record, parent } => {
                resume(&root, &settings, &daemon, *record, parent).await
            }
            Step::Reopen(kept) => reopen(&root, &settings, &daemon, kept).await,
            Step::Refuse {
                id,
                name,
                why,
                held_by,
            } => {
                refuse(&root, &records, &terminals, &id, held_by).await;
                BroughtBack {
                    id,
                    name,
                    by: None,
                    refused: Some(why),
                }
            }
        });
    }
    Ok(out)
}

/// Let go of what the user chose, once every loss among it is recorded.
pub async fn let_go(chosen: Vec<String>) -> Result<(), String> {
    ready(&chosen).await?;
    let_go_listed(chosen).await
}

/// Let go of `chosen`, by the daemon ids they ran as.
pub(crate) async fn let_go_listed(chosen: Vec<String>) -> Result<(), String> {
    let root = crate::delegation::app::root();
    with_store(&root, move |store| {
        for record in store.interrupted()? {
            if record
                .terminal
                .is_some_and(|t| chosen.contains(&crate::sessions::hex(t)))
            {
                store.let_go(record.id)?;
            }
        }
        for kept in store.interrupted_terminals()? {
            if chosen.contains(&crate::sessions::hex(kept.terminal.id)) {
                store.reopened_terminal(kept.terminal.id)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())
}

async fn resume_request(record: &Session) -> Result<crate::execution::StartRequest, String> {
    let mut request = crate::execution::StartRequest {
        agent: record.agent,
        profile: Some(record.profile.clone()),
        model: record.model.clone(),
        effort: record.effort.clone(),
        name: record.name.clone(),
        name_given: record.name_given,
        code: Some(record.code.clone()),
        cwd: record.started_dir().to_path_buf(),
        permissions: record.permissions.clone(),
        resume: record.conversation.clone(),
        home: record.home.clone(),
        env: crate::daemon::agent_env(),
        started_ms: crate::delegation::now_ms(),
        ..Default::default()
    };
    let Some(id) = record.home_chat.as_ref().or(record.started_as.as_ref()) else {
        // A task's leader is led as a bot by its task, not by its record.
        let record = record.clone();
        request.mcp_servers =
            crate::delegation::app::with_store(&crate::delegation::app::root(), move |store| {
                Ok(store.bot_running(&record)?.map(|bot| bot.mcp_servers))
            })
            .await
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        return Ok(request);
    };
    let bot = match crate::bots::known(id.clone()).await {
        Ok(bot) => bot,
        Err(e) if e.code == crate::delegation::Code::NotFound => {
            if !request.cwd.is_dir() {
                return Err(format!("{} is not there any more", request.cwd.display()));
            }
            return Ok(request);
        }
        Err(e) => return Err(e.to_string()),
    };
    if record.home_chat.is_some() {
        let records = crate::delegation::app::sessions(&crate::delegation::app::root())
            .await
            .map_err(|e| e.to_string())?;
        if crate::bots::running_chat(&bot, &records).is_some() {
            return Err("its Home Chat runs already".into());
        }
        crate::bots::furnish(&bot).map_err(|e| e.to_string())?;
        request.cwd = bot.home.clone();
        crate::bots::as_home_chat(&mut request, &bot, false).await;
    } else {
        let writes = request.permissions != tsumugi_model::AgentPermissions::ReadOnly
            || crate::bots::writes_home_read_only(request.agent);
        let persona = crate::bots::persona_with(
            &bot,
            writes,
            Some(tsumugi_model::connector::taken_by(request.agent)),
        )
        .await;
        request.run_as(&bot, persona);
    }
    Ok(request)
}

async fn resume(
    root: &Path,
    settings: &crate::settings::Settings,
    daemon: &tsumugi_term::Daemon,
    record: Session,
    parent: Option<SessionId>,
) -> BroughtBack {
    let old = record
        .terminal
        .map(crate::sessions::hex)
        .unwrap_or_default();
    let name = record.name.clone();
    let failed = |why: String| BroughtBack {
        id: old.clone(),
        name: name.clone(),
        by: None,
        refused: Some(why),
    };
    let opener = match parent {
        Some(parent) => with_store(root, move |store| {
            let records = store.session_records()?;
            let id = latest(parent, |id| {
                records.iter().find(|r| r.id == id)?.brought_back_by
            });
            let opener = store.known(id)?;
            Ok((!opener.ended).then_some(opener.id))
        })
        .await
        .ok()
        .flatten(),
        None => None,
    };
    let _opening = if record.home_chat.is_some() {
        Some(crate::bots::OPENING.lock().await)
    } else {
        None
    };
    let request = match resume_request(&record).await {
        Ok(request) => request,
        Err(why) => return failed(why),
    };
    let palette = match crate::themes::palette_in_force(settings) {
        Ok(palette) => palette,
        Err(e) => return failed(e),
    };
    let program = crate::work_host::tsumugi_program();
    let (resolved, recorded) = match crate::delegation::app::prepare_with_origin(
        root,
        settings,
        request,
        opener,
        &program,
        None,
        Some(record.id),
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(e) => return failed(e),
    };
    let mut spawn = resolved.spawn;
    spawn.tags.extend(crate::sessions::restored_tags(&old));
    let attach = recorded.clone();
    let spawned = crate::execution::spawn_headless_prepared(daemon, spawn, &palette, {
        move |terminal| async move { attach.attach(daemon, terminal).await }
    })
    .await;
    let terminal = match spawned {
        Ok(terminal) => terminal,
        Err(e) => {
            recorded.failed().await;
            return failed(crate::execution::spawn_failure(&e));
        }
    };
    let (id, by) = (record.id, recorded.id);
    if let Err(e) = with_store(root, move |store| store.brought_back(id, by)).await {
        return failed(e.to_string());
    }
    BroughtBack {
        id: old,
        name,
        by: Some(crate::sessions::hex(terminal)),
        refused: None,
    }
}

async fn reopen(
    root: &Path,
    settings: &crate::settings::Settings,
    daemon: &tsumugi_term::Daemon,
    kept: KeptTerminal,
) -> BroughtBack {
    let old = kept.terminal.id;
    let request = crate::execution::TerminalStartRequest {
        name_given: kept.terminal.name_given,
        floating: kept.terminal.floating,
        name: kept.terminal.name.clone(),
        cwd: kept.terminal.cwd.clone(),
        program: kept.terminal.program,
        env: crate::daemon::terminal_env(),
        file: kept.terminal.file.clone(),
        diff: None,
        line: None,
        command: kept.terminal.command.clone(),
        restored_from: Some(crate::sessions::hex(old)),
        opener: None,
        show: false,
    };
    let outcome = match crate::terminals::start(daemon, settings, request).await {
        Ok(terminal) => {
            let generation = daemon.generation();
            let now = crate::delegation::now_ms();
            let id = crate::sessions::hex(terminal.id);
            with_store(root, move |store| {
                store.open_terminal(&terminal, generation, now)?;
                store.reopened_terminal(old)
            })
            .await
            .map(|()| id)
            .map_err(|e| e.to_string())
        }
        Err(e) => Err(e),
    };
    BroughtBack {
        id: crate::sessions::hex(old),
        name: kept.terminal.name,
        by: outcome.as_ref().ok().cloned(),
        refused: outcome.err(),
    }
}

async fn refuse(
    root: &Path,
    records: &[Session],
    terminals: &[KeptTerminal],
    id: &str,
    held_by: Option<SessionId>,
) {
    // A session whose program exited stays listed, to be restarted when what
    // refused it is put right.
    let record = records
        .iter()
        .find(|r| r.terminal.map(crate::sessions::hex).as_deref() == Some(id))
        .filter(|r| r.rest.is_none())
        .map(|r| r.id);
    let terminal = terminals
        .iter()
        .find(|k| crate::sessions::hex(k.terminal.id) == id)
        .map(|k| k.terminal.id);
    let _ = with_store(root, move |store| {
        match (record, held_by, terminal) {
            (Some(record), Some(by), _) => store.brought_back(record, by)?,
            (Some(record), None, _) => store.let_go(record)?,
            (None, _, Some(terminal)) => store.reopened_terminal(terminal)?,
            (None, _, None) => {}
        }
        Ok(())
    })
    .await;
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tsumugi_model::{Agent, TerminalProgram, TerminalSession};

    use super::*;
    use crate::testing::record;

    #[test]
    fn what_ran_is_told_by_the_terminal_host_it_ran_in() {
        let cases = [
            (Some(false), Some("a"), Some("a"), Fate::Runs),
            (Some(false), Some("a"), Some("b"), Fate::Runs),
            (Some(true), Some("a"), Some("a"), Fate::Ended),
            (None, Some("a"), Some("a"), Fate::Ended),
            (None, Some("a"), Some("b"), Fate::Interrupted),
            (None, Some("a"), None, Fate::Unknown),
            (None, None, Some("b"), Fate::Ended),
            (None, None, None, Fate::Ended),
        ];
        for (listed, ran_in, now, expected) in cases {
            assert_eq!(
                fate(listed, ran_in, now),
                expected,
                "listed {listed:?}, ran in {ran_in:?}, now {now:?}"
            );
        }
    }

    #[test]
    fn what_ends_while_its_terminal_host_drains_toward_its_stop_waits_for_the_next_one() {
        let cases = [
            (Fate::Ended, Some(false), Fate::Ended),
            (Fate::Ended, Some(true), Fate::Unknown),
            (Fate::Ended, None, Fate::Unknown),
            (Fate::Runs, Some(true), Fate::Runs),
            (Fate::Interrupted, Some(true), Fate::Interrupted),
            (Fate::Unknown, Some(false), Fate::Unknown),
        ];
        for (told, draining, expected) in cases {
            assert_eq!(
                settled(told, draining),
                expected,
                "told {told:?}, draining {draining:?}"
            );
        }
    }

    fn interrupted(name: &str, terminal: u128, conversation: Option<&str>) -> Session {
        let mut built = record(name).build();
        built.terminal = Some(terminal);
        built.conversation = conversation.map(Into::into);
        built.interrupted = true;
        built.ended = true;
        built
    }

    fn shell(id: u128, cwd: &str) -> KeptTerminal {
        KeptTerminal {
            terminal: TerminalSession {
                id,
                name: "shell".into(),
                cwd: cwd.into(),
                program: TerminalProgram::Shell,
                ..Default::default()
            },
            generation: Some("a".into()),
            started_ms: 1,
        }
    }

    fn chosen(ids: &[u128]) -> Vec<String> {
        ids.iter().map(|id| crate::sessions::hex(*id)).collect()
    }

    fn outcome(step: &Step) -> String {
        match step {
            Step::Resume { record, .. } => format!("resume {}", record.name),
            Step::Reopen(kept) => format!("reopen {}", kept.terminal.id),
            Step::Refuse { name, why, .. } => format!("refuse {name}: {why}"),
        }
    }

    fn outcomes(steps: &[Step]) -> Vec<String> {
        steps.iter().map(outcome).collect()
    }

    #[tokio::test]
    async fn resume_keeps_the_launch_effort_unless_the_model_stopped_accepting_it() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::environment::Environment::at("test", dir.path()).unwrap();
        crate::environment::run(Some(env), async {
            let mut settings = crate::settings::Settings::default();
            *settings
                .profile_of_mut(Agent::Claude)
                .options
                .effort_mut()
                .unwrap() = "low".into();
            let mut old = interrupted("work", 1, Some("thread"));
            old.cwd = dir.path().into();
            let resolve = |request| {
                crate::execution::resolve(&settings, request, Path::new("/tsumugi")).unwrap()
            };
            assert_eq!(
                resolve(resume_request(&old).await.unwrap())
                    .effort
                    .as_deref(),
                Some("low")
            );
            old.effort = Some("high".into());
            assert_eq!(
                resolve(resume_request(&old).await.unwrap())
                    .effort
                    .as_deref(),
                Some("high")
            );
            {
                let catalog = crate::environment::models();
                let mut models = catalog.lock().unwrap();
                models.configure(
                    vec![tsumugi_model::Asked {
                        profile: old.profile.clone(),
                        agent: old.agent,
                        home: None,
                        through: "test".into(),
                    }],
                    old.profile.clone(),
                );
                let generation = models.to_ask()[0].1;
                models.learn(
                    generation,
                    vec![tsumugi_model::ProviderModel {
                        id: "default".into(),
                        efforts: vec!["low".into()],
                        ..Default::default()
                    }],
                );
            }
            let launch = resolve(resume_request(&old).await.unwrap());
            assert_eq!(launch.effort, None);
            assert!(!launch.spawn.args.iter().any(|a| a == "--effort"));
        })
        .await;
    }

    #[tokio::test]
    async fn bot_launches_resume_after_interruption_sleep_and_exit_with_current_access() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::environment::Environment::at("test", dir.path()).unwrap();
        crate::environment::run(Some(env), async {
            let root = crate::delegation::app::root();
            with_store(&root, |store| {
                store.create_project("new", "ADE", "")?;
                store.create_bot("b", "new", "Planner", "", None, None)?;
                store.set_bot_connector("b", "slack", true)?;
                Ok(())
            })
            .await
            .unwrap();
            let home = crate::bots::known("b".into()).await.unwrap().home;
            for rest in [
                None,
                Some(tsumugi_model::Rest::Hibernated),
                Some(tsumugi_model::Rest::Exited),
            ] {
                let mut old = interrupted("Planner", 1, Some("thread"));
                old.interrupted = rest.is_none();
                old.rest = rest;
                old.home_chat = Some("b".into());
                old.effort = Some("high".into());
                old.cwd = dir.path().join("old-home");
                if rest.is_some() {
                    assert_eq!(
                        resting(std::slice::from_ref(&old))[0].home_chat.as_deref(),
                        Some("b")
                    );
                }
                let steps = plan(&chosen(&[1]), &[old], &[], &[], Path::is_dir);
                let [Step::Resume { record, .. }] = steps.as_slice() else {
                    panic!("{steps:?}")
                };
                let request = resume_request(record).await.unwrap();
                assert_eq!(request.cwd, home);
                assert_eq!(request.home_chat.as_deref(), Some("b"));
                assert_eq!(request.started_as, None);
                assert!(request.persona.is_some());
                let launch = crate::execution::resolve(
                    &crate::settings::Settings::default(),
                    request,
                    Path::new("/tsumugi"),
                )
                .unwrap();
                assert!(
                    launch
                        .spawn
                        .args
                        .iter()
                        .any(|arg| arg.starts_with("--mcp-config=") && arg.contains("slack"))
                );
                assert!(
                    launch
                        .spawn
                        .args
                        .windows(2)
                        .any(|pair| pair == ["--effort", "high"])
                );
                let kept = tsumugi_term::Session {
                    id: 3,
                    tags: launch.spawn.tags,
                    title: None,
                    exited: false,
                    status: None,
                    sequence: 1,
                };
                let session = crate::sessions::agents(&[kept]).next().unwrap();
                assert_eq!(session.home_chat.as_deref(), Some("b"));
                assert_eq!(session.effort.as_deref(), Some("high"));
                let snapshot = tsumugi_protocol::testing::snapshot()
                    .with(|work| {
                        work.tree.projects = vec![
                            tsumugi_model::testing::project("new", "ADE")
                                .bot("b", "Planner", &home)
                                .build(),
                        ]
                    })
                    .listed(tsumugi_protocol::testing::listed().session(session.clone()))
                    .build();
                assert_eq!(snapshot.tree.project_of(&session).unwrap().id, "new");
            }

            let mut worker = exited("Worker", 2, Some("task"));
            worker.started_as = Some("b".into());
            worker.cwd = home.clone();
            let request = resume_request(&worker).await.unwrap();
            assert_eq!(request.home_chat, None);
            assert_eq!(request.started_as.as_deref(), Some("b"));
            assert_eq!(request.writable, [home]);
            assert_eq!(request.connectors.unwrap().ids, ["slack"]);
            assert_eq!(
                crate::bots::running_chat(
                    &crate::bots::known("b".into()).await.unwrap(),
                    &[Session {
                        ended: false,
                        ..worker.clone()
                    }]
                ),
                None
            );

            with_store(&root, |store| store.set_bot_mcp_server("b", "s1", true))
                .await
                .unwrap();
            assert_eq!(resume_request(&worker).await.unwrap().mcp_servers, ["s1"]);

            with_store(&root, |store| store.set_bot_connector("b", "slack", false))
                .await
                .unwrap();
            assert_eq!(resume_request(&worker).await.unwrap().connectors, None);
            let mut plain = worker.clone();
            plain.started_as = None;
            let request = resume_request(&plain).await.unwrap();
            assert_eq!(request.home_chat, None);
            assert!(request.persona.is_none());

            with_store(&root, |store| store.delete_bot("b"))
                .await
                .unwrap();
            let request = resume_request(&worker).await.unwrap();
            assert_eq!(request.started_as, None);
            assert_eq!(request.connectors, None);
            assert!(request.writable.is_empty());
        })
        .await;
    }

    #[test]
    fn a_running_home_chat_and_a_batch_each_allow_only_one_chat_per_bot() {
        let mut first = interrupted("Planner", 1, Some("old"));
        first.home_chat = Some("b".into());
        let mut second = exited("Planner", 2, Some("new"));
        second.home_chat = Some("b".into());
        let records = [first, second];
        let steps = plan(&chosen(&[1, 2]), &records, &[], &[], |_| true);
        assert!(matches!(
            steps.as_slice(),
            [Step::Resume { .. }, Step::Refuse { .. }]
        ));
        let running = tsumugi_model::Session {
            home_chat: Some("b".into()),
            ..Default::default()
        };
        let steps = plan(&chosen(&[1]), &records, &[], &[running], |_| true);
        assert!(matches!(steps.as_slice(), [Step::Refuse { .. }]));
    }

    #[test]
    fn an_interrupted_tidy_cannot_be_listed_or_brought_back() {
        let mut tidy = interrupted("renamed", 1, Some("thread"));
        tidy.cwd = crate::projects::projects_root().join("project/bots/id/tidy");
        let records = [tidy];
        assert!(listed(&records, &[]).is_empty());
        assert!(plan(&chosen(&[1]), &records, &[], &[], |_| true).is_empty());
    }

    #[tokio::test]
    async fn bring_back_and_let_go_ask_for_a_retry_until_interruptions_are_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let env = crate::environment::Environment::at("test", dir.path()).unwrap();
        crate::environment::run(Some(env), async {
            let root = crate::delegation::app::root();
            with_store(&root, |store| {
                for id in [1, 2] {
                    let kept = shell(id, "/repo");
                    store.open_terminal(&kept.terminal, kept.generation, kept.started_ms)?;
                }
                store.interrupt_terminal(1)
            })
            .await
            .unwrap();
            assert!(
                let_go(chosen(&[1, 2]))
                    .await
                    .unwrap_err()
                    .contains("try again")
            );
            assert!(
                bring_back(chosen(&[2]))
                    .await
                    .unwrap_err()
                    .contains("try again")
            );
            with_store(&root, |store| {
                assert_eq!(store.interrupted_terminals()?.len(), 1);
                store.interrupt_terminal(2)
            })
            .await
            .unwrap();
            // One settled meanwhile does not keep the host's own choice waiting.
            let_go_listed(chosen(&[1])).await.unwrap();
            let_go_listed(chosen(&[1, 2])).await.unwrap();
            assert!(
                with_store(&root, |store| store.interrupted_terminals())
                    .await
                    .unwrap()
                    .is_empty()
            );
        })
        .await;
    }

    #[test]
    fn only_what_was_chosen_comes_back() {
        let records = [
            interrupted("a", 1, Some("c1")),
            interrupted("b", 2, Some("c2")),
        ];
        let terminals = [shell(3, "/repo"), shell(4, "/repo")];

        let steps = plan(&chosen(&[2, 4]), &records, &terminals, &[], |_| true);

        assert_eq!(outcomes(&steps), ["resume b", "reopen 4"]);
    }

    #[test]
    fn a_session_whose_conversation_is_not_known_is_refused() {
        let records = [interrupted("a", 1, None), interrupted("b", 2, Some(""))];

        let steps = plan(&chosen(&[1, 2]), &records, &[], &[], |_| true);

        assert_eq!(
            outcomes(&steps),
            [
                "refuse a: Claude Code never told which conversation it held",
                "refuse b: Claude Code never told which conversation it held",
            ]
        );
    }

    #[test]
    fn what_ran_in_a_directory_gone_is_refused_saying_so() {
        let records = [interrupted("a", 1, Some("c1"))];
        let terminals = [shell(3, "/gone")];
        let mut gone = records[0].clone();
        gone.cwd = "/gone".into();

        let steps = plan(&chosen(&[1, 3]), &[gone], &terminals, &[], |p| {
            p != Path::new("/gone")
        });

        assert_eq!(
            outcomes(&steps),
            [
                "refuse a: /gone is not there any more",
                "refuse shell: /gone is not there any more"
            ]
        );
    }

    #[test]
    fn a_session_that_moved_comes_back_where_it_started_though_its_worktree_is_gone() {
        let mut moved = interrupted("a", 1, Some("c1"));
        moved.started_in = Some(moved.cwd.clone());
        moved.cwd = "/repo-wt/gone".into();

        let steps = plan(&chosen(&[1]), &[moved], &[], &[], |p| {
            p != Path::new("/repo-wt/gone")
        });

        assert_eq!(outcomes(&steps), ["resume a"]);
    }

    #[test]
    fn a_conversation_a_session_runs_already_is_not_resumed_again() {
        let records = [interrupted("a", 1, Some("c1"))];
        let holder = SessionId::new();
        let running = tsumugi_model::Session {
            agent: Agent::Claude,
            session_id: "c1".into(),
            delegation: Some(holder),
            ..Default::default()
        };

        let steps = plan(&chosen(&[1]), &records, &[], &[running], |_| true);

        assert_eq!(
            steps,
            [Step::Refuse {
                id: crate::sessions::hex(1),
                name: "a".into(),
                why: "its conversation runs already".into(),
                held_by: Some(holder),
            }]
        );
    }

    #[test]
    fn the_same_conversation_interrupted_twice_comes_back_once() {
        let records = [
            interrupted("a", 1, Some("c1")),
            interrupted("again", 2, Some("c1")),
        ];

        let steps = plan(&chosen(&[1, 2]), &records, &[], &[], |_| true);

        assert_eq!(
            outcomes(&steps),
            ["resume a", "refuse again: its conversation runs already"]
        );
    }

    #[test]
    fn the_same_conversation_of_another_agent_is_another_conversation() {
        let mut codex = interrupted("b", 2, Some("c1"));
        codex.agent = Agent::Codex;
        let records = [interrupted("a", 1, Some("c1")), codex];

        let steps = plan(&chosen(&[1, 2]), &records, &[], &[], |_| true);

        assert_eq!(outcomes(&steps), ["resume a", "resume b"]);
    }

    fn parents(steps: &[Step]) -> Vec<Option<SessionId>> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Resume { parent, .. } => Some(*parent),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_session_opened_by_one_brought_back_is_opened_by_what_stands_for_it() {
        let opener = interrupted("opener", 1, Some("c1"));
        let mut before = opener.clone();
        before.interrupted = false;
        before.brought_back_by = Some(SessionId::new());
        let mut opened = interrupted("opened", 2, Some("c2"));
        opened.parent = Some(opener.id);
        let records = [opener.clone(), opened.clone()];

        let together = plan(&chosen(&[1, 2]), &records, &[], &[], |_| true);
        let after = plan(&chosen(&[2]), &[before, opened], &[], &[], |_| true);

        assert_eq!(parents(&together), [None, Some(opener.id)]);
        assert_eq!(parents(&after), [Some(opener.id)]);
    }

    #[test]
    fn a_child_follows_its_twice_reopened_parent_even_in_a_batch() {
        let mut first = interrupted("first", 1, Some("p"));
        let mut child = interrupted("child", 2, Some("c"));
        let mut second = interrupted("second", 3, Some("p"));
        let mut latest = record("latest").build();
        child.parent = Some(first.id);
        first.interrupted = false;
        first.brought_back_by = Some(second.id);
        second.interrupted = false;
        second.brought_back_by = Some(latest.id);
        latest.terminal = Some(4);
        let id = latest.id;
        let mut records = [first, child, second, latest];

        let alone = plan(&chosen(&[2]), &records, &[], &[], |_| true);
        assert_eq!(parents(&alone), [Some(id)]);

        records[3].ended = true;
        records[3].interrupted = true;
        records[3].conversation = Some("p".into());
        let batch = plan(&chosen(&[2, 4]), &records, &[], &[], |_| true);
        assert_eq!(outcomes(&batch), ["resume latest", "resume child"]);
        assert_eq!(parents(&batch), [None, Some(id)]);
    }

    #[test]
    fn a_session_woken_goes_on_being_opened_by_the_session_that_runs_and_opened_it() {
        let opener = record("opener").build();
        let mut asleep = exited("asleep", 2, Some("c2"));
        asleep.rest = Some(tsumugi_model::Rest::Hibernated);
        asleep.parent = Some(opener.id);

        let steps = plan(&chosen(&[2]), &[opener.clone(), asleep], &[], &[], |_| true);

        assert_eq!(parents(&steps), [Some(opener.id)]);
    }

    #[test]
    fn a_session_opened_by_one_not_brought_back_answers_to_the_user() {
        let opener = interrupted("opener", 1, Some("c1"));
        let mut opened = interrupted("opened", 2, Some("c2"));
        opened.parent = Some(opener.id);

        let steps = plan(&chosen(&[2]), &[opener, opened], &[], &[], |_| true);

        assert_eq!(parents(&steps), [None]);
    }

    #[test]
    fn what_waits_is_listed_by_the_daemon_id_it_ran_as() {
        let records = [interrupted("a", 1, Some("c1"))];
        let terminals = [shell(3, "/repo")];

        let listed = listed(&records, &terminals);

        let ids: Vec<_> = listed
            .iter()
            .map(|i| (i.id.clone(), i.is_session()))
            .collect();
        assert_eq!(
            ids,
            [
                (crate::sessions::hex(1), true),
                (crate::sessions::hex(3), false)
            ]
        );
        assert_eq!(listed[1].cwd, PathBuf::from("/repo"));
    }

    fn exited(name: &str, terminal: u128, conversation: Option<&str>) -> Session {
        let mut built = record(name).build();
        built.conversation = conversation.map(Into::into);
        built.terminal = Some(terminal);
        built.ended = true;
        built.rest = Some(tsumugi_model::Rest::Exited);
        built
    }

    #[test]
    fn a_session_whose_program_exited_comes_back_by_the_daemon_id_it_ran_as() {
        let records = [exited("a", 1, Some("c1")), exited("b", 2, Some("c2"))];

        let steps = plan(&chosen(&[2]), &records, &[], &[], |_| true);

        assert_eq!(outcomes(&steps), ["resume b"]);
    }

    #[test]
    fn a_session_that_exited_before_its_conversation_was_known_restarts_afresh() {
        let records = [exited("a", 1, None)];

        let steps = plan(&chosen(&[1]), &records, &[], &[], |_| true);

        assert_eq!(outcomes(&steps), ["resume a"]);
    }

    #[test]
    fn a_session_that_exited_in_a_directory_gone_is_refused_saying_so() {
        let records = [exited("a", 1, Some("c1"))];

        let steps = plan(&chosen(&[1]), &records, &[], &[], |_| false);

        assert_eq!(outcomes(&steps), ["refuse a: /repo is not there any more"]);
    }

    #[test]
    fn a_session_that_was_ended_from_tsumugi_does_not_come_back_by_restarting() {
        let mut ended = record("a").conversation("c1").ended().build();
        ended.terminal = Some(1);

        assert!(plan(&chosen(&[1]), &[ended], &[], &[], |_| true).is_empty());
    }

    #[test]
    fn a_session_whose_program_exited_is_listed_as_resting_by_the_daemon_id_it_ran_as() {
        let mut gone = record("gone").build();
        gone.terminal = Some(9);
        let records = [exited("a", 1, Some("c1")), gone];

        let listed = resting(&records);

        assert_eq!(listed.len(), 1);
        let shown = &listed[0];
        assert_eq!(shown.id, crate::sessions::hex(1));
        assert_eq!(shown.delegation, Some(records[0].id));
        assert_eq!(shown.code, Some(records[0].code.clone()));
        assert_eq!(shown.session_id, "c1");
        assert_eq!(shown.rest, Some(tsumugi_model::Rest::Exited));
        assert_eq!(shown.state, tsumugi_model::State::Idle);
    }

    #[test]
    fn a_program_that_exited_on_its_own_is_told_from_one_that_was_ended() {
        assert!(exited_on_its_own(Some(true)));
        assert!(!exited_on_its_own(Some(false)));
        assert!(!exited_on_its_own(None));
    }
}
