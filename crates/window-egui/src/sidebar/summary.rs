use tsumugi_core::{
    icons::Icon,
    sidebar::Counts,
    standing::Tone,
    state::ViewState,
    tree::{self, nav::Item},
};
use tsumugi_window_shared::summary::{project_counts, project_tree, summarize};

pub type Count = (Icon, usize, Tone);

pub fn counts(c: &Counts) -> Vec<Count> {
    project_counts(c)
        .map(|(n, _, icon, label)| {
            (
                icon,
                n,
                match label {
                    "run" => Tone::Working,
                    "wait" => Tone::Attention,
                    "fail" => Tone::Error,
                    _ => Tone::Idle,
                },
            )
        })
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
    let Some(s) = summarize(
        rows,
        tree::replies(work),
        view.tree.completions.on(env),
        item,
    ) else {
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
