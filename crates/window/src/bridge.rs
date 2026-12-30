//! The window's view state held for Dioxus: the state `step` changes, one
//! signal per slice for components to read, and the runner that carries out
//! what each message asks.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use dioxus::core::{Runtime, current_scope_id};
use dioxus::prelude::*;
use tsumugi_connect::Target;
use tsumugi_core::actions::Action;
use tsumugi_core::chrome::Chrome;
use tsumugi_core::config::Config;
use tsumugi_core::console::ConsoleView;
use tsumugi_core::content::{Area, ContentView, Tab, read_kept};
use tsumugi_core::details::Details;
use tsumugi_core::effect::Effect;
use tsumugi_core::host::{Host as HostView, Hosts, Readings};
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::{self, Holder, Overlays};
use tsumugi_core::picker::PickerView;
use tsumugi_core::prompt::PromptView;
use tsumugi_core::state::ViewState;
use tsumugi_core::tree::TreeView;
use tsumugi_core::update::step;
use tsumugi_model::{EnvironmentId, Key};
use tsumugi_protocol::{Answer, Ask, DetailsWork, Request};

use crate::layout::{Kept as _, Layout};
use crate::link::{Events, Link, Links, Route, journal_root};
use crate::paths::{home, instance_state};

mod effects;
mod remotes;
mod worktree_effects;

#[cfg(test)]
use effects::refused;
use effects::{content_path, mutes_path, organize_path, reads_path, run, shown_path};
pub(crate) use effects::{open, open_args, run_detached};
pub(crate) use remotes::work_host;

/// How long the window waits for the work before it is first drawn, so it
/// opens in the configuration's zoom and theme; a work host started for it
/// takes a moment.
const FIRST_WORK: std::time::Duration = std::time::Duration::from_secs(10);

/// How the window reaches the work host.
trait HostLink {
    fn send(&self, request: Request);
}

impl HostLink for Link {
    fn send(&self, request: Request) {
        Link::send(self, request);
    }
}

impl<L: HostLink + ?Sized> HostLink for Rc<L> {
    fn send(&self, request: Request) {
        (**self).send(request);
    }
}

/// What runs an effect handed to `App`.
type Handed<E = Effect> = Rc<dyn Fn(E)>;

/// The effects handed to `App` and what runs them. The view state takes in
/// the host's first answers before the window is drawn, so effects are
/// handed before anything runs them; they wait, and those handed later wait
/// behind them, so each runs in the order it was asked.
struct Handoff<E = Effect> {
    run: Option<Handed<E>>,
    waiting: VecDeque<E>,
}

impl<E> Default for Handoff<E> {
    fn default() -> Self {
        Self {
            run: None,
            waiting: VecDeque::new(),
        }
    }
}

impl<E> Handoff<E> {
    /// `effect` with what runs it now, or none while it waits.
    fn hand(&mut self, effect: E) -> Option<(Handed<E>, E)> {
        match &self.run {
            Some(run) if self.waiting.is_empty() => Some((run.clone(), effect)),
            _ => {
                self.waiting.push_back(effect);
                None
            }
        }
    }

    /// `run` runs the effects from now on, those waiting first.
    fn over(&mut self, run: Handed<E>) {
        self.run = Some(run);
    }

    /// The effect waiting longest, with what runs it, once something does.
    fn next_waiting(&mut self) -> Option<(Handed<E>, E)> {
        let run = self.run.clone()?;
        let effect = self.waiting.pop_front()?;
        Some((run, effect))
    }
}

/// What runs an action handed to `App`, with the key that ran it.
type Performer = Rc<dyn Fn(Action, Option<Key>)>;

