use super::*;

/// One line of what the overview says about a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub label: &'static str,
    pub value: String,
    /// The colour of a value drawn as a badge, named as the sidebar's state
    /// glyphs are; `None` for plain text.
    pub tone: Option<&'static str>,
    /// Tooltip for plain text or an explanation shown after a badge.
    pub note: Option<String>,
}

impl Fact {
    /// A fact drawn as plain text.
    pub(crate) fn plain(label: &'static str, value: String) -> Fact {
        Fact {
            label,
            value,
            tone: None,
            note: None,
        }
    }
}

/// What the overview's head says of how the session `s` stands now, at
/// `now_ms` since the Unix epoch, as the tree marks it: `replies` says
/// which of the sessions whose turn ended wait for the user's reply.
pub fn overview_facts(
    s: &Session,
    stats: &tsumugi_model::ConversationStats,
    last_input_ms: Option<u64>,
    now_ms: u64,
    replies: Replies,
) -> Vec<Fact> {
    let mut out = vec![state_fact(s, replies)];
    out.extend(times(s, stats, last_input_ms, now_ms));
    out
}

/// The model the session `s` runs and its reasoning effort, each as last
/// observed and else as it was started; `None` for what is not known.
pub fn running_model<'a>(
    s: &'a Session,
    stats: &'a tsumugi_model::ConversationStats,
) -> (Option<&'a str>, Option<&'a str>) {
    let model = stats.model.as_deref().unwrap_or(&s.model);
    let effort = stats
        .effort
        .as_deref()
        .filter(|e| !e.trim().is_empty())
        .or_else(|| s.launch_effort(Some(stats)));
    (Some(model).filter(|m| !m.trim().is_empty()), effort)
}

fn state_fact(s: &Session, replies: Replies) -> Fact {
    let standing = standing::of(s, replies);
    // What a program says while it works or once it is done tends to be its
    // session's name, which the details already lead with.
    let note = match (&s.state, &s.status_message) {
        (State::Waiting(why), Some(said)) => Some(format!("{why} · {said}")),
        (State::Waiting(why), None) => Some(why.to_string()),
        (State::Failed, Some(said)) => Some(said.clone()),
        _ => None,
    };
    Fact {
        label: "State",
        value: standing.word.to_owned(),
        tone: Some(standing.tone.class()),
        note,
    }
}

fn times(
    s: &Session,
    stats: &tsumugi_model::ConversationStats,
    last_input_ms: Option<u64>,
    now_ms: u64,
) -> Vec<Fact> {
    let mut out = Vec::new();
    if let Some(started) = s.started_ms {
        out.push(Fact::plain("Started", ago(now_ms.saturating_sub(started))));
    }
    if let Some(at) = last_input_ms.max(stats.last_user_ms) {
        out.push(Fact::plain(
            "Last input",
            format!("{} ago", lasted(now_ms.saturating_sub(at))),
        ));
    }
    out
}

/// Where the session shown runs: the checkout, the branch and how it
/// stands, the machine and the session that opened it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub checkout: Checkout,
    /// What is checked out, none while it is not known.
    pub head: Option<Head>,
    /// The operation Git has not finished there.
    pub operation: Option<Operation>,
    /// How the branch stands against its base, as the tree reads it.
    pub standing: Option<tsumugi_model::repository::Standing>,
    /// The base it is compared with, when it is named.
    pub base: Option<String>,
    /// The directory the session runs in, as drawn ([`directory_drawn`]).
    pub directory: Option<String>,
    /// The work machine it runs on, none on this computer.
    pub machine: Option<String>,
    /// The name of the session that opened it.
    pub opener: Option<String>,
    /// The name of the bot it runs as, none for a session of no bot.
    pub bot: Option<String>,
}

/// What kind of directory a session runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Checkout {
    /// Not known yet.
    #[default]
    Unknown,
    /// The repository `repo`'s main checkout.
    Main { repo: String },
    /// A linked worktree of the repository `repo`.
    Worktree { repo: String },
    /// A directory outside git.
    Plain,
    /// The scratch directory.
    Scratch,
}

/// The facts kept visible even when About is closed, beside the line of
/// [`running_model`].
pub fn head_facts(
    s: &Session,
    stats: &tsumugi_model::ConversationStats,
    replies: Replies,
    operation: Option<Operation>,
) -> Vec<Fact> {
    let mut out = vec![state_fact(s, replies)];
    if let Some(operation) = operation {
        out.push(Fact {
            label: "Git",
            value: format!("{} in progress", operation.name()),
            tone: Some("wait"),
            note: None,
        });
    }
    if let Some(value) = windowless_context(stats) {
        let mut fact = Fact::plain("Context", value);
        fact.note = Some("Latest turn's context; the model's limit is not known".into());
        out.push(fact);
    }
    out
}

