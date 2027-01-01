//! Other machines paired with this computer: a link per environment, following
//! the environments catalog, tracking remote connection standing, and carrying
//! out remote-specific actions.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub mod ui;
pub mod unsettled;

use base64::Engine as _;
use eframe::egui;
use tsumugi_connect::{
    Target,
    environments::{Catalog, Environment},
};
use tsumugi_core::{
    attach::{Input, is_address, is_picture},
    content::Tab,
    msg::Msg,
    overlay::context_menu::Reach,
    viewers::media_type,
};
use tsumugi_model::{EnvironmentId, paths, time::now_ms};
use tsumugi_protocol::{Answer, Ask, Event, Told};
use tsumugi_window_shared::{
    connection::{self, Standing},
    editor,
    environments::follow,
    link::{Events, Link, RemotePhase, RemoteStatus, Route, To, Toward, failure, journal_root},
    window_socket,
};

use crate::client::State;

/// How often remote connection status is checked while at least one work
/// machine is linked. Never armed when no machine is paired.
const REMOTE_LOOK: Duration = Duration::from_millis(500);

/// Sent from each environment's host listener task to [`State::receive`].
pub(crate) enum HostSignal {
    Event(EnvironmentId, u64, Box<Event>),
    Changed,
}

#[derive(Default)]
pub struct Machines {
    /// Where each remote link reaches, to tell an address move from a new
    /// machine.
    targets: BTreeMap<EnvironmentId, Target>,
    /// Environments kept whose routes could not be opened, told once each.
    unopened: BTreeSet<EnvironmentId>,
    /// Cached remote status per remote environment.
    remotes: BTreeMap<EnvironmentId, RemoteStatus>,
    /// Wall clock kept ticking while a remote is not connected, so offline age
    /// counts up.
    clock: u64,
    /// Next check of remote statuses; `None` while no machine is paired.
    next_look: Option<Instant>,
    /// Work machine `(address, name)` to pair with again when Adding opens.
    pair_again: RefCell<Option<(String, String)>>,
    /// Generation token of each currently active link so stale events from a
    /// closed or replaced link are ignored.
    generations: BTreeMap<EnvironmentId, u64>,
    next_gen: u64,
    /// Set when pairing or Settings edited the catalog so `receive` reconciles
    /// links on the next tick without waiting for the file poll.
    refresh_catalog: Cell<bool>,
    /// Environments a record of which is being settled, until the work on it
    /// ends and how they stand is looked at again.
    settling: RefCell<BTreeMap<EnvironmentId, std::sync::Weak<()>>>,
}

impl Machines {
    pub(crate) fn take_refresh_catalog(&self) -> bool {
        self.refresh_catalog.replace(false)
    }

    pub(crate) fn register(&mut self, environment: EnvironmentId) -> u64 {
        self.next_gen = self.next_gen.wrapping_add(1);
        let generation = self.next_gen;
        self.generations.insert(environment, generation);
        generation
    }

    pub(crate) fn is_current(&self, environment: &EnvironmentId, generation: u64) -> bool {
        self.generations.get(environment) == Some(&generation)
    }

    pub(crate) fn remove(&mut self, environment: &EnvironmentId) {
        self.generations.remove(environment);
        self.targets.remove(environment);
        self.remotes.remove(environment);
        self.settling.get_mut().remove(environment);
    }

    pub(crate) fn status(&self, environment: &EnvironmentId) -> Option<&RemoteStatus> {
        self.remotes.get(environment)
    }

    pub(crate) fn clock(&self) -> u64 {
        self.clock
    }
}

/// How a local work host would be started for an environment shown beside the
/// window's own; paired machines use `Toward::Remote`, so this is only passed
/// to [`Link::selected`].
pub(crate) fn work_host(socket: PathBuf, terminal: &Path, work: &str) -> To {
    let program = tsumugi_sys::process::executable().unwrap_or_else(|_| PathBuf::from("tsumugi"));
    let env = vec![
        ("TSUMUGI_ENVIRONMENT".into(), None),
        ("TSUMUGI_REMOTE".into(), None),
        ("TSUMUGI_INSTANCE".into(), Some(work.into())),
        ("TSUMUGI_WORK_INSTANCE".into(), Some(work.into())),
        ("TSUMUGI_HOST".into(), Some(socket.display().to_string())),
        (
            "TSUMUGI_DAEMON".into(),
            Some(terminal.display().to_string()),
        ),
    ];
    To {
        socket,
        program,
        args: vec!["host".into()],
        env,
        build: crate::DESKTOP
            .get()
            .map_or_else(|| env!("CARGO_PKG_VERSION").into(), |d| d.build.clone()),
    }
}

