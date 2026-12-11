#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn a_primary_checkout_overrides_the_tasks_project_id() {
        let settings = Settings::parse(
            "[[finish.repositories]]\npath = '/r/api'\nfinish = 'merge'\n\
             [[finish.repositories]]\npath = '/r/web'\nfinish = 'pull_request'\n\
             [[finish.projects]]\nproject = 'project-id'\nfinish = 'pull_request'\n",
        )
        .unwrap();
        let finish = |path: &str, project| settings.finish.of(path.as_ref(), project);
        assert_eq!(finish("/r/api", Some("project-id")), Finish::Merge);
        assert_eq!(finish("/r/web", None), Finish::PullRequest);
        assert_eq!(finish("/r/db", Some("project-id")), Finish::PullRequest);
        assert_eq!(finish("/r/db", Some("project name")), Finish::Merge);
        assert_eq!(finish("/r/db", None), Finish::Merge);
        assert_eq!(
            Settings::parse(&toml::to_string_pretty(&settings).unwrap()).unwrap(),
            settings
        );
    }

    #[test]
    fn old_settings_finish_by_merging_and_unknown_choices_are_refused() {
        assert_eq!(
            Settings::parse("")
                .unwrap()
                .finish
                .of("/r/api".as_ref(), Some("p")),
            Finish::Merge
        );
        assert!(Settings::parse("[[finish.projects]]\nproject = 'p'\nfinish = 'push'").is_err());
    }
}
use std::path::Path;

use serde::{Deserialize, Serialize};

/// How a repository delivers the work committed in its worktree.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Finish {
    /// Merge into the primary checkout with the user's agreement.
    #[default]
    Merge,
    /// Publish the branch and hand off a draft pull request.
    PullRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryFinish {
    /// The repository's primary checkout, the directory holding its `.git`.
    pub path: String,
    /// How this repository finishes, overriding any project default.
    pub finish: Finish,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectFinish {
    /// The project's id, as shown by `tsumugi project list --json`.
    pub project: String,
    /// How the project's tasks finish where the repository has no override.
    pub finish: Finish,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FinishSettings {
    /// Repository overrides, one per `[[finish.repositories]]` table.
    pub repositories: Vec<RepositoryFinish>,
    /// Project defaults, one per `[[finish.projects]]` table.
    pub projects: Vec<ProjectFinish>,
}

impl FinishSettings {
    /// Resolve a repository's finish, using the project's id for task work.
    pub fn of(&self, primary: &Path, project: Option<&str>) -> Finish {
        self.repositories
            .iter()
            .find(|entry| Path::new(&entry.path) == primary)
            .map(|entry| entry.finish)
            .or_else(|| {
                let project = project?;
                self.projects
                    .iter()
                    .find(|entry| entry.project == project)
                    .map(|entry| entry.finish)
            })
            .unwrap_or_default()
    }
}