pub(crate) fn session_details(
    s: &Session,
    stats: &tsumugi_model::ConversationStats,
    settings: &crate::settings::Settings,
    mut facts: Vec<Fact>,
    now_ms: u64,
) -> Vec<Fact> {
    facts.extend(times(s, stats, s.last_input_ms, now_ms));
    facts.extend(started_from_facts(s, settings));
    facts.extend(
        conversation_totals(stats)
            .into_iter()
            .map(|(label, value)| Fact::plain(label, value)),
    );
    if !s.session_id.is_empty() {
        facts.push(Fact::plain("Conversation", s.session_id.clone()));
    }
    facts
}

pub(crate) fn place_facts(
    s: &Session,
    place: &Place,
    workspace: Option<&Path>,
    worktree: Option<&Path>,
    task: Option<&str>,
) -> Vec<Fact> {
    let mut out = Vec::new();
    let git = matches!(
        place.checkout,
        Checkout::Main { .. } | Checkout::Worktree { .. }
    );
    if git && let Some(head) = &place.head {
        out.push(Fact::plain(
            "Branch",
            match head {
                Head::Branch(name) => name.clone(),
                Head::Detached(short) => format!("detached at {short}"),
            },
        ));
    }
    if git && let Some(standing) = &place.standing {
        out.push(Fact::plain(
            "Base",
            base_line(standing, place.base.as_deref()),
        ));
    }
    let checkout = match &place.checkout {
        Checkout::Unknown => None,
        Checkout::Main { repo } => Some(format!("main checkout of {repo}")),
        Checkout::Worktree { repo } => Some(format!("worktree of {repo}")),
        Checkout::Plain => Some("outside git".into()),
        Checkout::Scratch => Some("scratch".into()),
    };
    if let Some(checkout) = checkout {
        out.push(Fact::plain("Checkout", checkout));
    }
    if let Some(directory) = &place.directory {
        let mut fact = Fact::plain("Directory", directory.clone());
        fact.note = Some(s.cwd.display().to_string());
        out.push(fact);
    }
    let distinct = workspace.filter(|root| Some(*root) != worktree);
    for (label, root) in [("Worktree", worktree), ("Workspace", distinct)] {
        if let Some(path) = root.filter(|path| *path != s.cwd.as_path()) {
            let mut fact = Fact::plain(label, path.display().to_string());
            fact.note = Some(fact.value.clone());
            out.push(fact);
        }
    }
    if let Some(machine) = &place.machine {
        out.push(Fact::plain("Machine", machine.clone()));
    }
    if let Some(task) = task {
        out.push(Fact::plain("Task", task.to_owned()));
    }
    if let Some(bot) = &place.bot
        && bot != &s.name
    {
        out.push(Fact::plain("Bot", bot.clone()));
    }
    if let Some(opener) = &place.opener {
        out.push(Fact::plain("Opened by", opener.clone()));
    }
    out
}

/// The directory `cwd` as the overview draws it: with `home` written as `~`
/// where it is known, as it is on this computer, and in full on a work
/// machine, whose home this computer does not know.
pub fn directory_drawn(cwd: &Path, home: Option<&Path>) -> String {
    match home {
        Some(home) => tsumugi_model::paths::tilde(cwd, home),
        None => cwd.display().to_string(),
    }
}

/// How `standing` reads against `base`, named when known.
fn base_line(standing: &tsumugi_model::repository::Standing, base: Option<&str>) -> String {
    let tsumugi_model::repository::Standing {
        ahead,
        behind,
        added,
        removed,
        ..
    } = *standing;
    if ahead == 0 && behind == 0 && added == 0 && removed == 0 {
        return match base {
            Some(base) => format!("even with {base}"),
            None => "even with its base".into(),
        };
    }
    let against = base.map(|b| format!(" vs {b}")).unwrap_or_default();
    format!("↑{ahead} ↓{behind}{against} · +{added} −{removed}")
}

