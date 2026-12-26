//! The window's view state held for Dioxus: the state `step` changes, one
//! signal per slice for components to read, and the runner that carries out
//! what each message asks.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use dioxus::core::{Runtime, current_scope_id};
use dioxus::prelude::*;
use tsumugi_connect::Target;
use tsumugi_connect::environments::{Catalog, Environment};
use tsumugi_core::actions::Action;
use tsumugi_core::chrome::Chrome;
use tsumugi_core::config::Config;
use tsumugi_core::console::ConsoleView;
use tsumugi_core::content::{Area, ContentView, Tab, kept_text, read_kept};
use tsumugi_core::details::{Details, Scroll};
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
use crate::link::{Events, Link, Links, Route, To, Toward, journal_root};
use crate::paths::{home, instance_state};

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
                Msg::PanelsKept(Layout::load()),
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
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                app.refresh_client_settings();
                app.follow_catalog();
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

impl AppCtx {
    /// Dispatch every event `events` tells as `environment`'s host's, for
    /// as long as `link` is the window's link to it.
    fn listen(&self, environment: EnvironmentId, mut events: Events, link: &Rc<Link>) {
        let app = *self;
        let link = Rc::downgrade(link);
        as_from(self.scope, || {
            spawn(async move {
                while let Some(event) = events.recv().await {
                    // A link dropped, or replaced by one to the machine the
                    // environment is kept on now, may still tell what it was
                    // telling.
                    let current = link.upgrade().is_some_and(|link| {
                        app.links
                            .peek()
                            .get(&environment)
                            .is_some_and(|linked| Rc::ptr_eq(linked, &link))
                    });
                    if !current {
                        break;
                    }
                    app.dispatch(Msg::Host {
                        environment: environment.clone(),
                        event,
                    });
                }
            })
        });
    }

    /// List the machine paired, once the window follows what the catalog
    /// keeps now; one archived is not listed, and says so.
    pub(crate) fn show_environment(&self, environment: &Environment) {
        self.follow_catalog();
        if environment.archived {
            self.notice(format!("{} is removed; restore it first", environment.name));
        }
    }

