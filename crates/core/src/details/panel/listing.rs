use super::*;

/// The images of the session shown, in their order, as the lightbox steps
/// through them. A file of an environment not `local` is left out, as no
/// viewer reads it.
pub fn images(details: &Details, work: Option<Work<'_>>, local: bool) -> Vec<Tab> {
    let read = session_read(details, work);
    let empty = Links::default();
    let links = read.and_then(|r| r.links.as_ref()).unwrap_or(&empty);
    let mut shots = shots(&details.shown.drawn, links, read);
    shots.truncate(details.shown.settings.links_kept);
    let session = details.shown.session.as_deref();
    shots
        .iter()
        .filter(|s| local || matches!(s.source, Source::Console { .. }))
        .filter_map(|s| shot_tab(s, &details.shown.environment, session))
        .collect()
}

/// What was read of the shown session.
fn session_read<'a>(details: &Details, work: Option<Work<'a>>) -> Option<&'a SessionRead> {
    let id = details.shown.session.as_ref()?;
    work?.details.sessions.get(id)
}

/// The session shown, as the tree lists it.
pub fn shown_session<'a>(details: &Details, work: Option<&'a WorkSnapshot>) -> Option<&'a Session> {
    let id = details.shown.session.as_ref()?;
    crate::tree::nav::find(work?.tree.tree(), id).map(|(_, s)| s)
}

/// The rows `placed` lists of the session shown, as it is placed: none for a
/// component that lists none, or while no session is shown. One `alone` in
/// its tab never folds.
/// Every row `placed` lists of `group`, unfolded and shown whole.
fn all_rows(
    details: &Details,
    work: Option<Work<'_>>,
    placed: &Placed,
    group: Group,
) -> Vec<Entry> {
    let mut whole = details.clone();
    // Unfolded, whichever way the placement starts.
    if placed_folded(details, group) {
        whole.toggled.insert(group);
    } else {
        whole.toggled.remove(&group);
    }
    whole.opened.insert(group);
    let placed = Placed {
        folded: Some(false),
        ..placed.clone()
    };
    rows_of(&whole, work, &placed, false)
}

/// The ports of every session and running terminal, or of those of the
/// project shown.
pub(super) fn listeners(details: &Details, work: Work<'_>) -> Vec<Entry> {
    let tree = &work.work().tree;
    let checkout = details.shown.checkout_row() && !status(details);
    let project = (!status(details) && !checkout).then(|| details.shown.project(work.work()));
    let of = |belongs: &dyn Fn(&tsumugi_model::project::Project) -> bool| match project {
        Some(shown) => shown.is_some_and(belongs),
        None => true,
    };
    let node = checkout.then(|| checkout_node(details, work)).flatten();
    let sessions = if checkout {
        node.map_or(&[][..], |n| n.sessions.as_slice())
    } else {
        tree.sessions()
    };
    let terminals = if checkout {
        node.map_or(&[][..], |n| n.terminals.as_slice())
    } else {
        tree.terminals()
    };
    let sessions = sessions
        .iter()
        .filter(|s| of(&|p| crate::details::overview::belongs(p, tree, s)))
        .map(crate::details::PortOwner::from);
    let terminals = terminals
        .iter()
        .filter(|t| t.running())
        .filter(|t| of(&|p| crate::details::overview::terminal_belongs(p, tree, t)))
        .map(crate::details::PortOwner::from);
    sessions
        .chain(terminals)
        .flat_map(|owner| {
            let read = work.details.sessions.get(&owner.id);
            read.and_then(|r| r.ports.as_deref())
                .unwrap_or_default()
                .iter()
                .map(move |port| Entry::Listener(port.clone(), owner.clone()))
        })
        .collect()
}