/// What the overview says of what the session `s` started from, as
/// `settings` name it: its profile, with its agent, and the login it runs
/// in.
pub(super) fn started_from_facts(s: &Session, settings: &crate::settings::Settings) -> Vec<Fact> {
    vec![
        Fact::plain(
            "Agent setup",
            settings.started_as(s.agent, &s.profile, s.home.as_deref(), &s.profile_name),
        ),
        Fact::plain(
            "Login",
            crate::profiles::login_name(s.home.as_deref()).to_string(),
        ),
    ]
}

/// What the overview's About says of the session `s`: the totals of its
/// conversation, what it started from as `settings` name it, the
/// `workspace` and `worktree` it works in, and its conversation's ID.
pub fn about_facts(
    s: &Session,
    stats: &tsumugi_model::ConversationStats,
    settings: &crate::settings::Settings,
    workspace: Option<&Path>,
    worktree: Option<&Path>,
) -> Vec<Fact> {
    let mut out: Vec<Fact> = conversation_totals(stats)
        .into_iter()
        .map(|(label, value)| Fact::plain(label, value))
        .collect();
    out.extend(started_from_facts(s, settings));
    if let Some(root) = workspace {
        out.push(Fact::plain("Workspace", root.display().to_string()));
    }
    if let Some(w) = worktree {
        out.push(Fact::plain("Worktree", w.display().to_string()));
    }
    if !s.session_id.is_empty() {
        out.push(Fact::plain("Conversation", s.session_id.clone()));
    }
    out
}

/// The conversation's totals, leaving out what the provider has not
/// reported.
pub(super) fn conversation_totals(
    stats: &tsumugi_model::ConversationStats,
) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(t) = stats.tokens {
        out.push(("Tokens used", token_breakdown(t)));
        if let Some(dollars) = stats.estimated_cost() {
            out.push(("Estimated cost", estimated_cost(dollars)));
        }
    }
    let mut activity = Vec::new();
    if stats.user_turns > 0 {
        activity.push(plural(stats.user_turns, "prompt", "prompts"));
    }
    if stats.tool_calls > 0 {
        activity.push(plural(stats.tool_calls, "tool", "tools"));
    }
    if !activity.is_empty() {
        out.push(("Activity", activity.join(" · ")));
    }
    out
}

fn token_breakdown(t: tsumugi_model::Tokens) -> String {
    let mut used = vec![
        format!("{} in", tokens(t.input)),
        format!("{} out", tokens(t.output)),
    ];
    if let Some(cached) = t.cached {
        used.push(format!("{} cache read", tokens(cached)));
    }
    if let Some(cache_write) = t.cache_write {
        used.push(format!("{} cache write", tokens(cache_write)));
    }
    used.join(" · ")
}

fn estimated_cost(dollars: f64) -> String {
    format!("{} · inferred pricing", tsumugi_model::cost::show(dollars))
}

/// The time `at`, by the clock of `zone` and by how long ago it is.
fn moment(at: u64, now_ms: u64, zone: &jiff::tz::TimeZone) -> String {
    let back = ago(now_ms.saturating_sub(at));
    let local = |ms: u64| {
        let ms = i64::try_from(ms).ok()?;
        let time = jiff::Timestamp::from_millisecond(ms).ok()?;
        Some(time.to_zoned_datetime(zone.clone()))
    };
    let Some((then, now)) = local(at).zip(local(now_ms)) else {
        return back;
    };
    let clock = if then.date() == now.date() {
        then.strftime("%H:%M")
    } else if then.year() == now.year() {
        then.strftime("%m-%d %H:%M")
    } else {
        then.strftime("%Y-%m-%d %H:%M")
    };
    format!("{clock} · {back}")
}

/// What an issue's Overview says of it before its request: how it stands and
/// since when, how urgent it is, when it was saved and edited, who queued it
/// and where it belongs. `home` is the home of this computer's user, for an
/// issue of this computer.
pub fn issue_facts(
    issue: &tsumugi_model::LocalIssue,
    work: Option<&tsumugi_protocol::WorkSnapshot>,
    home: Option<&Path>,
    now_ms: u64,
) -> Vec<Fact> {
    issue_facts_in(issue, work, home, now_ms, &jiff::tz::TimeZone::system())
}

