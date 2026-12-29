use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    content::{self, Opening},
    overlay::{self, Holder, confirm::Ask},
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
use tsumugi_protocol::{Answer, Ask as HostAsk, Event, Request, Told};
use tsumugi_window_shared::link::{Link, Route, Toward};

/// Said of what this window does not do yet.
const NOT_YET: &str = "Not in this window yet: use the old Tsumugi window for it";

#[derive(Default)]
pub struct State {
    pub editors: crate::conversation::Editors,
    pub recalls: std::cell::Cell<Vec<crate::conversation::Recall>>,
    home: Option<(egui::Context, mpsc::Sender<String>, mpsc::Receiver<String>)>,
    pub preferences: crate::preferences::Preferences,
    pub terminals: crate::terminal::Hub,
    pub view: ViewState,
    pub hosts: Hosts,
    pub readings: Readings,
    pub link: Option<Link>,
    pub runtime: Option<tokio::runtime::Handle>,
    pub revision: u64,
    pub retain: Vec<crate::pane_router::Live>,
    preview: Option<(Instant, u64)>,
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
    events: Option<mpsc::Receiver<Event>>,
    pub problem: Option<String>,
    /// What the user calls the environment the window is opened in.
    own: String,
}

pub fn allowed(request: &Request) -> bool {
    matches!(
        request,
        Request::Hello { .. }
            | Request::Watch(_)
            | Request::Snapshot
            | Request::ReadAgain
            | Request::Relist
            | Request::History { .. }
            | Request::CommandsWanted
            | Request::Rename { .. }
            | Request::TerminalOpened { .. }
            | Request::TerminalClosed { .. }
            | Request::Release { .. }
            | Request::Redrawn { .. }
            | Request::Typed { .. }
            | Request::Compose { .. }
    )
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
        let route = Route::selected(&paths::instance_state().join("execution.toml"));
        let (host, terminal) = match route.toward {
            Ok(Toward::Local { host, terminal, .. }) => (host, terminal),
            other => {
                state.problem = Some(
                    other
                        .err()
                        .unwrap_or_else(|| "The preview supports local hosts only".into()),
                );
                return Ok(state);
            }
        };
        let (link, mut events) = Link::observe(host, terminal, route.scope);
        let mut connection = link.watch_connection();
        let (tx, rx) = mpsc::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        state.runtime = Some(runtime.handle().clone());
        std::thread::Builder::new()
            .name("egui host events".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let mut failure = None;
                    loop {
                        tokio::select! {
                            event = events.recv() => {
                                let Some(event) = event else { break };
                                if let Event::Told(Told::Failure { text }) = &event {
                                    if failure.as_ref() == Some(text) { continue; }
                                    failure = Some(text.clone());
                                } else {
                                    failure = None;
                                }
                                if tx.send(event).is_err() { break; }
                            }
                            change = connection.changed() => if change.is_err() { break; },
                        }
                        ctx.request_repaint();
                    }
                });
            })?;
        state.link = Some(link);
        state.events = Some(rx);
        state.dispatch(Msg::Opened {
            home: paths::home(),
            environment: route.environment,
        });
        let file = paths::instance_state().join("egui-content.json");
        let kept = std::fs::read_to_string(&file)
            .map(|s| content::read_kept(&s))
            .unwrap_or_default();
        state.state_file = Some(file);
        state.dispatch(Msg::ContentOpened {
            kept,
            scratch: state.view.config.scratch.clone(),
        });
        state.follow_preferences(state.context().cloned().unwrap_or_default())?;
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

    pub fn connected(&self) -> bool {
        self.link.as_ref().and_then(Link::writable_epoch).is_some()
    }

    /// Reads or acknowledges what happened, on the connection it was shown on.
    fn catch_up(&mut self, view: u64, epoch: u64, operation: catch_up::Operation) {
        let (Some(link), Some(runtime), Some((ctx, ..))) =
            (self.link.clone(), &self.runtime, &self.home)
        else {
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
        if *environment != self.view.hosts.environment {
            return false;
        }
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
        self.ask(ask, |answer| match answer {
            Answer::Done => vec![],
            Answer::Failed { text } | Answer::Unconfirmed { text } => vec![Msg::Notice(text)],
            _ => vec![Msg::Notice(
                "The work host did not confirm the saved command change".into(),
            )],
        });
        true
    }

    /// Asks the host, and does what `then` makes of its answer.
    pub fn ask(&self, ask: HostAsk, then: impl FnOnce(Answer) -> Vec<Msg> + Send + 'static) {
        if let (Some(link), Some(runtime), Some((ctx, ..))) =
            (&self.link, &self.runtime, &self.home)
        {
            let (tx, rx) = mpsc::channel();
            let (answer, ctx) = (link.ask(ask), ctx.clone());
            runtime.spawn(async move {
                let _ = tx.send(then(answer.await));
                ctx.request_repaint();
            });
            self.asks.borrow_mut().push(rx);
        }
    }

    pub fn receive(&mut self) {
        self.receive_preferences();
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
        for msg in self.terminals.receive() {
            self.dispatch(msg);
        }
        while let Some(event) = self.events.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match &event {
                Event::Snapshot(_) => self.problem = None,
                Event::Told(Told::Failure { text }) => self.problem = Some(text.clone()),
                Event::Refused { .. } => self.problem = Some("Incompatible work host".into()),
                _ => {}
            }
            self.dispatch(Msg::Host {
                environment: self.view.hosts.environment.clone(),
                event,
            });
        }
    }

    pub fn timers(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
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

    pub fn dispatch(&mut self, mut msg: Msg) {
        if !matches!(
            &msg,
            Msg::WindowMoveOver { .. } | Msg::WindowDragMove(_) | Msg::RenameText { .. }
        ) {
            self.revision = self.revision.wrapping_add(1);
        }
        let opening_home = matches!(
            &msg,
            Msg::OpenRow {
                item: tsumugi_core::tree::nav::Item::Bot(..),
                ..
            }
        );
        let confirmed = match (&msg, &self.view.overlays.confirm) {
            // A key answers it too; what it comes to is the core's.
            (Msg::ConfirmAnswer(true) | Msg::HeldKey(_), Some(Ask::Stop(env, s))) => {
                Some((env.clone(), s.id.clone()))
            }
            _ => None,
        };
        self.terminals.probe_message(&self.view, &mut msg);
        let asked = matches!(&msg, Msg::MenuRun { .. } | Msg::PickerChoose(_))
            || matches!(&msg, Msg::PickerKey(key) if key.key == "Enter");
        let mut missing = false;
        if let Msg::Key { probe, .. } | Msg::Perform { probe, .. } = &mut msg {
            probe.inserting = self.view.prompt.mode.0.starts_with("insert");
        }
        // Not drawn yet: `]]` would take the keys where nothing shows them.
        if !self.parts.borrow().iter().any(|p| p.details()) {
            self.view.chrome.panels.layout.show_details = false;
        }
        let from_host = matches!(msg, Msg::Host { .. });
        let effects = step(&mut self.view, msg);
        if from_host {
            self.keep_preferences();
        }
        for effect in effects {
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
                } if self.can_send(&environment, &request) => {
                    if let Some(link) = &self.link {
                        link.send(request);
                    }
                }
                Effect::Host {
                    environment,
                    request: Request::Stop { session },
                } if confirmed
                    .as_ref()
                    .is_some_and(|(env, id)| env == &environment && *id == session.id)
                    && environment == self.view.hosts.environment =>
                {
                    if let Some(link) = &self.link {
                        link.send(Request::Stop { session });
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
                Effect::OpenFile {
                    environment,
                    path,
                    how: Opening::Existing,
                } => self.dispatch(Msg::OpenFile(environment, path)),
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
                        if *environment == self.view.hosts.environment) =>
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
                Effect::BringBack { environment, ids }
                    if environment == self.view.hosts.environment =>
                {
                    self.ask(HostAsk::BringBack { ids }, |answer| match answer {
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
                Effect::LetGo { environment, ids }
                    if environment == self.view.hosts.environment =>
                {
                    self.ask(HostAsk::LetGo { ids }, |answer| match answer {
                        Answer::Failed { text } => vec![Msg::Notice(text), Msg::Relist],
                        _ => vec![Msg::Relist],
                    })
                }
                Effect::CatchUpAsk {
                    view,
                    environment,
                    epoch,
                    operation,
                } if environment == self.view.hosts.environment => {
                    self.catch_up(view, epoch, operation)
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
                } if environment == self.view.hosts.environment => {
                    self.ask(HostAsk::ReadEndedSession { code }, move |answer| {
                        let answer = Box::new(answer);
                        vec![Msg::EndedRead { asked, answer }]
                    })
                }
                Effect::AskEndedSummary {
                    environment,
                    code,
                    asked,
                } if environment == self.view.hosts.environment => {
                    self.ask(HostAsk::SummarizeEndedSession { code }, move |answer| {
                        let answer = Box::new(answer);
                        vec![Msg::EndedSummarized { asked, answer }]
                    })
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
                // The old window keeps what was read; two would undo each other.
                Effect::KeepReads(_) => {}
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
                Effect::ChangeProject { environment, ask }
                    if opening_home
                        && environment == self.view.hosts.environment
                        && crate::conversation::home::allowed(&ask) =>
                {
                    if let (Some(link), Some(runtime), Some((ctx, tx, _))) =
                        (&self.link, &self.runtime, &self.home)
                    {
                        let (answer, tx, ctx) = (link.ask(ask), tx.clone(), ctx.clone());
                        runtime.spawn(async move {
                            if let Some(text) = tsumugi_window_shared::link::failure(answer.await) {
                                let _ = tx.send(text);
                                ctx.request_repaint();
                            }
                        });
                    }
                }
                Effect::Host { request, .. } => {
                    missing = true;
                    unsupported(&request);
                }
                ref e @ Effect::ReadConsole(_) if self.terminals.effect(&self.view, e) => {
                    self.dispatch(Msg::ReadingStarted)
                }
                ref e if self.editors.effect(&self.view, e) => {}
                ref e if self.terminals.effect(&self.view, e) => {}
                other => {
                    missing |= !matches!(
                        other,
                        Effect::PromptShow(_) | Effect::ConsoleLive | Effect::AskInputAfter { .. }
                    );
                    unsupported(&other);
                }
            }
        }
        if self.put_away_unseen() || asked && missing {
            self.dispatch(Msg::Notice(NOT_YET.into()));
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
                local_issues: old.local_issues.filter(|_| read),
                drafts: old.drafts,
                banner: old.banner,
                discards: old.discards,
                ended_asked: old.ended_asked,
                ..Default::default()
            };
            view.picker.open = view.picker.open.take().filter(|_| picking);
        }
        unseen
    }

    fn can_send(&self, environment: &EnvironmentId, request: &Request) -> bool {
        self.link.is_some()
            && environment == &self.view.hosts.environment
            && (allowed(request) || self.parts.borrow().iter().any(|p| p.allows(request)))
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

fn unsupported(effect: &impl std::fmt::Debug) {
    let debug = format!("{effect:?}");
    let name = debug.split([' ', '(', '{']).next().unwrap_or("unknown");
    eprintln!("Preview skipped {name}");
}