/// What components read of the view state and how they change it. A slice's
/// signal is set only when `step` changed that slice, so a component reading
/// one slice redraws for it alone.
#[derive(Clone, Copy)]
pub(crate) struct AppCtx {
    view: CopyValue<ViewState>,
    links: CopyValue<Links<Rc<Link>>>,
    pub(crate) chrome: Signal<Chrome>,
    pub(crate) config: Signal<Config>,
    /// The host of the window's own environment, without what it read for
    /// the details.
    pub(crate) host: Signal<HostView>,
    /// The host of every environment the window shows, without what each
    /// read for the details, which changes every second or two: those are
    /// `readings`, and what reads both joins them with `Hosts::joined`.
    pub(crate) hosts: Signal<Hosts>,
    pub(crate) bot_pictures: Signal<crate::bot_picture::Cache>,
    /// What each environment's host read for the details.
    pub(crate) readings: Signal<Readings>,
    pub(crate) system_usage: Signal<Samples>,
    pub(crate) content: Signal<ContentView>,
    pub(crate) tree: Signal<TreeView>,
    pub(crate) bulk_tree: Signal<crate::bulk_issues::Selection>,
    pub(crate) bulk_issues: Signal<Option<crate::bulk_issues::DialogState>>,
    pub(crate) sidebar: Signal<tsumugi_core::sidebar::Sidebar>,
    pub(crate) board: Signal<tsumugi_core::board::BoardView>,
    pub(crate) ai: Signal<tsumugi_core::ai::AiView>,
    pub(crate) resume: Signal<tsumugi_core::review_resume::ResumeViews>,
    pub(crate) details: Signal<Details>,
    pub(crate) picker: Signal<PickerView>,
    pub(crate) notices: Signal<tsumugi_core::notices::NoticeView>,
    pub(crate) overlays: Signal<Overlays>,
    pub(crate) floating: Signal<tsumugi_core::floating::Floating>,
    pub(crate) console: Signal<ConsoleView>,
    pub(crate) prompt: Signal<PromptView>,
    pub(crate) drafts_ready: Signal<bool>,
    pub(crate) annotation_edits: CopyValue<
        std::collections::HashMap<std::path::PathBuf, tsumugi_core::annotation::SavedEdit>,
    >,
    /// What the window knows of each profile's login.
    pub(crate) logins: Signal<crate::logins::Logins>,
    /// How the window stands with each environment on a work machine, as
    /// last looked at.
    pub(crate) remotes: Signal<BTreeMap<EnvironmentId, crate::link::RemoteStatus>>,
    /// The environment whose work settings the Settings window edits.
    settings_environment: CopyValue<EnvironmentId>,
    /// The configuration last read for the Settings window from the files
    /// of an environment other than the window's own.
    settings_config: CopyValue<Option<(tsumugi_protocol::ConfigWork, Config)>>,
    /// The time, in milliseconds, kept going while a link to a work machine
    /// is not connected, so how old its work is counts up.
    pub(crate) clock: Signal<u64>,
    /// The environments kept whose routes could not be opened, told once
    /// each while they stay kept.
    unopened: CopyValue<BTreeSet<EnvironmentId>>,
    /// Where each link the window opened beside its own reaches, so one
    /// whose environment is kept elsewhere since is pointed there.
    targets: CopyValue<BTreeMap<EnvironmentId, Target>>,
    /// The work machine, by its address and name, to pair with again when
    /// the sheet adding an environment opens.
    pair_again: CopyValue<Option<(String, String)>>,
    /// The effects whose state `App` still holds, and what runs them.
    handed: CopyValue<Handoff>,
    /// What runs an action where the keys are now, which `App` still does.
    performer: CopyValue<Option<Performer>>,
    /// The appearance last asked to be written into each environment's
    /// work settings.
    appearance_written: CopyValue<crate::client_settings::Written>,
    /// The component that opened the view state, whose tasks live as long
    /// as the window.
    scope: ScopeId,
}