pub(super) fn issue_facts_in(
    issue: &tsumugi_model::LocalIssue,
    work: Option<&tsumugi_protocol::WorkSnapshot>,
    home: Option<&Path>,
    now_ms: u64,
    zone: &jiff::tz::TimeZone,
) -> Vec<Fact> {
    use tsumugi_model::{LocalIssueState, Priority};
    let status = crate::tone::issue_status(issue, work);
    let times = issue.times;
    // An issue never moved is open since it was saved, which is said below.
    let since = status.since.or(times
        .state_ms
        .filter(|at| issue.state != LocalIssueState::Open || times.created_ms != Some(*at)));
    let badge = |label, value: String, tone: crate::standing::Tone, note| Fact {
        label,
        value,
        tone: Some(tone.class()),
        note,
    };
    let mut out = vec![badge(
        "State",
        status.display(),
        status.tone,
        since.map(|at| moment(at, now_ms, zone)),
    )];
    let word = match issue.priority {
        Priority::High => "High",
        Priority::Normal => "Normal",
        Priority::Low => "Low",
    };
    out.push(if issue.priority == Priority::High {
        let tone = crate::tone::priority(issue.priority);
        badge("Priority", word.into(), tone, None)
    } else {
        Fact::plain("Priority", word.into())
    });
    for (label, at) in [("Created", times.created_ms), ("Edited", times.edited_ms)] {
        if let Some(at) = at {
            out.push(Fact::plain(label, moment(at, now_ms, zone)));
        }
    }
    if let Some(requester) = &issue.requester {
        out.push(Fact::plain("Queued by", requester.name.clone()));
    }
    if let Some(id) = &issue.schedule {
        let schedule = work.and_then(|w| w.tree.schedules.iter().find(|s| s.id == *id));
        let name = schedule.map_or_else(|| id.clone(), |s| format!("#{} {}", s.number, s.name));
        out.push(Fact::plain("Schedule", name));
    }
    let project = issue.project.as_ref().and_then(|id| {
        let projects = crate::tree::listed_projects(work);
        projects.iter().find(|p| p.id == *id)
    });
    if let Some(project) = project {
        out.push(Fact::plain("Project", project.name.clone()));
    }
    if !issue.dir.as_os_str().is_empty() {
        out.push(Fact {
            note: Some(issue.dir.display().to_string()),
            ..Fact::plain("Folder", directory_drawn(&issue.dir, home))
        });
    }
    let usage = work.and_then(|w| w.details.task_usage.get(&issue.id));
    for (label, value) in usage.map(task_usage_facts).unwrap_or_default() {
        out.push(Fact::plain(label, value));
    }
    out
}

/// What a task's details show of the usage recorded by its sessions.
pub fn task_usage_facts(usage: &tsumugi_model::TaskUsage) -> Vec<(&'static str, String)> {
    let mut facts = Vec::new();
    if let Some(tokens) = usage.tokens {
        let label = if usage.without_tokens == 0 {
            "Tokens used"
        } else {
            "Tokens used (partial)"
        };
        facts.push((label, token_breakdown(tokens)));
    }
    if let Some(cost) = usage.estimated_cost {
        let label = if usage.without_tokens == 0 && usage.unpriced == 0 {
            "Estimated cost"
        } else {
            "Estimated cost (partial)"
        };
        facts.push((label, estimated_cost(cost)));
    }
    let mut coverage = Vec::new();
    if usage.without_tokens > 0 {
        coverage.push(format!(
            "{} with no token records",
            plural(usage.without_tokens, "session", "sessions")
        ));
    }
    if usage.unpriced > 0 {
        coverage.push(format!(
            "{} without pricing",
            plural(usage.unpriced, "session", "sessions")
        ));
    }
    if !coverage.is_empty() {
        facts.push(("Coverage", coverage.join(" · ")));
    }
    facts
}

/// `n` tokens in thousands or millions, to three significant figures at
/// most: the sizes differ too widely for every digit to be read.
pub(super) fn tokens(n: u64) -> String {
    let scaled = |unit: f64, suffix: &str| {
        let v = n as f64 / unit;
        let shown = if v < 100.0 {
            format!("{:.1}", v)
        } else {
            format!("{:.0}", v)
        };
        format!("{}{suffix}", shown.trim_end_matches(".0"))
    };
    match n {
        0..1_000 => n.to_string(),
        // 999,999 rounds to a thousand thousands, which reads better as 1M.
        1_000..999_500 => scaled(1e3, "k"),
        _ => scaled(1e6, "M"),
    }
}

pub(super) fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A usage limit as the foot of the overview draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gauge {
    pub label: String,
    /// How much of the bar is filled, from 0 to 100.
    pub used: u32,
    pub left: String,
    pub note: String,
    pub kind: GaugeKind,
    pub severity: Severity,
}