fn rows_of(details: &Details, work: Option<Work<'_>>, placed: &Placed, alone: bool) -> Vec<Entry> {
    let c = placed.component;
    let folded: HashSet<Group> = group_of(c)
        .filter(|g| !alone && is_folded(details, *g))
        .into_iter()
        .collect();
    let opened = &details.opened;
    let d = &details.shown.settings;
    let first = |default: usize| placed.shown.unwrap_or(default).max(1);
    let repository = |spot: Spot| -> Option<View> {
        let worktree = details.shown.worktree.as_ref()?;
        let read = work?.details.repository(worktree, &spot)?;
        Some(View::of(worktree.clone(), read.clone()))
    };
    match c {
        Component::TurnSnapshots => {
            return session_read(details, work)
                .and_then(|read| read.turn_snapshots.as_ref())
                .filter(|read| details.shown.worktree.as_ref() == Some(&read.worktree))
                .filter(|read| !read.snapshots.is_empty())
                .map(|_| Entry::TurnSnapshots)
                .into_iter()
                .collect();
        }
        Component::Changes => {
            let files = match repository(Spot::Files(Rev::WorkingCopy)).map(|v| v.listing) {
                Some(Listing::Files(files)) => files,
                _ => Vec::new(),
            };
            let conflicts = files.iter().filter(|f| f.is_conflicted()).count();
            let rows = files.into_iter().map(Entry::Changed).collect();
            let branch = repository(Spot::Branch).and_then(|v| match v.listing {
                Listing::Branch(branch) => Some(*branch),
                _ => None,
            });
            let mut out = Vec::new();
            if let Some(branch) = &branch {
                out.push(Entry::Branch(BranchCard::of(branch)));
                if let Some(operation) = branch.operation {
                    out.push(Entry::Operation(OperationCard {
                        operation,
                        conflicts,
                    }));
                }
            }
            out.extend(grouped(
                Group::Changed,
                rows,
                &folded,
                opened,
                first(usize::MAX),
            ));
            if let Some(comparison) = branch.as_ref().map(|b| &b.comparison)
                && let Some(since) = &comparison.merge_base
            {
                let committed: Vec<Entry> = comparison
                    .files
                    .iter()
                    .map(|f| Entry::Compared(Compared::new(since.clone(), f.clone())))
                    .collect();
                let shut: HashSet<Group> = (!alone && is_folded(details, Group::Branch))
                    .then_some(Group::Branch)
                    .into_iter()
                    .collect();
                out.extend(grouped(
                    Group::Branch,
                    committed,
                    &shut,
                    opened,
                    first(usize::MAX),
                ));
            }
            return out;
        }
        Component::Log => {
            let rows = match repository(Spot::Log).map(|v| v.listing) {
                Some(Listing::Log(commits)) => commits.into_iter().map(Entry::Commit).collect(),
                _ => Vec::new(),
            };
            return grouped(Group::Log, rows, &folded, opened, first(usize::MAX));
        }
        Component::History => {
            let rows = history(details, work)
                .into_iter()
                .map(Entry::Past)
                .collect();
            return grouped(Group::History, rows, &folded, opened, first(d.links_shown));
        }
        Component::BotSetup
        | Component::BotFiles
        | Component::BotConnectors
        | Component::BotSchedules => {
            let Some(w) = work else { return vec![] };
            let Some(bot) = details.shown.bot(w.work()) else {
                return vec![];
            };
            let group = group_of(c).unwrap();
            let rows = crate::details::overview::bot_rows(
                bot,
                &w.work().tree,
                group,
                &details.shown.environment,
            );
            return grouped(group, rows, &folded, opened, first(d.links_shown));
        }
        Component::ProjectSessions
        | Component::ProjectTasks
        | Component::ProjectRepositories
        | Component::ProjectBots
        | Component::ProjectReports => {
            let Some(w) = work else { return vec![] };
            let Some(project) = details.shown.project(w.work()) else {
                return vec![];
            };
            let group = group_of(c).unwrap();
            let rows = crate::details::overview::project_rows(
                project,
                w.work(),
                group,
                &details.shown.environment,
            );
            return grouped(group, rows, &folded, opened, first(d.links_shown));
        }
        Component::Schedules => {
            let Some((w, session)) = work.zip(details.shown.session.as_deref()) else {
                return vec![];
            };
            let rows = session_schedule_rows(&w.work().tree, session);
            return grouped(
                Group::Schedules,
                rows,
                &folded,
                opened,
                first(d.links_shown),
            );
        }
        Component::Profiles => {
            return vec![Entry::Heading {
                group: Group::Profiles,
                folded: is_folded(details, Group::Profiles),
                count: work.map_or(0, |w| w.work().agents.agents.len()),
            }];
        }
        Component::Running if details.shown.checkout_row() => {
            let rows = work
                .and_then(|w| checkout_node(details, w))
                .map(|n| crate::details::overview::checkout_rows(n, &details.shown.environment))
                .unwrap_or_default();
            return grouped(Group::Running, rows, &folded, opened, first(d.links_shown));
        }
        Component::Ports
            if status(details)
                || details.shown.project.is_some()
                || details.shown.checkout_row() =>
        {
            let rows = work.map(|w| listeners(details, w)).unwrap_or_default();
            return grouped(Group::Ports, rows, &folded, opened, first(d.links_shown));
        }
        Component::Pinned => {
            let project = details
                .shown
                .resource_dir()
                .as_deref()
                .zip(work.map(|w| w.work()))
                .map(|(path, work)| crate::resources::owner(work, path));
            let rows = project
                .zip(work.map(|w| w.work()))
                .map(|(project, work)| {
                    work.tree
                        .resources
                        .iter()
                        .filter(|r| r.project == project)
                        .cloned()
                        .map(Entry::Pinned)
                        .collect()
                })
                .unwrap_or_default();
            return grouped(Group::Pinned, rows, &folded, opened, first(d.links_shown));
        }
        _ => {}
    }
    let Some(shown) = shown_session(details, work.map(|w| w.work())) else {
        return Vec::new();
    };
    let read = session_read(details, work);
    let empty = Links::default();
    let links = read.and_then(|r| r.links.as_ref()).unwrap_or(&empty);
    let ties = || {
        let sessions: Vec<&Session> = work
            .map(|w| w.work().tree.tree().sessions().map(|(_, s)| s).collect())
            .unwrap_or_default();
        related(shown, &sessions, &links.peers)
    };
    let links_of = |group: Group| -> Vec<Entry> {
        let rows: Vec<Link> = links.rows().cloned().collect();
        crate::details::capped(&rows, d.links_kept)
            .into_iter()
            .filter(|l| Group::of(&l.kind) == group)
            .map(Entry::Link)
            .collect()
    };
    match c {
        Component::Timeline => {
            let shown = if opened.contains(&Group::Timeline) {
                usize::MAX
            } else {
                first(usize::MAX)
            };
            let mut below = read
                .and_then(|r| r.rollup.as_ref())
                .map(|rollup| below_entries(rollup, &toggled_nodes(details)))
                .unwrap_or_default();
            say_behind(&mut below, |id| {
                work.is_some_and(|w| {
                    let mut sessions = w.work().tree.tree().sessions();
                    sessions.any(|(_, s)| s.id == id && s.state == tsumugi_model::State::Background)
                })
            });
            let mut entries = timeline_entries(
                &timeline_of(read),
                &toggled_trees(details),
                shown,
                opened.contains(&Group::Timeline),
            );
            let end = entries
                .iter()
                .position(|row| matches!(row, Entry::Completed { .. }))
                .unwrap_or(entries.len());
            entries.splice(end..end, below);
            entries
        }
        Component::Running => {
            let processes = read
                .and_then(|r| r.processes.as_deref())
                .unwrap_or_default();
            running(
                &ties(),
                &links.agents,
                processes,
                &folded,
                opened,
                first(d.links_shown),
            )
        }
        Component::Processes => {
            let rows = read
                .and_then(|r| r.processes.as_deref())
                .unwrap_or_default()
                .iter()
                .cloned()
                .map(Entry::Process)
                .collect();
            grouped(
                Group::Processes,
                rows,
                &folded,
                opened,
                first(d.links_shown),
            )
        }
        Component::Ports => {
            let rows = read
                .and_then(|r| r.ports.as_deref())
                .unwrap_or_default()
                .iter()
                .cloned()
                .map(Entry::Port)
                .collect();
            grouped(Group::Ports, rows, &folded, opened, first(d.links_shown))
        }
        Component::Session | Component::About => about(&details.shown.about, &folded),
        Component::Sessions => {
            let rows = ties().into_iter().map(Entry::Session).collect();
            grouped(Group::Sessions, rows, &folded, opened, first(usize::MAX))
        }
        Component::Messages => {
            let notes = read.and_then(|r| r.notes.as_deref()).unwrap_or_default();
            let rows = notes.iter().cloned().map(Entry::Message).collect();
            grouped(Group::Messages, rows, &folded, opened, first(d.links_shown))
        }
        Component::Subagents => {
            let rows = links.agents.iter().cloned().map(Entry::Agent).collect();
            grouped(Group::Agents, rows, &folded, opened, first(usize::MAX))
        }
        Component::Artifacts | Component::Links | Component::Files => {
            let group = group_of(c).unwrap_or(Group::Files);
            grouped(
                group,
                links_of(group),
                &folded,
                opened,
                first(d.links_shown),
            )
        }
        Component::Prompts => {
            let rows = links
                .prompts
                .iter()
                .cloned()
                .map(|p| Entry::Prompt(crate::details::PromptRow::new(p)))
                .collect();
            grouped(Group::Prompts, rows, &folded, opened, first(d.links_shown))
        }
        Component::Images => {
            let mut shots = shots(&details.shown.drawn, links, read);
            shots.truncate(d.links_kept);
            let rows = shots.into_iter().map(Entry::Image).collect();
            grouped(Group::Images, rows, &folded, opened, first(d.links_shown))
        }
        _ => Vec::new(),
    }
}