/// The window's view state, opened once for the component that calls it,
/// with the work host linked and its events fed back as messages.
pub(crate) fn use_app() -> AppCtx {
    use_hook(|| {
        let route = Route::selected(&instance_state().join("execution.toml"));
        let environment = route.environment.clone();
        let (link, events, first) =
            Link::selected(route, work_host, journal_root(&instance_state(), None));
        let links = Links::new(environment.clone(), Rc::new(link));
        let mut events = vec![(environment.clone(), events)];
        // Drawn without the work, should the host not answer in time.
        let _ = first.recv_timeout(FIRST_WORK);
        let mut view = ViewState::default();
        // A window that kept no content yet shows the one tab it kept before
        // the content was, or else what the instance's one window kept
        // before there could be several.
        let kept = std::fs::read_to_string(content_path())
            .or_else(|_| std::fs::read_to_string(shown_path()))
            .or_else(|_| std::fs::read_to_string(instance_state().join("shown")))
            .map(|text| read_kept(&text))
            .unwrap_or_default();
        // The layout kept comes first: hiding a panel gives its keys away,
        // and a panel kept hidden was not hidden now. The host's first
        // answers are taken in before the window is drawn, so it opens in
        // the configuration's zoom and theme.
        let remote = links.own().remote_status().is_some();
        let mut effects = pump(
            &mut view,
            &links,
            &mut events,
            [
                Msg::PanelsKept(Layout::load(&crate::window_socket::kept_path(
                    "layout.json",
                ))),
                Msg::WindowFocused(dioxus::desktop::window().is_focused()),
                Msg::Opened {
                    home: home(),
                    environment: environment.clone(),
                },
            ]
            .into_iter()
            .chain(remote.then(|| Msg::OnWorkMachine(environment.clone()))),
        );
        // Where a session started with nothing open runs, as the host
        // answered.
        let scratch = view.config.scratch.clone();
        effects.extend(pump(
            &mut view,
            &links,
            &mut events,
            [Msg::ContentOpened { kept, scratch }],
        ));
        // What this window read of the notices before it closed.
        if let Some(reads) = std::fs::read(reads_path())
            .ok()
            .and_then(|bytes| tsumugi_core::notices::Reads::from_json(&bytes).ok())
        {
            effects.extend(pump(
                &mut view,
                &links,
                &mut events,
                [Msg::ReadsRestored(reads)],
            ));
        }
        // What this window silenced before it closed.
        if let Some(mutes) = std::fs::read(mutes_path())
            .ok()
            .and_then(|bytes| tsumugi_core::notices::Mutes::from_json(&bytes).ok())
        {
            effects.extend(pump(
                &mut view,
                &links,
                &mut events,
                [Msg::MutesRestored(mutes)],
            ));
        }
        // How this window's tree was arranged before it closed.
        if let Some(organize) = std::fs::read(organize_path())
            .ok()
            .and_then(|bytes| tsumugi_core::tree::Organize::from_json(&bytes).ok())
        {
            effects.extend(pump(
                &mut view,
                &links,
                &mut events,
                [Msg::OrganizeRestored(organize)],
            ));
        }
        // This computer's details panel, over whatever the hosts read.
        let chosen = crate::client_settings::chosen().map(|p| Msg::PanelChosen(p.panel));
        effects.extend(pump(
            &mut view,
            &links,
            &mut events,
            std::iter::once(Msg::KeysRead(crate::client_keys::read())).chain(chosen),
        ));
        // The window's state starts out with what it shows as already asked,
        // while the host starts out reading nothing: ask it once, since what
        // is shown may not change again before the machine's meters are due.
        effects.push(Effect::Host {
            environment: environment.clone(),
            request: tsumugi_protocol::Request::Watch(Box::new(view.hosts.own().watched().clone())),
        });
        crate::client_settings::apply(&mut view.config.settings);
        view.chrome.zoom = view.config.settings.zoom;
        let readings = Signal::new(Readings::new());
        let system_usage = Signal::new(Samples::new());
        publish_readings(|| host_readings(&view.hosts), readings, system_usage);
        let app = AppCtx {
            chrome: Signal::new(view.chrome.clone()),
            config: Signal::new(view.config.clone()),
            host: Signal::new(view.hosts.own().without_details()),
            bot_pictures: Signal::new(Default::default()),
            hosts: Signal::new(view.hosts.without_details()),
            readings,
            system_usage,
            content: Signal::new(view.content.clone()),
            tree: Signal::new(view.tree.clone()),
            bulk_tree: Signal::new(Default::default()),
            bulk_issues: Signal::new(None),
            sidebar: Signal::new(view.sidebar.clone()),
            board: Signal::new(view.board.clone()),
            ai: Signal::new(view.ai.clone()),
            resume: Signal::new(view.resume.clone()),
            details: Signal::new(view.details.clone()),
            picker: Signal::new(view.picker.clone()),
            notices: Signal::new(view.notices.clone()),
            overlays: Signal::new(view.overlays.clone()),
            floating: Signal::new(view.floating.clone()),
            console: Signal::new(view.console.clone()),
            prompt: Signal::new(view.prompt.clone()),
            drafts_ready: Signal::new(false),
            annotation_edits: CopyValue::new(Default::default()),
            logins: Signal::new(Default::default()),
            remotes: Signal::new(BTreeMap::new()),
            clock: Signal::new(tsumugi_model::time::now_ms()),
            settings_environment: CopyValue::new(environment.clone()),
            settings_config: CopyValue::new(None),
            unopened: CopyValue::new(Default::default()),
            targets: CopyValue::new(Default::default()),
            pair_again: CopyValue::new(None),
            handed: CopyValue::new(Handoff::default()),
            performer: CopyValue::new(None),
            appearance_written: CopyValue::new(Default::default()),
            scope: current_scope_id(),
            view: CopyValue::new(view),
            links: CopyValue::new(links),
        };
        provide_context(app);
        app.look_at_remotes();
        app.run(effects);
        spawn(async move {
            let mut poll = crate::client_settings::Poll::default();
            let mut catalog = crate::client_settings::Cache::default();
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                app.refresh_client_settings(&mut poll);
                app.poll_catalog(&mut catalog);
                app.look_at_remotes();
            }
        });
        for (environment, events) in events {
            let link = app.links.peek().of(&environment).clone();
            app.listen(environment, events, &link);
        }
        // Not while the window is first drawn: listing one changes what is
        // drawn.
        spawn(async move { app.follow_catalog() });
        app
    })
}