    /// List every environment the catalog keeps, and only those: one added
    /// is linked, one archived or deleted is closed, one whose work machine
    /// moved to another address has its link reach it there, and one renamed
    /// is called by its new name. A catalog that cannot be read changes
    /// nothing.
    fn follow_catalog(&self) {
        let Ok(catalog) = Catalog::load(&Catalog::path()) else {
            return;
        };
        let following = {
            let links = self.links.peek();
            let targets = self.targets.peek();
            let linked = links
                .each()
                .map(|(environment, _)| (environment.clone(), targets.get(environment).cloned()));
            crate::environments::follow(&catalog, linked, links.own_environment())
        };
        let mut unopened = self.unopened;
        unopened.write().retain(|id| {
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
            let mut targets = self.targets;
            targets.write().insert(id, environment.target.clone());
        }
        for environment in catalog.environments.iter().filter(|e| !e.archived) {
            let id = EnvironmentId::new(&environment.id);
            let renamed =
                self.links.peek().shows(&id) && self.hosts.peek().name(&id) != environment.name;
            if renamed {
                self.dispatch(Msg::EnvironmentOpened {
                    environment: id.clone(),
                    name: environment.name.clone(),
                });
            }
            if let Some(link) = self.links.peek().get(&id) {
                link.call(&environment.name);
            }
        }
    }

    /// Link `environment` beside those the window lists, its host greeted.
    /// A route that cannot be opened is tried again at the next look and
    /// told only the first time.
    fn link_environment(&self, environment: &Environment) {
        let id = EnvironmentId::new(&environment.id);
        let (link, events) = match open_shown(environment) {
            Ok(opened) => opened,
            Err(text) => {
                let mut unopened = self.unopened;
                if unopened.write().insert(id) {
                    self.notice(format!("cannot open {}: {text}", environment.name));
                }
                return;
            }
        };
        let mut unopened = self.unopened;
        unopened.write().remove(&id);
        let link = Rc::new(link);
        let mut links = self.links;
        links.write().add(id.clone(), || link.clone());
        let mut targets = self.targets;
        targets
            .write()
            .insert(id.clone(), environment.target.clone());
        self.listen(id.clone(), events, &link);
        self.keep(crate::hosts::look(*self, id.clone()));
        if let Err(e) = crate::editor::install_shown(
            &crate::panes::tsumugi_program(),
            &crate::window_socket::windows(),
            environment,
        ) {
            self.status(Some(format!("cannot write the editor script: {e}")));
        }
        let remote = link.remote_status().is_some();
        self.dispatch(Msg::EnvironmentOpened {
            environment: id.clone(),
            name: environment.name.clone(),
        });
        if remote {
            self.dispatch(Msg::OnWorkMachine(id));
        }
    }

    /// The link to `environment`, the window's own for one it does not show.
    fn link_of(&self, environment: &EnvironmentId) -> Rc<Link> {
        self.links.peek().of(environment).clone()
    }

    /// A scoped operation must reach the host named by its environment.
    pub(crate) fn exact_link(&self, environment: &EnvironmentId) -> Option<Rc<Link>> {
        self.links.peek().get(environment).cloned()
    }

    fn own_link(&self) -> Rc<Link> {
        self.links.peek().own().clone()
    }

    /// The terminal host of `environment`, where its sessions run.
    pub(crate) fn daemon_of(&self, environment: &EnvironmentId) -> tsumugi_term::Daemon {
        self.link_of(environment).daemon()
    }

    /// How the window stands with `environment`'s work machine, none for
    /// one on this computer.
    pub(crate) fn remote_status_of(
        &self,
        environment: &EnvironmentId,
    ) -> Option<crate::link::RemoteStatus> {
        self.link_of(environment).remote_status()
    }

    /// How the window stands now with each environment it shows that is on
    /// a work machine.
    pub(crate) fn remote_statuses(&self) -> BTreeMap<EnvironmentId, crate::link::RemoteStatus> {
        let links = self.links.peek();
        links
            .each()
            .filter_map(|(environment, link)| Some((environment.clone(), link.remote_status()?)))
            .collect()
    }

    /// Look again at how the window stands with each environment on a work
    /// machine.
    fn look_at_remotes(&self) {
        let remotes = self.remote_statuses();
        let mut clock = self.clock;
        if remotes
            .values()
            .any(|s| s.phase != crate::link::RemotePhase::Connected)
        {
            clock.set(tsumugi_model::time::now_ms());
        }
        set_changed(self.remotes, &remotes);
    }

    pub(crate) fn retry_remote(&self, environment: &EnvironmentId) {
        self.link_of(environment).retry_remote();
    }
    /// Reach `environment`'s work machine at `address` from now on, the
    /// window's own environment's too; one not linked yet is linked there
    /// when the window follows the catalog.
    pub(crate) fn move_remote(&self, environment: &EnvironmentId, address: &str) {
        let link = self.links.peek().get(environment).cloned();
        if let Some(link) = link {
            link.move_remote(address);
        }
    }
    /// Open the sheet adding an environment on pairing again with the work
    /// machine at `address`, called `name`.
    pub(crate) fn pair_again(&self, address: String, name: String) {
        let mut asked = self.pair_again;
        *asked.write() = Some((address, name));
        self.dispatch(Msg::AddingOpen);
    }
    /// The pairing asked for again, once.
    pub(crate) fn take_pair_again(&self) -> Option<(String, String)> {
        let mut asked = self.pair_again;
        asked.write().take()
    }
    pub(crate) fn query_remote(
        &self,
        environment: &EnvironmentId,
        stamp: tsumugi_protocol::MutationStamp,
    ) {
        self.link_of(environment).query_remote(stamp);
    }
    /// What the settings have draw the pages of the browser opened now.
    pub(crate) fn browser_engine(&self) -> tsumugi_core::settings::BrowserEngine {
        self.view.peek().config.settings.browser.engine
    }
    /// How long a page of the browser may go unviewed before it is freed,
    /// none when pages are not freed.
    pub(crate) fn page_idle_limit(&self) -> Option<std::time::Duration> {
        self.view.peek().config.settings.browser.memory_saver_idle()
    }
    /// The browser pages of the worktree of `environment` holding `dir`, which
    /// an agent working there may act on.
    pub(crate) fn reach(
        &self,
        environment: &EnvironmentId,
        dir: &std::path::Path,
    ) -> Result<tsumugi_core::agent_browser::Reach, String> {
        tsumugi_core::agent_browser::reach(&self.view.read(), environment, dir)
    }
    /// The port of this computer that reaches `port` of `environment`'s
    /// loopback: `port` itself where the environment is on this computer.
    pub(crate) fn forward_port(
        &self,
        environment: &EnvironmentId,
        port: u16,
    ) -> Result<u16, String> {
        self.link_of(environment).forward_port(port)
    }
    /// The port of `environment`'s work machine that `local` reaches through a
    /// forward.
    pub(crate) fn work_port(&self, environment: &EnvironmentId, local: u16) -> Option<u16> {
        self.link_of(environment).work_port(local)
    }
    pub(crate) fn remote_draft(
        &self,
        environment: &EnvironmentId,
        stamp: tsumugi_protocol::MutationStamp,
        forget: bool,
        checked: bool,
    ) -> impl std::future::Future<Output = Result<(), String>> + use<> {
        self.link_of(environment)
            .remote_draft(stamp, forget, checked)
    }
    pub(crate) fn resolve_remote(
        &self,
        environment: &EnvironmentId,
        stamp: tsumugi_protocol::MutationStamp,
        checked: bool,
    ) -> impl std::future::Future<Output = Result<(), String>> + use<> {
        self.link_of(environment).resolve_remote(stamp, checked)
    }
    /// `msg` applied to the view state, the slices it changed shown, and
    /// what it asks carried out. Called from handlers and tasks, never while
    /// rendering.
    pub(crate) fn dispatch(&self, msg: Msg) {
        let mut view = self.view;
        let from_host = matches!(msg, Msg::Host { .. });
        use tsumugi_core::attach::{Input, attached};
        match &msg {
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
        as_from(self.scope, || self.run(effects));
    }

    /// This computer's preferences and key bindings taken in again as their
    /// files changed, and the appearance written into the work settings of
    /// each environment that names another.
    fn refresh_client_settings(&self) {
        let keys = crate::client_keys::read();
        if self.view.read().config.keys.as_ref() != Some(&keys) {
            self.dispatch(Msg::KeysRead(keys));
        }
        let chosen = crate::client_settings::chosen();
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
        let asks: Vec<_> = {
            let view = self.view.read();
            view.hosts
                .each()
                .filter_map(|(environment, host)| {
                    let work = host.work.as_ref()?;
                    let written =
                        crate::client_settings::appearance_written(&work.config, preferences)
                            .ok()
                            .flatten()?;
                    Some((environment.clone(), written))
                })
                .collect()
        };
        let mut asked = self.appearance_written;
        for (environment, (text, expected)) in asks {
            let link = self.link_of(&environment);
            if link.remote_status().is_some_and(|status| !status.writable)
                || !asked.write().due(&environment, preferences)
            {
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
                bulk.reconcile(selection);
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
        self.link_of(environment).ask(ask)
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
        self.link_of(environment).ask_with_prompt(ask, Some(prompt))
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

    fn run(&self, effects: Vec<Effect>) {
        // Taken out, as a request run may show another environment.
        let links = self.links.peek().clone();
        let local = |effect: Effect| match refused(&effect, |e| self.remote_status_of(e).is_some())
        {
            Some(why) => self.notice(why.into()),
            None => self.run_local(effect),
        };
        run(effects, &links, local);
    }

    /// Carry out `effect`, one the window does itself rather than a host.
    fn run_local(&self, effect: Effect) {
        match effect {
            // The scaling hook draws chrome.zoom with this window's monitor
            // factor. Applying the raw adjustment here would briefly undo it.
            Effect::Zoom(_) => {}
            Effect::Open { target, .. } => open([target]),
            Effect::OpenPort {
                environment,
                port,
                url,
            } => match self.forward_port(&environment, port) {
                Ok(local) if local == port => open([url]),
                Ok(local) => {
                    self.notice(format!(
                        "Forwarded port {port} of the work machine to localhost:{local}"
                    ));
                    open([format!("http://localhost:{local}")]);
                }
                Err(text) => self.notice(text),
            },
            Effect::Reveal { path, .. } => open(["-R".into(), path]),
            Effect::PullWorktree {
                environment,
                repository,
                number,
                prompt,
            } => {
                self.notice(format!("Making a worktree for pull request #{number}"));
                let made = self.ask_in(&environment, Ask::PullWorktree { repository, number });
                let app = *self;
                spawn(async move {
                    match made.await {
                        Answer::Worktree { path } => app.dispatch(Msg::DraftWritten {
                            environment,
                            worktree: path,
                            prompt,
                        }),
                        Answer::Failed { text } => app.status(Some(format!(
                            "cannot make a worktree for pull request #{number}: {text}"
                        ))),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::SetCheckpoint {
                environment,
                worktree,
                status,
            } => {
                let app = *self;
                let asked = app.ask_in(
                    &environment,
                    Ask::SetCheckpoint {
                        worktree,
                        comment: tsumugi_model::Set::Keep,
                        status,
                    },
                );
                spawn(async move {
                    match asked.await {
                        Answer::Done => {}
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::Sleep { environment, ids } => {
                let asked = self.ask_in(&environment, Ask::Sleep { ids });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Slept { count, left } => Ok((count, left)),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::Slept { result });
                });
            }
            Effect::CleanupScan {
                environment,
                repository,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::CleanupEntries {
                        repository: repository.clone(),
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::CleanupEntries { entries } => Ok(entries),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::CleanupRead {
                        environment,
                        repository,
                        result,
                    });
                });
            }
            Effect::CleanupSetPinned {
                environment,
                path,
                pinned,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::SetWorktreePinned {
                        path: path.clone(),
                        pinned,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Done => Ok(pinned),
                        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::CleanupPinned {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::SwitchBranch {
                environment,
                worktree,
                to,
            } => {
                let name = to.name();
                let asked = self.ask_in(&environment, Ask::SwitchBranch { worktree, to });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Done => Ok(()),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::BranchSwitched { to: name, result });
                });
            }
            Effect::WorktreeStarts {
                environment,
                repository,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::WorktreeStarts {
                        repository: repository.clone(),
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeStarts { starts } => Ok(starts),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeStarts {
                        environment,
                        repository,
                        result,
                    });
                });
            }
            Effect::WorktreeCreate {
                environment,
                repository,
                id,
                new,
            } => {
                let asked = self.ask_in(&environment, Ask::CreateWorktree { repository, new });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Worktree { path } => Ok(path),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeMade { id, result });
                });
            }
            Effect::WorktreeSetup {
                environment,
                repository,
                worktree,
                id,
                choice,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::SetupWorktree {
                        repository,
                        worktree,
                        choice,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeSetup { setup } => Ok(setup),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeSetUp { id, result });
                });
            }
            Effect::WorktreeInspect { environment, path } => {
                let asked = self.ask_in(&environment, Ask::WorktreeStanding { path: path.clone() });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeStanding { standing } => Ok(standing),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeInspected {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::LookForPageHome {
                environment,
                path,
                after,
            } => {
                let app = *self;
                spawn(async move {
                    tokio::time::sleep(after).await;
                    // Never another machine's word for an environment the
                    // window shows no longer.
                    let there = match app.exact_link(&environment) {
                        Some(link) => {
                            crate::browser::homes::there(&path, async |ask| link.ask(ask).await)
                                .await
                        }
                        None => None,
                    };
                    app.dispatch(Msg::PageHomeLookedFor {
                        environment: environment.clone(),
                        path,
                        there,
                    });
                });
            }
            Effect::WorktreeMergeInspect { environment, path } => {
                let asked = self.ask_in(&environment, Ask::MergeStanding { path: path.clone() });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::MergeStanding { standing } => Ok(standing),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeMergeInspected {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::WorktreeMerge {
                environment,
                path,
                changes,
                close_issue,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::MergeWorktree {
                        path: path.clone(),
                        changes,
                        message: None,
                        close_issue,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Merged { merged } => Ok(merged),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeMerged {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::WorktreeResolve { environment, path } => {
                let asked = self.ask_in(&environment, Ask::ResolveMerge { path: path.clone() });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Told { text } => Ok(text),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeResolved { path, result });
                });
            }
            Effect::WorktreeDelete {
                environment,
                path,
                force,
                branch,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::DeleteWorktree {
                        path: path.clone(),
                        force,
                        branch,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeRemoved { removed } => Ok(removed),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeDeleted {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::Git {
                environment,
                worktree,
                op,
                prompt,
            } => {
                // What a commit was tried with, for Fix with AI to be made from
                // when a hook refuses it.
                let attempted = match &op {
                    tsumugi_protocol::GitOp::Commit { message, .. } => Some(message.clone()),
                    _ => None,
                };
                let made = self.ask_in(
                    &environment,
                    Ask::Git {
                        worktree: worktree.clone(),
                        op,
                    },
                );
                let app = *self;
                spawn(async move {
                    let made = made.await;
                    if let Some(message) = attempted {
                        app.dispatch(match &made {
                            Answer::Failed { text } => Msg::CommitRefused {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                message,
                                output: text.clone(),
                            },
                            _ => Msg::CommitMade {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                            },
                        });
                    }
                    match made {
                        Answer::Done => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                        }
                        Answer::PullCreated { number, url } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                            app.dispatch(Msg::PullCreated {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                number,
                            });
                            app.notice(format!("Opened pull request #{number}: {url}"));
                        }
                        Answer::Told { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                            if !text.is_empty() {
                                app.notice(text);
                            }
                        }
                        // What a hook or the remote said stays on screen, and
                        // what was written for a commit goes back to the prompt.
                        Answer::Failed { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            }
                            app.status(Some(text));
                        }
                        answer => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            }
                            app.notice(format!("the work host answered {answer:?}"));
                        }
                    }
                });
            }
            Effect::GitHubWrite {
                environment,
                repository,
                listing,
                number,
                write,
                prompt,
            } => {
                let made = self.ask_in(
                    &environment,
                    Ask::GitHubWrite {
                        repository: repository.clone(),
                        listing,
                        number,
                        write,
                    },
                );
                let app = *self;
                spawn(async move {
                    match made.await {
                        Answer::Told { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                            app.dispatch(Msg::GitHubWritten {
                                environment,
                                repository,
                                listing,
                                number,
                            });
                            app.notice(text);
                        }
                        // Nothing was written: what was typed goes back to
                        // the prompt, and GitHub's own words stay on screen.
                        Answer::Failed { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            } else {
                                // A box pressed in the page shows what was not
                                // written: read the page again to undo it.
                                app.dispatch(Msg::GitHubWritten {
                                    environment,
                                    repository,
                                    listing,
                                    number,
                                });
                            }
                            app.status(Some(text));
                        }
                        answer => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            }
                            app.notice(format!("the work host answered {answer:?}"));
                        }
                    }
                });
            }
            Effect::GenerateText {
                environment,
                worktree,
                action,
                profile,
                args,
                template,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::GenerateText {
                        worktree: worktree.clone(),
                        action,
                        profile,
                        args,
                        template,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Told { text } => Ok(text),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::GeneratedText {
                        environment,
                        worktree,
                        action,
                        result,
                    });
                });
            }
            Effect::ReviewGuide {
                environment,
                worktree,
                rev,
                request,
                generation,
            } => {
                let ask = match generation {
                    Some(recipe) => Ask::GenerateReviewGuide {
                        worktree: worktree.clone(),
                        rev: rev.clone(),
                        profile: recipe.profile,
                        args: recipe.args,
                        template: recipe.template,
                    },
                    None => Ask::ReviewGuide {
                        worktree: worktree.clone(),
                        rev: rev.clone(),
                    },
                };
                let answer = self.ask_in(&environment, ask);
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewGuide { guide } => Ok(guide),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewGuideRead {
                        environment,
                        worktree,
                        rev,
                        request,
                        result,
                    });
                });
            }
            Effect::ReadReview {
                environment,
                worktree,
                rev,
                what,
            } => {
                use tsumugi_core::review_resume::{Answered, Read};
                let scope = tsumugi_protocol::ReviewScope {
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                };
                let ask = match what {
                    Read::Resume => Ask::ReadReviewResume { scope },
                    Read::Since => Ask::ReadReviewSince { scope },
                    Read::History => Ask::ReadReviewCommentHistory { scope },
                };
                let answer = self.ask_in(&environment, ask);
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewResume { resume } => Ok(Answered::Resume(resume)),
                        Answer::ReviewSince { since } => Ok(Answered::Since(since)),
                        Answer::ReviewCommentHistory { comments } => {
                            Ok(Answered::History(comments))
                        }
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewResumeAnswered {
                        environment,
                        worktree,
                        rev,
                        result,
                    });
                });
            }
            Effect::MoveReviewPosition {
                environment,
                worktree,
                rev,
                guide,
                based_on,
                position,
            } => {
                let answer = self.ask_in(
                    &environment,
                    Ask::MoveReviewPosition {
                        scope: tsumugi_protocol::ReviewScope {
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                        },
                        guide,
                        based_on,
                        position,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewPositionMoved { accepted, resume } => {
                            Ok(tsumugi_core::review_resume::Answered::Moved { accepted, resume })
                        }
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewResumeAnswered {
                        environment,
                        worktree,
                        rev,
                        result,
                    });
                });
            }
            Effect::ConfirmReviewPoint {
                environment,
                worktree,
                rev,
                token,
            } => {
                let answer = self.ask_in(
                    &environment,
                    Ask::ConfirmReviewPoint {
                        scope: tsumugi_protocol::ReviewScope {
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                        },
                        token,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewConfirmed { confirmed, since } => {
                            Ok(tsumugi_core::review_resume::Answered::Confirmed {
                                confirmed,
                                since,
                            })
                        }
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewResumeAnswered {
                        environment,
                        worktree,
                        rev,
                        result,
                    });
                });
            }
            Effect::GitHubFixContext {
                environment,
                repository,
                number,
                checks,
                fix,
            } => {
                let read = self.ask_in(
                    &environment,
                    Ask::GitHubFixContext {
                        repository: repository.clone(),
                        number,
                        checks,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match read.await {
                        Answer::FixContext { context } => Ok(context),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::GitHubFixRead {
                        environment,
                        repository,
                        fix,
                        result,
                    });
                });
            }
            Effect::Copy { text, done } => {
                let told = match crate::clipboard::copy_to_clipboard(&text) {
                    Ok(()) => done,
                    Err(e) => format!("cannot copy: {e}"),
                };
                self.notice(told);
            }
            Effect::FocusTurnSnapshots => {
                document::eval(
                    "document.querySelector('.details-scroll .snapshot-target')?.focus()",
                );
            }
            Effect::ScrollDetails(scroll) => {
                let by = match scroll {
                    Scroll::Down => "17",
                    Scroll::Up => "-17",
                    Scroll::HalfDown => "b.clientHeight / 2",
                    Scroll::HalfUp => "-b.clientHeight / 2",
                    Scroll::Top => "-b.scrollHeight",
                    Scroll::Bottom => "b.scrollHeight",
                };
                document::eval(&format!(
                    "const b = document.querySelector('.details-scroll'); if (b) b.scrollBy(0, {by});"
                ));
            }
            Effect::Notice(text) => self.notice(text),
            Effect::MakeEntry {
                environment,
                worktree,
                path,
                dir,
            } => {
                let app = *self;
                let made = app.ask_in(
                    &environment,
                    Ask::MakeEntry {
                        path: path.clone(),
                        dir,
                    },
                );
                spawn(async move {
                    match made.await {
                        Answer::Done => app.dispatch(Msg::EntryMade {
                            environment,
                            worktree,
                            path,
                            dir,
                        }),
                        Answer::Failed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::ShowReport(environment, id) => self.dispatch(Msg::ReportShow(environment, id)),
            Effect::ScrollReport(scroll) => crate::report_sheet::scroll(scroll),
            Effect::ShowEnded(environment, code) => {
                self.dispatch(Msg::EndedShow(environment, code))
            }
            Effect::AskEnded {
                environment,
                code,
                asked,
            } => {
                let app = *self;
                let read = app.ask_in(&environment, Ask::ReadEndedSession { code });
                self.keep(async move {
                    let answer = Box::new(read.await);
                    app.dispatch(Msg::EndedRead { asked, answer });
                });
            }
            Effect::AskEndedSummary {
                environment,
                code,
                asked,
            } => {
                let app = *self;
                let written = app.ask_in(&environment, Ask::SummarizeEndedSession { code });
                self.keep(async move {
                    let answer = Box::new(written.await);
                    app.dispatch(Msg::EndedSummarized { asked, answer });
                });
            }
            Effect::ScrollEnded(scroll) => crate::ended_sheet::scroll(scroll),
            Effect::ShowSession(environment, id) => {
                self.dispatch(Msg::ShowSession(environment, id))
            }
            Effect::Show { thing, how } => self.dispatch(Msg::Show {
                thing,
                place: None,
                how: Some(how),
            }),
            Effect::OpenFile {
                environment,
                path,
                how,
            } => self.dispatch(Msg::OpenFileIn(environment, path, how)),
            Effect::OpenAddress {
                environment,
                worktree,
                url,
                how,
            } => crate::browser::open_at(*self, environment, worktree, url, how),
            Effect::FindInPage(window) => crate::browser::ask_find(window),
            Effect::ReopenPage {
                environment,
                worktree,
            } => crate::browser::reopen(*self, environment, worktree),
            Effect::KeepResource {
                environment,
                dir,
                target,
                label,
            } => {
                let app = *self;
                let kept = app.ask_in(
                    &environment,
                    Ask::KeepResource {
                        dir,
                        target: target.clone(),
                        label,
                        note: None,
                    },
                );
                spawn(async move {
                    match kept.await {
                        Answer::Done => app.notice(format!("Kept {target} in resources")),
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::CaptureScreen { delay } => crate::screen_capture::take(*self, delay),
            Effect::KeepCapture {
                keeping,
                screen,
                part,
            } => crate::screen_capture::keep(*self, keeping, screen, part),
            Effect::OpenTreeMenu(row) => crate::shell::overlays::open_tree_menu(*self, row),
            Effect::OpenAttachMenu(input) => crate::attach::open_menu(*self, input),
            Effect::KeepAttachment { into, mime, data } => {
                crate::attach::keep(*self, into, mime, data)
            }
            Effect::BrowseFiles(input) => crate::attach::browse(*self, input),
            Effect::UploadFiles { into, paths } => crate::attach::upload(*self, into, paths),
            Effect::KeepAttachmentFiles { into, paths } => {
                crate::attach::keep_files(*self, into, paths)
            }
            Effect::DropCapture => crate::screen_capture::drop_stills(),
            Effect::SyncTask {
                environment,
                id,
                on,
            } => {
                let app = *self;
                let asked = app.ask_in(&environment, Ask::SyncTask { id, on });
                spawn(async move {
                    match asked.await {
                        Answer::Done if on => app.notice("The main checkouts show the task".into()),
                        Answer::Done => {
                            app.notice("The main checkouts are back where they were".into())
                        }
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::ChangeProject { environment, ask } => {
                let app = *self;
                let asked = app.ask_in(&environment, ask);
                spawn(async move {
                    match asked.await {
                        Answer::Done => {}
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::NewBotChat {
                environment,
                id,
                name,
                force,
            } => self.new_bot_chat(environment, id, name, force),
            Effect::DropResource { environment, id } => {
                let app = *self;
                let dropped = app.ask_in(&environment, Ask::DropResource { id });
                spawn(async move {
                    match dropped.await {
                        Answer::Done => app.notice("Removed from resources".into()),
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::Lightbox(thing) => self.dispatch(Msg::LightboxOpen(thing)),
            Effect::KeepContent(kept) => {
                let path = content_path();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if std::fs::write(path, kept_text(&kept)).is_ok() {
                    let _ = std::fs::remove_file(shown_path());
                }
            }
            // Told only while the window is not in front, and by one window
            // of the instance alone.
            Effect::NotifyWaiting(told) | Effect::NotifyNotices(told) => {
                if !crate::input::in_front()
                    && crate::window_socket::first_open(
                        &crate::window_socket::windows(),
                        crate::window_socket::number(),
                    )
                {
                    for (name, why) in told {
                        spawn(crate::alerts::notify_waiting(&name, &why));
                    }
                }
            }
            Effect::KeepReads(reads) => {
                let path = reads_path();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(error) = std::fs::write(&path, reads.to_json()) {
                    tracing::warn!(%error, "cannot keep what was read of the notices");
                }
            }
            Effect::KeepMutes(mutes) => {
                let path = mutes_path();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(error) = std::fs::write(&path, mutes.to_json()) {
                    tracing::warn!(%error, "cannot keep what was muted");
                }
            }
            Effect::KeepOrganize(organize) => {
                let path = organize_path();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(error) = std::fs::write(&path, organize.to_json()) {
                    tracing::warn!(%error, "cannot keep how the tree is arranged");
                }
            }
            Effect::CatchUpAsk {
                view,
                environment,
                epoch,
                operation,
            } => {
                let link = self.exact_link(&environment);
                let app = *self;
                self.keep(async move {
                    let Some(link) = link else {
                        app.dispatch(Msg::CatchUpConnection {
                            view,
                            connection: None,
                        });
                        return;
                    };
                    let answer = link.ask_catch_up_on(epoch, operation).await;
                    let connection = app
                        .exact_link(&environment)
                        .filter(|current| Rc::ptr_eq(current, &link))
                        .and_then(|link| link.catch_up_connection());
                    app.dispatch(Msg::CatchUpConnection { view, connection });
                    app.dispatch(Msg::CatchUpResult {
                        view,
                        epoch,
                        operation,
                        answer,
                        at_ms: tsumugi_model::time::now_ms(),
                    });
                });
            }
            Effect::OpenSettings(environment) => self.open_settings(&environment),
            Effect::EnvironmentClosed(environment) => {
                let mut links = self.links;
                links.write().remove(&environment);
            }
            Effect::RetryEnvironment(environment) => self.retry_remote(&environment),
            Effect::PairAgain(environment) => match crate::connection::work_machine(&environment) {
                Some(machine) => {
                    self.pair_again(machine.address, self.environment_name(&environment))
                }
                None => self.notice("this computer has no work machine to pair with".into()),
            },
            Effect::OpenRemoteEditor(environment) => {
                let editor = std::env::var("TSUMUGI_REMOTE_EDITOR")
                    .ok()
                    .filter(|editor| !editor.trim().is_empty())
                    .unwrap_or_else(|| "code".into());
                match crate::connection::ssh_destination(&environment) {
                    None => self.notice(
                        "this machine was not paired by `tsumugi connect ssh`, so there is no ssh destination to open an editor on".into(),
                    ),
                    Some(host) => match tsumugi_connect::ssh::remote_editor(&editor, &host, None) {
                        None => self.notice(format!(
                            "cannot open {editor} on {host}: only VS Code, VS Code Insiders, Cursor and Zed open ssh hosts; name one in $TSUMUGI_REMOTE_EDITOR"
                        )),
                        Some(words) => {
                            if let Err(e) = std::process::Command::new(&words[0])
                                .args(&words[1..])
                                .spawn()
                            {
                                self.notice(format!("cannot run {}: {e}", words[0]));
                            }
                        }
                    },
                }
            }
            Effect::CloseWindow => dioxus::desktop::window().close(),
            Effect::OpenWindow => {
                if let Err(e) = open_another_window() {
                    self.notice(format!("cannot open another window: {e}"));
                }
            }
            effect @ (Effect::Viewer { .. }
            | Effect::TakeSuggestion { .. }
            | Effect::EndShell { .. }
            | Effect::FilterFocus(_)
            | Effect::BoardSearch(_)
            | Effect::PromptOffer(_)
            | Effect::PromptCommands(_)
            | Effect::Palette(_)
            | Effect::PromptRoot(_)
            | Effect::StartFloating { .. }
            | Effect::FloatingKey(_)
            | Effect::FloatingText { .. }
            | Effect::StartTerminal(_)
            | Effect::SavedCommand(_)
            | Effect::StartDiffEditor { .. }
            | Effect::OpenLogin { .. }
            | Effect::Clone { .. }
            | Effect::PromptClose(_)
            | Effect::StartWriting
            | Effect::KeepPanes { .. }
            | Effect::PaneKey(_)
            | Effect::PaneScrollKey(_)
            | Effect::PaneText { .. }
            | Effect::PaneWheel(_)
            | Effect::ReaderKey(_)
            | Effect::ReadConsole(_)
            | Effect::ConsoleLive
            | Effect::PromptKey(_)
            | Effect::PromptText { .. }
            | Effect::KeepImage { .. }
            | Effect::KeepImageFiles(_)
            | Effect::Annotation(_)
            | Effect::PromptAttach(_)
            | Effect::AskInput(_)
            | Effect::SideChat(..)
            | Effect::SendQueuedNow { .. }
            | Effect::PromptRecall { .. }
            | Effect::RemoveImage(_)
            | Effect::TakePrompt
            | Effect::SendPrompt(_)
            | Effect::StartDraft(_)
            | Effect::PromptSent
            | Effect::PromptRestore { .. }
            | Effect::PromptShow(_)
            | Effect::Resume { .. }
            | Effect::Fork { .. }
            | Effect::RestartDaemon(_)
            | Effect::BringBack { .. }
            | Effect::LetGo { .. }
            | Effect::Browser { .. }
            | Effect::TypeInto { .. }) => self.hand(effect),
            Effect::Perform(action) => self.perform(action, None),
            Effect::PerformKey(action, key) => self.perform(action, Some(key)),
            Effect::AskInputAfter(after) => self.later(after, Msg::AskInput),
            Effect::LapsePull { pull, after } => self.later(after, Msg::PullLapsed(pull)),
            Effect::LapseCompose { asked, after } => {
                self.later(after, Msg::ComposeLapsed(asked));
            }
            Effect::KeepLayout(layout) => layout.save(),
            Effect::ScrollKeysHelp(lines) => crate::keys_help_view::scroll(lines),
            Effect::LapseNotice {
                notice,
                text,
                after,
            } => self.later(after, Msg::NoticeLapsed { notice, text }),
            Effect::Host { .. } => unreachable!("requests go to the host link"),
        }
    }

    /// Dispatch `msg` once `after` has passed.
    fn later(&self, after: std::time::Duration, msg: Msg) {
        let app = *self;
        spawn(async move {
            tokio::time::sleep(after).await;
            app.dispatch(msg);
        });
    }
}

impl AppCtx {
    pub(crate) fn perform(&self, action: Action, key: Option<Key>) {
        let performer = self.performer.read().clone();
        if let Some(perform) = performer {
            perform(action, key);
        }
    }

    fn hand(&self, effect: Effect) {
        let mut handed = self.handed;
        let now = handed.write().hand(effect);
        if let Some((run, effect)) = now {
            run(effect);
        }
    }
}

/// Why the window does not carry out `effect` itself, where `remote` says
/// which environments are on a work machine: a path of such an environment
/// is not on this computer for a local application, the Finder or a viewer
/// to open, while an address opens from anywhere and a path of an
/// environment on this computer still opens.
fn refused(effect: &Effect, remote: impl Fn(&EnvironmentId) -> bool) -> Option<&'static str> {
    match effect {
        Effect::Open {
            environment,
            target,
        } if remote(environment)
            && !target.starts_with("https://")
            && !target.starts_with("http://") =>
        {
            Some("Opening a remote path in a local application is unavailable")
        }
        Effect::Reveal { environment, .. } if remote(environment) => {
            Some("This path is on the work machine and cannot be revealed here")
        }
        Effect::Viewer { environment, .. } if remote(environment) => {
            Some("Remote file previews are unavailable")
        }
        _ => None,
    }
}

/// `/usr/bin/open` run with `args`, without waiting for it.
pub(crate) fn open<const N: usize>(args: [String; N]) {
    open_args(args);
}

/// `/usr/bin/open` run with `args`, without waiting for it: `-R` and a path
/// shows it in the Finder, `-t` and a path opens it in the text editor, and a
/// path or an address alone opens it as the Finder would.
#[cfg(target_os = "macos")]
pub(crate) fn open_args(args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>) {
    run_detached("/usr/bin/open", args);
}

/// Open local files and addresses through the Linux desktop's default handlers.
#[cfg(target_os = "linux")]
pub(crate) fn open_args(args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>) {
    let args = args
        .into_iter()
        .map(|arg| arg.as_ref().to_owned())
        .collect::<Vec<_>>();
    if let Some(command) = tsumugi_sys::desktop::open_command(&args) {
        run_detached("xdg-open", command.get_args());
    }
}

/// What `/usr/bin/open` does with `args` on a Mac, done by Windows' own:
/// Explorer shows a path or opens it as its type says, and Notepad edits text.
#[cfg(windows)]
pub(crate) fn open_args(args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>) {
    let args: Vec<std::ffi::OsString> = args.into_iter().map(|a| a.as_ref().into()).collect();
    match args.as_slice() {
        [how, path] if how == "-R" => {
            let mut select = std::ffi::OsString::from("/select,");
            select.push(path);
            run_detached("explorer", [select]);
        }
        [how, path] if how == "-t" => run_detached("notepad", [path]),
        [target] => run_detached("explorer", [target]),
        _ => {}
    }
}

/// `program` run with `args`, without waiting for it.
pub(crate) fn run_detached(
    program: &str,
    args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
) {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args);
    spawn(async move {
        let _ = cmd.status().await;
    });
}

/// The work host listening at `socket` for an environment the window
/// shows, its own or one beside it, started as this program serving the
/// work instance `work` with its terminal host at `terminal`. Its routing is
/// named rather than inherited: the window process carries none, as it
/// shows several environments. It is named the work instance as its own, as
/// a routing apart from the instance a process belongs to is set aside.
pub(crate) fn work_host(socket: std::path::PathBuf, terminal: &std::path::Path, work: &str) -> To {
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
        program: crate::panes::tsumugi_program(),
        args: vec!["host".into()],
        env,
        build: crate::build::build(),
    }
}

/// Open another window of this instance, in a process of its own as every
/// window is.
fn open_another_window() -> std::io::Result<()> {
    let program = crate::panes::tsumugi_program();
    let mut window = std::process::Command::new(program)
        .args([
            "--instance",
            &tsumugi_model::paths::instance(),
            "--new-window",
        ])
        .stdin(std::process::Stdio::null())
        .spawn()?;
    // Waited for, so a window closed before this one leaves nothing behind.
    std::thread::spawn(move || window.wait());
    Ok(())
}

/// Where this window keeps its content, under its number.
fn content_path() -> std::path::PathBuf {
    crate::window_socket::kept_path("content.json")
}

/// Where this window keeps which notices it has read, under its number.
fn reads_path() -> std::path::PathBuf {
    crate::window_socket::kept_path("notice-reads.json")
}

/// Where this window keeps which workspaces and worktrees it silenced,
/// under its number.
fn mutes_path() -> std::path::PathBuf {
    crate::window_socket::kept_path("notice-mutes.json")
}

/// Where this window keeps how it arranged the tree, under its number.
fn organize_path() -> std::path::PathBuf {
    crate::window_socket::kept_path("tree-organize.json")
}

/// Where this window kept the one tab its focused window showed, before it
/// kept the whole content.
fn shown_path() -> std::path::PathBuf {
    crate::window_socket::kept_path("shown")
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

    /// The environment of what the middle shows, read so a component or an
    /// effect follows it: the details panel and the prompt read from its
    /// host.
    pub(crate) fn shown_environment(&self) -> EnvironmentId {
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
        let tree = tsumugi_core::tree::listed(hosts.work(hosts.environment_of(tab)));
        let settings = &self.config.read().settings;
        self.content.read().drafts.agent_of(tree, tab, settings)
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

/// `effects` carried out in order: requests sent through the link of the
/// environment they are for, the rest done by the window through `local`.
fn run(effects: Vec<Effect>, links: &Links<impl HostLink>, mut local: impl FnMut(Effect)) {
    for effect in effects {
        match effect {
            Effect::Host {
                environment,
                request,
            } => match links.get(&environment) {
                Some(link) => link.send(request),
                None => tracing::warn!(
                    ?environment,
                    ?request,
                    "no link to the environment; the request is dropped"
                ),
            },
            effect => local(effect),
        }
    }
}

/// A link to `environment`, shown beside the window's own, and what its
/// host tells.
fn open_shown(environment: &Environment) -> Result<(Link, Events), String> {
    let route = Route::shown(
        environment,
        &tsumugi_model::paths::instance(),
        &tsumugi_model::paths::state_dir(),
        Toward::own(),
    )?;
    let journal = journal_root(&instance_state(), Some(&route.environment));
    let (link, events, _) = Link::selected(route, work_host, journal);
    Ok((link, events))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_new_home_chat_that_cannot_be_opened_says_why_and_that_it_can_be_asked_for_again() {
        assert_eq!(
            super::new_chat_failed("Ada", "no such profile"),
            "Could not open a new Home Chat for Ada: no such profile. Try New Home Chat again."
        );
        assert_eq!(
            super::new_chat_reserved("Ada"),
            "Ada's Home Chat is in a turn; it switches to a new Home Chat when this turn ends"
        );
    }

    use tokio::sync::mpsc::UnboundedSender;
    use tsumugi_core::host::Link;
    use tsumugi_core::zoom::Step;
    use tsumugi_protocol::Event;
    use tsumugi_protocol::testing::snapshot;
    use tsumugi_protocol::{ConfigFile, ConfigWork, FileText, SPOKEN, WorkSnapshot, agree};

    use super::*;
    #[tokio::test]
    async fn system_usage_only_redraws_meters() {
        use std::cell::Cell;
        #[derive(Clone, Default)]
        struct Watch {
            signals: Cell<Option<(Signal<Readings>, Signal<Samples>)>>,
            meters: Cell<usize>,
            panels: Cell<usize>,
        }
        #[component]
        fn Subscriber(meter: bool) -> Element {
            let watch = use_context::<Rc<Watch>>();
            let (readings, samples) = watch.signals.get().unwrap();
            if meter {
                let _ = samples.read();
                watch.meters.set(watch.meters.get() + 1);
            } else {
                let _ = readings.read();
                watch.panels.set(watch.panels.get() + 1);
            }
            rsx! { div {} }
        }
        #[component]
        fn Frame() -> Element {
            let watch = use_context::<Rc<Watch>>();
            watch
                .signals
                .set(Some((use_signal(Readings::new), use_signal(Samples::new))));
            rsx! { Subscriber {meter:true} Subscriber {meter:false} }
        }
        let watch = Rc::new(Watch::default());
        let mut dom = VirtualDom::new(Frame).with_root_context(watch.clone());
        dom.rebuild_in_place();
        let (readings, samples) = watch.signals.get().unwrap();
        let id = EnvironmentId::new("remote");
        let mut source = Readings::from([
            (id.clone(), DetailsWork::default()),
            (EnvironmentId::unbound(), DetailsWork::default()),
        ]);
        for step in 0..6 {
            let work = source.get_mut(&id).unwrap();
            match step {
                0 => work.system = Some(Default::default()),
                1 => work.system.as_mut().unwrap().cpu = Some(0.5),
                2 => {
                    work.sessions.insert("s".into(), Default::default());
                }
                3 => {
                    work.repositories.insert("/repo".into(), vec![]);
                }
                4 => work.system.as_mut().unwrap().host_processes = Some(Default::default()),
                _ => {
                    source.remove(&id);
                }
            }
            watch.meters.set(0);
            watch.panels.set(0);
            dom.in_runtime(|| {
                assert_eq!(
                    same_readings_without_system(source.iter(), &readings.peek()),
                    matches!(step, 1 | 4)
                );
                publish_readings(|| source.iter(), readings, samples);
                assert!(readings.peek().values().all(|d| d.system.is_none()));
                assert_eq!(samples.peek().get(&id), source.get(&id).map(|d| &d.system));
            });
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(watch.meters.get(), usize::from(!matches!(step, 2 | 3)));
            assert_eq!(watch.panels.get(), usize::from(!matches!(step, 1 | 4)));
        }
    }

    /// A work host holding `work`, which answers hello as one does.
    struct Answering {
        work: WorkSnapshot,
        events: UnboundedSender<Event>,
    }

    impl HostLink for Answering {
        fn send(&self, request: Request) {
            if let Request::Hello { versions } = request {
                let version = agree(SPOKEN, &versions).expect("a version both speak");
                let _ = self.events.send(Event::Welcome { version });
                let _ = self
                    .events
                    .send(Event::Snapshot(Box::new(self.work.clone())));
            }
        }
    }

    /// The window as `AppCtx` runs it, without Dioxus: each message stepped,
    /// its effects run, and every event a host sends back stepped in turn.
    struct Window {
        view: ViewState,
        links: Links<Answering>,
        events: Vec<(EnvironmentId, Events)>,
        drawn: Vec<Effect>,
    }

    /// The work of a host that read these settings.
    fn work_reading(settings: &str) -> WorkSnapshot {
        let config = ConfigWork {
            settings: Some(ConfigFile {
                path: "/c/settings.toml".into(),
                text: FileText::Read {
                    text: settings.into(),
                },
            }),
            ..ConfigWork::default()
        };
        snapshot().with(|w| w.config = config).build()
    }

    /// A host holding `work`, and the events it sends back.
    fn answering(work: WorkSnapshot) -> (Answering, Events) {
        let (sent, events) = tokio::sync::mpsc::unbounded_channel();
        let link = Answering { work, events: sent };
        (link, Events::Local(events))
    }

    impl Window {
        /// A window opened on a host that read these settings.
        fn open(settings: &str) -> Self {
            let own = EnvironmentId::default();
            let (link, events) = answering(work_reading(settings));
            let mut window = Self {
                view: ViewState::default(),
                links: Links::new(own.clone(), link),
                events: vec![(own.clone(), events)],
                drawn: Vec::new(),
            };
            window.dispatch(Msg::Opened {
                home: Default::default(),
                environment: own,
            });
            window
        }

        /// The window links to `environment` too, whose host holds `work`.
        fn link(&mut self, environment: EnvironmentId, work: WorkSnapshot) {
            let (link, events) = answering(work);
            self.links.add(environment.clone(), || link);
            self.events.push((environment, events));
        }

        fn dispatch(&mut self, msg: Msg) {
            let drawn = pump(&mut self.view, &self.links, &mut self.events, [msg]);
            self.drawn.extend(drawn);
        }
    }

    #[test]
    fn each_environment_s_host_is_greeted_through_its_own_link_and_its_work_kept_as_its_own() {
        let mut window = Window::open("zoom = 1.25\n");
        let there = EnvironmentId::new("there");
        window.link(there.clone(), work_reading("zoom = 2.0\n"));
        window.dispatch(Msg::EnvironmentOpened {
            environment: there.clone(),
            name: "There".into(),
        });
        assert_eq!(
            window.view.hosts.work(&there),
            Some(&work_reading("zoom = 2.0\n"))
        );
        assert_eq!(
            window.view.hosts.own().work,
            Some(work_reading("zoom = 1.25\n"))
        );
        assert_eq!(
            window.view.hosts.get(&there).map(|h| &h.link),
            Some(&Link::Ready {
                version: *SPOKEN.iter().max().unwrap()
            })
        );
    }

    #[test]
    fn a_work_host_starts_in_the_work_instance_its_route_names_with_its_sockets_named() {
        let to = work_host(
            "/w/host/host.sock".into(),
            std::path::Path::new("/w/felis/daemon.sock"),
            "work",
        );
        assert_eq!(to.program, crate::panes::tsumugi_program());
        assert_eq!(to.args, ["host"]);
        let named = |name: &str| {
            to.env
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(named("TSUMUGI_WORK_INSTANCE"), Some(Some("work".into())));
        assert_eq!(
            named("TSUMUGI_INSTANCE"),
            Some(Some("work".into())),
            "an instance apart from its routing would set the routing aside"
        );
        assert_eq!(
            named("TSUMUGI_HOST"),
            Some(Some("/w/host/host.sock".into()))
        );
        assert_eq!(
            named("TSUMUGI_DAEMON"),
            Some(Some("/w/felis/daemon.sock".into()))
        );
        assert_eq!(
            named("TSUMUGI_ENVIRONMENT"),
            Some(None),
            "the window's own environment is not handed down"
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "written with Unix paths")]
    fn the_window_s_own_work_host_is_started_with_its_routing_named_as_an_added_one_s_is() {
        let route = Route::bound(
            &tsumugi_connect::environments::Binding {
                environment: "own".into(),
                name: "Own".into(),
                target: tsumugi_connect::Target::Local,
                scope: Some("scope-a".into()),
                client: "client".into(),
                work_instance: Some("work".into()),
            },
            "client",
            std::path::Path::new("/state"),
            crate::link::Toward::own(),
        );
        let Ok(crate::link::Toward::Local {
            host,
            terminal,
            work,
        }) = route.toward
        else {
            panic!("a local route");
        };
        let env = work_host(host, &terminal, &work).env;
        assert!(
            env.contains(&("TSUMUGI_WORK_INSTANCE".into(), Some("work".into()))),
            "{env:?}"
        );
        assert!(
            env.contains(&(
                "TSUMUGI_HOST".into(),
                Some("/state/tsumugi/instances/work/host/host.sock".into())
            )),
            "{env:?}"
        );
    }

    #[test]
    fn each_request_goes_to_the_link_of_its_environment_and_one_to_none_is_dropped() {
        #[derive(Default)]
        struct Recording(std::cell::RefCell<Vec<Request>>);
        impl HostLink for Recording {
            fn send(&self, request: Request) {
                self.0.borrow_mut().push(request);
            }
        }
        let mut links = Links::new(EnvironmentId::new("here"), Recording::default());
        links.add(EnvironmentId::new("there"), Recording::default);
        let mut local = Vec::new();
        run(
            vec![
                Effect::Host {
                    environment: EnvironmentId::new("there"),
                    request: Request::Relist,
                },
                Effect::Host {
                    environment: EnvironmentId::new("here"),
                    request: Request::Snapshot,
                },
                Effect::Host {
                    environment: EnvironmentId::new("nowhere"),
                    request: Request::ReadAgain,
                },
            ],
            &links,
            |effect| local.push(effect),
        );
        let sent = |environment: &str| {
            links
                .get(&EnvironmentId::new(environment))
                .unwrap()
                .0
                .borrow()
                .clone()
        };
        assert_eq!(sent("here"), vec![Request::Snapshot]);
        assert_eq!(sent("there"), vec![Request::Relist]);
        assert!(local.is_empty());
    }

    /// A task an overlay's handler starts through the window, as a picker
    /// does when Enter resumes a conversation and closes it.
    #[tokio::test]
    async fn work_started_from_an_overlay_outlives_the_overlay() {
        use std::cell::Cell;

        #[derive(Clone)]
        struct Asked {
            window: ScopeId,
            done: Rc<Cell<bool>>,
        }

        #[component]
        fn Overlay(onmount: EventHandler<()>) -> Element {
            let asked = use_context::<Asked>();
            use_hook(move || {
                as_from(asked.window, || {
                    let done = asked.done.clone();
                    spawn(async move {
                        tokio::task::yield_now().await;
                        done.set(true);
                    });
                });
                onmount.call(());
            });
            rsx! { div {} }
        }

        #[component]
        fn Frame() -> Element {
            let done = use_context::<Rc<Cell<bool>>>();
            use_context_provider(|| Asked {
                window: current_scope_id(),
                done,
            });
            let mut open = use_signal(|| true);
            rsx! {
                if open() {
                    Overlay { onmount: move |_| open.set(false) }
                }
            }
        }

        let done = Rc::new(Cell::new(false));
        let mut dom = VirtualDom::new(Frame).with_root_context(done.clone());
        dom.rebuild_in_place();
        for _ in 0..4 {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(50), dom.wait_for_work())
                .await;
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
        assert!(done.get());
    }

    #[test]
    fn a_local_environment_s_files_open_here_while_a_remote_one_is_shown_too() {
        let (here, there) = (EnvironmentId::new("here"), EnvironmentId::new("there"));
        let remote = |environment: &EnvironmentId| *environment == there;
        let window = tsumugi_core::content::WindowId::default();
        let action = tsumugi_core::viewers::ViewerAction::ZoomIn;
        // (effect, refused)
        let cases = [
            (
                Effect::Open {
                    environment: here.clone(),
                    target: "/w/a.rs".into(),
                },
                false,
            ),
            (
                Effect::Reveal {
                    environment: here.clone(),
                    path: "/w/a.rs".into(),
                },
                false,
            ),
            (
                Effect::Viewer {
                    environment: here.clone(),
                    window,
                    action,
                },
                false,
            ),
            (
                Effect::Open {
                    environment: there.clone(),
                    target: "https://a.dev".into(),
                },
                false,
            ),
            (
                Effect::Open {
                    environment: there.clone(),
                    target: "/w/a.rs".into(),
                },
                true,
            ),
            (
                Effect::Reveal {
                    environment: there.clone(),
                    path: "/w/a.rs".into(),
                },
                true,
            ),
            (
                Effect::Viewer {
                    environment: there.clone(),
                    window,
                    action,
                },
                true,
            ),
            (
                Effect::OpenPort {
                    environment: here.clone(),
                    port: 3000,
                    url: "http://localhost:3000".into(),
                },
                false,
            ),
            // Forwarded, not refused.
            (
                Effect::OpenPort {
                    environment: there.clone(),
                    port: 3000,
                    url: "http://localhost:3000".into(),
                },
                false,
            ),
        ];
        for (effect, want) in cases {
            assert_eq!(refused(&effect, remote).is_some(), want, "{effect:?}");
        }
    }

    #[test]
    fn an_opened_window_greets_the_host_and_holds_the_work() {
        let window = Window::open("zoom = 1.25\n");
        assert_eq!(
            window.view.hosts.own().link,
            Link::Ready {
                version: *SPOKEN.iter().max().unwrap()
            }
        );
        assert!(window.view.hosts.own().work.is_some());
        assert_eq!(window.view.config.settings.zoom, 1.25);
        assert_eq!(window.drawn, vec![Effect::Zoom(1.25)]);
    }

    #[test]
    fn the_zoom_keys_redraw_the_window_and_never_reach_the_host() {
        let mut window = Window::open("");
        window.dispatch(Msg::Zoom(Step::In));
        window.dispatch(Msg::Zoom(Step::In));
        window.dispatch(Msg::Zoom(Step::Reset));
        assert_eq!(
            window.drawn,
            vec![Effect::Zoom(1.1), Effect::Zoom(1.25), Effect::Zoom(1.0)]
        );
        assert_eq!(window.view.chrome.zoom, 1.0);
    }

    #[test]
    fn effects_handed_before_anything_runs_them_run_first_and_in_order_once_it_is_there() {
        let ran = Rc::new(std::cell::RefCell::new(Vec::new()));
        let run_all = |handoff: &mut Handoff<u8>| {
            while let Some((run, effect)) = handoff.next_waiting() {
                run(effect);
            }
        };
        let mut handoff = Handoff::default();
        assert!(handoff.hand(1).is_none());
        assert!(handoff.hand(2).is_none());
        handoff.over(Rc::new({
            let ran = ran.clone();
            move |effect| ran.borrow_mut().push(effect)
        }));
        assert!(
            handoff.hand(3).is_none(),
            "waits behind those handed before"
        );
        run_all(&mut handoff);
        let (run, effect) = handoff.hand(4).expect("nothing waits, so it runs now");
        run(effect);
        run_all(&mut handoff);
        assert_eq!(*ran.borrow(), [1, 2, 3, 4]);
    }
}
