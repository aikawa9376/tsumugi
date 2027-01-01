use super::*;
use tokio::sync::watch;

pub(super) struct LiveWork {
    pub(super) review_supported: bool,
    pub(super) route: Arc<SelectedRoute>,
    pub(super) sessions: Vec<SessionEntry>,
    pub(super) projects: Vec<BotProject>,
    pub(super) held_starts: Vec<HeldStartEntry>,
    pub(super) bot_edit_supported: bool,
    pub(super) connector_login_supported: bool,
    pub(super) slack_supported: bool,
    pub(super) secrets_supported: bool,
    pub(super) cross_project_read_supported: bool,
    pub(super) bot_mcp_supported: bool,
    pub(super) event_triggers_supported: bool,
    pub(super) effort_supported: bool,
    pub(super) terminal_console_supported: bool,
    pub(super) terminals: Vec<sessions::TerminalEntry>,
    pub(super) console_supported: bool,
    pub(super) console_input_supported: bool,
    pub(super) config: tsumugi_protocol::ConfigWork,
    pub(super) profile_models: Vec<tsumugi_model::ProfileModels>,
    pub(super) board: Board,
    machine_ports: Vec<sessions::MachinePort>,
    pub(super) history: Option<(String, CommandsSight)>,
}

pub(super) struct NotificationWork {
    pub(super) route: Arc<SelectedRoute>,
    pub(super) sessions: Vec<SessionEntry>,
}

#[derive(Default)]
pub(super) struct WatchState {
    ports: Option<(String, Vec<sessions::PreviewPort>)>,
    preview: Option<Preview>,
    pub(super) live: Option<LiveWork>,
    pub(super) notifications: Option<NotificationWork>,
    pub(super) stopped: bool,
    pub(super) phase: DisplayPhase,
    pub(super) history_revision: u64,
    config_revision: u64,
}

impl WatchState {
    pub(super) fn can_publish(&self, revision: u64) -> bool {
        !self.stopped && self.phase.foreground && self.phase.revision == revision
    }
}

/// One watch, bound to a paired machine for its lifetime.
#[derive(uniffi::Object)]
pub struct WorkWatch {
    pub(super) key: Fingerprint,
    pub(super) task: tokio::task::AbortHandle,
    pub(super) display: watch::Sender<DisplayPhase>,
    pub(super) selection: watch::Sender<Option<String>>,
    pub(super) usage_shown: watch::Sender<bool>,
    pub(super) machine_ports_shown: watch::Sender<bool>,
    pub(super) session_usage_shown: watch::Sender<bool>,
    pub(super) task_usage_shown: watch::Sender<Option<String>>,
    pub(super) earlier_shown: watch::Sender<Option<(String, usize)>>,
    pub(super) issue_pulls_shown: watch::Sender<BTreeSet<String>>,
    pub(super) update_routes: watch::Receiver<Option<Arc<UpdateRoute>>>,
    pub(super) state: Arc<Mutex<WatchState>>,
    /// What the Skills and MCP servers pages hold between asks.
    pub(super) management: Mutex<crate::manage::Management>,
}

#[uniffi::export]
impl WorkWatch {
    /// Close the action gate before releasing sight. Only live display streams
    /// can be kept while away.
    pub fn pause(&self, revision: u64) -> bool {
        self.set_display(revision, false)
    }

    pub fn resume(&self, revision: u64) {
        self.set_display(revision, true);
    }

    pub fn supports_project_secrets(&self, generation: String, project: String) -> bool {
        self.secret_route(&generation, &project).is_some()
    }

    pub fn live_generation(&self) -> Option<String> {
        Some(
            self.state
                .lock()
                .unwrap()
                .live
                .as_ref()?
                .route
                .generation
                .clone(),
        )
    }

    pub fn select(&self, session: Option<String>) {
        let mut state = self.state.lock().unwrap();
        if self.selection.send_if_modified(|selected| {
            if *selected == session {
                return false;
            }
            *selected = session;
            true
        }) {
            state.preview = None;
            state.ports = None;
            state.history_revision += 1;
        }
    }

