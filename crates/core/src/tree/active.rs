//! The tree while only what needs watching is listed: the work that runs,
//! waits or failed, under its project, and what started it above it.

use std::collections::HashSet;

use tsumugi_model::EnvironmentId;

use super::nav::{Folds, Item, Organized};

/// A session by where it is and its id.
pub(super) type SessionKey = (EnvironmentId, String);

/// What the listing knows of one row.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Facts {
    /// The session the row is, or, for a bot, stands for.
    pub session: Option<SessionKey>,
    /// The session that started it.
    pub starter: Option<SessionKey>,
    /// Whether its work runs, waits for the user or failed.
    pub active: bool,
    /// Whether it stays though it is not: the user is on it.
    pub held: bool,
}

struct Node {
    row: Item,
    facts: Facts,
    /// The task or the bot it is listed within.
    within: Option<usize>,
    /// The task it is part of, which a starter must share to be above it.
    task: Option<usize>,
}

/// The rows of `all`, every row of the tree unfolded, narrowed to what
/// `facts` calls active or held and what is above it: each project or
/// folder's row, then its bots, tasks and sessions, a session under the one
/// that started it. What `folds` closed hides what is under it.
pub(super) fn narrowed(
    all: &Organized,
    facts: impl Fn(&Item) -> Facts,
    folds: &Folds,
) -> Organized {
    let level = |row: &Item| all.levels.get(row).copied().unwrap_or(0);
    let mut out = Organized::default();
    let mut at = 0;
    while at < all.rows.len() {
        let head = &all.rows[at];
        let end = all.rows[at + 1..]
            .iter()
            .position(|row| level(row) == 0)
            .map_or(all.rows.len(), |n| at + 1 + n);
        group(
            &mut out,
            head,
            &all.rows[at + 1..end],
            &level,
            &facts,
            folds,
        );
        at = end;
    }
    out
}

fn group(
    out: &mut Organized,
    head: &Item,
    rows: &[Item],
    level: &dyn Fn(&Item) -> usize,
    facts: &dyn Fn(&Item) -> Facts,
    folds: &Folds,
) {
    let nodes = nodes(rows, level, facts);
    let parents = parents(&nodes);
    let mut kept = vec![false; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if node.facts.active || node.facts.held {
            let mut up = Some(i);
            while let Some(i) = up.filter(|i| !kept[*i]) {
                kept[i] = true;
                up = parents[i];
            }
        }
    }
    if !kept.contains(&true) && !facts(head).held {
        return;
    }
    out.push(head.clone(), 0);
    if folded(folds, head) {
        return;
    }
    let mut stack: Vec<(usize, usize)> = (0..nodes.len())
        .rev()
        .filter(|i| kept[*i] && parents[*i].is_none())
        .map(|i| (i, 1))
        .collect();
    while let Some((i, depth)) = stack.pop() {
        out.push(nodes[i].row.clone(), depth);
        if folded(folds, &nodes[i].row) {
            continue;
        }
        stack.extend(
            (0..nodes.len())
                .rev()
                .filter(|c| kept[*c] && parents[*c] == Some(i))
                .map(|c| (c, depth + 1)),
        );
    }
}

fn folded(folds: &Folds, row: &Item) -> bool {
    row.fold_key().is_some() && !folds.is_open(row)
}

/// The tasks, bots, sessions and terminals among `rows`, each session once: a row
/// gathered under a heading repeats one listed under its worktree.
fn nodes(
    rows: &[Item],
    level: &dyn Fn(&Item) -> usize,
    facts: &dyn Fn(&Item) -> Facts,
) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut seen = HashSet::new();
    let mut within: Option<(usize, usize)> = None;
    for row in rows {
        if within.is_some_and(|(_, at)| level(row) <= at) {
            within = None;
        }
        if matches!(row, Item::Gathered(_))
            || !matches!(
                row.own(),
                Item::Task(..) | Item::Bot(..) | Item::Session(..) | Item::Terminal(..)
            )
        {
            continue;
        }
        let facts = facts(row);
        if facts.session.clone().is_some_and(|key| !seen.insert(key)) {
            continue;
        }
        let holder = within.map(|(i, _)| i);
        let task = holder.filter(|i| matches!(nodes[*i].row.own(), Item::Task(..)));
        if matches!(row.own(), Item::Task(..) | Item::Bot(..)) {
            within = Some((nodes.len(), level(row)));
        }
        nodes.push(Node {
            row: row.clone(),
            facts,
            within: holder,
            task,
        });
    }
    nodes
}

