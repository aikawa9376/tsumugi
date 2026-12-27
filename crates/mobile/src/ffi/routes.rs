use super::*;

pub(super) fn is_tailcat(address: &str) -> bool {
    address.starts_with("tc")
        && address.len() > 64
        && address
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub(super) fn connection_failure(why: String, via_tailcat: bool) -> String {
    if via_tailcat {
        "Cannot reach the work machine through Tailcat".into()
    } else {
        why
    }
}

/// Say a failure through the Tailcat bridge as the failure to reach the work
/// machine it is, not as the bridge's own address.
pub(super) fn mark_bridge(outcome: &mut Outcome, route: &SelectedRoute) {
    if route.bridge.is_some() {
        match outcome {
            Outcome::NotSent { why } | Outcome::Unknown { why } if why.contains("127.0.0.1:") => {
                *why = connection_failure(std::mem::take(why), true);
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
pub(super) struct SelectedRoute {
    pub(super) remote: Remote,
    pub(super) identity: RemoteInfo,
    pub(super) generation: String,
    pub(super) bridge: Option<Arc<Route>>,
}

impl SelectedRoute {
    pub(super) fn host_generation(&self) -> String {
        format!(
            "{}:{}",
            self.identity.work.generation, self.identity.terminal.generation
        )
    }
}

/// Route preference held by the display for one selection and default network.
#[derive(Default, uniffi::Object)]
pub struct DisplayRoute {
    pub(super) tailcat: Mutex<Option<Fingerprint>>,
}

#[uniffi::export]
impl DisplayRoute {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RouteAttempt {
    Saved,
    Discovery,
    Tailcat,
}

pub(super) fn route_attempts(prefer_tailcat: bool) -> [RouteAttempt; 3] {
    use RouteAttempt::{Discovery, Saved, Tailcat};
    if prefer_tailcat {
        [Tailcat, Saved, Discovery]
    } else {
        [Saved, Discovery, Tailcat]
    }
}

pub(super) struct UpdateRoute {
    pub(super) remote: Remote,
    pub(super) bridge: Option<Arc<Route>>,
}

fn choice_route(
    route: &Arc<SelectedRoute>,
    sessions: &[SessionEntry],
    choice: &OutgoingChoice,
) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
    if route.generation != choice.generation {
        return None;
    }
    let questions = sessions
        .iter()
        .find_map(|entry| entry.asking(&choice.session, &choice.agent, choice.wait))?;
    Some((route.clone(), questions.to_vec()))
}

impl NotificationWork {
    pub(super) fn route_for_choice(
        &self,
        choice: &OutgoingChoice,
    ) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
        choice_route(&self.route, &self.sessions, choice)
    }
}

/// The route `choice` of a held start is answered by, with its questions,
/// while they are the ones chosen from.
pub(super) fn held_route(
    route: &Arc<SelectedRoute>,
    held_starts: &[HeldStartEntry],
    choice: &OutgoingChoice,
) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
    if route.generation != choice.generation {
        return None;
    }
    let held = held_starts
        .iter()
        .find(|held| held.id == choice.session && held.wait == choice.wait)?;
    Some((route.clone(), held.questions.clone()))
}

pub(super) struct Route {
    bridge: Arc<dyn Tailcat>,
    port: u16,
}
impl Route {
    pub(super) fn new(bridge: Arc<dyn Tailcat>, address: &str) -> Option<Arc<Self>> {
        let port = bridge.start(address.to_string());
        (port != 0).then(|| Arc::new(Self { bridge, port }))
    }
    pub(super) fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        self.bridge.stop(self.port);
    }
}

impl WorkWatch {
    pub(super) fn pull_feedback_route(&self, generation: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.pull_feedback.is_some())
            .then(|| live.route.clone())
    }

    pub(super) fn review_route(
        &self,
        generation: &str,
        session: &str,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.review_supported
            && live.route.generation == generation
            && self.selection.borrow().as_deref() == Some(session)
            && live.sessions.iter().any(|entry| entry.session == session))
        .then(|| live.route.clone())
    }

    pub(super) fn history_route(
        &self,
        generation: &str,
        session: &str,
    ) -> Option<(Arc<SelectedRoute>, u64, CommandsSight)> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        let (shown, context) = live.history.as_ref()?;
        (live.route.generation == generation
            && shown == session
            && self.selection.borrow().as_deref() == Some(session))
        .then(|| (live.route.clone(), state.history_revision, context.clone()))
    }

    pub(super) fn live_route(&self, generation: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation).then(|| live.route.clone())
    }

    /// The route of the connection `generation`, of a full watch or of one
    /// of the session states.
    pub(super) fn any_route(&self, generation: &str) -> Option<Arc<SelectedRoute>> {
        self.live_route(generation).or_else(|| {
            let state = self.state.lock().unwrap();
            let notifications = state.notifications.as_ref()?;
            (notifications.route.generation == generation).then(|| notifications.route.clone())
        })
    }

    pub(super) fn is_route(&self, generation: &str, route: &Arc<SelectedRoute>) -> bool {
        self.any_route(generation)
            .is_some_and(|live| Arc::ptr_eq(&live, route))
    }

    pub(super) fn route_for_issue(
        &self,
        generation: &str,
        issue: &NewIssue,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.takes(&issue.target))
            .then(|| live.route.clone())
    }

    pub(super) fn route_for_edit(&self, generation: &str, id: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.open_issue(id).is_some())
            .then(|| live.route.clone())
    }

    pub(super) fn route_for_reply_dismiss(
        &self,
        generation: &str,
        session: &str,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation
            && live
                .board
                .overview
                .needs_you
                .iter()
                .any(|need| need.session == session && need.can_dismiss_reply))
        .then(|| live.route.clone())
    }

    pub(super) fn route_for_hide(&self, generation: &str, id: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.takeable_off(id).is_some())
            .then(|| live.route.clone())
    }

    pub(super) fn route_for_order(&self, generation: &str, id: &str) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.orderable(id).is_some())
            .then(|| live.route.clone())
    }

    pub(super) fn route_for_move(
        &self,
        generation: &str,
        id: &str,
        to: crate::issues::IssueMove,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && live.board.movable(id, to).is_some())
            .then(|| live.route.clone())
    }

    pub(super) fn secret_route(
        &self,
        generation: &str,
        project: &str,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation
            && live.secrets_supported
            && live
                .board
                .overview
                .projects
                .iter()
                .chain(&live.board.overview.archived_projects)
                .any(|p| p.id == project))
        .then(|| live.route.clone())
    }

    pub(super) fn supports_slack(&self, generation: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .live
            .as_ref()
            .is_some_and(|live| live.route.generation == generation && live.slack_supported)
    }

    pub(super) fn route_for_bot(
        &self,
        generation: &str,
        project: &str,
        bot: &str,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        let live = state.live.as_ref()?;
        (live.route.generation == generation && sessions::has_bot(&live.projects, project, bot))
            .then(|| live.route.clone())
    }

    pub(super) fn supports_bot_mcp(&self, generation: &str) -> bool {
        let state = self.state.lock().unwrap();
        state
            .live
            .as_ref()
            .is_some_and(|live| live.route.generation == generation && live.bot_mcp_supported)
    }

    /// The route a sign-in to a connector of the bot goes by: the bot and the
    /// connection as shown, and a work host that takes the asks.
    pub(super) fn route_for_connector_login(
        &self,
        generation: &str,
        target: &BotAddress,
    ) -> Result<Arc<SelectedRoute>, String> {
        let supported = {
            let state = self.state.lock().unwrap();
            state
                .live
                .as_ref()
                .is_some_and(|live| live.connector_login_supported)
        };
        let route = self
            .route_for_bot(generation, &target.project, &target.bot)
            .ok_or(connector_login::CHANGED)?;
        if !supported {
            return Err(connector_login::TOO_OLD.into());
        }
        Ok(route)
    }

    /// The route the question `session` waits on is answered by, with the
    /// questions the session asks.
    pub(super) fn route_for_choice(
        &self,
        choice: &OutgoingChoice,
        notification: bool,
    ) -> Option<(Arc<SelectedRoute>, Vec<PendingQuestion>)> {
        let state = self.state.lock().unwrap();
        if notification {
            return state.notifications.as_ref()?.route_for_choice(choice);
        }
        // A held start is answered where it is listed, with no session open.
        if HeldStart::is_id(&choice.session) {
            let live = state.live.as_ref()?;
            return held_route(&live.route, &live.held_starts, choice);
        }
        if self.selection.borrow().as_deref() != Some(&choice.session) {
            return None;
        }
        let live = state.live.as_ref()?;
        choice_route(&live.route, &live.sessions, choice)
    }

    /// The route the permission request `request` of `session` is answered
    /// by, while the session still shows it for `wait`.
    pub(super) fn route_for_permission(
        &self,
        generation: &str,
        session: &str,
        agent: &str,
        wait: u64,
        request: u64,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        if self.selection.borrow().as_deref() != Some(session) {
            return None;
        }
        let live = state.live.as_ref()?;
        if live.route.generation != generation {
            return None;
        }
        live.sessions
            .iter()
            .find_map(|entry| entry.permitting(session, agent, wait))
            .filter(|shown| shown.request == request)
            .map(|_| live.route.clone())
    }

    pub(super) fn route_for(
        &self,
        generation: &str,
        session: &str,
        agent: &str,
        wait: Option<u64>,
    ) -> Option<Arc<SelectedRoute>> {
        let state = self.state.lock().unwrap();
        if self.selection.borrow().as_deref() != Some(session) {
            return None;
        }
        let live = state.live.as_ref()?;
        (live.route.generation == generation
            && live
                .sessions
                .iter()
                .any(|entry| entry.accepts(session, agent, wait)))
        .then(|| live.route.clone())
    }
}

