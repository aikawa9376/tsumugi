//! Layout ownership is independent of the focused worktree.
use super::{Content, ContentView, Kept, Tab, kept_name};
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
    shown_of: Option<TabGroup>,
    away: Vec<(TabGroup, Content<Tab>)>,
}

impl Layouts {
    pub(super) fn index(
        &mut self,
        env: &EnvironmentId,
        tree: &tsumugi_model::Tree,
        projects: &[tsumugi_model::project::Project],
    ) {
        self.routes.retain(|(p, _)| &p.environment != env);
        let active = projects.iter().filter(|p| !p.archived);
        let mut add = |path: &PathBuf, g: TabGroup| {
            if !path.as_os_str().is_empty() {
                self.routes.push((Place::at(env, path), g))
            }
        };
        for p in active.clone() {
            let group = TabGroup::Project(env.to_string(), p.id.clone());
            add(&p.folder, group.clone());
            for b in &p.bots {
                add(&b.home, group.clone());
            }
            for r in &p.repositories {
                if r.environment.is_none() {
                    add(&r.path, group.clone());
                }
            }
        }
        for w in &tree.workspaces {
            let mut groups: Vec<_> = active
                .clone()
                .filter(|p| {
                    p.repositories
                        .iter()
                        .any(|r| r.path == w.root && r.environment.is_none())
                })
                .map(|p| TabGroup::Project(env.to_string(), p.id.clone()))
                .collect();
            if groups.is_empty() {
                groups.push(if w.scratch {
                    TabGroup::Scratch(env.to_string())
                } else {
                    TabGroup::Workspace(env.to_string(), w.root.clone())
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
    fn group(&self, place: &Place) -> TabGroup {
        let routes = self.routes.iter().filter(|(p, _)| {
            p.environment == place.environment && place.worktree.starts_with(&p.worktree)
        });
        routes
            .max_by_key(|(p, g)| {
                let project = matches!(g, TabGroup::Project(..));
                (
                    project,
                    p.worktree.as_os_str().len(),
                    matches!(g,TabGroup::Project(_,id) if Some(id)==self.selected.as_ref()),
                    Some(g) == self.shown_of.as_ref(),
                )
            })
            .map(|(_, g)| g.clone())
            .unwrap_or_else(|| {
                TabGroup::Workspace(place.environment.to_string(), place.worktree.clone())
            })
    }

    /// The first group inherits any layout restored without a group key.
    pub(super) fn go_to(&mut self, windows: &mut Content<Tab>, place: &TabGroup) {
        let Some(from) = self.shown_of.replace(place.clone()) else {
            return;
        };
        if from == *place {
            return;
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
    }
}

impl ContentView {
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
        kept
    }
    pub(super) fn restore_groups(
        &mut self,
        mut kept: Kept<String>,
        back: impl Fn(String) -> Option<Tab>,
    ) {
        self.layouts.shown_of = kept.group.take();
        self.layouts.away = std::mem::take(&mut kept.away)
            .into_iter()
            .filter_map(|mut k| {
                let group = k.group.take()?;
                let windows = Content::from_kept(k, &back);
                (!windows.is_empty()).then_some((group, windows))
            })
            .collect();
        self.windows = Content::from_kept(kept, back);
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
    fn project_folders_and_shared_repositories_follow_the_selected_project() {
        let mut view = ContentView::default();
        let group = TabGroup::Project(here().to_string(), "p".into());
        for (path, g) in [
            ("/repo", TabGroup::Project(here().to_string(), "q".into())),
            ("/repo", group.clone()),
            ("/project", group.clone()),
            ("/wt", group.clone()),
        ] {
            view.layouts.routes.push((Place::at(&here(), path), g));
        }
        view.layouts.selected = Some("p".into());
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
