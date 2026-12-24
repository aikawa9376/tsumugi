//! Which project each family of agents is headed by.
use std::collections::BTreeMap;
use std::path::Path;

use tsumugi_model::project::Project;
use tsumugi_model::{EnvironmentId, LocalIssue};

use super::{Counts, Identity, NodeKey, Row};
use crate::host::Hosts;
use crate::tree::{self, nav};

/// The projects the tree lists, in its order, and the tasks it lists under
/// them.
pub(super) struct Projects<'a> {
    keeper: &'a EnvironmentId,
    listed: Vec<&'a Project>,
    tasks: Vec<&'a LocalIssue>,
}

impl<'a> Projects<'a> {
    pub(super) fn of(hosts: &'a Hosts) -> Self {
        let work = hosts.own().work.as_ref();
        let projects = tree::listed_projects(work);
        Self {
            keeper: &hosts.environment,
            listed: projects.iter().filter(|p| !p.archived).collect(),
            tasks: nav::listed_tasks(tree::listed_issues(work), projects),
        }
    }

    /// The place among the projects of the one the tree lists a session
    /// under, which runs in the worktree at `path` of the workspace at
    /// `root`: its task's, its bot's, or else the first that names the
    /// repository or keeps the folder.
    pub(super) fn owner(
        &self,
        environment: &EnvironmentId,
        root: &Path,
        path: &Path,
    ) -> Option<usize> {
        let own = environment == self.keeper;
        let position = |id: &str| self.listed.iter().position(|p| p.id == id);
        if own && let Some(task) = self.tasks.iter().find(|t| path.starts_with(&t.dir)) {
            return position(task.project.as_deref()?);
        }
        let find = |holds: &dyn Fn(&Project) -> bool| self.listed.iter().position(|p| holds(p));
        find(&|p| own && p.bots.iter().any(|bot| bot.is_home(path)))
            .or_else(|| {
                find(&|p| {
                    p.repositories
                        .iter()
                        .any(|m| m.path == root && m.is_in(environment, self.keeper))
                })
            })
            .or_else(|| {
                find(&|p| own && !p.folder.as_os_str().is_empty() && root.starts_with(&p.folder))
            })
    }

    /// Put the `families` of `environment` into `rows`, each project's under
    /// its heading and those of none last. A family goes where its top goes,
    /// or, under a parent no longer listed, its first session.
    pub(super) fn group(
        &self,
        environment: &EnvironmentId,
        families: Vec<Vec<Row>>,
        owners: &BTreeMap<NodeKey, Option<usize>>,
        rows: &mut Vec<Row>,
    ) {
        let mut groups: BTreeMap<usize, Vec<Vec<Row>>> = BTreeMap::new();
        for family in families {
            let owner = family
                .iter()
                .find_map(|row| owners.get(&row.key))
                .copied()
                .flatten();
            groups
                .entry(owner.unwrap_or(self.listed.len()))
                .or_default()
                .push(family);
        }
        for (at, families) in groups {
            let project = self.listed.get(at);
            let key = NodeKey {
                environment: environment.clone(),
                identity: Identity::Project(project.map(|p| p.id.clone())),
            };
            let mut counts = Counts::default();
            for family in &families {
                counts.add(&family[0].counts);
            }
            rows.push(Row {
                key: key.clone(),
                heading: Some(project.map_or_else(|| "No project".into(), |p| p.name.clone())),
                session: None,
                standing: None,
                parent: None,
                depth: 0,
                children: families.len(),
                counts,
                open: true,
            });
            for mut family in families {
                family[0].parent = Some(key.clone());
                rows.append(&mut family);
            }
        }
    }
}