type Samples = BTreeMap<EnvironmentId, Option<tsumugi_protocol::SystemUsage>>;

fn host_readings(hosts: &Hosts) -> impl Iterator<Item = (&EnvironmentId, &DetailsWork)> {
    hosts
        .each()
        .filter_map(|(id, host)| Some((id, &host.work.as_ref()?.details)))
}

fn same_readings_without_system<'a>(
    source: impl Iterator<Item = (&'a EnvironmentId, &'a DetailsWork)>,
    held: &Readings,
) -> bool {
    let mut count = 0;
    for (id, details) in source {
        let Some(old) = held.get(id) else {
            return false;
        };
        let DetailsWork {
            estimates,
            sessions,
            repositories,
            task_usage,
            usage,
            unavailable,
            system: _,
        } = details;
        if estimates != &old.estimates
            || sessions != &old.sessions
            || repositories != &old.repositories
            || task_usage != &old.task_usage
            || usage != &old.usage
            || unavailable != &old.unavailable
        {
            return false;
        }
        count += 1;
    }
    count == held.len()
}

fn publish_readings<'a, I: Iterator<Item = (&'a EnvironmentId, &'a DetailsWork)>>(
    source: impl Fn() -> I,
    mut readings: Signal<Readings>,
    mut samples: Signal<Samples>,
) {
    if !same_readings_without_system(source(), &readings.peek()) {
        readings.set(
            source()
                .map(|(id, d)| {
                    (
                        id.clone(),
                        DetailsWork {
                            system: None,
                            ..d.clone()
                        },
                    )
                })
                .collect(),
        );
    }
    let next = source()
        .map(|(id, d)| (id.clone(), d.system.clone()))
        .collect::<Samples>();
    if *samples.peek() != next {
        samples.set(next);
    }
}

fn ask_link<L, F: std::future::Future<Output = Answer>, A: FnOnce(&L) -> F>(
    links: &Links<L>,
    environment: &EnvironmentId,
    ask: A,
) -> impl std::future::Future<Output = Answer> + use<L, F, A> {
    let answer = links.get(environment).map(ask);
    async move {
        match answer {
            Some(answer) => answer.await,
            None => Answer::Failed {
                text: "The work machine is no longer connected".into(),
            },
        }
    }
}

