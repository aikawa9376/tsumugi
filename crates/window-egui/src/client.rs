use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    content,
    overlay::{self, Holder},
    sidebar::Panel,
};

use eframe::egui;
use tsumugi_core::{
    catch_up,
    effect::Effect,
    host::{Hosts, Readings},
    msg::Msg,
    picker::commands::Do,
    state::ViewState,
    tree::Place,
    update::step,
};
use tsumugi_model::{EnvironmentId, paths};
use tsumugi_protocol::{Answer, Ask as HostAsk, Event, Told};
use tsumugi_window_shared::link::{Link, Links, Route, Toward, journal_root};

use crate::machines::{HostSignal, Machines};

const UNAVAILABLE: &str = "This action is unavailable in this window";

#[derive(Default)]
pub struct State {
    pub metrics: crate::metrics::Frames,
    pub(crate) focus_frame: crate::focus_trail::Frame,
    pub editors: crate::conversation::Editors,
    pub recalls: std::cell::Cell<Vec<crate::conversation::Recall>>,
    home: Option<(egui::Context, mpsc::Sender<String>, mpsc::Receiver<String>)>,
    pub preferences: crate::preferences::Preferences,
    pub terminals: crate::terminal::Hub,
    pub(crate) logins: crate::logins::Logins,
    pub view: ViewState,
    pub hosts: Hosts,
    pub readings: Readings,
    pub links: Option<Links<Link>>,
    pub machines: Machines,
    pub runtime: Option<tokio::runtime::Handle>,
    stop_runtime: Option<tokio::sync::oneshot::Sender<()>>,
    pub revision: u64,
    pub retain: Vec<crate::pane_router::Live>,
    preview: Option<(Instant, u64)>,
    /// The kinds of effects nobody here carries out, of which the user was told.
    skipped: std::collections::BTreeSet<String>,
    /// When the prompt on its way is taken back, and its number.
    compose: Option<(Instant, u64)>,
    started: Option<mpsc::Receiver<crate::conversation::draft::Started>>,
    pub report: std::cell::RefCell<crate::chrome::sheets::Reading>,
    pub moved: crate::chrome::sheets::Moved,
    pub glimpse: std::cell::RefCell<crate::chrome::lists::Glimpse>,
    /// Asks of the host still to be answered, each with what it leads to.
    asks: std::cell::RefCell<Vec<mpsc::Receiver<Vec<Msg>>>>,
    /// What each stage adds; empty in a test.
    pub parts: std::cell::RefCell<Vec<Box<dyn crate::part::Part>>>,
    notice: Option<(Instant, u64, String)>,
    state_file: Option<std::path::PathBuf>,
    pub(crate) events_tx: Option<mpsc::Sender<HostSignal>>,
    events: Option<mpsc::Receiver<HostSignal>>,
    pub problem: Option<String>,
    /// What the user calls the environment the window is opened in.
    own: String,
}

