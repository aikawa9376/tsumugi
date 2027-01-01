//! The picker that goes to a session or starts one: one list of the sessions,
//! then of the directories to start one in, narrowed by a fuzzy query.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tsumugi_model::{CloneTarget, EnvironmentId, GitHubTyped, Session, Tree};
use tsumugi_protocol::{Offers, PickWork};

use super::fuzzy::{Query, best};
use super::sources::{
    ActionOffer, BotOffer, BranchOffer, ConversationOffer, FileOffer, NewWorktreeOffer,
    ResourceOffer, WorktreeOffer,
};
use crate::attention::{self, Changes};
use crate::completion::Completions;
use crate::settings::PickerSource;

/// One row of the list as drawn: the heading of the group it starts, what
/// the query marks, where it is, and a badge beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub heading: Option<&'static str>,
    pub name: String,
    pub place: Option<String>,
    pub badge: String,
    pub mark: Mark,
    pub bot: Option<Box<BotOffer>>,
}

/// What a row is marked as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Scratch,
    Session,
    Terminal,
    /// A path, drawn in a fixed-width face.
    Directory,
    /// A repository to clone.
    Clone,
    /// An owner on GitHub whose repositories to look through.
    Owner,
    /// How to look through GitHub.
    Help,
    /// A worktree to go to.
    Worktree,
    /// A worktree to make.
    NewWorktree,
    /// A resource a project keeps.
    Resource,
    Issue(tsumugi_model::LocalIssueState),
    /// A file of the project shown.
    File,
    /// An action to run.
    Action,
    /// A branch to go to or switch to.
    Branch,
    /// A conversation an agent kept, found by what was said in it.
    Conversation,
    /// A named project to go to.
    Project,
    /// A bot, whose Home Chat to open.
    Bot,
    /// A bot's soul or memory to open.
    BotFile,
    /// Pairing with a work machine.
    Pair,
}

/// What the scratch row says.
pub const SCRATCH: &str = "New scratch session";

/// What the row pairing with a work machine says.
pub const PAIR: &str = "Pair with a work machine…";

/// What the row telling how to clone from GitHub says.
pub const GITHUB_HELP: &str = "Type github:owner/repo to clone from GitHub";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueOffer {
    pub environment: EnvironmentId,
    pub id: String,
    pub number: u64,
    pub title: String,
    pub state: tsumugi_model::LocalIssueState,
}

/// What a row of the list offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Issue(IssueOffer),
    /// A session to start in the scratch folder.
    Scratch,
    /// A session to open.
    Session(SessionOffer),
    Terminal(TerminalOffer),
    /// A directory to start a session in.
    Directory(Candidate),
    /// A repository to clone, then take as a directory chosen.
    Clone(CloneOffer),
    /// An owner on GitHub, typed to look through its repositories.
    Owner(String),
    /// [`GITHUB_HELP`], which types the prefix that looks through GitHub.
    GitHubHelp,
    /// A worktree to go to in the tree.
    Worktree(WorktreeOffer),
    /// A worktree to make, named as typed.
    NewWorktree(NewWorktreeOffer),
    /// A resource to open.
    Resource(ResourceOffer),
    /// A file of the project shown to open.
    File(FileOffer),
    /// An action to run.
    Action(ActionOffer),
    /// A branch to go to, or switch the worktree shown to.
    Branch(BranchOffer),
    /// A conversation to show, or resume in a new session.
    Conversation(ConversationOffer),
    /// A named project to go to.
    Project(ProjectOffer),
    /// A bot's Home Chat, soul or memory to open.
    Bot(BotOffer),
    /// [`PAIR`], which pairs with a work machine.
    Pair,
}

