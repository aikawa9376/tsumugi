//! The projects the user names, told to every window as the sessions are
//! read, and the changes made to them from a window or a command.
use std::path::{Path, PathBuf};

use tsumugi_model::project::{self, Project, TaskMember};
use tsumugi_protocol::TreeChange;

use crate::delegation::app::{root, with_store};
use crate::delegation::store::Claim;
use crate::delegation::{Code, Error};
use crate::watch::Watched;

/// Tell the windows the projects as they are kept, and hand them back.
pub(crate) async fn publish(watched: &Watched) -> Result<Vec<Project>, String> {
    let mut projects = with_store(&root(), |store| store.projects())
        .await
        .map_err(|e| e.to_string())?;
    let root = projects_root();
    for project in &mut projects {
        project.folder = root.join(&project.id);
        crate::bots::homed(project, &root);
    }
    watched.record([TreeChange::Projects {
        projects: projects.clone(),
    }]);
    Ok(projects)
}

/// The repositories of this work host's own environment of every project
/// not archived, which the tree keeps whether anything runs in them or not,
/// so that one taken out of its project, or of one archived, stays listed as
/// a project of its own.
pub(crate) fn listed_repositories(projects: &[Project]) -> Vec<PathBuf> {
    projects
        .iter()
        .filter(|p| !p.archived)
        .flat_map(|p| {
            p.repositories
                .iter()
                .filter(|m| m.environment.is_none())
                .map(|m| m.path.clone())
        })
        .collect()
}