impl AppCtx {
    /// `msg` applied to the view state, the slices it changed shown, and
    /// what it asks carried out. Called from handlers and tasks, never while
    /// rendering.
    pub(crate) fn dispatch(&self, msg: Msg) {
        let start = crate::metrics::Start::new(&msg, &self.view.read());
        let mut view = self.view;
        let from_host = matches!(msg, Msg::Host { .. });
        use tsumugi_core::attach::{Input, attached};
        match &msg {
            Msg::Host {
                environment,
                event: tsumugi_protocol::Event::Snapshot(_),
            }
            | Msg::EnvironmentRemoved(environment) => {
                let mut written = self.appearance_written;
                written.write().forget_check(environment);
            }
            Msg::Detach { path, .. } => {
                crate::annotation::forget(*self, std::slice::from_ref(path))
            }
            Msg::AttachClear(input) => {
                crate::annotation::forget(*self, attached(&view.read(), *input))
            }
            Msg::IssueEdit(_) | Msg::LocalIssuesClose => {
                crate::annotation::forget(*self, attached(&view.read(), Input::IssueEdit));
            }
            _ => {}
        }
        let mut effects = step(&mut view.write(), msg);
        let measurement = start.and_then(|start| start.measure(&view.read(), &effects));
        if from_host {
            crate::client_settings::apply(&mut view.write().config.settings);
            let zoom = view.read().config.settings.zoom;
            view.write().chrome.zoom = zoom;
            for effect in &mut effects {
                if let Effect::Zoom(level) = effect {
                    *level = zoom;
                }
            }
        }
        self.publish();
        as_from(self.scope, || {
            self.run(effects);
            if let Some(m) = measurement {
                crate::metrics::after_dispatch(m);
            }
        });
    }

    /// This computer's preferences and key bindings taken in again as their
    /// files changed, and the appearance written into the work settings of
    /// each environment that names another.
    fn refresh_client_settings(&self, poll: &mut crate::client_settings::Poll) {
        poll.begin();
        let keys = crate::client_keys::cached_at(&mut poll.keys, &crate::client_keys::path());
        if self.view.read().config.keys.as_ref() != Some(&keys) {
            self.dispatch(Msg::KeysRead(keys));
        }
        let chosen = poll.chosen();
        if let Some(preferences) = &chosen {
            if self.view.read().config.settings.panel != preferences.panel {
                self.dispatch(Msg::PanelChosen(preferences.panel.clone()));
            }
            self.write_appearance(preferences);
        }
        let mut view = self.view;
        let mut next = view.read().config.settings.clone();
        if let Some(preferences) = &chosen {
            preferences.apply(&mut next);
        }
        if next != view.read().config.settings {
            let zoom = next.zoom;
            view.write().config.settings = next;
            view.write().chrome.zoom = zoom;
            // The scaling hook composes this adjustment with the display.
            // Other preference changes must not reset its effective zoom.
            self.publish();
        }
    }

    /// `preferences`' appearance written into the work settings of each
    /// environment whose host names another and can be written to, asked
    /// once for each text the host last read.
    fn write_appearance(&self, preferences: &crate::client_settings::Preferences) {
        let mut asked = self.appearance_written;
        let asks: Vec<_> = {
            let view = self.view.read();
            view.hosts
                .each()
                .filter_map(|(environment, host)| {
                    let work = host.work.as_ref()?;
                    let link = self.link_of(environment);
                    if link.remote_status().is_some_and(|status| !status.writable)
                        || !asked
                            .write()
                            .needs_check(environment, &work.config, preferences)
                    {
                        return None;
                    }
                    let written =
                        crate::client_settings::appearance_written(&work.config, preferences)
                            .ok()
                            .flatten()?;
                    Some((environment.clone(), link, written))
                })
                .collect()
        };
        for (environment, link, (text, expected)) in asks {
            if !asked.write().due(&environment, preferences) {
                continue;
            }
            let saved = link.ask(Ask::SaveSettingsChecked { text, expected });
            self.keep(async move {
                if let Some(error) = crate::link::failure(saved.await) {
                    tracing::warn!(?environment, %error, "the appearance was not written");
                }
            });
        }
    }