pub(super) async fn candidate_route(
    attempt: RouteAttempt,
    machine: &Machine,
    identity: &Identity,
    kept: &Mutex<Machines>,
    multicast: &dyn Multicast,
    tailcat: &Arc<dyn Tailcat>,
) -> Result<Option<(Remote, Option<Arc<Route>>)>, LinkError> {
    let remote = |address| Remote::new(identity.clone(), machine.key, address);
    match attempt {
        RouteAttempt::Saved => {
            Ok((!machine.address.is_empty()).then(|| (remote(machine.address.clone()), None)))
        }
        RouteAttempt::Discovery => {
            let Some(found) = recover(identity, machine.key, &machine.address, multicast).await?
            else {
                return Ok(None);
            };
            let saved = keep_recovered_address(
                &kept.lock().unwrap(),
                &machine.key,
                &machine.address,
                found.address(),
            )
            .map_err(|error| LinkError::Lost(error.to_string()))?;
            Ok(saved.then_some((found, None)))
        }
        RouteAttempt::Tailcat => Ok(machine
            .tailcat
            .as_deref()
            .and_then(|address| Route::new(tailcat.clone(), address))
            .map(|bridge| (remote(bridge.address()), Some(bridge)))),
    }
}

/// An announcement only supplies locations. Try the pinned gateway at each
/// one before allowing a replacement for the saved address.
async fn recover(
    identity: &Identity,
    key: Fingerprint,
    previous: &str,
    multicast: &dyn Multicast,
) -> Result<Option<Remote>, LinkError> {
    let found = {
        let _receiving = Receiving::start(multicast);
        tsumugi_net::find(key, DISCOVERY_WAIT).await.ok().flatten()
    };
    for address in found.iter().flat_map(addresses) {
        let address = address.to_string();
        if address == previous {
            continue;
        }
        let remote = Remote::new(identity.clone(), key, address);
        match link::info(&remote).await {
            Ok(_) => return Ok(Some(remote)),
            Err(LinkError::NotPaired) => return Err(LinkError::NotPaired),
            Err(_) => {}
        }
    }
    Ok(None)
}

pub(super) fn keep_recovered_address(
    machines: &Machines,
    key: &Fingerprint,
    previous: &str,
    found: &str,
) -> Result<bool, machines::MachinesError> {
    match machines.get(key) {
        Ok(machine) if machine.address == previous => machines.readdress(key, found).map(|_| true),
        Ok(_) | Err(machines::MachinesError::Unknown) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The host part of `address`, a machine's name until the user gives it
/// another.
pub(super) fn host(address: &str) -> &str {
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    host.trim_start_matches('[').trim_end_matches(']')
}