    pub fn show_machine_ports(&self, shown: bool) {
        self.machine_ports_shown.send_replace(shown);
        if !shown && self.selection.borrow().is_none() {
            self.stop_preview();
        }
    }

    /// Say whether the Overview shows agent and system usage.
    pub fn show_usage(&self, shown: bool) {
        self.usage_shown.send_replace(shown);
    }

    /// Say whether the open session's details sheet shows the usage of the
    /// account the session runs in.
    pub fn show_session_usage(&self, shown: bool) {
        self.session_usage_shown.send_replace(shown);
    }

    /// Say which task's details show its recorded consumption.
    pub fn show_task_usage(&self, task: Option<String>) {
        self.task_usage_shown.send_replace(task);
    }

    /// Read the conversation of `session` from further back: its last
    /// `messages`, as [`Conversation::earlier`] tells how many to ask for.
    pub fn show_earlier(&self, session: String, messages: u32) {
        self.earlier_shown
            .send_replace(Some((session, messages as usize)));
    }

    /// Say which issue rows show their linked pull requests.
    pub fn show_issue_pulls(&self, issues: Vec<String>) {
        self.issue_pulls_shown
            .send_replace(issues.into_iter().collect());
    }

    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        state.stopped = true;
        state.live = None;
        state.preview = None;
        state.ports = None;
        state.notifications = None;
        state.phase.foreground = false;
        self.display.send_replace(state.phase);
        self.task.abort();
    }
}

impl Drop for WorkWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

impl WorkWatch {
    fn set_display(&self, revision: u64, foreground: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.stopped || revision <= state.phase.revision {
            return false;
        }
        let healthy = state.live.take().is_some();
        state.history_revision += 1;
        let phase = DisplayPhase {
            revision,
            foreground,
        };
        state.phase = phase;
        self.display.send_replace(phase);
        healthy
    }
}

