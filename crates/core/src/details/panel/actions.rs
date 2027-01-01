use super::*;

/// Back out to the list the shown row was opened from.
pub(crate) fn back(details: &mut Details) -> Vec<Effect> {
    details.drill.back();
    Vec::new()
}

/// Entry `at` selected, as its menu is opened on it.
pub(crate) fn select(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    if let Some(l) = list(details, work) {
        details.drill.select(&l, at);
    }
    Vec::new()
}

/// A row of a commit's files clicked: it opens as `Enter` on it would.
pub(crate) fn open_row(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    if let Some(v) = repository(details, work) {
        details.drill.open_at(&v.listing, at);
    }
    Vec::new()
}

/// An entry clicked: it is selected and does what `Enter` on it would, save
/// that a heading folds or unfolds its group where it is.
pub(crate) fn click(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    let Some(l) = entry_listing(details, work) else {
        return Vec::new();
    };
    details.drill.select(&l, at);
    let Listing::Entries(entries) = &l else {
        return Vec::new();
    };
    match entries.get(at) {
        Some(Entry::Heading { group, folded, .. }) => {
            fold(details, *group, !folded);
            Vec::new()
        }
        Some(Entry::Tree(card)) => {
            fold_tree(details, card, !card.folded);
            Vec::new()
        }
        // A click on a node's card folds or unfolds it; its title opens its
        // session ([`jump_to`]).
        Some(Entry::Below(Below::Node(card))) => {
            fold_below(details, work, card, !card.folded);
            Vec::new()
        }
        Some(Entry::Below(Below::Step(_))) => {
            details.drill.open(&l);
            Vec::new()
        }
        Some(Entry::Below(_)) => Vec::new(),
        Some(entry) => opened(details, &l, entry, Opening::Existing),
        None => Vec::new(),
    }
}