impl State {
    pub fn open(ctx: egui::Context) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let mut state = Self {
            home: Some((ctx.clone(), tx, rx)),
            parts: crate::part::all().into(),
            own: tsumugi_window_shared::environments::active_name(),
            ..Self::default()
        };
        state.view.extra_viewers = crate::viewers::EXTRA_VIEWERS;
        let route = Route::selected(&paths::instance_state().join("execution.toml"));
        let own_env = route.environment.clone();
        let (link, events) = match route.toward {
            Ok(Toward::Local {
                host,
                terminal,
                work,
            }) => {
                let to = crate::machines::work_host(host, &terminal, &work);
                let (link, events, _) = Link::open(to, terminal, route.scope);
                (link, events)
            }
            Ok(Toward::Remote(target)) => {
                let route = Route {
                    environment: own_env.clone(),
                    scope: route.scope,
                    toward: Ok(Toward::Remote(target)),
                };
                let journal = journal_root(&paths::instance_state(), None);
                let (link, events, _) = Link::selected(route, crate::machines::work_host, journal);
                (link, events)
            }
            Err(text) => {
                state.problem = Some(text);
                return Ok(state);
            }
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        state.runtime = Some(runtime.handle().clone());
        state.stop_runtime = Some(stop_tx);
        std::thread::Builder::new()
            .name("egui host events".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = stop_rx.await;
                });
            })?;
        let (events_tx, events_rx) = mpsc::channel();
        state.events_tx = Some(events_tx);
        state.events = Some(events_rx);
        let remote = link.remote_status().is_some();
        let generation = state.machines.register(own_env.clone());
        state.links = Some(Links::new(own_env.clone(), link.clone()));
        state.spawn_listener(own_env.clone(), generation, events, &link);
        state.dispatch(Msg::Opened {
            home: paths::home(),
            environment: own_env.clone(),
        });
        if remote {
            state.dispatch(Msg::OnWorkMachine(own_env));
        }
        let file = tsumugi_window_shared::window_socket::kept_path("content.json");
        let kept = std::fs::read_to_string(&file)
            .map(|s| content::read_kept(&s))
            .unwrap_or_default();
        state.state_file = Some(file);
        state.dispatch(Msg::ContentOpened {
            kept,
            scratch: state.view.config.scratch.clone(),
        });
        state.follow_preferences(state.context().cloned().unwrap_or_default())?;
        state.look_at_remotes();
        state.publish();
        Ok(state)
    }

    pub fn name(&self, environment: &EnvironmentId) -> String {
        if *environment == self.view.hosts.environment {
            return self.own.clone();
        }
        self.hosts.name(environment)
    }

    pub fn context(&self) -> Option<&egui::Context> {
        self.home.as_ref().map(|(ctx, ..)| ctx)
    }

    /// Reads or acknowledges what happened, on the connection it was shown on.
    fn catch_up(
        &mut self,
        view: u64,
        environment: EnvironmentId,
        epoch: u64,
        operation: catch_up::Operation,
    ) {
        let (Some(runtime), Some((ctx, ..))) = (&self.runtime, &self.home) else {
            return;
        };
        let Some(link) = self.link_in(&environment).cloned() else {
            self.dispatch(Msg::CatchUpConnection {
                view,
                connection: None,
            });
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        runtime.spawn(async move {
            let answer = link.ask_catch_up_on(epoch, operation).await;
            let _ = tx.send(vec![
                Msg::CatchUpConnection {
                    view,
                    connection: link.catch_up_connection(),
                },
                Msg::CatchUpResult {
                    view,
                    epoch,
                    operation,
                    answer,
                    at_ms: tsumugi_model::time::now_ms(),
                },
            ]);
            ctx.request_repaint();
        });
        self.asks.borrow_mut().push(rx);
    }

    /// Runs, keeps or deletes a saved command; whether this window can.
    fn saved_command(&mut self, done: &Do) -> bool {
        let (Do::Run {
            place: Place { environment, .. },
            ..
        }
        | Do::Save { environment, .. }
        | Do::Delete { environment, .. }) = done;
        if !self.reaches(environment) {
            return false;
        }
        let environment = environment.clone();
        let ask = match done.clone() {
            Do::Run {
                place,
                label,
                script,
                behind,
            } => {
                return self.terminals.run(&self.view, place, label, script, behind);
            }
            Do::Save { command, .. } => HostAsk::SaveCommand(command),
            Do::Delete { id, .. } => HostAsk::DeleteSavedCommand { id },
        };
        self.ask_in(&environment, ask, |answer| match answer {
            Answer::Done => vec![],
            Answer::Failed { text } | Answer::Unconfirmed { text } => vec![Msg::Notice(text)],
            _ => vec![Msg::Notice(
                "The work host did not confirm the saved command change".into(),
            )],
        });
        true
    }

    /// Asks `environment`'s host, and does what `then` makes of its answer.
    pub fn ask_in(
        &self,
        environment: &EnvironmentId,
        ask: HostAsk,
        then: impl FnOnce(Answer) -> Vec<Msg> + Send + 'static,
    ) {
        let (Some(runtime), Some((ctx, ..))) = (&self.runtime, &self.home) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match self.link_in(environment) {
            Some(link) => {
                let answer = link.ask(ask);
                runtime.spawn(async move {
                    let _ = tx.send(then(answer.await));
                    ctx.request_repaint();
                });
            }
            None => {
                let _ = tx.send(then(Answer::Failed {
                    text: "The work machine is no longer connected".into(),
                }));
                ctx.request_repaint();
            }
        }
        self.asks.borrow_mut().push(rx);
    }

    /// Nobody here carries out `effect`: whether the user is to be told, once
    /// for each kind.
    fn unsupported(&mut self, effect: &impl std::fmt::Debug) -> bool {
        let name = effect_name(effect);
        eprintln!("skipped {name}");
        !typed(&name) && self.skipped.insert(name)
    }

    /// Dispatches what `work` comes to, which no frame waits for.
    pub fn background(&self, work: impl Future<Output = Vec<Msg>> + Send + 'static) {
        if let (Some(runtime), Some((ctx, ..))) = (&self.runtime, &self.home) {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            runtime.spawn(async move {
                let _ = tx.send(work.await);
                ctx.request_repaint();
            });
            self.asks.borrow_mut().push(rx);
        }
    }

    pub fn receive(&mut self) {
        self.receive_preferences();
        if self.machines.take_refresh_catalog() {
            self.follow_catalog();
        }
        let mut told = Vec::new();
        self.asks.borrow_mut().retain(|rx| match rx.try_recv() {
            Ok(msgs) => {
                told.extend(msgs);
                false
            }
            Err(e) => e == mpsc::TryRecvError::Empty,
        });
        for msg in told {
            self.dispatch(msg);
        }
        if let Some(Ok(started)) = self.started.as_ref().map(mpsc::Receiver::try_recv) {
            self.started = None;
            match started {
                Ok((draft, id)) => {
                    let env = draft.environment().clone();
                    self.editors.started(&draft);
                    self.dispatch(Msg::Relist);
                    self.dispatch(Msg::Replace {
                        from: draft,
                        to: content::Tab::Session(env, id),
                    });
                    self.dispatch(Msg::PromptWent(true));
                }
                Err(text) => {
                    self.dispatch(Msg::PromptWent(false));
                    self.dispatch(Msg::Notice(text));
                }
            }
        }
        if let Some((_, _, rx)) = &self.home
            && let Ok(text) = rx.try_recv()
        {
            self.problem = Some(text);
        }
        for msg in self.terminals.shell_reply(&self.view) {
            self.dispatch(msg);
        }
        // A host lists a terminal before it answers that it started, so what it
        // told is taken before the terminals it started.
        let mut remote_changed = false;
        while let Some(signal) = self.events.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match signal {
                HostSignal::Changed => remote_changed = true,
                HostSignal::Event(environment, generation, event) => {
                    if !self.machines.is_current(&environment, generation) {
                        continue;
                    }
                    if environment == self.view.hosts.environment {
                        match &*event {
                            Event::Snapshot(_) => self.problem = None,
                            Event::Told(Told::Failure { text }) => {
                                self.problem = Some(text.clone())
                            }
                            Event::Refused { .. } => {
                                self.problem = Some("Incompatible work host".into())
                            }
                            _ => {}
                        }
                    }
                    self.dispatch(Msg::Host {
                        environment,
                        event: *event,
                    });
                }
            }
        }
        self.check_broadcast();
        for msg in self.terminals.receive(&self.view) {
            // What waits to be let go at the next draw was told before this
            // terminal came, and would take the pane it came with.
            if let Msg::TerminalOpened {
                environment,
                terminal,
            } = &msg
            {
                for live in &mut self.retain {
                    if live.environment == *environment {
                        live.terminals.insert(terminal.id);
                    }
                }
            }
            self.dispatch(msg);
        }
        if remote_changed {
            self.look_at_remotes();
        }
    }

    pub fn timers(&mut self, ctx: &egui::Context) {
        self.remote_timers(ctx);
        let now = Instant::now();
        if let Some(text) = self.terminals.clone().foreground(self, ctx, now) {
            self.dispatch(Msg::Notice(text));
        }
        if let Some((at, id)) = self.preview {
            if at <= now {
                self.preview = None;
                self.dispatch(Msg::PreviewDue(id));
            } else {
                ctx.request_repaint_after(at - now);
            }
        }
        if let Some((at, asked)) = self.compose {
            if at <= now {
                self.compose = None;
                self.dispatch(Msg::ComposeLapsed(asked));
            } else {
                ctx.request_repaint_after(at - now);
            }
        }
        if let Some((at, ..)) = &self.notice {
            if *at <= now {
                if let Some((_, notice, text)) = self.notice.take() {
                    self.dispatch(Msg::NoticeLapsed { notice, text });
                }
            } else {
                ctx.request_repaint_after(*at - now);
            }
        }
    }

    fn check_broadcast(&mut self) {
        if tsumugi_core::content::broadcast::enabled(&self.view)
            && self.terminals.broadcast_targets(&self.view).is_empty()
        {
            self.dispatch(Msg::BroadcastUnavailable);
        }
    }

    pub fn dispatch(&mut self, msg: Msg) {
        if let Some(chosen) = self.terminals.hint_key(&msg) {
            for msg in chosen {
                // A hint belongs only to the pane that offered it.
                self.dispatch_inner(msg, false);
            }
            return;
        }
        // A key may dismiss the overlay that originally held it.
        let share = tsumugi_core::content::broadcast::accepts_input(&self.view);
        self.dispatch_inner(msg, share);
    }

    fn dispatch_inner(&mut self, mut msg: Msg, share: bool) {
        if let Msg::PromptTaken(taken) = &mut msg
            && taken.tab.is_none()
        {
            if !self.view.prompt.still_taking(None) {
                return;
            }
            if self.view.content.active().is_some() {
                self.dispatch(Msg::PromptRetained);
                return;
            }
            // The core assigns the draft its identity and the pending launch options.
            self.dispatch(Msg::Draft {
                worktree: self.view.config.scratch.clone(),
                write: false,
            });
            let Some(tab @ content::Tab::Draft { .. }) = self.view.content.active() else {
                self.dispatch(Msg::PromptRetained);
                return;
            };
            taken.agent = content::agent_of(&self.view, Some(tab));
            taken.tab = Some(tab.clone());
        }
        let timing = crate::DESKTOP
            .get()
            .and_then(|_| tsumugi_window_shared::metrics::Start::new(&msg, &self.view));
        if !matches!(
            &msg,
            Msg::WindowMoveOver { .. } | Msg::WindowDragMove(_) | Msg::RenameText { .. }
        ) {
            self.revision = self.revision.wrapping_add(1);
        }
        self.terminals.probe_message(&self.view, &mut msg);
        if let Msg::Perform { action, .. } = &msg {
            self.terminals.shell_action(&self.view, action);
        }
        let asked = matches!(&msg, Msg::MenuRun { .. } | Msg::PickerChoose(_))
            || matches!(&msg, Msg::PickerKey(key) if key.key == "Enter");
        let mut missing = false;
        if let Msg::Key { .. } = &msg {
            self.editors.key_pressed(&mut self.view);
        }
        if let Msg::Key { probe, .. } | Msg::Perform { probe, .. } = &mut msg {
            probe.prompt_busy = self.editors.prompt_busy(self.view.content.active());
            probe.inserting = self.view.prompt.mode.0.starts_with("insert");
        }
        // Not drawn yet: `]]` would take the keys where nothing shows them.
        if !self.parts.borrow().iter().any(|p| p.details()) {
            self.view.chrome.panels.layout.show_details = false;
        }
        if let Msg::Host {
            environment,
            event: Event::Snapshot(_),
        }
        | Msg::EnvironmentRemoved(environment) = &msg
        {
            self.preferences.written.forget_check(environment);
        }
        let from_host = matches!(msg, Msg::Host { .. });
        let paired = matches!(msg, Msg::AddingPaired);
        let effects = step(&mut self.view, msg);
        self.editors.focus_changed(&mut self.view);
        let measurement = timing.and_then(|start| start.measure(&self.view, &effects));
        if from_host {
            self.keep_preferences();
        }
        if paired {
            self.follow_catalog();
        }
        for effect in effects {
            if self.links.is_some()
                && matches!(
                    &effect,
                    Effect::Open { environment, .. }
                        | Effect::Reveal { environment, .. }
                        | Effect::OpenPort { environment, .. }
                        | Effect::Viewer { environment, .. }
                        if !self.reaches(environment)
                )
            {
                continue;
            }
            if let Some(why) =
                tsumugi_window_shared::connection::refused(&effect, |e| self.is_remote(e))
            {
                self.dispatch(Msg::Notice(why.into()));
                continue;
            }
            let mut out = Vec::new();
            let left = self
                .parts
                .borrow_mut()
                .iter_mut()
                .try_fold(effect, |effect, part| part.effect(self, effect, &mut out));
            for msg in out {
                self.dispatch(msg);
            }
            let Some(effect) = left else { continue };
            match effect {
                Effect::Host {
                    environment,
                    request,
                } if self.reaches(&environment) => {
                    if let tsumugi_protocol::Request::TerminalOpened { terminal } = &request {
                        self.terminals.opened(&environment, terminal.id);
                    }
                    if let Some(link) = self.link_in(&environment) {
                        link.send(request);
                    }
                }
                Effect::PromptRecall {
                    tab: Some(tab),
                    back,
                    sent,
                } => self.recalls.get_mut().push((tab, back, sent)),
                Effect::PerformKey(action, key) => self.dispatch(Msg::Perform {
                    action,
                    key: Some(key),
                    probe: Box::default(),
                }),
                Effect::Perform(action) => self.dispatch(Msg::Perform {
                    action,
                    key: None,
                    probe: Box::default(),
                }),
                Effect::Notice(text) => self.dispatch(Msg::Notice(text)),
                Effect::LapseCompose { asked, after } => {
                    self.compose = Some((Instant::now() + after, asked));
                }
                Effect::StartDraft(start) => {
                    self.compose = None;
                    if let Some((ctx, ..)) = &self.home {
                        let (tx, rx) = mpsc::channel();
                        crate::conversation::draft::start(self, *start, tx, ctx.clone());
                        self.started = Some(rx);
                    }
                }
                effect @ (Effect::Resume { .. } | Effect::Fork { .. })
                    if matches!(&effect, Effect::Resume { environment, .. } | Effect::Fork { environment, .. }
                        if self.reaches(environment)) =>
                {
                    let fork = matches!(effect, Effect::Fork { .. });
                    if let Effect::Resume { environment, past } | Effect::Fork { environment, past } =
                        effect
                        && let Some((ctx, ..)) = &self.home
                    {
                        let (tx, rx) = mpsc::channel();
                        let ctx = ctx.clone();
                        crate::conversation::draft::resume(self, environment, past, fork, tx, ctx);
                        self.asks.borrow_mut().push(rx);
                    }
                }
                Effect::BringBack { environment, ids } if self.reaches(&environment) => {
                    let env = environment.clone();
                    self.ask_in(&env, HostAsk::BringBack { ids }, |answer| match answer {
                        Answer::BroughtBack { outcomes } => vec![
                            Msg::BroughtBack {
                                environment,
                                outcomes,
                            },
                            Msg::Relist,
                        ],
                        Answer::Failed { text } => vec![Msg::Notice(text), Msg::Relist],
                        _ => vec![Msg::Relist],
                    })
                }
                Effect::LetGo { environment, ids } if self.reaches(&environment) => self.ask_in(
                    &environment,
                    HostAsk::LetGo { ids },
                    |answer| match answer {
                        Answer::Failed { text } => vec![Msg::Notice(text), Msg::Relist],
                        _ => vec![Msg::Relist],
                    },
                ),
                Effect::CatchUpAsk {
                    view,
                    environment,
                    epoch,
                    operation,
                } if self.reaches(&environment) => {
                    self.catch_up(view, environment, epoch, operation)
                }
                Effect::ScrollKeysHelp(lines) => self.moved.lines(lines),
                Effect::ScrollReport(scroll) | Effect::ScrollEnded(scroll) => self.moved.by(scroll),
                Effect::ShowEnded(environment, code) => {
                    self.dispatch(Msg::EndedShow(environment, code))
                }
                Effect::AskEnded {
                    environment,
                    code,
                    asked,
                } if self.reaches(&environment) => self.ask_in(
                    &environment,
                    HostAsk::ReadEndedSession { code },
                    move |answer| {
                        let answer = Box::new(answer);
                        vec![Msg::EndedRead { asked, answer }]
                    },
                ),
                Effect::AskEndedSummary {
                    environment,
                    code,
                    asked,
                } if self.reaches(&environment) => self.ask_in(
                    &environment,
                    HostAsk::SummarizeEndedSession { code },
                    move |answer| {
                        let answer = Box::new(answer);
                        vec![Msg::EndedSummarized { asked, answer }]
                    },
                ),
                Effect::Layout(action) => {
                    use tsumugi_core::picker::layouts::Do as Layout;
                    let (place, ask) = match action {
                        Layout::Open(batch) => {
                            if !self.terminals.layout(&self.view, batch) {
                                self.dispatch(Msg::Notice(
                                    "The work machine is unavailable".into(),
                                ));
                            }
                            continue;
                        }
                        Layout::Save { place, layout } => {
                            let dir = place.worktree.clone();
                            (place, HostAsk::SaveLayoutTemplate { dir, layout })
                        }
                        Layout::Delete { place, id } => {
                            (place, HostAsk::DeleteLayoutTemplate { id })
                        }
                    };
                    self.ask_in(&place.environment, ask, |answer| match answer {
                        Answer::Done => vec![],
                        Answer::Failed { text } | Answer::Unconfirmed { text } => {
                            vec![Msg::Notice(text)]
                        }
                        _ => vec![Msg::Notice(
                            "The work host did not confirm the layout change".into(),
                        )],
                    });
                }
                Effect::SavedCommand(done) if self.saved_command(&done) => {}
                Effect::Copy { text, done } => {
                    if let Some((ctx, ..)) = &self.home {
                        ctx.copy_text(text);
                    }
                    self.dispatch(Msg::Notice(done));
                }
                // Drawn from what the window holds.
                Effect::Zoom(_) => {}
                // The editor keeps what is written until it went.
                Effect::PromptRestore { .. } => {}
                Effect::PreviewSoon(id) => {
                    self.preview = Some((Instant::now() + Duration::from_millis(120), id))
                }
                Effect::LapseNotice {
                    notice,
                    text,
                    after,
                } => self.notice = Some((Instant::now() + after, notice, text)),
                Effect::FilterFocus(on) => self.dispatch(match self.view.sidebar.panel {
                    Panel::Tree => Msg::TreeFiltering(on),
                    Panel::Agents => Msg::SidebarFiltering(on),
                }),
                Effect::KeepContent(kept) => {
                    if let Some(file) = &self.state_file {
                        let tmp = file.with_extension("tmp");
                        if let Err(e) = std::fs::write(&tmp, content::kept_text(&kept))
                            .and_then(|_| std::fs::rename(tmp, file))
                        {
                            self.problem = Some(e.to_string());
                        }
                    }
                }
                Effect::KeepPanes {
                    environment,
                    sessions,
                    terminals,
                } => {
                    self.editors.retain(&environment, &sessions);
                    self.retain.push(crate::pane_router::Live {
                        environment,
                        sessions,
                        terminals,
                    });
                }
                Effect::ChangeProject { environment, ask } if self.reaches(&environment) => self
                    .ask_in(&environment, ask, |answer| match answer {
                        Answer::Done => Vec::new(),
                        Answer::Failed { text } | Answer::Unconfirmed { text } => {
                            vec![Msg::Notice(text)]
                        }
                        answer => vec![Msg::Notice(format!("the work host answered {answer:?}"))],
                    }),
                Effect::EnvironmentClosed(environment) => self.close_environment(&environment),
                Effect::RetryEnvironment(environment) => self.retry_remote(&environment),
                Effect::PairAgain(environment) => {
                    match tsumugi_window_shared::connection::work_machine(&environment) {
                        Some(machine) => self.pair_again(machine.address, self.name(&environment)),
                        None => self.dispatch(Msg::Notice(
                            "this computer has no work machine to pair with".into(),
                        )),
                    }
                }
                Effect::OpenRemoteEditor(environment) => self.open_remote_editor(&environment),
                Effect::UploadFiles { into, paths } => self.upload_files(into, paths),
                Effect::Host { request, .. } => missing |= self.unsupported(&request) || asked,
                ref e @ Effect::ReadConsole(_) if self.terminals.effect(&self.view, e) => {
                    self.dispatch(Msg::ReadingStarted)
                }
                Effect::ConsoleHints(action) => {
                    if let Some(msg) = self.terminals.hints(&self.view, action) {
                        self.dispatch(msg);
                    }
                }
                Effect::ConsoleSearch => {
                    if let Some(msg) = self.terminals.search(&self.view) {
                        self.dispatch(msg);
                    }
                }
                ref e if self.editors.effect(&self.view, e) => {}
                ref e @ (Effect::PaneText { .. } | Effect::PaneKey(_)) if !share => {
                    self.terminals.focused_effect(&self.view, e);
                }
                ref e if self.terminals.effect(&self.view, e) => {}
                // No live reader or editor remains to update.
                Effect::ConsoleLive | Effect::PromptRecall { tab: None, .. } => {}
                other => missing |= self.unsupported(&other) || asked,
            }
        }
        self.check_broadcast();
        if self.put_away_unseen() || missing && !from_host {
            self.dispatch(Msg::Notice(UNAVAILABLE.into()));
        }
        if let Some(measurement) = measurement {
            self.metrics.pending.push(measurement.handled());
        }
    }

    /// Closes what the core opened and this window does not draw, which would
    /// hold the keys unseen. Whether there was any.
    fn put_away_unseen(&mut self) -> bool {
        let read = crate::chrome::issue::open(&self.view).is_some();
        let picking = crate::chrome::picker::open(&self.view).is_some();
        let parts = self.parts.borrow();
        let view = &self.view;
        let unseen = overlay::holding(&view.overlays, &view.picker, &view.chrome)
            .into_iter()
            .any(|h| match h {
                Holder::Menu
                | Holder::KeysHelp
                | Holder::Report
                | Holder::Ended
                | Holder::Rename
                | Holder::Confirm
                | Holder::PaneHints
                | Holder::Switcher => false,
                Holder::LocalIssues => !read,
                Holder::Picker => !picking,
                _ => true,
            } && !parts.iter().any(|p| p.draws(view, h)));
        if unseen {
            let view = &mut self.view;
            let old = std::mem::take(&mut view.overlays);
            view.overlays = overlay::Overlays {
                menu: old.menu,
                report: old.report,
                ended: old.ended,
                confirm: old.confirm,
                rename: old.rename,
                switcher: old.switcher,
                pane_hints: old.pane_hints,
                local_issues: old.local_issues.filter(|_| read),
                drafts: old.drafts,
                banner: old.banner,
                discards: old.discards,
                ended_asked: old.ended_asked,
                // A countdown holds nothing that would have to be drawn.
                capture: old.capture.filter(|c| !c.choosing()),
                captures: old.captures,
                ..Default::default()
            };
            view.picker.open = view.picker.open.take().filter(|_| picking);
        }
        unseen
    }

    pub fn publish(&mut self) {
        let hosts = &self.view.hosts;
        if !hosts.same_but_details(&self.hosts) {
            self.hosts = hosts.without_details();
        }
        if !hosts.same_readings(&self.readings) {
            self.readings = hosts.readings();
        }
    }
}