#[uniffi::export]
impl Phone {
    /// Watch a paired machine and the selected session, reconnecting while lost.
    pub fn watch(
        &self,
        key: String,
        session: Option<String>,
        installed_version: u64,
        hint: Arc<DisplayRoute>,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<WorkWatch>, PhoneError> {
        self.watch_machine(
            key,
            session,
            Some((installed_version, hint)),
            multicast,
            listener,
        )
    }

    /// Watch session states without requesting conversations, usage or updates.
    pub fn watch_sessions(
        &self,
        key: String,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<WorkWatch>, PhoneError> {
        self.watch_machine(key, None, None, multicast, listener)
    }
}

impl Phone {
    fn watch_machine(
        &self,
        key: String,
        session: Option<String>,
        display_options: Option<(u64, Arc<DisplayRoute>)>,
        multicast: Arc<dyn Multicast>,
        listener: Arc<dyn WorkListener>,
    ) -> Result<Arc<WorkWatch>, PhoneError> {
        let notifications_only = display_options.is_none();
        let installed_version = display_options.as_ref().map(|(version, _)| *version);
        let hint = display_options.map(|(_, hint)| hint);
        let max_backoff = if notifications_only {
            NOTIFICATION_BACKOFF
        } else {
            BACKOFF
        };
        let key = self::key(&key)?;
        self.machines.lock().unwrap().get(&key).map_err(failed)?;
        let tailcat = self.tailcat.clone();
        let identity = self.identity.clone();
        let kept = self.machines.clone();
        let (display, mut phase) = watch::channel(DisplayPhase::default());
        let update_phase = phase.clone();
        let (selection, selected) = watch::channel(session);
        let (usage_shown, usage_wanted) = watch::channel(false);
        let (machine_ports_shown, machine_ports_wanted) = watch::channel(false);
        let (session_usage_shown, session_usage_wanted) = watch::channel(false);
        let (task_usage_shown, task_usage_wanted) = watch::channel(None);
        let (earlier_shown, earlier_wanted) = watch::channel(None);
        let (issue_pulls_shown, issue_pulls_wanted) = watch::channel(BTreeSet::new());
        let state = Arc::new(Mutex::new(WatchState::default()));
        let current = state.clone();
        let (candidate, update_routes) = watch::channel::<Option<Arc<UpdateRoute>>>(None);
        let routes = update_routes.clone();
        let update_listener = listener.clone();
        let work = async move {
            let mut backoff = Duration::from_secs(1);
            let mut last_tailcat = None;
            'reconnect: loop {
                let Ok(revision) = phase.wait_for(|p| p.foreground).await.map(|p| p.revision)
                else {
                    return;
                };
                let machine = kept.lock().unwrap().get(&key);
                let machine = match machine {
                    Ok(machine) => machine,
                    Err(error) => {
                        publish_update_route(&candidate, None);
                        listener.standing(
                            revision,
                            Standing::Refused {
                                why: error.to_string(),
                            },
                        );
                        return;
                    }
                };
                listener.standing(revision, Standing::Connecting);
                let prefer_tailcat = hint
                    .as_ref()
                    .is_some_and(|hint| *hint.tailcat.lock().unwrap() == Some(key));
                let mut failure = None;
                let mut fallback = None;
                let same_tailcat = last_tailcat == machine.tailcat;
                last_tailcat = machine.tailcat.clone();
                for attempt in route_attempts(prefer_tailcat) {
                    let Some(route) = while_foreground(&mut phase, revision, async {
                        if attempt == RouteAttempt::Tailcat
                            && same_tailcat
                            && let Some(route) = candidate.borrow().as_ref()
                            && route.bridge.is_some()
                        {
                            return Ok(Some((route.remote.clone(), route.bridge.clone())));
                        }
                        candidate_route(
                            attempt,
                            &machine,
                            &identity,
                            &kept,
                            multicast.as_ref(),
                            &tailcat,
                        )
                        .await
                    })
                    .await
                    else {
                        publish_update_route(&candidate, None);
                        continue 'reconnect;
                    };
                    let (remote, bridge) = match route {
                        Ok(Some(route)) => route,
                        Ok(None) => continue,
                        Err(error) if !error.passing() => {
                            failure = Some((error, false));
                            break;
                        }
                        Err(error) => {
                            if failure.is_none() {
                                failure = Some((error, false));
                            }
                            continue;
                        }
                    };
                    let via_tailcat = bridge.is_some();
                    let update_route = Arc::new(UpdateRoute {
                        remote: remote.clone(),
                        bridge: bridge.clone(),
                    });
                    let Some(info) =
                        probe_gateway(&candidate, &update_route, &mut phase, revision, link::info)
                            .await
                    else {
                        continue 'reconnect;
                    };
                    let mut live = false;
                    let mut verified = false;
                    let mut published_route = None;
                    let mut published_revision = revision;
                    let error = match info {
                        Ok(info) => {
                            fallback = None;
                            if !notifications_only {
                                publish_update_route(&candidate, Some(update_route.clone()));
                            }
                            let target = Arc::new(SelectedRoute {
                                remote: remote.clone(),
                                generation: format!(
                                    "{}:{}",
                                    info.work.generation, info.terminal.generation
                                ),
                                identity: info,
                                bridge,
                            });
                            link::watch_with_mode(
                                &remote,
                                &target.identity,
                                link::Views {
                                    selection: selected.clone(),
                                    usage: usage_wanted.clone(),
                                    machine_ports: (!notifications_only)
                                        .then(|| machine_ports_wanted.clone()),
                                    session_usage: session_usage_wanted.clone(),
                                    task_usage: (!notifications_only)
                                        .then(|| task_usage_wanted.clone()),
                                    earlier: (!notifications_only).then(|| earlier_wanted.clone()),
                                    issue_pulls: (!notifications_only)
                                        .then(|| issue_pulls_wanted.clone()),
                                    display: (!notifications_only).then(|| phase.clone()),
                                },
                                notifications_only,
                                |shown, revision| {
                                    if revision != published_revision {
                                        live = false;
                                        published_route = None;
                                        published_revision = revision;
                                    }
                                    let Some(shown) = shown else {
                                        let mut state = current.lock().unwrap();
                                        if !state.can_publish(revision) {
                                            return;
                                        }
                                        state.live = None;
                                        state.preview = None;
                                        state.ports = None;
                                        state.notifications = None;
                                        drop(state);
                                        live = false;
                                        published_route = None;
                                        listener.standing(revision, Standing::Connecting);
                                        return;
                                    };
                                    if notifications_only {
                                        let feedback = std::mem::take(&mut shown.new_pull_feedback);
                                        let sessions = shown.notification_sessions();
                                        {
                                            let mut state = current.lock().unwrap();
                                            if state.stopped {
                                                return;
                                            }
                                            state.notifications =
                                                sessions.as_ref().map(|sessions| {
                                                    NotificationWork {
                                                        route: target.clone(),
                                                        sessions:
                                                            sessions
                                                                .iter()
                                                                .filter(|entry| {
                                                                    matches!(
                                                                entry.prompt,
                                                                sessions::Prompt::Question { .. }
                                                            )
                                                                })
                                                                .cloned()
                                                                .collect(),
                                                    }
                                                });
                                        }
                                        if let Some(sessions) = sessions {
                                            listener.work(WorkView {
                                                revision,
                                                generation: target.generation.clone(),
                                                work_generation: target
                                                    .identity
                                                    .work
                                                    .generation
                                                    .clone(),
                                                sessions,
                                                projects: Vec::new(),
                                                detail: None,
                                                system_resources: None,
                                                config_revision: 0,
                                                board: None,
                                                machine_ports: Vec::new(),
                                                usage: Vec::new(),
                                                held_starts: Vec::new(),
                                                session_account: None,
                                                review_supported: false,
                                                terminal_console_supported: false,
                                                terminals: None,
                                                console_supported: false,
                                                console_input_supported: false,
                                            });
                                            live = true;
                                        }
                                        if !feedback.is_empty() {
                                            listener.new_pull_feedback(feedback);
                                        }
                                        return;
                                    }
                                    let view_route = published_route.get_or_insert_with(|| {
                                        Arc::new(SelectedRoute {
                                            generation: format!(
                                                "{}:{}",
                                                target.generation,
                                                uuid::Uuid::new_v4()
                                            ),
                                            ..(*target).clone()
                                        })
                                    });
                                    let sessions = shown.entries();
                                    let projects = sessions::bot_projects(
                                        shown.work(),
                                        shown
                                            .picture_version
                                            .unwrap_or(tsumugi_protocol::Version(0)),
                                    );
                                    let held_starts = held::entries(shown.work());
                                    let mut board = shown.take_board();
                                    let terminals;
                                    let history = shown.selected_session().map(|session| {
                                        (session.id.clone(), sessions::command_sight(session))
                                    });
                                    let machine_ports = if shown.machine_ports {
                                        sessions::machine_ports(shown.work())
                                    } else {
                                        vec![]
                                    };
                                    let config_revision = {
                                        let mut state = current.lock().unwrap();
                                        if !state.can_publish(revision) {
                                            return;
                                        }
                                        if state
                                            .live
                                            .as_ref()
                                            .and_then(|live| live.history.as_ref())
                                            != history.as_ref()
                                        {
                                            state.history_revision += 1;
                                        }
                                        if state.live.as_ref().is_none_or(|live| {
                                            live.config.settings != shown.work().config.settings
                                                || live.profile_models
                                                    != shown.work().profile_models
                                        }) {
                                            state.config_revision += 1;
                                        }
                                        let config_revision = state.config_revision;
                                        if let Some(hint) = &hint {
                                            *hint.tailcat.lock().unwrap() =
                                                via_tailcat.then_some(key);
                                        }
                                        state.ports = selected.borrow().as_ref().map(|id| {
                                            (id.clone(), sessions::preview_ports(shown.work(), id))
                                        });
                                        if let Some(p) = state.preview.as_ref()
                                            && ((!state.offers(&p.session, p.forward.remote())
                                                && !machine_offers(
                                                    &machine_ports,
                                                    &p.session,
                                                    p.forward.remote(),
                                                ))
                                                || p.route.generation != view_route.generation)
                                        {
                                            state.preview = None;
                                        }
                                        let mut previous = state.live.take().filter(|work| {
                                            work.route.generation == view_route.generation
                                        });
                                        terminals = shown.take_terminals(
                                            previous.as_ref().map(|work| work.terminals.as_slice()),
                                        );
                                        let live_terminals = match (&terminals, &mut previous) {
                                            (Some(rows), _) => rows.clone(),
                                            (None, Some(work)) => {
                                                std::mem::take(&mut work.terminals)
                                            }
                                            (None, None) => Vec::new(),
                                        };
                                        let live_board = match previous {
                                            Some(work) if board.is_none() => work.board,
                                            _ => board.get_or_insert_with(|| shown.board()).clone(),
                                        };
                                        state.live = Some(LiveWork {
                                            review_supported: shown.review_supported,
                                            route: view_route.clone(),
                                            sessions: sessions.clone(),
                                            projects: projects.clone(),
                                            held_starts: held_starts.clone(),
                                            bot_edit_supported: shown.bot_edit_supported,
                                            slack_supported: shown.slack_supported,
                                            secrets_supported: shown.secrets_supported,
                                            connector_login_supported: shown
                                                .connector_login_supported,
                                            cross_project_read_supported: shown
                                                .cross_project_read_supported,
                                            bot_mcp_supported: shown.bot_mcp_supported,
                                            event_triggers_supported: shown
                                                .event_triggers_supported,
                                            effort_supported: shown.effort_supported,
                                            terminal_console_supported: shown
                                                .terminal_console_supported,
                                            terminals: live_terminals,
                                            console_supported: shown.console_supported,
                                            console_input_supported: shown.console_input_supported,
                                            config: shown.work().config.clone(),
                                            profile_models: shown.work().profile_models.clone(),
                                            board: live_board,
                                            machine_ports: machine_ports.clone(),
                                            history,
                                        });
                                        config_revision
                                    };
                                    verified = true;
                                    listener.work(WorkView {
                                        revision,
                                        generation: view_route.generation.clone(),
                                        work_generation: target.identity.work.generation.clone(),
                                        sessions,
                                        projects,
                                        detail: shown.take_detail().flatten(),
                                        system_resources: usage::system_resources(shown.work()),
                                        config_revision,
                                        board,
                                        machine_ports,
                                        usage: usage::accounts(shown.work()),
                                        held_starts,
                                        session_account: shown
                                            .session_account()
                                            .map(SessionAccount::from),
                                        review_supported: shown.review_supported,
                                        terminal_console_supported: shown
                                            .terminal_console_supported,
                                        terminals,
                                        console_supported: shown.console_supported,
                                        console_input_supported: shown.console_input_supported,
                                    });
                                    if !live {
                                        live = true;
                                        listener.standing(revision, Standing::Live);
                                    }
                                },
                            )
                            .await
                        }
                        Err(error) => error,
                    };
                    {
                        let mut state = current.lock().unwrap();
                        state.live = None;
                        state.preview = None;
                        state.ports = None;
                        state.notifications = None;
                    }
                    let next_phase = *phase.borrow();
                    if !next_phase.foreground || next_phase.revision != revision {
                        publish_update_route(&candidate, None);
                        continue 'reconnect;
                    }
                    if !notifications_only {
                        fallback = update_fallback(fallback, update_route, &error);
                    }
                    if verified || live {
                        listener.standing(revision, Standing::Connecting);
                        backoff = Duration::from_secs(1);
                        failure = Some((error, via_tailcat));
                        break;
                    }
                    let terminal = !error.passing() && error != LinkError::OtherMachine;
                    if terminal
                        || failure
                            .as_ref()
                            .is_none_or(|(error, _): &(LinkError, bool)| error.passing())
                    {
                        failure = Some((error, via_tailcat));
                    }
                    if terminal {
                        break;
                    }
                }
                let (error, via_tailcat) = failure.unwrap_or_else(|| {
                    (
                        LinkError::Lost("No route to the paired machine".into()),
                        false,
                    )
                });
                publish_update_route(&candidate, fallback);
                if !error.passing() {
                    listener.standing(
                        revision,
                        Standing::Refused {
                            why: error.to_string(),
                        },
                    );
                    // An incompatible host may still serve an app update through its gateway.
                    std::future::pending::<()>().await;
                    return;
                }
                let why = if matches!(error, LinkError::Lost(_)) {
                    connection_failure(error.to_string(), via_tailcat)
                } else {
                    error.to_string()
                };
                listener.standing(revision, Standing::Lost { why });
                if while_foreground(&mut phase, revision, tokio::time::sleep(backoff))
                    .await
                    .is_some()
                {
                    backoff = (backoff * 2).min(max_backoff);
                } else {
                    publish_update_route(&candidate, None);
                    backoff = Duration::from_secs(1);
                }
            }
        };
        let task = self.runtime.spawn(async move {
            if let Some(version) = installed_version {
                tokio::join!(
                    work,
                    watch_updates(
                        routes,
                        update_phase,
                        version,
                        |revision, offer| update_listener
                            .update_available(revision, offer.map(Into::into)),
                        async |remote| remote.android_update().await.ok().flatten(),
                    )
                );
            } else {
                work.await;
            }
        });
        Ok(Arc::new(WorkWatch {
            key,
            task: task.abort_handle(),
            display,
            selection,
            usage_shown,
            machine_ports_shown,
            session_usage_shown,
            task_usage_shown,
            earlier_shown,
            issue_pulls_shown,
            update_routes,
            state,
            management: Mutex::default(),
        }))
    }
}

pub(super) async fn probe_gateway(
    candidate: &watch::Sender<Option<Arc<UpdateRoute>>>,
    route: &UpdateRoute,
    phase: &mut watch::Receiver<DisplayPhase>,
    revision: u64,
    info: impl AsyncFnOnce(&Remote) -> Result<RemoteInfo, LinkError>,
) -> Option<Result<RemoteInfo, LinkError>> {
    let result = while_foreground(phase, revision, info(&route.remote)).await;
    if result.is_none() {
        publish_update_route(candidate, None);
    }
    result
}

pub(super) fn update_fallback(
    previous: Option<Arc<UpdateRoute>>,
    route: Arc<UpdateRoute>,
    error: &LinkError,
) -> Option<Arc<UpdateRoute>> {
    match error {
        LinkError::AppTooOld | LinkError::HostTooOld => Some(route),
        LinkError::WorkUnavailable => previous.or(Some(route)),
        LinkError::NotPaired => None,
        LinkError::Lost(_) | LinkError::OtherMachine => previous,
    }
}

pub(super) fn publish_update_route(
    candidate: &watch::Sender<Option<Arc<UpdateRoute>>>,
    next: Option<Arc<UpdateRoute>>,
) {
    // Poll deadlines and the last offer follow the identity of the published Arc.
    let unchanged = match (candidate.borrow().as_ref(), next.as_ref()) {
        (Some(old), Some(new)) => match (&old.bridge, &new.bridge) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => old.remote.address() == new.remote.address(),
            _ => false,
        },
        (None, None) => true,
        _ => false,
    };
    if !unchanged {
        candidate.send_replace(next);
    }
}