/// What a gauge measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GaugeKind {
    /// The conversation's context.
    Context,
    /// The account's limit of the session it is in.
    Session,
    /// The account's limit of the week.
    Week,
    /// Any other account limit: one model's of the week, or one the agent
    /// names on its own.
    Other,
}

/// The share of a limit used from which it is warned of.
pub const WARN_AT: u32 = 80;

impl Gauge {
    /// Whether this is the conversation's context, not an account limit.
    pub fn context(&self) -> bool {
        self.kind == GaugeKind::Context
    }

    /// Whether an account limit has reached [`WARN_AT`].
    pub fn warning(&self) -> bool {
        !self.context() && self.used >= WARN_AT
    }

    /// What is used, or, as `left` chooses, what is left.
    pub fn shown(&self, left: bool) -> String {
        if left {
            self.left.clone()
        } else {
            format!("{}% used", self.used)
        }
    }
}

/// The context fact shown in place of a gauge when the limit is unknown.
pub fn windowless_context(stats: &tsumugi_model::ConversationStats) -> Option<String> {
    if stats.context.is_some_and(|(_, total)| total > 0) {
        return None;
    }
    Some(format!("{} tokens", tokens(stats.context_used?)))
}

/// Context utilization alongside the agent's account usage limits.
pub fn context_gauge(stats: &tsumugi_model::ConversationStats) -> Option<Gauge> {
    let (used, total) = stats.context.filter(|(_, total)| *total > 0)?;
    let percent = ((used as f64 / total as f64 * 100.0).round() as u32).min(100);
    Some(Gauge {
        label: "Context".into(),
        used: percent,
        left: format!("{}% left", 100 - percent),
        note: format!(
            "{percent}% used · {} / {} tokens",
            tokens(used),
            tokens(total)
        ),
        kind: GaugeKind::Context,
        severity: Severity::Normal,
    })
}

/// The gauges for `limits`, at `now_ms` since the Unix epoch.
pub fn gauges(limits: &[Limit], now_ms: u64) -> Vec<Gauge> {
    shown_gauges(limits, ShownLimits::ALL, now_ms)
}

/// The gauges for the `limits` that `shown` includes, at `now_ms` since the
/// Unix epoch.
pub fn shown_gauges(limits: &[Limit], shown: ShownLimits, now_ms: u64) -> Vec<Gauge> {
    limits
        .iter()
        .filter(|l| shown.includes(&l.window))
        .map(|l| {
            let (label, kind) = match &l.window {
                Window::Session => ("Session".to_string(), GaugeKind::Session),
                Window::Week => ("Week".to_string(), GaugeKind::Week),
                Window::WeekOf(name) => (format!("Week · {name}"), GaugeKind::Other),
                Window::Other(kind) => (kind.replace('_', " "), GaugeKind::Other),
            };
            let (percent, note) = match l.resets_ms {
                Some(at) if at <= now_ms => (0, "reset".to_string()),
                resets => {
                    let percent = l.percent.max(0.0).round() as u32;
                    let mut note = format!("{percent}% used");
                    if let Some(at) = resets {
                        note.push_str(&format!(" · resets {}", until(at - now_ms)));
                    }
                    (percent, note)
                }
            };
            Gauge {
                label,
                used: percent.min(100),
                left: format!("{}% left", 100u32.saturating_sub(percent)),
                note,
                kind,
                severity: l.severity,
            }
        })
        .collect()
}

/// `ms` milliseconds ahead, in the two largest whole units.
pub(crate) fn until(ms: u64) -> String {
    let min = ms / 60_000;
    let (h, m) = (min / 60, min % 60);
    let (d, dh) = (h / 24, h % 24);
    let days = match d {
        1 => "1 day".to_string(),
        d => format!("{d} days"),
    };
    match (d, h, m) {
        (0, 0, 0) => "in under a minute".into(),
        (0, 0, m) => format!("in {m} min"),
        (0, h, 0) => format!("in {h} h"),
        (0, h, m) => format!("in {h} h {m} min"),
        (_, _, _) if dh == 0 => format!("in {days}"),
        _ => format!("in {days} {dh} h"),
    }
}

