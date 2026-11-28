//! The projects the user names, told to every window as the sessions are
//! read, and the changes made to them from a window or a command.
use std::path::{Path, PathBuf};

use tsumugi_model::project::{self, Project};
use tsumugi_protocol::TreeChange;

use crate::delegation::app::{root, with_store};
use crate::delegation::{Code, Error};
use crate::watch::Watched;

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    let projects = with_store(&root(), |store| store.projects())
        .await
        .map_err(|e| e.to_string())?;
    watched.record([TreeChange::Projects { projects }]);
    Ok(())
}

/// The folder the work host keeps for the task `task` of the project
/// `project`: where its leader runs and its worktrees are made.
pub(crate) fn task_folder(project: &str, task: &str) -> PathBuf {
    crate::paths::data_dir()
        .join("projects")
        .join(project)
        .join("tasks")
        .join(task)
}

/// Keep a new project named `name`.
pub(crate) async fn create(
    watched: &Watched,
    name: String,
    description: String,
) -> crate::delegation::Result<Project> {
    let id = tsumugi_model::SessionId::new().to_string();
    let made = with_store(&root(), move |store| {
        store.create_project(&id, &name, &description)
    })
    .await?;
    published(watched).await?;
    Ok(made)
}

/// Add the repository holding `dir` to the project `selector` names, as
/// `alias` or by its directory's name: the repository is known by its primary
/// checkout, whichever of its worktrees `dir` is in.
pub(crate) async fn add_repository(
    watched: &Watched,
    selector: String,
    dir: &Path,
    alias: Option<String>,
) -> crate::delegation::Result<Project> {
    let primary = tsumugi_vcs::worktree::primary(dir).await.map_err(|_| {
        Error::new(
            Code::Invalid,
            format!("{} is not in a Git repository", dir.display()),
        )
    })?;
    let alias = alias.unwrap_or_else(|| project::alias_for(&primary));
    let changed = with_store(&root(), move |store| {
        let id = store.project_named(&selector)?.id;
        store.add_project_repository(&id, &alias, &primary)
    })
    .await?;
    published(watched).await?;
    Ok(changed)
}

/// Do `change` to the project `selector` names, which the windows then show.
pub(crate) async fn change(
    watched: &Watched,
    selector: String,
    change: impl FnOnce(&mut crate::delegation::store::Store, &str) -> crate::delegation::Result<Project>
    + Send
    + 'static,
) -> crate::delegation::Result<Project> {
    let changed = with_store(&root(), move |store| {
        let id = store.project_named(&selector)?.id;
        change(store, &id)
    })
    .await?;
    published(watched).await?;
    Ok(changed)
}

async fn published(watched: &Watched) -> crate::delegation::Result<()> {
    publish(watched)
        .await
        .map_err(crate::delegation::Error::storage)
}

/// What a project says of itself to a command or an agent.
pub(crate) fn view(project: &Project) -> serde_json::Value {
    serde_json::json!({
        "id": project.id,
        "name": project.name,
        "description": project.description,
        "archived": project.archived,
        "repositories": project.repositories.iter().map(|m| serde_json::json!({
            "alias": m.alias,
            "path": m.path,
        })).collect::<Vec<_>>(),
    })
}
