//! The work host's side of delegation: it answers sessions on a socket,
//! starts the sessions they ask for, hands Codex its messages and watches
//! every session it keeps a record of.
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use tsumugi_model::ModelCatalog;
use tsumugi_term::Daemon;

use super::{Code, Error, Result, protocol, store::Store};
use crate::settings::Settings;

mod antigravity;
mod bots;
mod bounds;
pub(crate) use bots::bot_for;
mod browsing;
mod client;
mod commands;
#[cfg(test)]
mod fixtures;
pub(crate) mod mirroring;
mod models;
mod moves;
mod projects;
mod review;
mod serve;
mod settling;
mod stopping;
mod watcher;

pub use serve::envelope;
pub(super) use serve::wait_reply;

type SettingsSource = Arc<dyn Fn() -> std::result::Result<Settings, String> + Send + Sync>;

/// How long a session may start without becoming ready or showing a dialog
/// before it shows as stalled.
pub(crate) const STALL: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Context {
    store: Arc<Mutex<Store>>,
    models: Arc<Mutex<ModelCatalog>>,
    daemon: Daemon,
    program: PathBuf,
    root: PathBuf,
    settings: SettingsSource,
    /// The way to the windows, which render the browser pages agents drive.
    watched: crate::watch::Watched,
    /// What the hooks of Antigravity's plugin told of the sessions they run in.
    antigravity: antigravity::Hooks,
    /// How often each session's turn was held at its stop hook.
    holds: stopping::Holds,
}

impl Context {
    async fn call<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.store.clone();
        crate::environment::spawn_blocking(move || {
            let mut store = store.lock().expect("the store's lock");
            store.ensure_current_schema()?;
            operation(&mut store)
        })
        .await
        .map_err(Error::storage)?
    }

    fn settings(&self) -> Result<Settings> {
        (self.settings)()
            .map(Settings::sane)
            .map_err(|error| Error::new(Code::Invalid, error))
    }
}

pub struct Service {
    tasks: Vec<tokio::task::JoinHandle<()>>,
    socket: PathBuf,
    _claim: File,
}

impl Drop for Service {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

impl Service {
    /// Opens the state at `root`, answers sessions on its socket and watches them.
    pub async fn start(
        root: &Path,
        daemon: Daemon,
        program: PathBuf,
        settings: impl Fn() -> std::result::Result<Settings, String> + Send + Sync + 'static,
        watched: crate::watch::Watched,
    ) -> Result<Self> {
        tsumugi_sys::fs::private_dir(root).map_err(Error::storage)?;
        let claim = tsumugi_sys::fs::lockable(root).map_err(Error::storage)?;
        claim.try_lock().map_err(Error::storage)?;
        let mut store = Store::open(&super::app::database(root))?;
        // A failed sweep leaves what is kept, which is only clutter.
        if let Err(error) = store.prune_missing_checkpoints() {
            tracing::warn!(%error, "could not forget the checkpoints of deleted worktrees");
        }
        let antigravity = antigravity::Hooks::open(root);
        antigravity.discard_ended(&store.watched_records()?);
        let context = Context {
            store: Arc::new(Mutex::new(store)),
            models: crate::environment::models(),
            daemon,
            program,
            root: root.to_path_buf(),
            settings: Arc::new(settings),
            watched,
            antigravity,
            holds: Default::default(),
        };
        let socket = protocol::socket(root);
        tsumugi_term::own_dir(&socket).map_err(Error::storage)?;
        let listener = crate::work_host::bind_private(&socket).map_err(Error::storage)?;
        let serving = context.clone();
        let tasks = vec![
            crate::environment::spawn(async move { serve::serve(listener, serving).await }),
            crate::environment::spawn(watcher::supervise(context.clone())),
            crate::environment::spawn(models::watch_models(context)),
        ];
        Ok(Self {
            tasks,
            socket,
            _claim: claim,
        })
    }
}