    fn publish(&self) {
        let view = self.view.read();
        set_changed(self.chrome, &view.chrome);
        set_changed(self.config, &view.config);
        crate::feed::publish(&self.settings_config(&view));
        self.publish_hosts(&view.hosts);
        if !self.bulk_tree.peek().is_empty() {
            let before =
                tsumugi_core::content::shown_environment_of(&self.content.peek(), &view.hosts);
            let now = tsumugi_core::content::shown_environment_of(&view.content, &view.hosts);
            let mut selection = self.bulk_tree;
            if before != now || view.overlays.local_issues.is_some() {
                selection.write().clear();
            } else if *self.tree.peek() != view.tree {
                let bulk = crate::bulk_issues::tree_rows(
                    &view.tree,
                    &view.hosts,
                    selection.peek().group(),
                );
                crate::bulk_issues::reconcile_tree(&bulk, selection);
            }
        }
        set_changed(self.content, &view.content);
        set_changed(self.tree, &view.tree);
        set_changed(self.sidebar, &view.sidebar);
        set_changed(self.board, &view.board);
        set_changed(self.ai, &view.ai);
        set_changed(self.resume, &view.resume);
        set_changed(self.details, &view.details);
        set_changed(self.picker, &view.picker);
        set_changed(self.notices, &view.notices);
        set_changed(self.overlays, &view.overlays);
        set_changed(self.floating, &view.floating);
        set_changed(self.console, &view.console);
        set_changed(self.prompt, &view.prompt);
    }

    /// The hosts' work and what it read for the details, each in its own
    /// signal and copied only when it changed, so what the details read
    /// every second or two neither copies nor redraws what reads the rest.
    fn publish_hosts(&self, hosts: &Hosts) {
        let (mut host, mut held, readings) = (self.host, self.hosts, self.readings);
        if !hosts.same_but_details(&held.peek()) {
            let apart = hosts.without_details();
            host.set(apart.own().clone());
            crate::bot_picture::prune(self.bot_pictures, &apart);
            held.set(apart);
        }
        publish_readings(|| host_readings(hosts), readings, self.system_usage);
    }

    /// Bring the Settings window forward on the work settings of
    /// `environment`, opening it when it is not open on them.
    pub(crate) fn open_settings(&self, environment: &EnvironmentId) {
        let Some(link) = self.exact_link(environment) else {
            return;
        };
        let mut edited = self.settings_environment;
        edited.set(environment.clone());
        self.publish();
        let own = *environment == self.environment();
        let data_dir = if own {
            crate::environments::work_data_dir()
        } else {
            crate::environments::data_dir_of(environment)
        };
        let name = if own {
            crate::environments::active_name()
        } else {
            self.environment_name(environment)
        };
        crate::settings_window::open(
            self.agents_of(environment),
            self.hosts,
            (*link).clone(),
            crate::settings_window::Edited {
                environment: environment.clone(),
                name,
                data_dir,
            },
        );
    }

    /// The configuration the Settings window shows: that of the
    /// environment it edits, with this computer's preferences over it.
    fn settings_config(&self, view: &ViewState) -> Config {
        let environment = self.settings_environment.peek().clone();
        if environment == view.hosts.environment {
            return view.config.clone();
        }
        let files = view
            .hosts
            .work(&environment)
            .map(|w| w.config.clone())
            .unwrap_or_default();
        let mut kept = self.settings_config;
        if let Some((was, config)) = &*kept.peek()
            && *was == files
        {
            let mut config = config.clone();
            config.keys = view.config.keys.clone();
            return config;
        }
        let mut config = Config::of_work(&files);
        crate::client_settings::apply(&mut config.settings);
        config.keys = view.config.keys.clone();
        kept.set(Some((files, config.clone())));
        config
    }

    /// Run `task` for as long as the window, whatever component started it.
    pub(crate) fn keep(&self, task: impl std::future::Future<Output = ()> + 'static) {
        as_from(self.scope, || {
            spawn(task);
        });
    }

    /// Ask the host `ask`, and what came of it.
    pub(crate) fn ask(&self, ask: Ask) -> impl std::future::Future<Output = Answer> + use<> {
        self.own_link().ask(ask)
    }

    /// Ask `environment`'s host `ask`, and what came of it.
    pub(crate) fn ask_in(
        &self,
        environment: &EnvironmentId,
        ask: Ask,
    ) -> impl std::future::Future<Output = Answer> + use<> {
        ask_link(&self.links.peek(), environment, |link| link.ask(ask))
    }