/// The components in sight, each with the rows it lists: the shown tab's,
/// then the foot's. A component alone in its tab lists its rows without a
/// heading over them.
pub fn parts(details: &Details, work: Option<Work<'_>>) -> Vec<Part> {
    let mut at = 0;
    let sight = in_sight(details);
    let in_tab = sight.iter().filter(|(_, foot)| !foot).count();
    sight
        .into_iter()
        .enumerate()
        .map(|(place, (placed, foot))| {
            let alone = !foot
                && in_tab == 1
                && !matches!(placed.component, Component::Profiles | Component::Session);
            let mut rows = rows_of(details, work, &placed, alone);
            if alone {
                // The tab's own title names what it lists, but not what the
                // branch committed, which is a list of its own.
                rows.retain(
                    |e| !matches!(e, Entry::Heading { group, .. } if *group != Group::Branch),
                );
            }
            let said = group_of(placed.component)
                .filter(|_| placed.component != Component::Session)
                .map(|group| crate::details::said(group, &all_rows(details, work, &placed, group)));
            let part = Part {
                placed,
                place,
                at,
                rows,
                foot,
                said,
            };
            at += part.rows.len();
            part
        })
        .collect()
}

/// `parts` as they are drawn: in lines, each of a part and those beside it;
/// and the lines in runs, those of the machine's meters next to each other
/// drawn together as one, as are those of the agent's gauges, the rest each
/// on its own.
pub fn runs(parts: Vec<Part>) -> Vec<Vec<Vec<Part>>> {
    let mut lines: Vec<Vec<Part>> = Vec::new();
    for part in parts {
        let joins = part.placed.beside
            && lines
                .last()
                .and_then(|l| l.last())
                .is_some_and(|last| last.foot == part.foot);
        match lines.last_mut() {
            Some(line) if joins => line.push(part),
            _ => lines.push(vec![part]),
        }
    }
    // Whether a line is all meters or all gauges, and where it is.
    let family = |line: &[Part]| {
        let all = |f: fn(Component) -> bool| line.iter().all(|p| f(p.placed.component));
        let kind = if all(|c| c.meter().is_some()) {
            Some(true)
        } else if all(|c| c.gauge().is_some()) {
            Some(false)
        } else {
            None
        };
        kind.map(|k| (k, line.first().is_some_and(|p| p.foot)))
    };
    let mut out: Vec<Vec<Vec<Part>>> = Vec::new();
    for line in lines {
        let joins = family(&line).is_some_and(|f| {
            out.last()
                .and_then(|run| run.last())
                .is_some_and(|last| family(last) == Some(f))
        });
        match out.last_mut() {
            Some(run) if joins => run.push(line),
            _ => out.push(vec![line]),
        }
    }
    out
}

