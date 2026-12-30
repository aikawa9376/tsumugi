use super::*;

/// Which conversations the host lists for the panel: those kept in the
/// worktree shown, while History is in sight of what a window shows.
pub(crate) fn history_sight(details: &Details) -> Option<tsumugi_protocol::PastSight> {
    let shown = &details.shown;
    (shown.open
        && matches!(shown.subject(), Subject::Session | Subject::Bot)
        && shows(details, Component::History))
    .then(|| tsumugi_protocol::PastSight {
        dir: shown.worktree.clone(),
    })
    .filter(|s| s.dir.is_some())
}

/// The root of the repository whose pull requests the host keeps read for
/// **github**, while it is in sight of what a window shows.
pub fn pulls_wanted(details: &Details, work: Option<&WorkSnapshot>) -> Option<PathBuf> {
    let shown = details.shown.open
        && details.shown.subject() == Subject::Session
        && in_sight(details)
            .iter()
            .any(|(p, _)| p.component.is_github() || p.component == Component::Readiness);
    let worktree = details.shown.worktree.as_ref().filter(|_| shown)?;
    let workspace = crate::tree::listed(work).workspace_of(worktree)?;
    workspace.git.then(|| workspace.root.clone())
}

/// The pull request open for the branch the worktree shown has checked out,
/// as last read: the root of its repository and its number.
pub fn branch_pull(details: &Details, work: Option<&WorkSnapshot>) -> Option<(PathBuf, u64)> {
    pull_at(details.shown.worktree.as_deref()?, work)
}

pub(crate) fn pull_at(worktree: &Path, work: Option<&WorkSnapshot>) -> Option<(PathBuf, u64)> {
    let workspace = crate::tree::listed(work).workspace_of(worktree)?;
    let branch = workspace
        .worktrees
        .iter()
        .find(|w| w.worktree.path == worktree)?
        .worktree
        .branch
        .as_ref()?;
    let pulls = crate::tree::github(work, &workspace.root)?
        .read(tsumugi_model::github::Listing::Pulls)?
        .as_ref()
        .ok()?;
    pulls
        .iter()
        .find(|i| i.pull.as_ref().is_some_and(|p| &p.head == branch))
        .map(|i| (workspace.root.clone(), i.number))
}

/// The machine's meters the components in sight show, together; none while
/// none shows the machine.
pub fn meters(details: &Details) -> Option<UsageSettings> {
    in_sight(details)
        .iter()
        .filter_map(|(p, _)| p.component.meter())
        .reduce(|a, b| a.or(b))
}

/// Whether the components in sight list the environment's profiles, with
/// the usage of every login they keep.
pub fn lists_profiles(details: &Details) -> bool {
    details.shown.open && shows(details, Component::Profiles)
}

/// What the host keeps read for the panel: the shown session's conversation,
/// and, for the components in sight, its links, messages and processes, the
/// spots of the worktree shown and the account's usage.
pub(crate) fn sight(details: &Details) -> Sight {
    let shown = &details.shown;
    let of_window = shown.subject() == Subject::Session;
    let has = |c| of_window && shows(details, c);
    let reads_entries = [
        Component::Prompts,
        Component::Running,
        Component::Processes,
        Component::Ports,
        Component::Sessions,
        Component::Messages,
        Component::Subagents,
        Component::Artifacts,
        Component::Images,
        Component::Links,
        Component::Files,
    ]
    .into_iter()
    .any(has);
    let mut spots = Vec::new();
    let readiness = has(Component::Readiness);
    if has(Component::Change) || has(Component::Changes) || readiness {
        spots.push(Spot::Files(Rev::WorkingCopy));
    }
    // The head says what Git has not finished and the base it compares with.
    if has(Component::Changes) || has(Component::Session) || readiness {
        spots.push(Spot::Branch);
    }
    if has(Component::Log) {
        spots.push(Spot::Log);
    }
    if let Some(spot) = details.drill.spot().filter(|s| !spots.contains(s)) {
        spots.push(spot);
    }
    let repositories = match &shown.worktree {
        Some(worktree) if of_window => spots
            .into_iter()
            .map(|spot| RepositorySight {
                worktree: worktree.clone(),
                spot,
            })
            .collect(),
        _ => Vec::new(),
    };
    Sight {
        session: shown.session.clone(),
        past: history_sight(details),
        details: shown.open,
        host_processes: shown.open && shows(details, Component::HostProcesses),
        all_ports: shown.open
            && (status(details) || shown.project.is_some() || shown.checkout_row())
            && shows(details, Component::Ports),
        // A picture drawn in its console opens the file it was made from.
        overview: (reads_entries && !status(details)) || !shown.drawn.is_empty(),
        turn_snapshots: shown.open && shown.session.is_some() && has(Component::TurnSnapshots),
        repositories,
        usage: shown.usage.clone().filter(|_| {
            Component::ALL.iter().any(|c| {
                c.gauge().is_some_and(|g| match g {
                    crate::details::GaugeKind::Context => false,
                    crate::details::GaugeKind::Session => shown.usage_limits.session,
                    crate::details::GaugeKind::Week => shown.usage_limits.week,
                    crate::details::GaugeKind::Other => shown.usage_limits.models,
                }) && has(*c)
            })
        }),
        ..Default::default()
    }
}

/// Take in what was read again for the spot shown.
pub(crate) fn refresh(details: &mut Details, work: Option<Work<'_>>) {
    let now = work.map(|w| (w.seq, details.drill.spot()));
    if now.is_none() || details.refreshed == now {
        return;
    }
    details.refreshed = now;
    if let Some(v) = repository(details, work) {
        details.drill.refreshed(&v.listing);
    }
}

/// A subagent, process or task opened that the entries no longer list is
/// gone back from.
pub(crate) fn forget_gone(details: &mut Details, work: Option<&DetailsWork>) {
    let read = details
        .shown
        .session
        .as_ref()
        .and_then(|id| work?.sessions.get(id));
    let gone = details.drill.agent().is_some_and(|call| {
        !read
            .and_then(|r| r.links.as_ref())
            .is_some_and(|l| l.agents.iter().any(|a| a.call == call))
    }) || details.drill.process().is_some_and(|key| {
        !read
            .and_then(|r| r.processes.as_ref())
            .is_some_and(|rows| rows.iter().any(|p| p.key == key))
    }) || details
        .drill
        .task()
        .is_some_and(|id| detail_in(read, id).is_none());
    if gone {
        details.drill.back();
    }
}