    /// Tell `environment`'s host what the view state does not hold.
    pub(crate) fn tell_host_in(&self, environment: &EnvironmentId, request: Request) {
        self.link_of(environment).send(request);
    }

    pub(crate) fn ask_prompt(
        &self,
        environment: &EnvironmentId,
        ask: Ask,
        prompt: tsumugi_connect::journal::PromptContext,
    ) -> impl std::future::Future<Output = Answer> + use<> {
        ask_link(&self.links.peek(), environment, |link| {
            link.ask_with_prompt(ask, Some(prompt))
        })
    }

    /// Hand the effects whose state still lives in `App` to `run`: the
    /// panes, the prompt and the console, terminals started and images shown.
    pub(crate) fn hand_over(&self, run: impl Fn(Effect) + 'static) {
        let mut handed = self.handed;
        handed.write().over(Rc::new(run));
        // Not run here: this is called while the window is drawn, and the
        // effects change what is drawn.
        as_from(self.scope, || {
            spawn(async move {
                loop {
                    let next = handed.write().next_waiting();
                    let Some((run, effect)) = next else {
                        break;
                    };
                    run(effect);
                }
            })
        });
    }

    /// Hand the actions a menu entry runs to `perform`.
    pub(crate) fn hand_perform(&self, perform: impl Fn(Action, Option<Key>) + 'static) {
        let mut performer = self.performer;
        performer.set(Some(Rc::new(perform)));
    }

    /// What is drawn over the window and holds the keys, the first to
    /// take a key first.
    pub(crate) fn held(&self) -> Vec<Holder> {
        overlay::holding(
            &self.overlays.peek(),
            &self.picker.peek(),
            &self.chrome.peek(),
        )
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn input_target(
        &self,
        probe: &tsumugi_core::console::Probe,
    ) -> tsumugi_core::console::InputTarget {
        // Subscribe to the slices the pure routing policy reads. `view` is
        // kept in a CopyValue and does not itself notify reactive readers.
        let _ = (
            self.chrome.read(),
            self.content.read(),
            self.console.read(),
            self.overlays.read(),
            self.picker.read(),
            self.prompt.read(),
            self.hosts.read(),
        );
        tsumugi_core::console::input_target(&self.view.peek(), probe)
    }
}

impl AppCtx {
    /// The environment the window's work belongs to.
    pub(crate) fn environment(&self) -> EnvironmentId {
        self.view.read().hosts.environment.clone()
    }

    /// What `environment`, one the window shows, is called.
    pub(crate) fn environment_name(&self, environment: &EnvironmentId) -> String {
        self.view.read().hosts.name(environment)
    }

    /// What the content's focused window shows now.
    pub(crate) fn active(&self) -> Option<Tab> {
        self.content.peek().active().cloned()
    }

    /// The tabs of the floating terminal of the environment shown, and the
    /// one it shows.
    pub(crate) fn floating_tabs(&self) -> (Vec<Tab>, Option<Tab>) {
        let view = self.view.peek();
        (
            tsumugi_core::floating::tabs(&view),
            tsumugi_core::floating::shown(&view),
        )
    }

    /// The tab the floating terminal shows now, if it shows one.
    pub(crate) fn floating_tab(&self) -> Option<Tab> {
        tsumugi_core::floating::shown(&self.view.peek())
    }

    /// The area that has the keys now.
    pub(crate) fn focus(&self) -> Area {
        self.content.peek().focus
    }

    /// The environment of what the content's focused window shows, the
    /// window's own with nothing open.
    pub(crate) fn active_environment(&self) -> EnvironmentId {
        let active = self.active();
        self.hosts.peek().environment_of(active.as_ref()).clone()
    }

    /// The machine described by Details, including a sidebar preview with no tab.
    pub(crate) fn shown_environment(&self) -> EnvironmentId {
        self.details.read().shown.environment.clone()
    }

    pub(crate) fn content_environment(&self) -> EnvironmentId {
        tsumugi_core::content::shown_environment_of(&self.content.read(), &self.hosts.read())
    }

