//! Layout ownership is independent of the focused worktree.
use super::{Content, ContentView, Grouped, Kept, Tab, kept_name};
use crate::tree::Place;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tsumugi_model::EnvironmentId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum TabGroup {
    Project(String, String),
    Workspace(String, PathBuf),
    Scratch(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Layouts {
    pub(crate) selected: Option<String>,
    routes: Vec<(Place, TabGroup)>,
    pub(super) shown_of: Option<TabGroup>,
    recent: Vec<TabGroup>,
    away: Vec<(TabGroup, Content<Tab>)>,
}

impl Layouts {
    pub(super) fn index(
        &mut self,
        env: &EnvironmentId,
        keeper: &EnvironmentId,
        tree: &tsumugi_model::Tree,
        projects: &[tsumugi_model::project::Project],
        issues: &[tsumugi_model::LocalIssue],
    ) {
        self.routes.retain(|(p, _)| &p.environment != env);
        let active = projects.iter().filter(|p| !p.archived);
        let mut add = |path: &PathBuf, g: TabGroup| {
            if !path.as_os_str().is_empty() {
                self.routes.push((Place::at(env, path), g))
            }
        };
        for p in active.clone() {
            let group = TabGroup::Project(keeper.to_string(), p.id.clone());
            if env == keeper {
                for task in issues.iter().filter(|t| t.project.as_ref() == Some(&p.id)) {
                    add(&task.dir, group.clone());
                }
                add(&p.folder, group.clone());
                for b in &p.bots {
                    add(&b.home, group.clone());
                }
            }
            for r in &p.repositories {
                if r.is_in(env, keeper) {
                    add(&r.path, group.clone());
                }
            }
        }
        for w in &tree.workspaces {
            let root = if crate::tree::nav::taken_apart(w) {
                &w.worktrees[0].worktree.repo
            } else {
                &w.root
            };
            let mut groups: Vec<_> = active
                .clone()
                .filter(|p| {
                    p.repositories
                        .iter()
                        .any(|r| &r.path == root && r.is_in(env, keeper))
                })
                .map(|p| TabGroup::Project(keeper.to_string(), p.id.clone()))
                .collect();
            if groups.is_empty() {
                groups.push(if w.scratch {
                    TabGroup::Scratch(env.to_string())
                } else {
                    TabGroup::Workspace(env.to_string(), root.clone())
                });
            }
            for g in groups {
                add(&w.root, g.clone());
                for wt in &w.worktrees {
                    add(&wt.worktree.path, g.clone());
                }
            }
        }
    }
    pub(super) fn group(&self, place: &Place) -> TabGroup {
        self.group_for(place, None)
    }

    fn group_for(&self, place: &Place, saved: Option<&TabGroup>) -> TabGroup {
        self.routed(place, saved).unwrap_or_else(|| {
            TabGroup::Workspace(place.environment.to_string(), place.worktree.clone())
        })
    }

    /// The group of a listed workspace or project `place` lies in.
    fn routed(&self, place: &Place, saved: Option<&TabGroup>) -> Option<TabGroup> {
        let routes = self.routes.iter().filter(|(p, _)| {
            p.environment == place.environment && place.worktree.starts_with(&p.worktree)
        });
        routes
            .max_by_key(|(p, g)| {
                let project = matches!(g, TabGroup::Project(..));
                (
                    project,
                    p.worktree.as_os_str().len(),
                    Some(g) == saved,
                    matches!(g,TabGroup::Project(_,id) if Some(id)==self.selected.as_ref()),
                    Some(g) == self.shown_of.as_ref(),
                )
            })
            .map(|(_, g)| g.clone())
    }

    pub(super) fn go_to(&mut self, windows: &mut Content<Tab>, place: &TabGroup) {
        let Some(from) = self.shown_of.replace(place.clone()) else {
            return;
        };
        if from == *place {
            return;
        }
        self.recent.retain(|g| g != place && *g != from);
        if !windows.is_empty() {
            self.recent.insert(0, from.clone());
        }
        let next = self
            .away
            .iter()
            .position(|(p, _)| p == place)
            .map(|at| self.away.remove(at).1)
            .unwrap_or_default();
        windows.preview = None;
        let put_away = std::mem::replace(windows, next);
        if !put_away.is_empty() {
            self.away.push((from, put_away));
        }
    }

    fn trim_recent(&mut self) {
        self.recent
            .retain(|group| self.away.iter().any(|(g, c)| g == group && !c.is_empty()));
    }

    pub(super) fn destination(
        &self,
        order: &[TabGroup],
        forward: Option<bool>,
        online: impl Fn(&EnvironmentId) -> bool,
    ) -> Option<TabGroup> {
        let available = |group: &TabGroup| {
            self.away.iter().any(|(g, c)| {
                g == group && c.focused().is_some_and(|tab| online(tab.environment()))
            })
        };
        let Some(forward) = forward else {
            return self
                .recent
                .iter()
                .find(|g| order.contains(g) && available(g))
                .cloned();
        };
        let n = order.len();
        let at = order.iter().position(|g| Some(g) == self.shown_of.as_ref());
        (0..n)
            .map(|i| {
                let index = if forward {
                    (at.map_or(0, |a| a + 1) + i) % n
                } else {
                    (at.unwrap_or(n) + n - 1 - i) % n
                };
                &order[index]
            })
            .find(|g| available(g))
            .cloned()
    }

    pub(super) fn away_for(&mut self, group: TabGroup) -> &mut Content<Tab> {
        let index = self
            .away
            .iter()
            .position(|(g, _)| *g == group)
            .unwrap_or_else(|| {
                self.away.push((group, Content::default()));
                self.away.len() - 1
            });
        &mut self.away[index].1
    }

    /// Every layout put away.
    pub(super) fn each(&self) -> impl Iterator<Item = &Content<Tab>> {
        self.away.iter().map(|(_, c)| c)
    }

    /// Change every layout put away with `f`, dropping those left empty.
    pub(super) fn edit(&mut self, f: impl Fn(&mut Content<Tab>)) {
        for (_, c) in &mut self.away {
            f(c);
        }
        self.away.retain(|(_, c)| !c.is_empty());
        self.trim_recent();
    }
}

impl ContentView {
    pub(super) fn find_live(&mut self, thing: &Tab) -> bool {
        if !thing.is_unique() {
            return false;
        }
        if !self.windows.shows_anywhere(thing) {
            let Some((group, _)) = self
                .layouts
                .away
                .iter()
                .find(|(_, c)| c.shows_anywhere(thing))
            else {
                return false;
            };
            let group = group.clone();
            self.layouts.go_to(&mut self.windows, &group);
        }
        true
    }

    pub(super) fn keep_groups(&self) -> Kept<String> {
        let mut kept = self.windows.kept(kept_name);
        kept.group = self.layouts.shown_of.clone();
        kept.away = self
            .layouts
            .away
            .iter()
            .filter_map(|(group, c)| {
                let mut k = c.kept(kept_name);
                k.group = Some(group.clone());
                (!k.tabs.is_empty()).then_some(k)
            })
            .collect();
        kept.recent = self
            .layouts
            .recent
            .iter()
            .filter(|g| kept.away.iter().any(|k| k.group.as_ref() == Some(*g)))
            .cloned()
            .collect();
        kept
    }
    pub(super) fn restore_groups(
        &mut self,
        mut kept: Kept<String>,
        back: impl Fn(String) -> Option<Tab>,
    ) {
        self.layouts.shown_of = kept.group.take();
        self.layouts.recent = std::mem::take(&mut kept.recent);
        let away = std::mem::take(&mut kept.away);
        let mut seen = std::collections::HashSet::new();
        self.windows = Content::restore_unique(kept, &back, &mut seen);
        self.layouts.away = away
            .into_iter()
            .filter_map(|mut k| {
                let group = k.group.take()?;
                let windows = Content::restore_unique(k, &back, &mut seen);
                (!windows.is_empty()).then_some((group, windows))
            })
            .collect();
        self.layouts.trim_recent();
    }

    pub(super) fn regroup(&mut self, place: impl Fn(&Tab) -> Option<Place>) {
        let mut groups: Vec<Kept<Tab>> = Vec::new();
        let mut renamed = Vec::new();
        let mut shown = self.layouts.shown_of.clone();
        let current = std::iter::once((shown.clone(), std::mem::take(&mut self.windows)));
        let away = std::mem::take(&mut self.layouts.away)
            .into_iter()
            .map(|(g, c)| (Some(g), c));
        for (source, (saved, windows)) in current.chain(away).enumerate() {
            // Rebuild window IDs because separate layouts can use the same IDs.
            let kept = windows.kept(|tab| Some(tab.clone()));
            // A session waiting for its host may not have a listed place yet.
            let fallback = saved.clone().or_else(|| {
                windows
                    .current()
                    .into_iter()
                    .chain(windows.tabs())
                    .find_map(|tab| place(&tab.focused().shows))
                    .map(|p| self.layouts.group(&p))
            });
            for (index, (tab, layout)) in windows.tabs().iter().zip(kept.tabs).enumerate() {
                let group = place(&tab.focused().shows)
                    .map(|p| match &saved {
                        // A shell docked from the home folder stays where it was put.
                        Some(group) => self
                            .layouts
                            .routed(&p, Some(group))
                            .unwrap_or_else(|| group.clone()),
                        None => self.layouts.group(&p),
                    })
                    .or_else(|| fallback.clone());
                let at = groups
                    .iter()
                    .position(|k| k.group == group)
                    .unwrap_or_else(|| {
                        groups.push(Kept {
                            group: group.clone(),
                            ..Default::default()
                        });
                        groups.len() - 1
                    });
                let target = &mut groups[at];
                if index == kept.current {
                    if source == 0 {
                        shown = group.clone();
                    } else if let (Some(old), Some(new)) = (&saved, &group) {
                        renamed.push((old.clone(), new.clone()));
                    }
                    if source == 0 || shown != group {
                        target.current = target.tabs.len();
                    }
                }
                target.tabs.push(layout);
            }
        }
        for old in std::mem::take(&mut self.layouts.recent) {
            let next = renamed
                .iter()
                .find(|(g, _)| *g == old)
                .map_or(old, |(_, g)| g.clone());
            if Some(&next) != shown.as_ref() && !self.layouts.recent.contains(&next) {
                self.layouts.recent.push(next);
            }
        }
        self.layouts.shown_of = shown.clone();
        for mut kept in groups {
            let group = kept.group.take();
            let windows = Content::from_kept(kept, Some);
            if group == shown {
                self.windows = windows;
            } else if let Some(group) = group {
                self.layouts.away.push((group, windows));
            }
        }
        self.layouts.trim_recent();
    }

    /// Show the layout of `place` and make it what the middle is of; what is
    /// opened next opens in it.
    pub(crate) fn go_to_place(&mut self, place: Place) {
        let group = self.layouts.group(&place);
        self.layouts.go_to(&mut self.windows, &group);
        self.place = Some(place);
    }

    /// Everything some window shows, in the layout shown or in one put away.
    pub fn shown_in_layouts(&self) -> Vec<&Tab> {
        let mut out = self.windows.shown();
        for tab in self.layouts.each().flat_map(|c| c.shown()) {
            if !out.contains(&tab) {
                out.push(tab);
            }
        }
        out
    }

    /// Whether some window of the layout shown or of one put away shows
    /// `thing`.
    pub fn shows_in_any_layout(&self, thing: &Tab) -> bool {
        self.windows.shows_anywhere(thing) || self.layouts.each().any(|c| c.shows_anywhere(thing))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Kept;
    use super::*;
    use crate::testing::{here, session_tab};
    #[test]
    fn parked_layouts_survive_a_round_trip_and_old_layouts_still_load() {
        let old: Kept<String> = serde_json::from_str(r#"{"tabs":[],"current":0}"#).unwrap();
        assert!(old.away.is_empty());
        let mut view = ContentView::default();
        for id in ["a", "b"] {
            view.go_to_place(Place::at(&here(), id));
            view.windows.open(session_tab(id));
        }
        let json = serde_json::to_string(&view.keep_groups()).unwrap();
        let mut restored = ContentView::default();
        restored.restore_groups(serde_json::from_str(&json).unwrap(), |s| {
            super::super::from_kept(&s, &here())
        });
        assert_eq!(restored.active(), Some(&session_tab("b")));
        restored.go_to_place(Place::at(&here(), "a"));
        assert_eq!(restored.active(), Some(&session_tab("a")));
    }
    #[test]
    fn place_history_survives_regrouping_and_a_different_storage_order() {
        let mut view = ContentView::default();
        for id in ["a", "b", "c"] {
            view.go_to_place(Place::at(&here(), id));
            view.windows.open(session_tab(id));
        }
        let mut kept = view.keep_groups();
        kept.away.reverse();
        let mut restored = ContentView::default();
        restored.restore_groups(kept, |s| super::super::from_kept(&s, &here()));
        restored.regroup(|tab| match tab {
            Tab::Session(_, id) => Some(Place::at(&here(), id.as_str())),
            _ => None,
        });
        let group = |id: &str| TabGroup::Workspace(here().to_string(), id.into());
        assert_eq!(restored.keep_groups().recent, [group("b"), group("a")]);
        restored
            .layouts
            .edit(|c| c.close_showing(|t| t == &session_tab("b")));
        assert_eq!(restored.keep_groups().recent, [group("a")]);
    }

    #[test]
    fn names_survive_regrouping_split_tabs() {
        let mut view = ContentView::default();
        view.windows.open(session_tab("a"));
        view.windows
            .split(crate::content::Axis::Row, session_tab("b"));
        let key = view.windows.current().unwrap().key();
        view.windows.rename_tab(key, Some("pair".into()));
        view.regroup(|_| Some(Place::at(&here(), "/a")));
        assert_eq!(view.windows.current().unwrap().shown_title(), Some("pair"));
    }

    #[test]
    fn a_tab_in_a_folder_nothing_lists_stays_in_the_group_it_was_put_in() {
        let mut view = ContentView::default();
        view.go_to_place(Place::at(&here(), "/a"));
        view.windows.open(session_tab("docked"));
        let group = view.layouts.shown_of.clone();
        view.regroup(|_| Some(Place::at(&here(), "/home/me")));
        assert_eq!(view.layouts.shown_of, group);
        assert_eq!(view.active(), Some(&session_tab("docked")));
    }
    #[test]
    fn project_folders_and_shared_repositories_follow_the_selected_project() {
        let mut view = ContentView::default();
        let group = TabGroup::Project(here().to_string(), "p".into());
        let projects:Vec<tsumugi_model::project::Project>=serde_json::from_str(r#"[
 {"id":"p","name":"one","folder":"/project","repositories":[{"alias":"a","path":"/repo"},{"alias":"b","path":"/wt"},{"alias":"remote","environment":"remote","path":"/remote"}]},
 {"id":"q","name":"two","repositories":[{"alias":"a","path":"/repo"}]}]"#).unwrap();
        let remote = EnvironmentId::new("remote");
        for env in [here(), remote.clone()] {
            view.layouts.index(
                &env,
                &here(),
                &tsumugi_model::Tree::default(),
                &projects,
                &[],
            );
        }
        assert_eq!(view.layouts.group(&Place::at(&remote, "/remote")), group);
        view.layouts.selected = Some("p".into());
        let shared = Place::at(&here(), "/repo");
        let other = TabGroup::Project(here().to_string(), "q".into());
        assert_eq!(view.layouts.group_for(&shared, Some(&other)), other);
        for path in [
            "/project/bots/a",
            "/project/bots/b",
            "/project/tasks/t",
            "/project/tasks/t/worker",
            "/repo",
            "/wt",
        ] {
            view.go_to_place(Place::at(&here(), path));
            view.windows.open(session_tab(path));
            assert_eq!(view.layouts.shown_of.as_ref(), Some(&group));
            assert_eq!(view.place, Some(Place::at(&here(), path)));
        }
        assert_eq!(view.windows.tabs().len(), 6);
    }
}