/// The title of a node of the rollup clicked: it is selected and its session
/// shown, as any session is.
pub(crate) fn jump_to(details: &mut Details, work: Option<Work<'_>>, at: usize) -> Vec<Effect> {
    let Some(l) = entry_listing(details, work) else {
        return Vec::new();
    };
    details.drill.select(&l, at);
    match &l {
        Listing::Entries(entries) => match entries.get(at) {
            Some(Entry::Below(Below::Node(card))) => jump(details, card),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// `key` pressed on the panel: the cursor moves through a list shown and
/// scrolls anything else.
pub(crate) fn press(details: &mut Details, work: Option<Work<'_>>, key: Key) -> Vec<Effect> {
    if matches!(
        key,
        Key::Stage
            | Key::StageAll
            | Key::Discard
            | Key::Commit
            | Key::Amend
            | Key::Pull
            | Key::Push
            | Key::ForcePush
            | Key::CreatePull
            | Key::DraftPull
            | Key::GenerateCommit
            | Key::FixCommit
            | Key::Abort
            | Key::Resume
            | Key::Base
            | Key::Resolve
            | Key::Neovim
            | Key::OpenDiff
    ) {
        return staged(details, work, key);
    }
    let shown = list(details, work);
    match (key, &shown) {
        // A row opened from the entries shows no list: the keys scroll,
        // and those that fold go back to the entries.
        (_, Some(Listing::Entries(_))) if details.drill.shows_row() => match key {
            Key::Fold => {
                details.drill.back();
                Vec::new()
            }
            _ => scrolled(key),
        },
        (_, Some(l @ Listing::Entries(entries))) => {
            let chosen = details.drill.selected(l).map(|at| &entries[at]);
            pressed_on_entries(details, work, l, chosen, key)
        }
        (Key::Fold, _) => {
            details.drill.back();
            Vec::new()
        }
        (Key::Open | Key::OpenIn(Opening::Existing), Some(l)) => {
            details.drill.open(l);
            Vec::new()
        }
        (_, Some(l)) => moved(details, l, key),
        (_, None) => scrolled(key),
    }
}

/// The cursor moved through `l` as `key` moves it; the other keys do
/// nothing.
fn moved(details: &mut Details, l: &Listing, key: Key) -> Vec<Effect> {
    match key {
        Key::Down => details.drill.step(l, 1),
        Key::Up => details.drill.step(l, -1),
        Key::First => details.drill.first(l),
        Key::Last => details.drill.last(l),
        Key::Open | Key::OpenIn(_) | Key::Fold | Key::Copy | Key::Reveal => {}
        Key::Stage
        | Key::StageAll
        | Key::Discard
        | Key::Commit
        | Key::Amend
        | Key::Pull
        | Key::Push
        | Key::ForcePush
        | Key::CreatePull
        | Key::DraftPull
        | Key::GenerateCommit
        | Key::FixCommit
        | Key::Abort
        | Key::Resume
        | Key::Base
        | Key::Resolve
        | Key::Neovim
        | Key::OpenDiff
        | Key::LogCopyHash
        | Key::LogOpenRemote
        | Key::LogExplain
        | Key::LogBranch
        | Key::LogWorktree
        | Key::LogCherryPick
        | Key::LogRevert => {}
    }
    Vec::new()
}

fn scrolled(key: Key) -> Vec<Effect> {
    let scroll = match key {
        Key::Down => Scroll::Down,
        Key::Up => Scroll::Up,
        Key::First => Scroll::Top,
        Key::Last => Scroll::Bottom,
        _ => return Vec::new(),
    };
    vec![Effect::ScrollDetails(scroll)]
}

fn pressed_on_entries(
    details: &mut Details,
    work: Option<Work<'_>>,
    l: &Listing,
    chosen: Option<&Entry>,
    key: Key,
) -> Vec<Effect> {
    // A heading folds and unfolds as a workspace's row does; a row folds the
    // group it is listed under.
    if let Some(effects) = pressed_on_timeline(details, work, l, chosen, key) {
        return effects;
    }
    let folds = match (chosen, key) {
        (
            Some(Entry::Heading { group, folded, .. }),
            Key::Open | Key::OpenIn(Opening::Existing),
        ) => Some((*group, !folded)),
        (Some(_), Key::Fold) => details
            .drill
            .selected(l)
            .and_then(|at| l.group_at(at))
            .map(|group| (group, true)),
        _ => None,
    };
    let how = match key {
        Key::Open => Some(Use::Open(Opening::Existing)),
        Key::OpenIn(how) => Some(Use::Open(how)),
        Key::Copy => Some(Use::Copy),
        Key::Reveal => Some(Use::Reveal),
        _ => None,
    };
    match (folds, how, chosen) {
        (Some((group, shut)), ..) => {
            fold(details, group, shut);
            if let Some(now) = entry_listing(details, work)
                && let Some(at) = now.heading(group)
            {
                details.drill.select(&now, at);
            }
            Vec::new()
        }
        (None, Some(Use::Open(how)), Some(entry)) => opened(details, l, entry, how),
        (None, Some(how), Some(entry)) => used(details, entry, how),
        (None, Some(_), None) => Vec::new(),
        _ => moved(details, l, key),
    }
}

/// The entry the cursor is on, when a list of entries is shown.
pub fn chosen(details: &Details, work: Option<Work<'_>>) -> Option<Entry> {
    let listing = entry_listing(details, work)?;
    let at = details.drill.selected(&listing)?;
    match listing {
        Listing::Entries(entries) => entries.into_iter().nth(at),
        _ => None,
    }
}

/// `entry` of `l` opened: the row for a group's rest shows the group whole,
/// a subagent, message, process, task, file changed or change of the log
/// opens to a level of its own, and any other row is used.
fn opened(details: &mut Details, l: &Listing, entry: &Entry, how: Opening) -> Vec<Effect> {
    let in_place = how == Opening::Existing;
    match entry {
        Entry::Image(_) | Entry::Pinned(_) => used(details, entry, Use::Open(how)),
        _ if !in_place => Vec::new(),
        Entry::TurnSnapshots => vec![Effect::FocusTurnSnapshots],
        Entry::More { group, .. } => {
            details.opened.insert(*group);
            Vec::new()
        }
        Entry::Agent(_)
        | Entry::Message(_)
        | Entry::Process(_)
        | Entry::Below(Below::Step(_))
        | Entry::Task(_)
        | Entry::Changed(_)
        | Entry::Compared(_)
        | Entry::Commit(_)
        | Entry::Prompt(_) => {
            details.drill.open(l);
            Vec::new()
        }
        Entry::Completed { open, .. } => {
            if let Some(session) = details.shown.session.clone() {
                let key = (session, crate::details::COMPLETED.to_owned());
                if *open {
                    details.trees.remove(&key);
                } else {
                    details.trees.insert(key);
                }
            }
            Vec::new()
        }
        Entry::Tree(card) => {
            fold_tree(details, card, !card.folded);
            Vec::new()
        }
        entry => used(details, entry, Use::Open(how)),
    }
}

/// Keys on the timeline's rows: a tree's card folds and unfolds as a
/// heading does, and the keys that fold fold the tree a task is in; a node of
/// the rollup opens its session, or folds and unfolds when it has none, and
/// the keys that fold fold it, or unfold it when it is folded; none for the
/// keys that do as they do on any row.
fn pressed_on_timeline(
    details: &mut Details,
    work: Option<Work<'_>>,
    l: &Listing,
    chosen: Option<&Entry>,
    key: Key,
) -> Option<Vec<Effect>> {
    let Listing::Entries(entries) = l else {
        return None;
    };
    let at = details.drill.selected(l)?;
    if let Entry::Below(below) = chosen? {
        return pressed_below(details, work, entries, below, key);
    }
    let (card, shut) = match (chosen?, key) {
        (Entry::Tree(card), Key::Open | Key::OpenIn(Opening::Existing)) => {
            (card.clone(), !card.folded)
        }
        (Entry::Tree(_) | Entry::Task(_), Key::Fold) => (tree_at(entries, at)?.clone(), true),
        _ => return None,
    };
    fold_tree(details, &card, shut);
    details.drill.aim(&card.key);
    if let Some(now) = entry_listing(details, work) {
        details.drill.refreshed(&now);
    }
    Some(Vec::new())
}

/// Keys on a row of the rollup, none for those that do as they do on any row.
fn pressed_below(
    details: &mut Details,
    work: Option<Work<'_>>,
    entries: &[Entry],
    below: &Below,
    key: Key,
) -> Option<Vec<Effect>> {
    match (below, key) {
        (Below::Node(card), Key::Open | Key::OpenIn(Opening::Existing)) => {
            if card.session.is_some() || card.ended().is_some() {
                return Some(jump(details, card));
            }
            fold_below(details, work, card, !card.folded);
            Some(Vec::new())
        }
        (Below::Node(card), Key::Fold) => {
            fold_below(details, work, card, !card.folded);
            Some(Vec::new())
        }
        (
            Below::Step(StepLine { owner, .. })
            | Below::Cut(CutLine {
                owner: Some(owner), ..
            }),
            Key::Fold,
        ) => {
            let card = node_by_key(entries, owner)?.clone();
            fold_below(details, work, &card, true);
            Some(Vec::new())
        }
        (Below::Node(_), Key::OpenIn(_)) => Some(Vec::new()),
        _ => None,
    }
}

/// The session of `card` shown, as any session is opened.
fn jump(details: &Details, card: &NodeCard) -> Vec<Effect> {
    match &card.session {
        Some(id) => vec![Effect::ShowSession(
            details.shown.environment.clone(),
            id.clone(),
        )],
        None => match card.ended() {
            Some(code) => vec![Effect::ShowEnded(details.shown.environment.clone(), code)],
            None => Vec::new(),
        },
    }
}

/// The node `card` folded, when `shut`, or unfolded, the cursor staying on it.
fn fold_below(details: &mut Details, work: Option<Work<'_>>, card: &NodeCard, shut: bool) {
    if !card.expandable {
        return;
    }
    let Some(session) = details.shown.session.clone() else {
        return;
    };
    let key = (session, card.key.clone());
    // A node starts folded unless it is active, and the set keeps what the
    // user turned against that.
    if shut != card.open {
        details.nodes.remove(&key);
    } else {
        details.nodes.insert(key);
    }
    details.drill.aim(&card.key);
    if let Some(now) = entry_listing(details, work) {
        details.drill.refreshed(&now);
    }
}

/// The nodes of the rollup of the session shown the user folded or unfolded.
pub(super) fn toggled_nodes(details: &Details) -> HashSet<String> {
    let session = details.shown.session.as_deref();
    details
        .nodes
        .iter()
        .filter(|(s, _)| Some(s.as_str()) == session)
        .map(|(_, node)| node.clone())
        .collect()
}

/// The tree of `card` folded, when `shut`, or unfolded.
fn fold_tree(details: &mut Details, card: &TreeCard, shut: bool) {
    let Some(session) = details.shown.session.clone() else {
        return;
    };
    let key = (session, card.id.clone());
    if shut != card.open {
        details.trees.remove(&key);
    } else {
        details.trees.insert(key);
    }
}

/// What the agent of a session recorded, replayed from what was `read`.
pub(super) fn timeline_of(read: Option<&SessionRead>) -> Timeline {
    Timeline::replay(read.and_then(|r| r.timeline.as_deref()).unwrap_or_default())
}

/// The trees of the session shown the user folded or unfolded.
pub(super) fn toggled_trees(details: &Details) -> HashSet<String> {
    let session = details.shown.session.as_deref();
    details
        .trees
        .iter()
        .filter(|(s, _)| Some(s.as_str()) == session)
        .map(|(_, tree)| tree.clone())
        .collect()
}

/// `group` folded, when `shut`, or unfolded. A folded group forgets it was
/// shown whole, so it shows its first few when it opens again.
fn fold(details: &mut Details, group: Group, shut: bool) {
    if shut == placed_folded(details, group) {
        details.toggled.remove(&group);
    } else {
        details.toggled.insert(group);
    }
    if shut {
        details.opened.remove(&group);
    }
}

/// What using `entry` the way `how` says asks done.
pub(super) fn used(details: &Details, entry: &Entry, how: Use) -> Vec<Effect> {
    match entry {
        Entry::Link(link) => use_link(link, how, &details.shown.environment),
        Entry::Pinned(resource) => match how {
            Use::Open(opening) => opened_resource(details, resource, opening),
            Use::Copy | Use::Reveal => {
                use_link(&resource_link(resource), how, &details.shown.environment)
            }
        },
        Entry::Image(shot) => use_shot(
            shot,
            how,
            &details.shown.environment,
            details.shown.session.as_deref(),
        ),
        Entry::Overview(row) => match how {
            Use::Open(_) if let Some(id) = row.report => {
                vec![Effect::ShowReport(details.shown.environment.clone(), id)]
            }
            Use::Open(how) => row
                .target
                .as_ref()
                .map(|tab| match tab {
                    Tab::Viewer(environment, path) => Effect::OpenFile {
                        environment: environment.clone(),
                        path: path.clone(),
                        how,
                    },
                    Tab::Session(environment, id) => {
                        Effect::ShowSession(environment.clone(), id.clone())
                    }
                    _ => Effect::Show {
                        thing: tab.clone(),
                        how,
                    },
                })
                .into_iter()
                .collect(),
            _ => copied(how, &row.label, format!("Copied {}", row.label)),
        },
        Entry::Session(r) => use_related(r, how, &details.shown.environment),
        Entry::Past(p) => use_past(p, how, &details.shown.environment),
        Entry::Schedule(s) => match how {
            Use::Open(_) => vec![match &s.bot {
                Some((project, bot)) => Effect::EditBot(
                    details.shown.environment.clone(),
                    project.clone(),
                    bot.clone(),
                ),
                None => Effect::ShowSchedules,
            }],
            _ => copied(how, &s.name, format!("Copied {}", s.name)),
        },
        Entry::Process(p) => copied(how, &p.command, "Copied the process command".into()),
        Entry::Port(p) | Entry::Listener(p, _) => match how {
            Use::Open(_) => vec![Effect::OpenPort {
                environment: details.shown.environment.clone(),
                port: p.port,
                url: p.url(),
            }],
            Use::Reveal => Vec::new(),
            Use::Copy => copied(how, &p.address(), format!("Copied {}", p.address())),
        },
        Entry::Message(n) => copied(how, &n.body, "Copied the message".into()),
        Entry::Fact(f) => {
            let value = f.note.as_deref().unwrap_or(&f.value);
            copied(how, value, format!("Copied {value}"))
        }
        Entry::Agent(a) => copied(
            how,
            &a.prompt,
            format!("Copied the prompt of {}", a.description),
        ),
        Entry::Tree(card) => copied(how, &card.title, format!("Copied {}", card.title)),
        Entry::Task(line) => copied(how, &line.title, format!("Copied {}", line.title)),
        Entry::Below(Below::Node(card)) => {
            copied(how, &card.title, format!("Copied {}", card.title))
        }
        Entry::Below(Below::Step(step)) => {
            copied(how, &step.line.title, format!("Copied {}", step.line.title))
        }
        Entry::Below(_) => Vec::new(),
        Entry::Changed(c) => copied(how, &c.path, format!("Copied {}", c.path)),
        Entry::Compared(c) => copied(how, &c.change.path, format!("Copied {}", c.change.path)),
        Entry::Branch(card) => copied(how, &card.head, format!("Copied {}", card.head)),
        Entry::Operation(_) => Vec::new(),
        Entry::Commit(c) => copied(how, &c.short, format!("Copied {}", c.short)),
        Entry::Prompt(p) => copied(how, &p.prompt.text, "Copied the prompt".into()),
        Entry::Completed { .. }
        | Entry::Heading { .. }
        | Entry::More { .. }
        | Entry::TurnSnapshots => Vec::new(),
    }
}

fn copied(how: Use, text: &str, done: String) -> Vec<Effect> {
    match how {
        Use::Copy => vec![Effect::Copy {
            text: text.to_owned(),
            done,
        }],
        Use::Open(_) | Use::Reveal => Vec::new(),
    }
}

/// `resource` opened in the content as `how` says: an address as a page of
/// the browser under the worktree shown, a path as the file tree opens it;
/// an address the browser does not take is left to the system.
fn opened_resource(
    details: &Details,
    resource: &tsumugi_model::Resource,
    how: Opening,
) -> Vec<Effect> {
    let environment = details.shown.environment.clone();
    let web = resource.target.starts_with("http://") || resource.target.starts_with("https://");
    match (resource.reach(), &details.shown.worktree) {
        (tsumugi_model::Reach::Address, Some(worktree)) if web => vec![Effect::OpenAddress {
            environment,
            worktree: worktree.clone(),
            url: resource.target.clone(),
            how,
        }],
        (tsumugi_model::Reach::Address, _) => vec![Effect::Open {
            environment,
            target: resource.target.clone(),
        }],
        (tsumugi_model::Reach::Path, _) => vec![Effect::OpenFile {
            environment,
            path: PathBuf::from(&resource.target),
            how,
        }],
    }
}

/// `resource` as the link it opens and copies as: a path as a file, which
/// reveals, and any other address as a web address.
fn resource_link(resource: &tsumugi_model::Resource) -> Link {
    Link {
        kind: match resource.reach() {
            tsumugi_model::Reach::Path => LinkKind::File(tsumugi_model::links::Touch::Mentioned),
            tsumugi_model::Reach::Address => LinkKind::Url,
        },
        target: resource.target.clone(),
        title: Some(resource.title()),
        line: None,
    }
}

/// Open `link`, read in `environment`, in the app macOS opens it with, copy
/// it, or show its file in the Finder.
fn use_link(link: &Link, how: Use, environment: &EnvironmentId) -> Vec<Effect> {
    match how {
        Use::Open(_) => vec![Effect::Open {
            environment: environment.clone(),
            target: link.target.clone(),
        }],
        Use::Reveal if matches!(link.kind, LinkKind::File(_)) => vec![Effect::Reveal {
            environment: environment.clone(),
            path: link.target.clone(),
        }],
        Use::Reveal => Vec::new(),
        Use::Copy => vec![Effect::Copy {
            text: link.target.clone(),
            done: format!("Copied {}", link.target),
        }],
    }
}

/// Show `related`, a session of `environment`, or copy its name, which
/// Claude Code's messaging addresses it by.
fn use_related(related: &Related, how: Use, environment: &EnvironmentId) -> Vec<Effect> {
    match (how, &related.id) {
        (Use::Open(_), Some(id)) => vec![Effect::ShowSession(environment.clone(), id.clone())],
        (Use::Open(_), None) => vec![Effect::Notice(format!("{} is not running", related.name))],
        (Use::Copy, _) => vec![Effect::Copy {
            text: related.name.clone(),
            done: format!("Copied {}", related.name),
        }],
        (Use::Reveal, _) => Vec::new(),
    }
}

/// A conversation kept resumed in a new session, or, when a session holds
/// it, that session shown; or the line that resumes it copied.
fn use_past(row: &PastRow, how: Use, environment: &EnvironmentId) -> Vec<Effect> {
    match (how, &row.session) {
        (Use::Open(_), Some(id)) => vec![Effect::ShowSession(environment.clone(), id.clone())],
        (Use::Open(_), None) => vec![Effect::Resume {
            environment: environment.clone(),
            past: row.past.clone(),
        }],
        (Use::Copy, _) if row.past.command.is_empty() => {
            vec![Effect::Notice(
                "This conversation has no resume command".into(),
            )]
        }
        (Use::Copy, _) => copied(how, &row.past.command, "Copied the resume command".into()),
        (Use::Reveal, _) => Vec::new(),
    }
}

/// Show `shot` in the content where `how` says, a file in its viewer, or copy
/// or reveal its file as one of the files of Resources is. A drawn image is
/// the console's of `session`, both of `environment`.
fn use_shot(
    shot: &Shot,
    how: Use,
    environment: &EnvironmentId,
    session: Option<&str>,
) -> Vec<Effect> {
    match (&shot.source, how) {
        (_, Use::Open(how)) => shot_tab(shot, environment, session)
            .map(|thing| match how {
                Opening::Existing => Effect::Lightbox(thing),
                how => Effect::Show { thing, how },
            })
            .into_iter()
            .collect(),
        (Source::Console { .. }, Use::Copy) => {
            vec![Effect::Notice("A drawn image has no file to copy".into())]
        }
        (Source::Console { .. }, Use::Reveal) => Vec::new(),
        (Source::File { path, touch }, how) => use_link(&file_link(path, *touch), how, environment),
    }
}

/// What shows `shot` in the content: a file in its viewer, or the drawn image
/// of `session`'s console, both of `environment`.
pub(super) fn shot_tab(
    shot: &Shot,
    environment: &EnvironmentId,
    session: Option<&str>,
) -> Option<Tab> {
    match &shot.source {
        Source::Console { id, width, height } => session.map(|session| Tab::Drawn {
            environment: environment.clone(),
            session: session.to_owned(),
            id: *id,
            width: *width,
            height: *height,
        }),
        Source::File { path, .. } => Some(Tab::Viewer(environment.clone(), path.into())),
    }
}