impl Choice {
    /// Whether `other` is this row, however it now stands.
    pub fn same_row(&self, other: &Choice) -> bool {
        match (self, other) {
            (Choice::Scratch, Choice::Scratch) => true,
            (Choice::Session(a), Choice::Session(b)) => {
                a.environment == b.environment && a.id == b.id
            }
            (Choice::Terminal(a), Choice::Terminal(b)) => {
                a.environment == b.environment && a.id == b.id
            }
            (Choice::Directory(a), Choice::Directory(b)) => {
                a.environment == b.environment && a.path == b.path
            }
            (Choice::Clone(a), Choice::Clone(b)) => a == b,
            (Choice::Owner(a), Choice::Owner(b)) => a == b,
            (Choice::GitHubHelp, Choice::GitHubHelp) => true,
            (Choice::Pair, Choice::Pair) => true,
            (Choice::Project(a), Choice::Project(b)) => a.id == b.id,
            (Choice::Bot(a), Choice::Bot(b)) => {
                a.environment == b.environment && a.bot.id == b.bot.id && a.file == b.file
            }
            (Choice::Worktree(a), Choice::Worktree(b)) => {
                a.environment == b.environment && a.path == b.path
            }
            (Choice::Issue(a), Choice::Issue(b)) => a.environment == b.environment && a.id == b.id,
            (Choice::Resource(a), Choice::Resource(b)) => {
                a.environment == b.environment && a.resource.id == b.resource.id
            }
            (Choice::NewWorktree(a), Choice::NewWorktree(b)) => a == b,
            (Choice::File(a), Choice::File(b)) => a == b,
            (Choice::Action(a), Choice::Action(b)) => a.name == b.name,
            (Choice::Branch(a), Choice::Branch(b)) => {
                a.environment == b.environment && a.point == b.point
            }
            (Choice::Conversation(a), Choice::Conversation(b)) => {
                a.environment == b.environment
                    && a.found.past.agent == b.found.past.agent
                    && a.found.past.id == b.found.past.id
            }
            _ => false,
        }
    }
}

/// Where a candidate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The tree lists it.
    Tree,
    /// Claude Code has been used there.
    Recent,
    /// `ghq list` names it.
    Ghq,
    /// A folder in one of the roots the settings list.
    Listed,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Tree => "tree",
            Source::Recent => "recent",
            Source::Ghq => "ghq",
            Source::Listed => "listed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The environment the directory is in.
    pub environment: EnvironmentId,
    pub path: PathBuf,
    pub source: Source,
}

/// A named project, kept by the host of `environment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOffer {
    pub environment: EnvironmentId,
    pub id: String,
    pub name: String,
}

/// The named projects that are not archived for `query`, ranked by their
/// names and cut at `cap`; none for a query that names a state.
pub fn project_rows(
    environment: &EnvironmentId,
    projects: &[tsumugi_model::project::Project],
    query: &str,
    cap: usize,
) -> Vec<Choice> {
    if Narrowing::new(query).states.is_some() {
        return Vec::new();
    }
    let query = Query::new(query);
    best(
        projects.iter().filter(|p| !p.archived).filter_map(|p| {
            query.rank_named(&p.name, &p.name).map(|rank| {
                (
                    rank,
                    Choice::Project(ProjectOffer {
                        environment: environment.clone(),
                        id: p.id.clone(),
                        name: p.name.clone(),
                    }),
                )
            })
        }),
        cap,
    )
}

/// A repository typed that the host of `environment` can clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneOffer {
    pub environment: EnvironmentId,
    pub target: CloneTarget,
}