/// Opens a link to `environment`, shown beside the window's own.
pub(crate) fn open_shown(environment: &Environment) -> Result<(Link, Events), String> {
    let route = Route::shown(
        environment,
        &paths::instance(),
        &paths::state_dir(),
        Toward::own(),
    )?;
    let journal = journal_root(&paths::instance_state(), Some(&route.environment));
    let (link, events, _) = Link::selected(route, work_host, journal);
    Ok((link, events))
}

impl State {
    /// The exact link to `environment`, none for one this window does not show.
    pub fn link_in(&self, environment: &EnvironmentId) -> Option<&Link> {
        self.links.as_ref()?.get(environment)
    }

    /// Whether what `environment` is asked gets to its host.
    pub fn reaches(&self, environment: &EnvironmentId) -> bool {
        self.link_in(environment).is_some()
    }

    /// Whether `environment`'s host currently accepts writes.
    pub fn connected_in(&self, environment: &EnvironmentId) -> bool {
        self.link_in(environment)
            .and_then(Link::writable_epoch)
            .is_some()
    }

    /// Whether any linked environment is on a remote work machine.
    pub fn has_remotes(&self) -> bool {
        self.links
            .as_ref()
            .is_some_and(|links| links.each().any(|(_, link)| link.remote_status().is_some()))
    }

    /// How the window stands with `environment`'s work machine, none for one on
    /// this computer.
    pub fn remote_status(&self, environment: &EnvironmentId) -> Option<RemoteStatus> {
        self.machines
            .status(environment)
            .cloned()
            .or_else(|| self.link_in(environment).and_then(Link::remote_status))
    }

    /// Whether `environment` is on a remote work machine.
    pub fn is_remote(&self, environment: &EnvironmentId) -> bool {
        self.link_in(environment)
            .is_some_and(|link| link.remote_status().is_some())
    }

    /// How the window stands with `environment` right now.
    pub fn standing(&self, environment: &EnvironmentId) -> Standing {
        let link = self
            .view
            .hosts
            .get(environment)
            .map(|h| h.link.clone())
            .unwrap_or_default();
        let remote = self.remote_status(environment);
        let now = if self.machines.clock() == 0 {
            now_ms()
        } else {
            self.machines.clock()
        };
        connection::standing(&link, remote.as_ref(), now)
    }

    /// Where `environment` works, as its menu offers to reach it.
    pub fn reach(&self, environment: &EnvironmentId) -> Reach {
        connection::reach(self.remote_status(environment).as_ref())
    }

    /// Retry connecting to `environment`'s work machine now.
    pub fn retry_remote(&self, environment: &EnvironmentId) {
        if let Some(link) = self.link_in(environment) {
            link.retry_remote();
        }
    }

    /// Reach `environment`'s work machine at `address` from now on.
    pub fn move_remote(&self, environment: &EnvironmentId, address: &str) {
        if let Some(link) = self.link_in(environment) {
            link.move_remote(address);
        }
    }