/// The name of `effect`, without what it holds.
fn effect_name(effect: &impl std::fmt::Debug) -> String {
    let debug = format!("{effect:?}");
    let name = debug.split([' ', '(', '{']).next().unwrap_or("unknown");
    name.to_owned()
}

/// Whether `name` is of typing, which finds nobody where nothing runs.
fn typed(name: &str) -> bool {
    ["Pane", "Prompt", "Read", "Console"]
        .iter()
        .any(|kind| name.starts_with(kind))
}

#[test]
fn what_nobody_carries_out_is_told_once_and_typing_never() {
    let mut state = State::default();
    let effect = Effect::Notice("text".into());
    assert_eq!(effect_name(&effect), "Notice");
    assert!(state.unsupported(&effect));
    assert!(!state.unsupported(&effect));
    let typed = Effect::PromptKey(tsumugi_model::Key::new("i"));
    assert!(!state.unsupported(&typed));
}

#[test]
fn pane_hints_survive_put_away_unseen() {
    use tsumugi_core::actions::Action;
    let mut state = State::default();
    let env = state.view.hosts.environment.clone();
    state
        .view
        .content
        .windows
        .open(content::Tab::Terminal(env.clone(), 1));
    state
        .view
        .content
        .windows
        .split(content::Axis::Row, content::Tab::Terminal(env, 2));
    state.dispatch(Msg::Window(Action::WindowJump));
    assert!(!state.put_away_unseen());
    assert_eq!(overlay::holder(&state.view), Some(Holder::PaneHints));
}