/// The repository `query` names, offered to clone in `environment` while its
/// host clones with ghq and ghq does not keep it already.
pub fn clone_offer(
    environment: &EnvironmentId,
    offers: &Offers,
    query: &str,
) -> Option<CloneOffer> {
    let target = CloneTarget::parse(query)?;
    (offers.clones && target.kept_in(&offers.ghq).is_none()).then(|| CloneOffer {
        environment: environment.clone(),
        target,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalOffer {
    pub environment: EnvironmentId,
    pub id: u128,
    pub name: String,
    pub cwd: PathBuf,
    pub floating: bool,
    pub place: String,
}

pub(super) fn terminals(
    state: &crate::state::ViewState,
    limit: Option<&super::go::CurrentProject>,
    query: &str,
    cap: usize,
) -> Vec<Choice> {
    let shown = crate::floating::environment(state);
    let query = Query::new(query);
    let mut ranked = Vec::new();
    for (environment, host) in state.hosts.each() {
        let work = host.work.as_ref();
        let tree = crate::tree::listed(work);
        for terminal in crate::tree::terminals(work).iter().filter(|t| t.running()) {
            let floating = state.floating.is_floating(environment, terminal);
            if floating && *environment != shown {
                continue;
            }
            let location = tree.terminal(terminal.id);
            if let Some(project) = limit {
                let belongs = match location {
                    Some((ws, _, _)) => project.contains(environment, &ws.root),
                    None => project.roots.iter().any(|root| {
                        root.environment == *environment && terminal.cwd.starts_with(&root.worktree)
                    }),
                };
                if !belongs {
                    continue;
                }
            }
            let name = state.content.terminal_signals.name(environment, terminal);
            let cwd = terminal.cwd.display();
            let place = match location {
                Some((ws, wt, _)) => match &wt.worktree.branch {
                    Some(branch) => format!("{} › {branch} · {cwd}", ws.name),
                    None => format!("{} · {cwd}", ws.name),
                },
                None => cwd.to_string(),
            };
            let badge = if floating { "floating" } else { "" };
            if let Some(rank) = query.rank_named(&format!("{name} {place} {badge}"), &name) {
                ranked.push((
                    rank,
                    Choice::Terminal(TerminalOffer {
                        environment: environment.clone(),
                        id: terminal.id,
                        name,
                        cwd: terminal.cwd.clone(),
                        floating,
                        place,
                    }),
                ));
            }
        }
    }
    best(ranked, cap)
}

/// What one environment's host offers of GitHub: whether it clones, what
/// ghq keeps there, and what `gh` listed there.
pub struct GitHubOffers<'a> {
    pub environment: &'a EnvironmentId,
    pub offers: &'a Offers,
    pub listed: &'a PickWork,
}

/// The best `cap` rows for what `typed` asks of GitHub, from the hosts that
/// clone: the owners `gh` is logged in as for the start of an owner, or the
/// repositories of one ghq does not keep for an owner and a slash, the one
/// typed in full among them while the owner's are not listed. [`None`] when
/// `typed` asks nothing of GitHub.
pub fn github_choices<'a>(
    typed: &str,
    offered: impl IntoIterator<Item = GitHubOffers<'a>>,
    cap: usize,
) -> Option<Vec<Choice>> {
    let asked = GitHubTyped::parse(typed)?;
    let cloning = offered.into_iter().filter(|o| o.offers.clones);
    Some(match asked {
        GitHubTyped::Owner(start) => {
            let mut owners: Vec<&String> = Vec::new();
            for o in cloning {
                for owner in o.listed.accounts.iter().flatten() {
                    if !owners.contains(&owner) {
                        owners.push(owner);
                    }
                }
            }
            let query = Query::new(&start);
            best(
                owners.into_iter().filter_map(|owner| {
                    query
                        .rank_named(owner, owner)
                        .map(|rank| (rank, Choice::Owner(owner.clone())))
                }),
                cap,
            )
        }
        GitHubTyped::Repository { owner, name } => {
            let query = Query::new(&name);
            cloning
                .flat_map(|o| {
                    let listed = o.listed.owned.get(&owner);
                    let names: Vec<&str> = match listed {
                        Some(names) => names.iter().map(String::as_str).collect(),
                        None if !name.is_empty() => vec![name.as_str()],
                        None => Vec::new(),
                    };
                    let offers = names.into_iter().filter_map(|n| {
                        let target = GitHubTyped::target(&owner, n);
                        let rank = query.rank_named(n, n)?;
                        target.kept_in(&o.offers.ghq).is_none().then(|| {
                            let offer = CloneOffer {
                                environment: o.environment.clone(),
                                target,
                            };
                            (rank, Choice::Clone(offer))
                        })
                    });
                    best(offers, cap)
                })
                .collect()
        }
    })
}

/// Whether the row telling how to clone from GitHub is offered: where a host
/// clones, while nothing is typed or the start of the prefix.
pub fn github_help<'a>(typed: &str, offered: impl IntoIterator<Item = &'a Offers>) -> bool {
    let typed = typed.trim();
    let prefix = GitHubTyped::PREFIX.trim_end_matches(':');
    prefix.starts_with(typed) && offered.into_iter().any(|o| o.clones)
}

/// A session the picker offers, with where it runs and how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOffer {
    /// The environment the session runs in.
    pub environment: EnvironmentId,
    pub id: String,
    pub name: String,
    /// The workspace, and the worktree when the sidebar shows one.
    pub place: String,
    /// The state as the sidebar shows it: a finished session the user has
    /// seen stands idle.
    pub state: &'static str,
    /// When the window saw its state last change, as [`Changes`] counts.
    pub changed: u64,
}

/// What was typed, cut into the states it names and the rest: a term `@`
/// followed by a state's word, or the start of one, keeps the sessions in
/// that state, and the rest is matched as fzf would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Narrowing {
    /// What is matched against the rows, the state terms taken out.
    pub text: String,
    /// The states the sessions kept stand in; [`None`] when no term names
    /// one, and every row is kept.
    pub states: Option<Vec<&'static str>>,
}