    /// The port of this computer's loopback that reaches `port` of
    /// `environment`'s loopback (`port` itself when local).
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Only pages of the built-in browser ask.")
    )]
    pub fn forward_port(&self, environment: &EnvironmentId, port: u16) -> Result<u16, String> {
        match self.link_in(environment) {
            Some(link) => link.forward_port(port),
            None => Err("the work machine is not connected".into()),
        }
    }

    /// The port of `environment`'s work machine that `local` reaches through a
    /// forward; none for a local environment.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Only pages of the built-in browser ask.")
    )]
    pub fn work_port(&self, environment: &EnvironmentId, local: u16) -> Option<u16> {
        self.link_in(environment)?.work_port(local)
    }

    /// Open the sheet adding an environment on pairing again with the work
    /// machine at `address`, called `name`.
    pub fn pair_again(&mut self, address: String, name: String) {
        *self.machines.pair_again.borrow_mut() = Some((address, name));
        self.dispatch(Msg::AddingOpen);
    }

    /// The pairing asked for again, once.
    pub fn take_pair_again(&self) -> Option<(String, String)> {
        self.machines.pair_again.borrow_mut().take()
    }

    /// Drop the link to `environment` after the core removed it.
    pub fn close_environment(&mut self, environment: &EnvironmentId) {
        if let Some(links) = &mut self.links {
            links.remove(environment);
        }
        self.machines.remove(environment);
        if !self.has_remotes() {
            self.machines.next_look = None;
        }
    }

    /// Spawns a task on the existing runtime forwarding `events` and connection
    /// changes for `environment` into `self.events_tx`.
    pub(crate) fn spawn_listener(
        &self,
        environment: EnvironmentId,
        generation: u64,
        mut events: Events,
        link: &Link,
    ) {
        let (Some(runtime), Some(tx), Some(ctx)) =
            (&self.runtime, &self.events_tx, self.context().cloned())
        else {
            return;
        };
        let tx = tx.clone();
        let mut connection = link.watch_connection();
        runtime.spawn(async move {
            let mut failure = None;
            loop {
                tokio::select! {
                    event = events.recv() => {
                        let Some(event) = event else { break };
                        if let Event::Told(Told::Failure { text }) = &event {
                            if failure.as_ref() == Some(text) {
                                continue;
                            }
                            failure = Some(text.clone());
                        } else {
                            failure = None;
                        }
                        if tx.send(HostSignal::Event(environment.clone(), generation, Box::new(event))).is_err() {
                            break;
                        }
                    }
                    change = connection.changed() => {
                        if change.is_err() {
                            break;
                        }
                        if tx.send(HostSignal::Changed).is_err() {
                            break;
                        }
                    }
                }
                ctx.request_repaint();
            }
        });
    }

    /// Asks the window to reconcile linked environments from the catalog on
    /// the next tick (e.g. immediately after pairing, renaming, or forgetting).
    pub fn refresh_catalog(&self) {
        self.machines.refresh_catalog.set(true);
        if let Some(ctx) = self.context() {
            ctx.request_repaint();
        }
    }

    /// Read the catalog from disk and reconcile linked environments now.
    pub fn follow_catalog(&mut self) {
        if let Ok(catalog) = Catalog::load(&Catalog::path()) {
            self.follow_catalog_with(&catalog);
        }
    }

    /// List every unarchived work machine `catalog` keeps, and only those:
    /// link new ones, remove archived/deleted ones, redirect moved ones, and
    /// update names. Does nothing when no machine is paired.
    pub fn follow_catalog_with(&mut self, catalog: &Catalog) {
        let Some(links) = &self.links else {
            return;
        };
        let own = links.own_environment().clone();
        let linked: Vec<_> = links
            .each()
            .map(|(env, _)| (env.clone(), self.machines.targets.get(env).cloned()))
            .collect();
        let following = follow(catalog, linked, &own);
        self.machines.unopened.retain(|id| {
            following
                .link
                .iter()
                .any(|e| EnvironmentId::new(&e.id) == *id)
        });
        for environment in following.unlink {
            self.dispatch(Msg::EnvironmentRemoved(environment));
        }
        for environment in &following.link {
            self.link_environment(environment);
        }
        for environment in &following.moved {
            let Target::Native { address, .. } = &environment.target else {
                continue;
            };
            let id = EnvironmentId::new(&environment.id);
            self.move_remote(&id, address);
            self.machines.targets.insert(id, environment.target.clone());
        }
        let mut renamed = Vec::new();
        for environment in catalog.environments.iter().filter(|e| !e.archived) {
            let id = EnvironmentId::new(&environment.id);
            if let Some(link) = self.link_in(&id) {
                link.call(&environment.name);
                if self.view.hosts.name(&id) != environment.name {
                    renamed.push((id, environment.name.clone()));
                }
            }
        }
        for (environment, name) in renamed {
            self.dispatch(Msg::EnvironmentOpened { environment, name });
        }
        self.look_at_remotes();
    }

    fn link_environment(&mut self, environment: &Environment) {
        let id = EnvironmentId::new(&environment.id);
        let (link, events) = match open_shown(environment) {
            Ok(opened) => opened,
            Err(text) => {
                if self.machines.unopened.insert(id) {
                    self.dispatch(Msg::Notice(format!(
                        "cannot open {}: {text}",
                        environment.name
                    )));
                }
                return;
            }
        };
        self.machines.unopened.remove(&id);
        let remote = link.remote_status().is_some();
        let generation = self.machines.register(id.clone());
        if let Some(links) = &mut self.links {
            links.add(id.clone(), || link.clone());
        }
        self.machines
            .targets
            .insert(id.clone(), environment.target.clone());
        self.spawn_listener(id.clone(), generation, events, &link);
        if let Ok(program) = tsumugi_sys::process::executable()
            && let Err(e) = editor::install_shown(&program, &window_socket::windows(), environment)
        {
            self.dispatch(Msg::Status(Some(format!(
                "cannot write the editor script: {e}"
            ))));
        }
        self.dispatch(Msg::EnvironmentOpened {
            environment: id.clone(),
            name: environment.name.clone(),
        });
        if remote {
            self.dispatch(Msg::OnWorkMachine(id.clone()));
        }
        link.call(&environment.name);
    }

    /// Refresh cached remote statuses; bumps `self.revision` only when
    /// something visible changed. Does nothing when no machine is paired.
    pub fn look_at_remotes(&mut self) {
        let Some(links) = &self.links else {
            return;
        };
        let remotes: BTreeMap<EnvironmentId, RemoteStatus> = links
            .each()
            .filter_map(|(env, link)| Some((env.clone(), link.remote_status()?)))
            .collect();
        if remotes.is_empty() && self.machines.remotes.is_empty() {
            self.machines.next_look = None;
            return;
        }
        let offline = remotes.values().any(|s| s.phase != RemotePhase::Connected);
        let ticking = remotes
            .values()
            .any(|s| s.phase == RemotePhase::Error && s.last_work_ms.is_some());
        let now = if offline {
            now_ms()
        } else {
            self.machines.clock
        };
        let clock_changed = ticking && now / 1000 != self.machines.clock / 1000;
        if offline {
            self.machines.clock = now;
        }
        if remotes != self.machines.remotes || clock_changed {
            self.machines.remotes = remotes;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Schedules remote status polling ONLY while at least one remote machine
    /// is linked; when no machine is paired, schedules no timer.
    pub fn remote_timers(&mut self, ctx: &egui::Context) {
        if !self.has_remotes() {
            self.machines.next_look = None;
            return;
        }
        let now = Instant::now();
        let settling = self.machines.settling.get_mut();
        let before = settling.len();
        settling.retain(|_, work| work.strong_count() > 0);
        if settling.len() != before {
            self.machines.next_look = None;
        }
        match self.machines.next_look {
            Some(at) if at > now => ctx.request_repaint_after(at - now),
            _ => {
                self.look_at_remotes();
                let next = now + REMOTE_LOOK;
                self.machines.next_look = Some(next);
                ctx.request_repaint_after(REMOTE_LOOK);
            }
        }
    }

    /// The environment an attachment input (`Prompt` or a form) belongs to.
    pub fn input_environment(&self, input: Input) -> EnvironmentId {
        let overlays = &self.view.overlays;
        match input {
            Input::NewTask => overlays.new_task.as_ref().map(|t| t.environment.clone()),
            Input::LocalIssue | Input::IssueEdit => overlays
                .local_issues
                .as_ref()
                .map(|l| l.place.environment.clone()),
            Input::Prompt => None,
        }
        .unwrap_or_else(|| {
            self.view
                .hosts
                .environment_of(self.view.content.active())
                .clone()
        })
    }

    /// Opens an SSH-capable editor on `environment`'s work machine.
    pub(crate) fn open_remote_editor(&mut self, environment: &EnvironmentId) {
        let editor = std::env::var("TSUMUGI_REMOTE_EDITOR")
            .ok()
            .filter(|editor| !editor.trim().is_empty())
            .unwrap_or_else(|| "code".into());
        match connection::ssh_destination(environment) {
            None => self.dispatch(Msg::Notice(
                "this machine was not paired by `tsumugi connect ssh`, so there is no ssh destination to open an editor on".into(),
            )),
            Some(host) => match tsumugi_connect::ssh::remote_editor(&editor, &host, None) {
                None => self.dispatch(Msg::Notice(format!(
                    "cannot open {editor} on {host}: only VS Code, VS Code Insiders, Cursor and Zed open ssh hosts; name one in $TSUMUGI_REMOTE_EDITOR"
                ))),
                Some(words) => {
                    if let Err(e) = std::process::Command::new(&words[0])
                        .args(&words[1..])
                        .spawn()
                    {
                        self.dispatch(Msg::Notice(format!("cannot run {}: {e}", words[0])));
                    }
                }
            },
        }
    }

    /// Uploads local files chosen on this computer to `into`'s remote machine,
    /// attaching each kept path in order.
    pub(crate) fn upload_files(&self, into: Input, paths: Vec<PathBuf>) {
        let environment = self.input_environment(into);
        let tab = self.view.content.active().cloned();
        let Some(link) = self.link_in(&environment).cloned() else {
            self.background(async {
                vec![Msg::Notice(
                    "The work machine is no longer connected".into(),
                )]
            });
            return;
        };
        self.background(async move {
            let mut out = Vec::new();
            let mut asked = Vec::new();
            for path in paths {
                let name = chip_name(&path);
                let read = tokio::task::spawn_blocking({
                    let path = path.clone();
                    move || std::fs::read(path)
                })
                .await;
                let bytes = match read {
                    Ok(Ok(bytes)) => bytes,
                    Ok(Err(error)) => {
                        out.push(Msg::Notice(format!("Cannot read {name}: {error}")));
                        continue;
                    }
                    Err(error) => {
                        out.push(Msg::Notice(format!("Cannot read {name}: {error}")));
                        continue;
                    }
                };
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                let ask = if is_picture(&path) {
                    keep_ask(into, media_type(&path).into(), data)
                } else {
                    Ask::KeepFile {
                        name,
                        data,
                        persist: into != Input::Prompt,
                    }
                };
                asked.push(link.ask(ask));
            }
            for kept in asked {
                out.extend(attach_kept(into, &tab, kept.await));
            }
            out
        });
    }
}

fn keep_ask(input: Input, mime: String, data: String) -> Ask {
    match input {
        Input::Prompt => Ask::KeepImage { mime, data },
        Input::NewTask | Input::LocalIssue | Input::IssueEdit => Ask::KeepAttachment { mime, data },
    }
}

fn attach_kept(input: Input, tab: &Option<Tab>, answer: Answer) -> Vec<Msg> {
    match answer {
        Answer::Kept { path } if input == Input::Prompt => vec![Msg::PromptAttach {
            tab: tab.clone(),
            paths: vec![path],
        }],
        Answer::Kept { path } => vec![Msg::Attach {
            into: input,
            paths: vec![path],
        }],
        other => {
            vec![Msg::Notice(failure(other).unwrap_or_else(|| {
                "The work host did not confirm the upload".into()
            }))]
        }
    }
}

fn chip_name(path: &Path) -> String {
    let whole = path.to_string_lossy();
    if is_address(path) {
        let bare = whole.split_once("://").map_or(&*whole, |(_, rest)| rest);
        return bare.trim_end_matches('/').to_string();
    }
    path.file_name()
        .map_or_else(|| whole.to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_paired_machines_arms_no_remote_timer() {
        let state = State::default();
        assert!(!state.has_remotes());
        assert!(state.machines.next_look.is_none());
    }

    #[test]
    fn replacing_an_environment_generation_invalidates_prior_events() {
        let mut machines = Machines::default();
        let env = EnvironmentId::new("box");
        let first = machines.register(env.clone());
        assert!(machines.is_current(&env, first));
        let second = machines.register(env.clone());
        assert!(!machines.is_current(&env, first));
        assert!(machines.is_current(&env, second));
        machines.remove(&env);
        assert!(!machines.is_current(&env, second));
    }

    #[test]
    fn pair_again_is_consumed_once() {
        let mut state = State::default();
        *state.parts.borrow_mut() = vec![crate::forms::part()];
        state.pair_again("box.local:47130".into(), "Box".into());
        assert!(state.view.overlays.adding);
        assert_eq!(
            state.take_pair_again(),
            Some(("box.local:47130".into(), "Box".into()))
        );
        assert_eq!(state.take_pair_again(), None);
    }

    #[test]
    fn keep_ask_uses_image_for_prompt_and_attachment_for_forms() {
        assert!(matches!(
            keep_ask(Input::Prompt, "image/png".into(), "AA==".into()),
            Ask::KeepImage { .. }
        ));
        assert!(matches!(
            keep_ask(Input::NewTask, "image/png".into(), "AA==".into()),
            Ask::KeepAttachment { .. }
        ));
    }
}