/// The rows the components in sight list, in their order; none while a
/// change of the log or a file it changed is opened, or no component lists
/// any.
pub fn entry_listing(details: &Details, work: Option<Work<'_>>) -> Option<Listing> {
    if details.drill.spot().is_some() {
        return None;
    }
    let entries: Vec<Entry> = parts(details, work)
        .into_iter()
        .flat_map(|p| p.rows)
        .collect();
    (!entries.is_empty()).then_some(Listing::Entries(entries))
}

/// The change the worktree shown is on: what was read of the working copy's
/// files, while it was.
pub fn working_copy(details: &Details, work: Option<Work<'_>>) -> Option<View> {
    working_copy_at(details.shown.worktree.as_deref()?, work)
}

pub(crate) fn working_copy_at(worktree: &Path, work: Option<Work<'_>>) -> Option<View> {
    let spot = Spot::Files(Rev::WorkingCopy);
    let read = work?.details.repository(worktree, &spot)?;
    Some(View::of(worktree.to_path_buf(), read.clone()))
}

/// What was read of the log of the worktree shown, while it was.
pub fn log(details: &Details, work: Option<Work<'_>>) -> Option<View> {
    let worktree = details.shown.worktree.as_ref()?;
    let read = work?.details.repository(worktree, &Spot::Log)?;
    Some(View::of(worktree.clone(), read.clone()))
}