impl Narrowing {
    pub fn new(query: &str) -> Self {
        let (named, rest): (Vec<&str>, Vec<&str>) =
            query.split_whitespace().partition(|t| t.starts_with('@'));
        let states = (!named.is_empty()).then(|| {
            let mut states: Vec<&'static str> = named
                .iter()
                .flat_map(|t| attention::named(&t[1..]))
                .collect();
            states.sort_by_key(|w| attention::rank(w));
            states.dedup();
            states
        });
        Self {
            text: rest.join(" "),
            states,
        }
    }

    fn keeps(&self, state: &str) -> bool {
        self.states.as_ref().is_none_or(|s| s.contains(&state))
    }
}

/// Every session of `environment`, listed as `tree`, in the sidebar's
/// order, each standing as it is marked ([`crate::standing`]), `replies`
/// telling which of the turns that ended wait for the user, a finished one
/// not yet seen, as `completions` say, standing as done, and `changes` having
/// when it last changed.
pub fn sessions(
    environment: &EnvironmentId,
    tree: &Tree,
    replies: crate::standing::Replies,
    completions: &Completions,
    changes: &Changes,
) -> Vec<SessionOffer> {
    sessions_in(environment, tree, replies, completions, changes, None)
}

pub(super) fn sessions_in(
    environment: &EnvironmentId,
    tree: &Tree,
    replies: crate::standing::Replies,
    completions: &Completions,
    changes: &Changes,
    limit: Option<&super::go::CurrentProject>,
) -> Vec<SessionOffer> {
    let offer = |s: &Session, place: String| {
        let standing = crate::standing::of(s, replies);
        let unseen = standing.word == "idle"
            && s.rest.is_none()
            && s.state == tsumugi_model::State::Done
            && completions.unread(s);
        SessionOffer {
            environment: environment.clone(),
            id: s.id.clone(),
            name: s.name.clone(),
            place,
            state: if unseen { "done" } else { standing.word },
            changed: changes.last(environment, &s.id),
        }
    };
    tree.workspaces
        .iter()
        .filter(|ws| limit.is_none_or(|c| c.contains(environment, &ws.root)))
        .flat_map(|ws| {
            ws.worktrees.iter().flat_map(move |w| {
                let place = if ws.flat() {
                    ws.name.clone()
                } else {
                    let label = w.worktree.branch.clone().unwrap_or_else(|| {
                        w.worktree
                            .path
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    });
                    format!("{} › {label}", ws.name)
                };
                w.sessions.iter().map(move |s| offer(s, place.clone()))
            })
        })
        .collect()
}

/// The best `cap` sessions for `query`, best first, each matched by its name
/// and where it runs, its name counting for more. With nothing typed but
/// states, the first `cap` by how much they need the user: by
/// [`attention::ORDER`], then the latest to change first, then as given.
pub fn matching_sessions(offers: &[SessionOffer], query: &str, cap: usize) -> Vec<SessionOffer> {
    let narrowing = Narrowing::new(query);
    let query = Query::new(&narrowing.text);
    let kept = offers.iter().filter(|s| narrowing.keeps(s.state));
    if query.is_empty() {
        let mut kept: Vec<SessionOffer> = kept.cloned().collect();
        kept.sort_by_key(|s| (attention::rank(s.state), Reverse(s.changed)));
        kept.truncate(cap);
        return kept;
    }
    best(
        kept.filter_map(|s| {
            let text = format!("{} {}", s.name, s.place);
            query
                .rank_named(&text, &s.name)
                .map(|rank| (rank, s.clone()))
        }),
        cap,
    )
}

/// The sources of `environment` as one list, in the order given, each path
/// once: the first source that offers a path is the one it is listed under.
pub fn candidates(
    environment: &EnvironmentId,
    running: &[PathBuf],
    recent: &[PathBuf],
    ghq: &[PathBuf],
    listed: &[PathBuf],
) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    [
        (running, Source::Tree),
        (recent, Source::Recent),
        (ghq, Source::Ghq),
        (listed, Source::Listed),
    ]
    .into_iter()
    .flat_map(|(paths, source)| paths.iter().map(move |path| (path, source)))
    .filter(|(path, _)| seen.insert(*path))
    .map(|(path, source)| Candidate {
        environment: environment.clone(),
        path: path.clone(),
        source,
    })
    .collect()
}

/// The best `cap` candidates for `query`, best first; with nothing typed, the
/// first `cap` as given.
///
/// Each is matched as it is drawn, `home` written as `~`: the absolute path
/// would let the home directory's own name answer for every row, and a `~`
/// typed answer for none.
pub fn matching(candidates: &[Candidate], query: &str, home: &Path, cap: usize) -> Vec<Candidate> {
    let query = Query::new(query);
    best(
        candidates.iter().filter_map(|c| {
            let shown = PathBuf::from(short(&c.path, home));
            query.rank_path(&shown).map(|rank| (rank, c.clone()))
        }),
        cap,
    )
}