pub(super) async fn while_foreground<T>(
    phase: &mut watch::Receiver<DisplayPhase>,
    revision: u64,
    until: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = phase.wait_for(|p| !p.foreground || p.revision != revision) => None,
        result = until => Some(result),
    }
}

pub(super) async fn watch_updates(
    mut routes: watch::Receiver<Option<Arc<UpdateRoute>>>,
    mut phase: watch::Receiver<DisplayPhase>,
    installed_version: u64,
    tell: impl Fn(u64, Option<AndroidUpdate>),
    check: impl AsyncFn(&Remote) -> Option<AndroidUpdate>,
) {
    let mut previous: Option<Weak<UpdateRoute>> = None;
    let mut offered = None;
    let mut next_poll = Instant::now();
    let mut returned_poll = next_poll;
    let mut published_revision = None;
    loop {
        let Ok(revision) = phase.wait_for(|p| p.foreground).await.map(|p| p.revision) else {
            return;
        };
        let route = routes.borrow_and_update().clone();
        let changed_route = match (&previous, &route) {
            (Some(previous), Some(route)) => !std::ptr::eq(previous.as_ptr(), Arc::as_ptr(route)),
            _ => previous.is_some() != route.is_some(),
        };
        if changed_route {
            previous = route.as_ref().map(Arc::downgrade);
            offered = None;
            next_poll = Instant::now();
        }
        if changed_route || published_revision != Some(revision) {
            next_poll = next_poll.min(returned_poll);
            tell(revision, offered);
            published_revision = Some(revision);
        }
        let remote = route.map(|route| route.remote.clone());
        let next = tokio::select! {
            biased;
            changed = phase.changed() => changed,
            changed = routes.changed() => changed,
            () = async {
                let Some(remote) = remote else {
                    return std::future::pending().await;
                };
                tokio::time::sleep_until(next_poll).await;
                // Suspension can cancel a poll after it has dialed.
                next_poll = Instant::now() + UPDATE_INTERVAL;
                returned_poll = Instant::now() + UPDATE_RETURN;
                let offer = check(&remote).await
                    .filter(|offer| u64::from(offer.version_code) > installed_version);
                next_poll = Instant::now() + UPDATE_INTERVAL;
                returned_poll = Instant::now() + UPDATE_RETURN;
                if offer != offered {
                    offered = offer;
                    tell(revision, offered);
                }
            } => Ok(()),
        };
        if next.is_err() {
            return;
        }
    }
}