/// The images: what the console `drawn`, and the image files of `links`
/// there are small copies of in `read`, newest first.
pub(super) fn shots(drawn: &[Shot], links: &Links, read: Option<&SessionRead>) -> Vec<Shot> {
    let files = links.images.iter().filter_map(|f| {
        let thumb = read?.thumbs.get(&f.path)?;
        Some(Shot::file(&f.path, f.touch, f.at_ms, thumb.clone()))
    });
    newest_first(drawn.iter().cloned().chain(files).collect())
}

/// What was read of the worktree shown for the row opened: a change's files
/// or a file's diff.
pub fn repository(details: &Details, work: Option<Work<'_>>) -> Option<View> {
    let spot = details.drill.spot()?;
    let worktree = details.shown.worktree.as_ref()?;
    let read = work?.details.repository(worktree, &spot)?;
    Some(View::of(worktree.clone(), read.clone()))
}

/// The list the panel's cursor moves through: the components' rows, or the
/// files of a change opened; none while the panel shows no list.
pub fn list(details: &Details, work: Option<Work<'_>>) -> Option<Listing> {
    if details.drill.spot().is_none() {
        return entry_listing(details, work);
    }
    repository(details, work)
        .map(|v| v.listing)
        .filter(Listing::is_list)
}

/// What the conversation of the session shown says of itself, while it is
/// the conversation it goes on in.
pub fn stats(details: &Details, work: Option<Work<'_>>) -> Option<ConversationStats> {
    let shown = shown_session(details, work.map(|w| w.work()))?;
    current_stats(session_read(details, work)?, &shown.session_id)
}

/// Combine only readings that belong to the session's current conversation.
pub fn current_stats(read: &SessionRead, id: &str) -> Option<ConversationStats> {
    let mut stats = read
        .conversation
        .as_ref()
        .filter(|c| c.id == id)?
        .stats
        .clone();
    if stats.context.is_none() {
        stats.context = read
            .context
            .as_ref()
            .filter(|c| c.conversation == id)
            .map(|c| c.context);
    }
    Some(stats)
}