/// The scratch row while `query` answers to it, then the sessions for
/// `query`, ranked and cut at `cap`. A query that names a state offers only
/// sessions, since nothing else stands in one.
pub fn session_rows(sessions: &[SessionOffer], query: &str, cap: usize) -> Vec<Choice> {
    let matched = matching_sessions(sessions, query, cap).into_iter();
    if Narrowing::new(query).states.is_some() {
        return matched.map(Choice::Session).collect();
    }
    let scratch = Query::new(query)
        .rank_named(SCRATCH, SCRATCH)
        .map(|_| Choice::Scratch);
    scratch
        .into_iter()
        .chain(matched.map(Choice::Session))
        .collect()
}

/// The directories for `query`, ranked and cut at `cap`; none for a query
/// that names a state, which only sessions stand in.
pub fn directory_rows(
    directories: &[Candidate],
    query: &str,
    home: &Path,
    cap: usize,
) -> Vec<Choice> {
    if Narrowing::new(query).states.is_some() {
        return Vec::new();
    }
    matching(directories, query, home, cap)
        .into_iter()
        .map(Choice::Directory)
        .collect()
}

/// The scratch row while `query` answers to it, the sessions for `query`,
/// then the directories, each group ranked among its own and cut at `cap`: a
/// directory never comes between sessions.
pub fn choices(
    sessions: &[SessionOffer],
    directories: &[Candidate],
    query: &str,
    home: &Path,
    cap: usize,
) -> Vec<Choice> {
    let mut rows = session_rows(sessions, query, cap);
    rows.extend(directory_rows(directories, query, home, cap));
    rows
}

/// The rows `choices` are drawn as, the first of each group under its heading.
pub fn lines(choices: &[Choice], home: &Path) -> Vec<Line> {
    labelled_lines(choices, home, |_| None)
}