/// Linked worktrees directly in a task folder, including idle worker
/// worktrees. A failed directory reading does not mean there are none.
pub(crate) async fn task_worktree_paths(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let folder = folder.to_path_buf();
    crate::environment::spawn_blocking(move || {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                let path = entry.path();
                match std::fs::symlink_metadata(path.join(".git")) {
                    Ok(meta) if meta.is_file() => paths.push(path),
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        paths.sort();
        Ok(paths)
    })
    .await
    .map_err(std::io::Error::other)?
}

/// The folder the work host keeps the projects' tasks in.
pub(crate) fn projects_root() -> PathBuf {
    crate::paths::data_dir().join("projects")
}

/// Whether `dir` is in a folder the work host keeps itself under the projects'
/// `root`: a task's folder or what is made in it, such as its worktrees, or a
/// bot's home. Agents are not asked to trust these, as the host made them;
/// no other folder is, whatever lies beside them.
pub(crate) fn is_kept(root: &Path, dir: &Path) -> bool {
    let Ok(below) = dir.strip_prefix(root) else {
        return false;
    };
    let mut parts = below.components().map(|c| c.as_os_str());
    let (_project, Some(kind), Some(_owner)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    kind == "tasks" || kind == "bots"
}

/// [`is_kept`] for the folder the host keeps the projects in, as `dir` stands
/// after links are followed.
pub(crate) fn keeps(dir: &Path) -> bool {
    let canonical =
        |path: &Path| tsumugi_sys::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    is_kept(&canonical(&projects_root()), &canonical(dir))
}

/// What keeps the resources kept from `dir`: the repository or directory
/// holding it, as for any workspace, or, for a directory of a project's
/// folder outside any repository, as a task's folder is, the project's
/// folder, so the project's own resources are kept once for all its tasks.
pub(crate) async fn resource_owner(dir: &Path) -> PathBuf {
    if tsumugi_vcs::inspect(dir).await.is_none()
        && let Some(folder) = folder_holding(&projects_root(), dir)
    {
        return folder;
    }
    crate::workspaces::root_of(dir).await
}

/// The folder of the project under `root` that holds `dir`.
fn folder_holding(root: &Path, dir: &Path) -> Option<PathBuf> {
    let root = tsumugi_sys::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let id = dir.strip_prefix(&root).ok()?.components().next()?;
    Some(root.join(id))
}

/// What a script set up in a task's worktree at `worktree` is told of the
/// task, so the servers, databases and containers it names can be told apart
/// from other tasks': its id, its folder, and the first of a hundred ports
/// chosen from its id. Nothing for a worktree of no task.
pub(crate) fn task_environment(root: &Path, worktree: &Path) -> Vec<(String, String)> {
    let Ok(below) = worktree.strip_prefix(root) else {
        return Vec::new();
    };
    let parts: Vec<_> = below.components().collect();
    let [project, tasks, task, ..] = parts.as_slice() else {
        return Vec::new();
    };
    if tasks.as_os_str() != "tasks" {
        return Vec::new();
    }
    let task = task.as_os_str().to_string_lossy().into_owned();
    let folder = root.join(project).join("tasks").join(&task);
    // FNV-1a, so the port stays the same from one run to the next.
    let hash = task.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let port = 20_000 + (hash % 400) * 100;
    vec![
        ("TSUMUGI_TASK_ID".into(), task),
        (
            "TSUMUGI_TASK_FOLDER".into(),
            folder.to_string_lossy().into_owned(),
        ),
        ("TSUMUGI_TASK_PORT_BASE".into(), port.to_string()),
    ]
}

/// The folder the work host keeps for the task `task` of the project
/// `project`: where its leader runs and its worktrees are made.
pub(crate) fn task_folder(project: &str, task: &str) -> PathBuf {
    projects_root().join(project).join("tasks").join(task)
}

/// Keep a new project of `id` named `name`.
pub(crate) async fn create(
    watched: &Watched,
    id: String,
    name: String,
    description: String,
) -> crate::delegation::Result<Project> {
    if id.parse::<tsumugi_model::SessionId>().is_err() {
        return Err(Error::new(
            Code::Invalid,
            "A project needs an id Tsumugi made",
        ));
    }
    let folder = projects_root().join(&id);
    let made = with_store(&root(), move |store| {
        store.create_project(&id, &name, &description)
    })
    .await?;
    // Its own resources are kept for its folder, which is there before its
    // first task.
    if let Err(error) = std::fs::create_dir_all(&folder) {
        tracing::warn!(%error, folder = %folder.display(), "cannot make the project's folder");
    }
    published(watched).await?;
    Ok(made)
}

/// Add the repository holding `dir` to the project `selector` names, as
/// `alias` or by its directory's name: the repository is known by its primary
/// checkout, whichever of its worktrees `dir` is in. One of another
/// `environment` is taken as the primary checkout it names, since only that
/// environment's work host can look into it.
pub(crate) async fn add_repository(
    watched: &Watched,
    selector: String,
    dir: &Path,
    alias: Option<String>,
    environment: Option<String>,
) -> crate::delegation::Result<Project> {
    let primary = match &environment {
        Some(_) => dir.to_path_buf(),
        None => {
            let dir = typed(dir, &tsumugi_model::paths::home());
            tsumugi_vcs::worktree::primary(&dir).await.map_err(|_| {
                Error::new(
                    Code::Invalid,
                    format!("{} is not in a Git repository", dir.display()),
                )
            })?
        }
    };
    let alias = alias.unwrap_or_else(|| project::alias_for(&primary));
    let changed = with_store(&root(), move |store| {
        let id = store.project_named(&selector)?.id;
        store.add_project_repository(&id, &alias, &primary, environment.as_deref())
    })
    .await?;
    published(watched).await?;
    Ok(changed)
}

/// Why a task cannot take `member`, when it is in another environment than
/// the one whose work host keeps the task's folder.
fn refuse_elsewhere(member: &project::Member) -> crate::delegation::Result<()> {
    match &member.environment {
        Some(environment) => Err(Error::new(
            Code::Refused,
            format!(
                "{} is in the environment {environment}, and a task cannot take a repository of another environment yet",
                member.alias
            ),
        )),
        None => Ok(()),
    }
}

/// `dir` as the user typed it, with a leading `~` standing for `home`: the
/// window hands the field's text over unexpanded, and only the work host
/// knows whose home it means.
fn typed(dir: &Path, home: &Path) -> PathBuf {
    match dir.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => dir.to_path_buf(),
    }
}

/// Do `change` to the project `selector` names, which the windows then show.
pub(crate) async fn change(
    watched: &Watched,
    selector: String,
    change: impl FnOnce(
        &mut crate::delegation::store::Store,
        &str,
    ) -> crate::delegation::Result<Project>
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
        .map_err(crate::delegation::Error::storage)?;
    crate::resources::publish(watched)
        .await
        .map_err(crate::delegation::Error::storage)
}

/// Add the repository the project of the task `selector` knows as `alias` to
/// the task: a worktree of it in the task's folder, on the task's branch,
/// made from the primary checkout's current commit and set up as the
/// repository and the user's policy say. One made already is handed back as
/// it is, and one that failed is tried again; a repository the project does
/// not have is refused, since only the user adds repositories to a project.
pub(crate) async fn add_to_task(
    host: crate::starting::Host<'_>,
    settings: &crate::settings::Settings,
    selector: String,
    alias: String,
) -> crate::delegation::Result<TaskMember> {
    let root = host.root.to_path_buf();
    let (task, project) = with_store(&root, move |store| {
        let (_, task) = store.local_issue_named(&selector)?;
        let Some(project) = task.project.clone() else {
            return Err(Error::new(
                Code::Invalid,
                "This local issue is no task of a project",
            ));
        };
        let project = store.project(&project)?;
        Ok((task, project))
    })
    .await?;
    let Some(member) = project.member(&alias).cloned() else {
        let known: Vec<&str> = project
            .repositories
            .iter()
            .map(|m| m.alias.as_str())
            .collect();
        return Err(Error::new(
            Code::Refused,
            format!(
                "{} has no repository {alias}; it has {}. Only the user adds repositories to a project",
                project.name,
                if known.is_empty() {
                    "none".to_owned()
                } else {
                    known.join(", ")
                }
            ),
        ));
    };
    refuse_elsewhere(&member)?;
    let path = task.dir.join(&member.alias);
    let branch = project::task_branch(&task.title, &task.id);
    let claim = with_store(&root, {
        let (id, alias, path) = (task.id.clone(), member.alias.clone(), path.clone());
        move |store| store.claim_task_member(&id, &alias, &path, &branch)
    })
    .await?;
    let claimed = match claim {
        Claim::Ready(made) => return Ok(made),
        Claim::Make(claimed) => claimed,
    };
    // A draft of a run an event started goes on from the pull request.
    let base = with_store(&root, {
        let id = task.id.clone();
        move |store| store.trigger_base(&id)
    })
    .await?;
    let base = match base {
        Some((repository, base))
            if tsumugi_vcs::worktree::primary(&member.path)
                .await
                .is_ok_and(|primary| primary == repository) =>
        {
            Some(base)
        }
        _ => None,
    };
    let made = make(host, settings, &member.path, &claimed, base.as_deref()).await;
    let settled = with_store(&root, {
        let (id, alias) = (task.id.clone(), member.alias.clone());
        move |store| store.settle_task_member(&id, &alias, made.as_deref().map_err(String::as_str))
    })
    .await?;
    match &settled.error {
        Some(error) => Err(Error::new(Code::Refused, error.clone())),
        None => Ok(settled),
    }
}

/// The worktree `claimed` asks for made of the repository at `repository`
/// and set up, from `base` or the commit the repository is at, with the commit
/// it was made from. One that is there already,
/// made by a try that failed in its setup, is set up again rather than made
/// anew.
async fn make(
    host: crate::starting::Host<'_>,
    settings: &crate::settings::Settings,
    repository: &Path,
    claimed: &TaskMember,
    base: Option<&str>,
) -> Result<String, String> {
    let base = if claimed.path.exists() {
        tsumugi_vcs::worktree::head(&claimed.path).await?
    } else {
        tsumugi_vcs::worktree::create_at(repository, &claimed.path, &claimed.branch, base)
            .await?
            .base
    };
    // No person is there to ask, so a policy of `ask` runs nothing.
    let set_up = crate::worktree_setup::set_up(
        host.daemon,
        settings,
        repository,
        &claimed.path,
        tsumugi_model::SetupChoice::Inherit,
        false,
    )
    .await
    .map_err(|error| {
        format!(
            "{} was made but its setup failed: {error}",
            claimed.path.display()
        )
    })?;
    for warning in set_up.warnings {
        tracing::warn!(worktree = %claimed.path.display(), "{warning}");
    }
    Ok(base)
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

/// What a task's worktree says of itself to a command or an agent.
pub(crate) fn member_view(member: &TaskMember) -> serde_json::Value {
    serde_json::json!({
        "repository": member.alias,
        "path": member.path,
        "branch": member.branch,
        "base": member.base,
        "ready": member.ready,
        "error": member.error,
    })
}

/// What the leader of `task` is first told: the project's repositories, to
/// read; how to have a worktree made of each one the change needs, the only
/// place its work is done; and the request.
pub(crate) fn leader_prompt(
    project: &Project,
    resources: &[tsumugi_model::Resource],
    task: &tsumugi_model::LocalIssue,
    bot: Option<&tsumugi_model::bot::Bot>,
    consult_opener: bool,
    finish: &crate::settings::FinishSettings,
) -> String {
    let mut told = format!(
        "You lead the task \"{}\" of the project {}{}. Your session only reads: it cannot change a file, \
         and the repositories' checkouts below are the user's, to read and never to change.\n\n",
        task.title,
        project.name,
        bot.map(|bot| format!(" as {}", bot.name))
            .unwrap_or_default()
    );
    if !project.description.is_empty() {
        told.push_str(&format!("The project: {}\n\n", project.description));
    }
    told.push_str("Repositories of the project (alias: primary checkout, finish):\n");
    let mut pull_requests = false;
    let mut merging = false;
    for member in &project.repositories {
        match &member.environment {
            None => {
                let primary = tsumugi_sys::fs::canonicalize(&member.path).unwrap_or_else(|_| member.path.clone());
                let choice = match finish.of(&primary, Some(&project.id)) {
                    crate::settings::Finish::Merge => {
                        merging = true;
                        "merge"
                    }
                    crate::settings::Finish::PullRequest => {
                        pull_requests = true;
                        "pull_request"
                    }
                };
                told.push_str(&format!("- {}: {} (finish: {choice})\n", member.alias, member.path.display()));
            }

            Some(environment) => told.push_str(&format!(
                "- {}: {} in the environment {environment}, on another machine: it cannot be added to this task\n",
                member.alias,
                member.path.display()
            )),
        }
    }
    if project.repositories.is_empty() {
        told.push_str(
            "- none yet: ask the user to add the repositories with `tsumugi project add-repo`\n",
        );
    }
    if !resources.is_empty() {
        told.push_str(
            "\nThe project's own material, which `resources` also lists (title: path or address):\n",
        );
        for resource in resources {
            told.push_str(&format!("- {}: {}\n", resource.title(), resource.target));
            if let Some(note) = resource.note.as_deref().filter(|n| !n.is_empty()) {
                told.push_str(&format!("  {note}\n"));
            }
        }
    }
    told.push_str(&format!(
        "\nWork through the task this way:\n\
         1. Read the request and the repositories, and decide which repositories the change needs.\n\
         2. For each one, call `add_task_repository` with its alias. The work host makes a worktree of it in this task's folder ({}), \
         on a branch of this task's own, and answers with its path; call it again whenever the work needs another repository.\n\
         3. Have each change made in those worktrees only: start a supervised worker with `start_session`, `dir` set to the worktree's path, \
         and end your turn to receive its report. A worker may be given several worktrees when one change spans them.\n\
         A worker's own `worktree` from inside one is made on a branch of the task's and merges back into the task's branch, never into the main checkout.\n\
         If the user chose a Worker profile or model for this task, the host uses that choice for these starts.\n\
         4. Read what the workers did, have the repositories' gates run where they have one, and tell the user, repository by repository, \
         what changed, on which branch, how it was tested and what is left.\n\
         5. Deliver each changed repository from its worktree added with `add_task_repository`, after bringing in any parallel branches.\n",
        task.dir.display(),
    ));
    if merging {
        told.push_str(
            "   For `merge`, ask the user whether to merge into the main checkout. With their agreement, call `merge_worktree` \
             with the worktree's `dir` and `remove`, after a `check`. A branch left unmerged keeps its worktree.\n",
        );
    }
    if pull_requests {
        told.push_str(
            "   For `pull_request`, commit the change and get a pass from `request_gate` where configured. Call `open_pull_request` \
             with the worktree's `dir`, a title and a body; the repository's opt-in authorizes this push and draft. \
             The user decides when to mark it ready and request reviewers. Keep the task open until every required draft is handed off.\n",
        );
    }
    told.push_str(
        "Ask the user before any other push or branch deletion. Merge only as step 5 says.\n\
         The task ends when this session does, not when your turn does: waiting for the user's answer keeps it at work. \
         Once the work is taken in or handed off, show the user where things stand and close this session only after they agree.\n",
    );
    if let Some(bot) = bot {
        told.push_str(&format!(
            "6. Before the task ends, write what this task taught you that will matter for the next ones \
             into a note of its own, {}. Do not edit your MEMORY.md as your instructions say: other tasks of \
             yours run at the same time, and your next tidy folds the notes into your memory.\n",
            bot.journal().join(format!("task-{}.md", task.id)).display()
        ));
    }
    if let Some(requester) = &task.requester {
        told.push_str(&format!(
            "\nThis task was queued by {}, a session that waits for how it ends. Once the work is taken in or handed off, or you cannot go on, \
             call `report_done` once with the outcome, a summary and the files modified: it reaches {} between its turns. \
             The work host tells it how the task ended itself, so your report is for what only you know. ",
            requester.name, requester.name,
        ));
        match requester.holder {
            Some(holder) => told.push_str(&format!(
                "To ask it something meanwhile, `send` to {holder}; it hears you between its turns, so never wait on it by polling.\n"
            )),
            None => told.push_str("It has ended, so there is no one to ask meanwhile.\n"),
        }
        if consult_opener {
            told.push_str(&format!(
                "\n{} `ask_opener` reaches {}.\n",
                crate::delegation::launch::CONSULT_OPENER,
                requester.name
            ));
        }
    }
    told.push_str(
        "\nA message headed `worker_question` is a question of a worker you started. \
         Answer it with `send` when it falls within this task. \
         When it needs the user's own decision, ask the user yourself, naming the worker and its question with its choices, \
         then `send` the user's answer back to the worker.\n",
    );
    told.push_str(&format!("\nThe request:\n\n{}\n", task.body));
    told
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::is_kept;

    #[test]
    fn a_task_s_folder_its_worktrees_and_a_bot_s_home_are_kept_by_the_host() {
        let root = Path::new("/data/projects");
        for dir in [
            "/data/projects/p1/tasks/t1",
            "/data/projects/p1/tasks/t1/api",
            "/data/projects/p1/tasks/t1/api-fix/src",
            "/data/projects/p1/bots/b1",
            "/data/projects/p1/bots/b1/tidy",
        ] {
            assert!(is_kept(root, Path::new(dir)), "{dir}");
        }
    }

    #[test]
    fn any_other_folder_is_a_folder_of_the_user_s_own() {
        let root = Path::new("/data/projects");
        for dir in [
            "/data/projects",
            "/data/projects/p1",
            "/data/projects/p1/tasks",
            "/data/projects/p1/bots",
            "/data/projects/p1/other/t1",
            "/data/projects-other/p1/tasks/t1",
            "/data/p1/tasks/t1",
            "/home/me/src/api",
            "tasks/t1",
        ] {
            assert!(!is_kept(root, Path::new(dir)), "{dir}");
        }
    }

    #[test]
    fn the_tree_keeps_the_repositories_of_every_project_not_archived() {
        use tsumugi_model::testing::project;
        let projects = [
            project("p1", "EC")
                .repo("/api")
                .repo("/web")
                .repo_in("/elsewhere", "work-mac")
                .build(),
            project("p2", "Old").repo("/legacy").archived().build(),
        ];
        assert_eq!(
            listed_repositories(&projects),
            [PathBuf::from("/api"), PathBuf::from("/web")]
        );
    }

    use super::*;
    use tsumugi_model::project::Member;

    #[test]
    fn a_directory_of_a_project_s_folder_keeps_resources_for_the_project() {
        let root = tempfile::tempdir().unwrap();
        let root = tsumugi_sys::fs::canonicalize(root.path()).unwrap();
        assert_eq!(
            folder_holding(&root, &root.join("p1/tasks/t1")),
            Some(root.join("p1"))
        );
        assert_eq!(
            folder_holding(&root, &root.join("p1")),
            Some(root.join("p1"))
        );
        assert_eq!(folder_holding(&root, Path::new("/elsewhere")), None);
        assert_eq!(folder_holding(&root, &root), None);
    }

    #[test]
    fn a_task_cannot_take_a_repository_of_another_environment() {
        let mut member = Member {
            alias: "api".into(),
            path: "/src/api".into(),
            environment: None,
        };
        assert!(refuse_elsewhere(&member).is_ok());
        member.environment = Some("work-mac".into());
        let refused = refuse_elsewhere(&member).unwrap_err();
        assert_eq!(refused.code, Code::Refused);
        assert!(refused.message.contains("work-mac"));
    }

    #[test]
    fn a_repository_typed_from_the_home_is_looked_for_there() {
        let home = Path::new("/home/me");
        assert_eq!(
            typed(Path::new("~/work/api"), home),
            PathBuf::from("/home/me/work/api")
        );
        assert_eq!(typed(Path::new("~"), home), PathBuf::from("/home/me"));
        assert_eq!(
            typed(Path::new("~other/api"), home),
            PathBuf::from("~other/api")
        );
        assert_eq!(
            typed(Path::new("/srv/~/api"), home),
            PathBuf::from("/srv/~/api")
        );
    }

    #[test]
    fn a_task_s_worktree_s_setup_is_told_its_task_and_ports_of_its_own() {
        let root = Path::new("/data/projects");
        let told = task_environment(root, Path::new("/data/projects/p1/tasks/t1/api"));
        let value = |name: &str| told.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        assert_eq!(value("TSUMUGI_TASK_ID").as_deref(), Some("t1"));
        assert_eq!(
            value("TSUMUGI_TASK_FOLDER").as_deref(),
            Some("/data/projects/p1/tasks/t1")
        );
        let port: u64 = value("TSUMUGI_TASK_PORT_BASE").unwrap().parse().unwrap();
        assert!((20_000..60_000).contains(&port) && port.is_multiple_of(100));
        let again = task_environment(root, Path::new("/data/projects/p1/tasks/t1/web"));
        assert_eq!(told[2], again[2], "the same task, the same ports");
        let other = task_environment(root, Path::new("/data/projects/p1/tasks/t2/api"));
        assert_ne!(told[0], other[0]);
        assert!(task_environment(root, Path::new("/src/api-wt/fix")).is_empty());
        assert!(task_environment(root, Path::new("/data/projects/p1/other/t1")).is_empty());
    }

    #[test]
    fn a_task_s_leader_is_told_the_repositories_how_to_add_one_to_the_task_and_the_request() {
        let project = Project {
            triggers: Vec::new(),
            id: "p1".into(),
            name: "EC Platform".into(),
            description: "A shop".into(),
            repositories: vec![Member {
                alias: "api".into(),
                path: "/src/api".into(),
                environment: None,
            }],
            archived: false,
            folder: Default::default(),
            bots: Vec::new(),
        };
        let task = tsumugi_model::LocalIssue {
            times: Default::default(),
            hidden: false,
            id: "t1".into(),
            number: 0,
            dir: "/data/projects/p1/tasks/t1".into(),
            title: "Add member editing".into(),
            body: "Members can edit their profile.".into(),
            state: tsumugi_model::LocalIssueState::Starting,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p1".into()),
            members: Vec::new(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
            requester: None,
        };
        let resource = tsumugi_model::Resource {
            id: "r1".into(),
            project: "/data/projects/p1".into(),
            target: "/docs/spec.md".into(),
            label: Some("Spec".into()),
            note: Some("read first".into()),
        };
        let told = leader_prompt(
            &project,
            std::slice::from_ref(&resource),
            &task,
            None,
            false,
            &Default::default(),
        );
        assert!(told.contains("Spec: /docs/spec.md"));
        assert!(told.contains("read first"));
        for said in [
            "\"Add member editing\" of the project EC Platform",
            "only reads",
            "A shop",
            "- api: /src/api",
            "`add_task_repository`",
            "/data/projects/p1/tasks/t1",
            "`start_session`",
            "end your turn to receive its report",
            "`merge_worktree`",
            "on a branch of the task's",
            "The task ends when this session does",
            "Members can edit their profile.",
        ] {
            assert!(told.contains(said), "{said} in {told}");
        }
        let mut mixed = project.clone();
        mixed.repositories.push(Member {
            alias: "web".into(),
            path: "/src/web".into(),
            environment: None,
        });
        let settings = crate::settings::Settings::parse(
            "[[finish.repositories]]\npath = '/src/api'\nfinish = 'pull_request'",
        )
        .unwrap();
        let handoff = leader_prompt(&mixed, &[], &task, None, false, &settings.finish);
        for words in [
            "- api: /src/api (finish: pull_request)",
            "- web: /src/web (finish: merge)",
            "`request_gate`",
            "`open_pull_request`",
            "`merge_worktree`",
            "request reviewers",
        ] {
            assert!(handoff.contains(words), "{words}: {handoff}");
        }
        assert!(
            !told.contains("MEMORY.md") && !told.contains("memory/journal"),
            "a task led by no bot keeps no memory"
        );
        assert!(
            !told.contains("report_done") && !told.contains("queued by"),
            "a task nobody requested has no one to report to"
        );
        let empty = Project {
            repositories: Vec::new(),
            ..project.clone()
        };
        assert!(
            leader_prompt(&empty, &[], &task, None, false, &Default::default())
                .contains("tsumugi project add-repo")
        );
        let bot = tsumugi_model::testing::project("p1", "EC")
            .bot("b1", "Reviewer", "/data/projects/p1/bots/b1")
            .build()
            .bots
            .remove(0);
        let led = leader_prompt(&project, &[], &task, Some(&bot), false, &Default::default());
        let ending = led
            .find("/data/projects/p1/bots/b1/memory/journal/task-t1.md")
            .unwrap();
        assert!(
            ending < led.find("The request:").unwrap(),
            "the leader is told to keep what it learned before the task ends"
        );
        assert!(
            led.contains("Do not edit your MEMORY.md"),
            "a leader leaves the memory to the tidy, since tasks of one bot run at once: {led}"
        );
        assert!(led.contains("as Reviewer"));
    }

    #[test]
    fn a_task_s_leader_is_told_who_queued_the_task_and_that_its_report_reaches_it() {
        let project = Project {
            triggers: Vec::new(),
            id: "p1".into(),
            name: "EC".into(),
            description: String::new(),
            repositories: Vec::new(),
            archived: false,
            folder: Default::default(),
            bots: Vec::new(),
        };
        let holder = tsumugi_model::SessionId::new();
        let mut task = tsumugi_model::LocalIssue {
            times: Default::default(),
            hidden: false,
            id: "t1".into(),
            number: 0,
            dir: "/data/projects/p1/tasks/t1".into(),
            title: "Add member editing".into(),
            body: "Members can edit their profile.".into(),
            state: tsumugi_model::LocalIssueState::Starting,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p1".into()),
            members: Vec::new(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
            requester: Some(tsumugi_model::Requester {
                session: tsumugi_model::SessionId::new(),
                bot: Some("b1".into()),
                name: "Reviewer".into(),
                holder: Some(holder),
            }),
        };

        let told = leader_prompt(&project, &[], &task, None, false, &Default::default());

        let at = told.find("queued by Reviewer").expect(&told);
        assert!(at < told.find("The request:").unwrap());
        assert!(told.contains("`report_done`"), "{told}");
        assert!(
            told.contains(&holder.to_string()),
            "how to reach it: {told}"
        );

        // The leader is told to consult its requester only while the user
        // lets it, and to answer its workers' questions either way.
        let consulting = leader_prompt(&project, &[], &task, None, true, &Default::default());
        assert!(
            consulting.contains("`ask_opener` reaches Reviewer"),
            "{consulting}"
        );
        assert!(consulting.contains("product decision"), "{consulting}");
        assert!(!told.contains("ask_opener"), "{told}");
        assert!(told.contains("`worker_question`"), "{told}");
        assert!(consulting.contains("`worker_question`"), "{consulting}");

        // A requester that is gone cannot be written to, but its bot is told
        // when the task ends.
        task.requester.as_mut().unwrap().holder = None;
        let gone = leader_prompt(&project, &[], &task, None, false, &Default::default());
        assert!(gone.contains("queued by Reviewer"), "{gone}");
        assert!(!gone.contains(&holder.to_string()), "{gone}");
    }
}