    /// What `environment`'s work host told of each agent.
    pub(crate) fn agents_of(&self, environment: &EnvironmentId) -> tsumugi_protocol::AgentsWork {
        self.hosts
            .peek()
            .work(environment)
            .map(|w| w.agents.clone())
            .unwrap_or_default()
    }

    /// The agent the prompt of `tab` goes to, as the host of its
    /// environment lists its sessions, read so a component or an effect
    /// follows it.
    pub(crate) fn agent_of(&self, tab: Option<&Tab>) -> tsumugi_model::Agent {
        let hosts = self.hosts.read();
        let settings = &self.config.read().settings;
        self.content.read().drafts.agent_of(&hosts, tab, settings)
    }
}

impl AppCtx {
    /// Show `line` in the status line until something replaces it, or
    /// clear it.
    pub(crate) fn status(&self, line: Option<String>) {
        self.dispatch(Msg::Status(line));
    }

    /// Show `text` in the status line for a while.
    pub(crate) fn notice(&self, text: String) {
        self.dispatch(Msg::Notice(text));
    }

    /// Ask for a new Home Chat of the bot of `id`, called `name`, to take the
    /// place of the one running. One in a turn is switched when the turn ends,
    /// which is said; one that waits for the user is asked about, unless
    /// `force` ends it.
    pub(crate) fn new_bot_chat(
        &self,
        environment: EnvironmentId,
        id: String,
        name: String,
        force: bool,
    ) {
        let app = *self;
        let asked = app.ask_in(
            &environment,
            Ask::OpenBotChat {
                id: id.clone(),
                fresh: true,
                force,
            },
        );
        // The bot sheet that asks closes at once: the answer outlives it.
        dioxus::core::spawn_forever(async move {
            match asked.await {
                Answer::Done => {}
                Answer::BotChatReserved => app.notice(new_chat_reserved(&name)),
                Answer::BotChatWaits { what } => {
                    app.dispatch(Msg::Confirm(Box::new(
                        tsumugi_core::overlay::confirm::Ask::NewBotChat {
                            environment,
                            id,
                            name,
                            what,
                        },
                    )));
                }
                Answer::Failed { text } | Answer::Unconfirmed { text } => {
                    app.notice(new_chat_failed(&name, &text))
                }
                answer => app.notice(new_chat_failed(
                    &name,
                    &format!("the work host answered {answer:?}"),
                )),
            }
        });
    }
}

/// What the status line says when a new Home Chat of `name` waits for the end
/// of the turn the old one is in.
fn new_chat_reserved(name: &str) -> String {
    format!("{name}'s Home Chat is in a turn; it switches to a new Home Chat when this turn ends")
}

/// What the status line says when a new Home Chat of `name` could not be
/// opened: why, and that New Home Chat can be asked for again.
fn new_chat_failed(name: &str, reason: &str) -> String {
    format!("Could not open a new Home Chat for {name}: {reason}. Try New Home Chat again.")
}

fn set_changed<T: Clone + PartialEq + 'static>(mut signal: Signal<T>, now: &T) {
    if *signal.peek() != *now {
        signal.set(now.clone());
    }
}

/// `run` called as from the component at `scope`, so the tasks it spawns
/// live as long as that component: the handler that asked may belong to an
/// overlay its own message closes.
fn as_from<O>(scope: ScopeId, run: impl FnOnce() -> O) -> O {
    Runtime::current().in_scope(scope, run)
}

/// `msgs` stepped in turn with every event the hosts send back, each as its
/// environment's, the requests among their effects sent through `links`: the
/// effects left for the window to carry out.
fn pump(
    view: &mut ViewState,
    links: &Links<impl HostLink>,
    events: &mut [(EnvironmentId, Events)],
    msgs: impl IntoIterator<Item = Msg>,
) -> Vec<Effect> {
    let mut queue: std::collections::VecDeque<Msg> = msgs.into_iter().collect();
    let mut local = Vec::new();
    while let Some(msg) = queue.pop_front() {
        run(step(view, msg), links, |e| local.push(e));
        for (environment, events) in events.iter_mut() {
            while let Ok(event) = events.try_recv() {
                queue.push_back(Msg::Host {
                    environment: environment.clone(),
                    event,
                });
            }
        }
    }
    local
}

#[cfg(test)]
mod tests;