/// The rows `choices` are drawn as, each session and directory beside the
/// name `label` gives its environment, if it gives one.
pub fn labelled_lines(
    choices: &[Choice],
    home: &Path,
    label: impl Fn(&EnvironmentId) -> Option<String>,
) -> Vec<Line> {
    let mut last = None;
    choices
        .iter()
        .map(|c| {
            let (group, line) = match c {
                Choice::Scratch => (
                    None,
                    Line {
                        bot: None,
                        heading: None,
                        name: SCRATCH.into(),
                        place: None,
                        badge: String::new(),
                        mark: Mark::Scratch,
                    },
                ),
                Choice::Session(s) => (
                    Some("Sessions"),
                    Line {
                        bot: None,
                        heading: None,
                        name: s.name.clone(),
                        place: Some(match label(&s.environment) {
                            Some(environment) => format!("{environment} · {}", s.place),
                            None => s.place.clone(),
                        }),
                        badge: s.state.into(),
                        mark: Mark::Session,
                    },
                ),
                Choice::Terminal(t) => (
                    Some(PickerSource::Terminals.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: t.name.clone(),
                        place: Some(match label(&t.environment) {
                            Some(environment) => format!("{environment} · {}", t.place),
                            None => t.place.clone(),
                        }),
                        badge: if t.floating {
                            "floating".into()
                        } else {
                            String::new()
                        },
                        mark: Mark::Terminal,
                    },
                ),
                Choice::Directory(d) => (
                    Some("Start in"),
                    Line {
                        bot: None,
                        heading: None,
                        name: short(&d.path, home),
                        place: label(&d.environment),
                        badge: d.source.label().into(),
                        mark: Mark::Directory,
                    },
                ),
                Choice::Clone(c) => (
                    Some("Clone with ghq"),
                    Line {
                        bot: None,
                        heading: None,
                        name: c.target.path.clone(),
                        place: label(&c.environment),
                        badge: "ghq".into(),
                        mark: Mark::Clone,
                    },
                ),
                Choice::Owner(owner) => (
                    Some("GitHub owners"),
                    Line {
                        bot: None,
                        heading: None,
                        name: owner.clone(),
                        place: None,
                        badge: "gh".into(),
                        mark: Mark::Owner,
                    },
                ),
                Choice::GitHubHelp => (
                    None,
                    Line {
                        bot: None,
                        heading: None,
                        name: GITHUB_HELP.into(),
                        place: None,
                        badge: String::new(),
                        mark: Mark::Help,
                    },
                ),
                Choice::Pair => (
                    None,
                    Line {
                        bot: None,
                        heading: None,
                        name: PAIR.into(),
                        place: None,
                        badge: String::new(),
                        mark: Mark::Pair,
                    },
                ),
                Choice::Project(p) => (
                    Some(PickerSource::Projects.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: p.name.clone(),
                        place: None,
                        badge: "project".into(),
                        mark: Mark::Project,
                    },
                ),
                Choice::Bot(b) => (
                    Some(PickerSource::Bots.heading()),
                    match b.file_name() {
                        None => Line {
                            bot: Some(Box::new(b.clone())),
                            heading: None,
                            name: b.bot.name.clone(),
                            place: Some(b.project.clone()),
                            badge: "Home Chat".into(),
                            mark: Mark::Bot,
                        },
                        Some(file) => Line {
                            bot: None,
                            heading: None,
                            name: file.into(),
                            place: Some(format!("{} · {}", b.bot.name, b.project)),
                            badge: String::new(),
                            mark: Mark::BotFile,
                        },
                    },
                ),
                Choice::Worktree(w) => (
                    Some(PickerSource::Worktrees.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: w.name.clone(),
                        place: Some(match label(&w.environment) {
                            Some(environment) => format!("{environment} · {}", w.place),
                            None => w.place.clone(),
                        }),
                        badge: String::new(),
                        mark: Mark::Worktree,
                    },
                ),
                Choice::NewWorktree(n) => (
                    Some(PickerSource::Worktrees.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: format!("Create worktree {}", n.name),
                        place: Some(n.project.clone()),
                        badge: "new".into(),
                        mark: Mark::NewWorktree,
                    },
                ),
                Choice::Issue(i) => (
                    None,
                    Line {
                        bot: None,
                        heading: None,
                        name: i.title.clone(),
                        place: (i.number != 0).then(|| format!("#{}", i.number)),
                        badge: i.state.word().into(),
                        mark: Mark::Issue(i.state),
                    },
                ),
                Choice::Resource(r) => (
                    Some(PickerSource::Resources.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: r.resource.title(),
                        place: Some(match label(&r.environment) {
                            Some(environment) => format!("{environment} · {}", r.resource.target),
                            None => r.resource.target.clone(),
                        }),
                        badge: match r.resource.reach() {
                            tsumugi_model::Reach::Path => "path",
                            tsumugi_model::Reach::Address => "link",
                        }
                        .into(),
                        mark: Mark::Resource,
                    },
                ),
                Choice::File(f) => {
                    let (name, dir) = f.parts();
                    (
                        Some(PickerSource::Files.heading()),
                        Line {
                            bot: None,
                            heading: None,
                            name,
                            place: Some(dir).filter(|d| !d.is_empty()),
                            badge: String::new(),
                            mark: Mark::File,
                        },
                    )
                }
                Choice::Action(a) => (
                    Some(PickerSource::Actions.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: a.label.clone(),
                        place: Some(a.name.into()),
                        badge: String::new(),
                        mark: Mark::Action,
                    },
                ),
                Choice::Branch(b) => (
                    Some(PickerSource::Branches.heading()),
                    Line {
                        bot: None,
                        heading: None,
                        name: b.point.name(),
                        place: Some(b.subject.clone()).filter(|s| !s.is_empty()),
                        badge: match b.checked_out {
                            Some(_) => "checked out".into(),
                            None => String::new(),
                        },
                        mark: Mark::Branch,
                    },
                ),
                Choice::Conversation(c) => {
                    let past = &c.found.past;
                    let place = format!("{} · {}", past.title, short(&past.cwd, home));
                    (
                        Some(PickerSource::Conversations.heading()),
                        Line {
                            bot: None,
                            heading: None,
                            name: c.found.turn.text.clone(),
                            place: Some(match label(&c.environment) {
                                Some(environment) => format!("{environment} · {place}"),
                                None => place,
                            }),
                            badge: match c.found.turns {
                                0 | 1 => past.agent.label().to_string(),
                                n => format!("{} · {n} turns", past.agent.label()),
                            },
                            mark: Mark::Conversation,
                        },
                    )
                }
            };
            let heading = group.filter(|_| last != Some(group));
            last = Some(group);
            Line { heading, ..line }
        })
        .collect()
}

pub use tsumugi_model::paths::tilde as short;

#[cfg(test)]
mod tests;