/// What each node sits under: the session that started it, or else the task
/// or bot it is listed within.
fn parents(nodes: &[Node]) -> Vec<Option<usize>> {
    let mut parents: Vec<Option<usize>> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            node.facts
                .starter
                .as_ref()
                .and_then(|starter| {
                    nodes.iter().position(|n| {
                        n.facts.session.as_ref() == Some(starter) && n.task == node.task
                    })
                })
                .filter(|j| *j != i)
                .or(node.within)
        })
        .collect();
    // Sessions that say they started one another hang where they are listed.
    for i in 0..nodes.len() {
        let mut up = parents[i];
        for _ in 0..nodes.len() {
            up = up.and_then(|j| parents[j]);
        }
        if up.is_some() {
            parents[i] = nodes[i].within;
        }
    }
    parents
}

pub(super) fn cursor(
    before: &[Item],
    levels: &std::collections::HashMap<Item, usize>,
    after: &[Item],
    selected: Option<&Item>,
) -> Option<Item> {
    let selected = selected?;
    if after.contains(selected) {
        return Some(selected.clone());
    }
    let Some(at) = before.iter().position(|row| row == selected) else {
        return Some(selected.clone());
    };
    if let Some(row) = super::nav::standing_for(after, selected) {
        return Some(row);
    }
    let level = |row: &Item| levels.get(row).copied().unwrap_or_default();
    let depth = level(selected);
    let waiting = |row: &Item| matches!(row, Item::Waiting(..));
    let within = |row: &&Item| waiting(row) == waiting(selected) && level(row) >= depth;
    let remaining: HashSet<_> = after.iter().collect();
    let sibling = |row: &&Item| level(row) == depth && remaining.contains(*row);
    let listed = |row: &&Item| !waiting(row) && remaining.contains(*row);
    let mut below = before[at + 1..].iter();
    let mut above = before[..at].iter().rev();
    below
        .clone()
        .take_while(within)
        .find(sibling)
        .or_else(|| above.clone().take_while(within).find(sibling))
        .or_else(|| above.find(listed))
        .or_else(|| below.find(listed))
        .or_else(|| after.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::here;
    use crate::tree::nav::ProjectPart;

    fn session(id: &str) -> Item {
        Item::Session(here(), id.into())
    }

    fn project(id: &str) -> Item {
        Item::Project(here(), id.into())
    }

    fn part(part: ProjectPart) -> Item {
        Item::ProjectPart(here(), "p".into(), part)
    }

    fn tree(rows: &[(Item, usize)]) -> Organized {
        let mut out = Organized::default();
        for (row, level) in rows {
            out.push(row.clone(), *level);
        }
        out
    }

    /// Sessions named in `active` are; `b>a` says `a` started `b`.
    fn facts<'a>(active: &'a [&str], started: &'a [(&str, &str)]) -> impl Fn(&Item) -> Facts + 'a {
        move |row| {
            let id = match row.own() {
                Item::Session(_, id) | Item::Task(_, id) | Item::Bot(_, _, id) => id.as_str(),
                _ => return Facts::default(),
            };
            let key = |id: &str| (here(), id.to_owned());
            Facts {
                session: (!matches!(row.own(), Item::Task(..))).then(|| key(id)),
                starter: started
                    .iter()
                    .find(|(child, _)| *child == id)
                    .map(|(_, parent)| key(parent)),
                active: active.contains(&id),
                held: false,
            }
        }
    }

    fn listed(out: &Organized) -> Vec<(Item, usize)> {
        out.rows
            .iter()
            .map(|row| (row.clone(), out.levels[row]))
            .collect()
    }

    fn bot(id: &str) -> Item {
        Item::Bot(here(), "p".into(), id.into())
    }

    fn sample() -> Organized {
        tree(&[
            (project("p"), 0),
            (part(ProjectPart::Tasks), 1),
            (Item::Task(here(), "t".into()), 2),
            (Item::InTask("t".into(), Box::new(session("leader"))), 3),
            (part(ProjectPart::Bots), 1),
            (bot("home"), 2),
            (part(ProjectPart::Repositories), 1),
            (session("worker"), 4),
            (session("quiet"), 4),
            (part(ProjectPart::Issues), 1),
            (project("still"), 0),
            (session("idle"), 2),
        ])
    }

    #[test]
    fn only_active_work_is_listed_under_its_project_without_middle_headings() {
        let out = narrowed(&sample(), facts(&["worker"], &[]), &Folds::default());
        assert_eq!(listed(&out), [(project("p"), 0), (session("worker"), 1)]);
    }

    #[test]
    fn an_idle_starter_stays_above_the_active_work_it_started() {
        let out = narrowed(
            &sample(),
            facts(&["worker"], &[("worker", "home")]),
            &Folds::default(),
        );
        assert_eq!(
            listed(&out),
            [(project("p"), 0), (bot("home"), 1), (session("worker"), 2)]
        );
    }

    #[test]
    fn a_task_keeps_what_runs_in_it_under_itself_even_when_started_from_outside() {
        let leader = Item::InTask("t".into(), Box::new(session("leader")));
        let out = narrowed(
            &sample(),
            facts(&["leader"], &[("leader", "home")]),
            &Folds::default(),
        );
        assert_eq!(
            listed(&out),
            [
                (project("p"), 0),
                (Item::Task(here(), "t".into()), 1),
                (leader, 2)
            ]
        );
    }

    #[test]
    fn a_folded_row_hides_what_is_under_it() {
        let mut folds = Folds::default();
        folds.set(&project("p"), false);
        let out = narrowed(&sample(), facts(&["worker"], &[]), &folds);
        assert_eq!(listed(&out), [(project("p"), 0)]);
    }

    #[test]
    fn a_session_listed_twice_is_listed_once() {
        let all = tree(&[
            (project("p"), 0),
            (Item::Gathered(Box::new(session("a"))), 2),
            (session("a"), 3),
        ]);
        let out = narrowed(&all, facts(&["a"], &[]), &Folds::default());
        assert_eq!(listed(&out), [(project("p"), 0), (session("a"), 1)]);
    }

    #[test]
    fn sessions_that_say_they_started_one_another_are_still_listed() {
        let all = tree(&[(project("p"), 0), (session("a"), 1), (session("b"), 1)]);
        let out = narrowed(
            &all,
            facts(&["a"], &[("a", "b"), ("b", "a")]),
            &Folds::default(),
        );
        assert_eq!(out.rows.len(), 2);
    }

    #[test]
    fn the_only_child_leaves_the_cursor_on_its_parent() {
        let before = [project("p"), session("a"), project("q")];
        let after = [project("p"), project("q")];
        let at = session("a");
        let levels = [(session("a"), 1)].into_iter().collect();
        assert_eq!(
            cursor(&before, &levels, &after, Some(&at)),
            Some(project("p"))
        );
        assert_eq!(cursor(&before, &levels, &[], Some(&at)), None);
        // One not listed yet, as a session just started, is waited for.
        let ahead = session("new");
        assert_eq!(cursor(&before, &levels, &after, Some(&ahead)), Some(ahead));
    }
}

#[cfg(test)]
mod listing {
    use tsumugi_model::State;

    use super::*;
    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use crate::testing::{here, listing, session, session_tab, show_in};
    use crate::tree::Organize;

    fn listed(working: State) -> Scenario {
        Scenario::new().event(listing([
            session("busy").cwd("/r").state(working),
            session("rest").cwd("/r").state(State::Idle),
            session("away").cwd("/r").state(State::Idle),
        ]))
    }

    fn row(id: &str) -> Item {
        Item::Session(here(), id.into())
    }

    fn folder() -> Item {
        Item::Workspace(here(), "/r".into())
    }

    fn rows(run: &Scenario) -> Vec<Item> {
        run.state().tree.rows().to_vec()
    }

    #[test]
    fn turning_it_on_lists_the_active_work_under_its_folder_and_keeps_the_choice() {
        let before = listed(State::Working);
        let run = before
            .send(Msg::TreeSelect(Some(row("rest"))))
            .send(Msg::TreeActiveOnly);
        assert_eq!(rows(&run), [folder(), row("busy")]);
        assert_eq!(run.state().tree.selected, Some(row("busy")));
        assert!(run.effects().iter().any(|e| matches!(
            e,
            crate::effect::Effect::KeepOrganize(kept) if kept.active_only
        )));
    }

    #[test]
    fn turning_it_off_brings_back_the_tree_folded_as_it_was() {
        let folded = listed(State::Working).send(Msg::TreeFoldToggle(folder()));
        let whole = rows(&folded);
        let run = folded.send(Msg::TreeActiveOnly);
        assert_eq!(rows(&run), [folder(), row("busy")]);
        let run = run.send(Msg::TreeActiveOnly);
        assert_eq!(rows(&run), whole);
    }

    #[test]
    fn a_row_that_stops_being_active_stays_while_the_cursor_is_on_it() {
        let run = listed(State::Working)
            .send(Msg::TreeActiveOnly)
            .send(Msg::TreeSelect(Some(row("busy"))))
            .event(listing([
                session("busy").cwd("/r").state(State::Idle),
                session("rest").cwd("/r").state(State::Working),
            ]));
        assert!(rows(&run).contains(&row("busy")));
        let run = run.send(Msg::TreeSelect(Some(row("rest"))));
        assert_eq!(rows(&run), [folder(), row("rest")]);
    }

    #[test]
    fn a_row_shown_in_the_focused_window_stays_until_the_window_leaves_it() {
        let run = listed(State::Working)
            .send(Msg::TreeActiveOnly)
            .send(show_in(session_tab("busy"), "/r"))
            .send(Msg::TreeSelect(Some(folder())))
            .event(listing([session("busy").cwd("/r").state(State::Idle)]));
        assert_eq!(rows(&run), [folder(), row("busy")]);
    }

    #[test]
    fn an_idle_session_the_cursor_is_taken_to_is_listed_while_it_is_there() {
        use crate::content::Area;
        use crate::sidebar::Panel;
        let run = listed(State::Working)
            .send(Msg::TreeActiveOnly)
            .send(show_in(session_tab("rest"), "/r"))
            .send(Msg::Focus(Area::Console))
            .send(Msg::SidebarPanel(Panel::Tree));
        assert_eq!(run.state().tree.selected, Some(row("rest")));
        assert!(rows(&run).contains(&row("rest")));
        let run = run
            .send(show_in(session_tab("busy"), "/r"))
            .send(Msg::TreeSelect(Some(folder())));
        assert_eq!(rows(&run), [folder(), row("busy")]);
    }

    #[test]
    fn nothing_active_lists_nothing() {
        let run = listed(State::Idle).send(Msg::TreeActiveOnly);
        assert!(rows(&run).is_empty());
        assert_eq!(run.state().tree.selected, None);
    }

    #[test]
    fn an_arrangement_saved_without_the_choice_loads_with_it_off() {
        let old = Organize::from_json(br#"{"sort":"name"}"#).unwrap();
        assert!(!old.active_only);
        let mut on = Organize::default();
        on.active_only = true;
        assert!(
            Organize::from_json(on.to_json().as_bytes())
                .unwrap()
                .active_only
        );
    }

    #[test]
    fn a_heading_that_holds_nothing_is_folded_and_the_fold_key_goes_past_it() {
        use crate::tree::Key;
        use crate::tree::nav::ProjectPart;
        let run =
            Scenario::new().event(listing(Vec::<tsumugi_model::Session>::new()).with(|work| {
                work.tree.projects = vec![tsumugi_model::testing::project("p1", "tsumugi").build()];
            }));
        let tasks = Item::ProjectPart(here(), "p1".into(), ProjectPart::Tasks);
        assert!(run.state().tree.is_empty_heading(&tasks));
        assert!(!run.state().tree.is_open(&tasks));
        let run = run
            .send(Msg::TreeSelect(Some(tasks)))
            .send(Msg::TreeKey(Key::Fold));
        assert_eq!(
            run.state().tree.selected,
            Some(Item::Project(here(), "p1".into()))
        );
    }
}
