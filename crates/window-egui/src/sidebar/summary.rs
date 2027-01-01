use tsumugi_core::{
    icons::Icon,
    sidebar::Counts,
    standing::Tone,
    state::ViewState,
    tree::{self, nav::Item},
};
use tsumugi_window_shared::summary::{self as shared, project_counts, project_tree, summarize};

pub type Count = (Icon, usize, Tone);

fn tone(label: &str) -> Tone {
    match label {
        "run" => Tone::Working,
        "wait" => Tone::Attention,
        "fail" => Tone::Error,
        _ => Tone::Idle,
    }
}

pub fn word(tone: Tone) -> Option<&'static str> {
    match tone {
        Tone::Working => Some("run"),
        Tone::Attention => Some("wait"),
        Tone::Error => Some("fail"),
        Tone::Idle => Some("idle"),
        _ => None,
    }
}

/// Every agent by state, in words, as the line over the lists says it.
pub fn totals(c: &Counts) -> (String, Vec<(Icon, Tone, String)>) {
    let total = c.total();
    let noun = if total == 1 { "agent" } else { "agents" };
    let states = shared::summary(c)
        .map(|(n, _, icon, label)| (icon, tone(label), format!("{n} {label}")))
        .collect();
    (format!("{total} {noun}"), states)
}

pub fn counts(c: &Counts) -> Vec<Count> {
    project_counts(c)
        .map(|(n, _, icon, label)| (icon, n, tone(label)))
        .collect()
}

pub fn heading(view: &ViewState, item: &Item) -> Vec<Count> {
    let env = item.environment();
    let work = view.hosts.work(env);
    let scope;
    let rows = if let Item::Project(_, id) = item {
        scope = project_tree(
            tree::listed(work),
            tree::listed_projects(work),
            tree::listed_issues(work),
            id,
        );
        &scope
    } else {
        view.tree.narrowed(env)
    };
    let marks = view.tree.completions.on(env);
    let bot = if matches!(item, Item::Heading(..)) && *env == view.tree.keeper() {
        shared::bot_heading(rows, tree::listed_projects(work), marks, item)
    } else {
        None
    };
    let Some(s) = bot.or_else(|| summarize(rows, tree::replies(work), marks, item)) else {
        return Vec::new();
    };
    // What states there are reads first; the totals give way first.
    let mut result: Vec<_> = s
        .states
        .into_iter()
        .filter_map(|(s, n)| Some((s.icon?, n, s.tone)))
        .collect();
    for (icon, n) in [
        (Icon::Message, s.sessions),
        (Icon::Terminal2, s.terminals),
        (Icon::FilePencil, s.neovims),
    ] {
        if n > 0 {
            result.push((icon, n, Tone::Idle));
        }
    }
    result
}
