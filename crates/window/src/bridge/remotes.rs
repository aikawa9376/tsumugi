use tsumugi_connect::environments::{Catalog, Environment};

use super::*;
use crate::link::{To, Toward};

impl AppCtx {
    /// Dispatch every event `events` tells as `environment`'s host's, for
    /// as long as `link` is the window's link to it.
    pub(super) fn listen(&self, environment: EnvironmentId, mut events: Events, link: &Rc<Link>) {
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
    pub(super) fn follow_catalog(&self) {
        self.poll_catalog(&mut Default::default());
    }

    pub(super) fn poll_catalog(&self, cache: &mut crate::client_settings::Cache<Catalog>) {
        let path = Catalog::path();
        let Ok(catalog) = cache.read(&[&path], || Catalog::load(&path)) else {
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
    pub(super) fn link_of(&self, environment: &EnvironmentId) -> Rc<Link> {
        self.links.peek().of(environment).clone()
    }

    /// A scoped operation must reach the host named by its environment.
    pub(crate) fn exact_link(&self, environment: &EnvironmentId) -> Option<Rc<Link>> {
        self.links.peek().get(environment).cloned()
    }

    pub(super) fn own_link(&self) -> Rc<Link> {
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
    pub(super) fn look_at_remotes(&self) {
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