/// What a link of Resources shows: what it is called, and a word on it.
pub fn shown_link(link: &Link, worktree: &Path, home: &Path) -> (String, String) {
    let id = || tsumugi_model::links::artifact_id(&link.target).unwrap_or(&link.target);
    match link.kind {
        LinkKind::Artifact => match &link.title {
            Some(t) => (t.clone(), id().to_string()),
            None => (id().to_string(), String::new()),
        },
        LinkKind::Url => {
            let bare = link
                .target
                .split_once("://")
                .map_or(&*link.target, |(_, r)| r);
            let host = bare.split(['/', '?', '#']).next().unwrap_or_default();
            let label = link.title.clone().unwrap_or_else(|| bare.to_string());
            (label, host.to_string())
        }
        LinkKind::File(touch) => {
            let path = Path::new(&link.target);
            let mut label = match (path.strip_prefix(worktree), path.strip_prefix(home)) {
                (Ok(rel), _) => rel.display().to_string(),
                (_, Ok(rel)) => format!("~/{}", rel.display()),
                _ => link.target.clone(),
            };
            if let Some(line) = link.line {
                label.push_str(&format!(":{line}"));
            }
            let word = match touch {
                Touch::Edited => "edited",
                Touch::Read => "read",
                Touch::Mentioned => "mentioned",
            };
            (label, word.to_string())
        }
    }
}

/// Where an image of Resources came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The console drew it: kept by its id, `width` by `height` pixels.
    Console { id: u64, width: u32, height: u32 },
    /// The session came across the file at `path`.
    File { path: String, touch: Touch },
}

/// An image of Resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    /// What tells it apart from every other row.
    pub key: String,
    pub source: Source,
    /// When it came up, in milliseconds since the Unix epoch.
    pub at_ms: Option<u64>,
    /// A small copy as a `data:` URL, when one could be made.
    pub thumb: Option<Arc<str>>,
}

impl Shot {
    pub fn console(id: u64, width: u32, height: u32, at_ms: u64, thumb: Option<Arc<str>>) -> Shot {
        Shot {
            // No path or address starts with a NUL, so no other row takes a
            // drawn image's place.
            key: format!("\0drawn {id:016x}"),
            source: Source::Console { id, width, height },
            at_ms: Some(at_ms),
            thumb,
        }
    }

    pub fn file(path: &str, touch: Touch, at_ms: Option<u64>, thumb: Option<Arc<str>>) -> Shot {
        Shot {
            key: path.to_string(),
            source: Source::File {
                path: path.to_string(),
                touch,
            },
            at_ms,
            thumb,
        }
    }
}

/// `shots` newest first; those of an unknown time keep their order last.
pub fn newest_first(mut shots: Vec<Shot>) -> Vec<Shot> {
    shots.sort_by_key(|s| (s.at_ms.is_none(), std::cmp::Reverse(s.at_ms)));
    shots
}

/// What an image of Resources shows: what it is called, and a word on
/// how the session came by it.
pub fn shown_shot(shot: &Shot, worktree: &Path, home: &Path) -> (String, String) {
    match &shot.source {
        Source::Console { width, height, .. } => {
            (format!("Image {width} × {height}"), "drawn".to_string())
        }
        Source::File { path, touch } => shown_link(&file_link(path, *touch), worktree, home),
    }
}

/// The file at `path` as a link, as the session came across it.
pub(super) fn file_link(path: &str, touch: Touch) -> Link {
    Link {
        kind: LinkKind::File(touch),
        target: path.to_string(),
        title: None,
        line: None,
    }
}

/// What a subagent shows: what it is called now, and how it
/// stands, how long it ran told at `now_ms`.
pub fn shown_agent(a: &Agent, now_ms: u64) -> (String, String) {
    let label = agent_title(a);
    let took = a
        .started_ms
        .map(|start| lasted(a.ended_ms.unwrap_or(now_ms).saturating_sub(start)));
    let tag = match (a.standing, took) {
        (Standing::Running, Some(t)) => format!("running {t}"),
        (Standing::Done, Some(t)) => format!("done in {t}"),
        (Standing::Failed, Some(t)) => format!("failed after {t}"),
        (Standing::Stopped, Some(t)) => format!("stopped after {t}"),
        (s, None) => standing_word(s).to_string(),
    };
    (label, tag)
}

pub fn agent_title(a: &Agent) -> String {
    match (&a.title, a.description.as_str()) {
        (Some(title), _) => title.clone(),
        (None, "") => "subagent".to_string(),
        (None, description) => description.to_string(),
    }
}

pub fn standing_word(s: Standing) -> &'static str {
    match s {
        Standing::Running => "running",
        Standing::Done => "done",
        Standing::Failed => "failed",
        Standing::Stopped => "stopped",
    }
}

/// `ms` milliseconds as seconds, minutes, or hours and minutes.
pub(super) fn lasted(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} s"),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}