/// The gauges of the agent's usage: how full the shown conversation's
/// context is, then the account's limits at `now_ms`.
pub fn usage(details: &Details, work: Option<Work<'_>>, now_ms: u64) -> Vec<Gauge> {
    let mut out = match (&details.shown.usage, work) {
        (Some(account), Some(work)) => work
            .details
            .usage
            .get(account)
            .map(|limits| shown_gauges(limits, details.shown.usage_limits, now_ms))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let context = stats(details, work).as_ref().and_then(context_gauge);
    if let Some(gauge) = context {
        out.insert(0, gauge);
    }
    out
}

/// The subagent opened.
pub fn opened_agent(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::subagents::Agent> {
    let call = details.drill.agent()?;
    session_read(details, work)?
        .links
        .as_ref()?
        .agents
        .iter()
        .find(|a| a.call == call)
        .cloned()
}

/// The message opened.
pub fn opened_note(details: &Details, work: Option<Work<'_>>) -> Option<Note> {
    let id = details.drill.message()?;
    session_read(details, work)?
        .notes
        .as_ref()?
        .iter()
        .find(|n| n.id == id)
        .cloned()
}

/// The process opened.
pub fn opened_process(details: &Details, work: Option<Work<'_>>) -> Option<Process> {
    let key = details.drill.process()?;
    session_read(details, work)?
        .processes
        .as_ref()?
        .iter()
        .find(|p| p.key == key)
        .cloned()
}

/// The prompt opened.
pub fn opened_prompt(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::links::Prompt> {
    let turn = details.drill.prompt()?;
    session_read(details, work)?
        .links
        .as_ref()?
        .prompts
        .iter()
        .find(|p| p.turn == turn)
        .cloned()
}

/// The task opened.
pub fn opened_task(details: &Details, work: Option<Work<'_>>) -> Option<TaskDetail> {
    let id = details.drill.task()?;
    detail_in(session_read(details, work), id)
}

pub(super) fn detail_in(read: Option<&SessionRead>, id: &str) -> Option<TaskDetail> {
    if id.starts_with("\0node:") {
        return crate::details::step_detail(&read?.rollup.as_ref()?.nodes, "", id);
    }
    task_detail(&timeline_of(read), id)
}

/// The conversations the agents kept in the worktree shown, as the host
/// listed them for it, each with the session of the environment that holds
/// it; none while they are not listed.
fn history(details: &Details, work: Option<Work<'_>>) -> Vec<PastRow> {
    let Some((sight, work)) = history_sight(details).zip(work) else {
        return Vec::new();
    };
    let sessions = work.tree.sessions();
    work.past
        .of(&sight)
        .unwrap_or_default()
        .iter()
        .map(|p| {
            let held = sessions
                .iter()
                .find(|s| s.agent == p.agent && s.session_id == p.id)
                .map(|s| s.id.clone());
            PastRow::new(p.clone(), held)
        })
        .collect()
}

fn checkout_node<'a>(details: &Details, work: Work<'a>) -> Option<&'a tsumugi_model::WorktreeNode> {
    let path = details.shown.worktree.as_ref()?;
    work.work()
        .tree
        .tree()
        .worktrees()
        .find(|n| &n.worktree.path == path)
}

/// The checkout shown when there is no session to describe.
pub fn worktree_facts(details: &Details, work: Option<Work<'_>>, home: Option<&Path>) -> Vec<Fact> {
    let Some(path) = details.shown.worktree.as_deref() else {
        return vec![];
    };
    let workspace = work.and_then(|w| w.work().tree.tree().workspace_of(path));
    let mut facts = Vec::new();
    if let Some(ws) = workspace {
        facts.push(Fact::plain("Repository", ws.name.clone()));
    }
    facts.push(Fact::plain(
        "Folder",
        crate::details::directory_drawn(path, home),
    ));
    if let Some(branch) = branch(details, work) {
        let card = BranchCard::of(&branch);
        facts.push(Fact::plain("Branch", card.head));
        if let Some(base) = card.base {
            facts.push(Fact::plain("Base", base));
        }
        if let Some(note) = card.note {
            facts.push(Fact::plain("Comparison", note));
        } else {
            facts.push(Fact::plain(
                "Ahead / behind",
                format!("{} / {}", card.ahead, card.behind),
            ));
        }
    } else if let Some(name) = work
        .and_then(|w| checkout_node(details, w))
        .and_then(|n| n.worktree.branch.clone())
    {
        facts.push(Fact::plain("Branch", name));
    }
    if let Some(Listing::Files(files)) = working_copy(details, work).map(|v| v.listing) {
        facts.push(Fact::plain("Uncommitted", files.len().to_string()));
    }
    facts
}

pub fn gauges_for(component: Component, gauges: &[Gauge]) -> impl Iterator<Item = &Gauge> {
    let kind = component.gauge();
    gauges.iter().filter(move |g| Some(g.kind) == kind)
}