pub(super) fn machine_offers(rows: &[sessions::MachinePort], session: &str, port: u16) -> bool {
    rows.iter()
        .any(|p| p.previewable && p.session_id == session && p.number == port)
}
struct Preview {
    session: String,
    forward: tsumugi_net::PortForward,
    route: Arc<SelectedRoute>,
}
impl WatchState {
    fn offers(&self, session: &str, port: u16) -> bool {
        self.ports
            .as_ref()
            .is_some_and(|(id, ports)| id == session && ports.iter().any(|p| p.number == port))
    }
}
#[uniffi::export]
impl WorkWatch {
    pub fn previewing(&self) -> Option<u16> {
        self.state
            .lock()
            .unwrap()
            .preview
            .as_ref()
            .map(|p| p.forward.remote())
    }
    pub fn stop_preview(&self) {
        self.state.lock().unwrap().preview = None;
    }
}
#[uniffi::export]
impl Phone {
    pub fn preview(
        &self,
        watch: Arc<WorkWatch>,
        generation: String,
        session: String,
        port: u16,
    ) -> Result<String, PhoneError> {
        let mut state = watch.state.lock().unwrap();
        let route = state
            .live
            .as_ref()
            .filter(|l| l.route.generation == generation)
            .ok_or_else(|| failed("The connection changed"))?
            .route
            .clone();
        let selected =
            state.offers(&session, port) && watch.selection.borrow().as_deref() == Some(&session);
        let listed = *watch.machine_ports_shown.borrow()
            && state
                .live
                .as_ref()
                .is_some_and(|l| machine_offers(&l.machine_ports, &session, port));
        if !selected && !listed {
            return Err(failed("The server is no longer listed"));
        }
        let _guard = self.runtime.enter();
        let forward = route
            .remote
            .forward_port(port)
            .map_err(|_| failed("Could not open the local preview port"))?;
        let url = format!("http://127.0.0.1:{}", forward.local());
        state.preview = Some(Preview {
            session,
            forward,
            route,
        });
        Ok(url)
    }
}
