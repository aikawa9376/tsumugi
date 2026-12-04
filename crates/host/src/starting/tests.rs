use super::*;
use crate::testing::repository;

async fn new_worktree(dir: &std::path::Path) -> Worktree {
    tsumugi_vcs::worktree::create(&repository(dir), "review", None)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_start_refused_before_its_agent_was_asked_takes_its_new_worktree_back() {
    let dir = tempfile::tempdir().unwrap();
    let worktree = new_worktree(dir.path()).await;
    let path = worktree.path.clone();

    let refused = settled::<()>(
        Some(worktree),
        Err(Failure::new(
            Stage::Refused,
            "the opening session has ended",
        )),
    )
    .await
    .unwrap_err();

    assert_eq!(refused.stage, Stage::Refused);
    assert!(!path.exists());
}

#[tokio::test]
async fn a_start_whose_agent_did_not_start_takes_its_new_worktree_back() {
    let dir = tempfile::tempdir().unwrap();
    let worktree = new_worktree(dir.path()).await;
    let path = worktree.path.clone();

    settled::<()>(
        Some(worktree),
        Err(Failure::new(Stage::NotStarted, "cannot start review")),
    )
    .await
    .unwrap_err();

    assert!(!path.exists());
}

#[tokio::test]
async fn a_start_that_may_have_run_keeps_its_new_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let worktree = new_worktree(dir.path()).await;
    let path = worktree.path.clone();

    let failed = settled::<()>(
        Some(worktree),
        Err(Failure::new(
            Stage::MayHaveRun,
            "cannot start review: the work machine did not answer",
        )),
    )
    .await
    .unwrap_err();

    assert_eq!(failed.stage, Stage::MayHaveRun);
    assert!(path.is_dir());
}

#[tokio::test]
async fn a_start_whose_worktree_setup_failed_keeps_the_worktree_for_the_user_to_look_at() {
    let dir = tempfile::tempdir().unwrap();
    let worktree = new_worktree(dir.path()).await;
    let path = worktree.path.clone();

    let failed = settled::<()>(
        Some(worktree),
        Err(Failure::new(
            Stage::SetupFailed,
            "the setup script ended with status 3",
        )),
    )
    .await
    .unwrap_err();

    assert_eq!(failed.stage, Stage::SetupFailed);
    assert!(path.is_dir());
}

#[tokio::test]
async fn a_started_session_keeps_its_new_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let worktree = new_worktree(dir.path()).await;
    let path = worktree.path.clone();

    settled(Some(worktree), Ok("review")).await.unwrap();

    assert!(path.is_dir());
}

/// An agent session the terminal host runs in terminal `id`, called `name`.
fn agent(id: u128, name: &str) -> tsumugi_term::Session {
    use tsumugi_term::tags::tagged;
    tsumugi_term::Session {
        id,
        tags: [
            tagged(crate::sessions::KIND, "claude"),
            tagged(crate::sessions::CWD, "/repo"),
            tagged(crate::sessions::NAME, name),
        ]
        .concat(),
        title: None,
        exited: false,
        status: None,
        sequence: 1,
    }
}

#[test]
fn a_session_is_named_from_its_prompt_unless_given_one() {
    assert_eq!(
        name_for(None, "Find why the login test is flaky", &[]),
        "find-login-test"
    );
    assert_eq!(name_for(Some("Review API"), "anything", &[]), "review-api");
}

#[test]
fn a_name_another_agent_session_goes_by_gets_a_number() {
    assert_eq!(
        name_for(Some("review"), "anything", &[agent(1, "review")]),
        "review-2"
    );
}

#[test]
fn a_session_keeps_the_name_it_already_goes_by() {
    let listed = [agent(1, "review"), agent(2, "review-2")];

    assert_eq!(fresh_name("review", &listed, Some(1)), "review");
    assert_eq!(fresh_name("review", &listed, Some(3)), "review-3");
}

/// A project's task kept in a database under `root`, in the folder `dir`.
fn task_in(root: &std::path::Path, dir: &std::path::Path) -> tsumugi_model::NewLocalIssue {
    let mut store =
        crate::delegation::store::Store::open(&crate::delegation::app::database(root)).unwrap();
    store.create_project("p1", "EC", "").unwrap();
    let new = tsumugi_model::NewLocalIssue {
        id: tsumugi_model::SessionId::new().to_string(),
        dir: dir.to_path_buf(),
        title: "Edit users".into(),
        body: String::new(),
        project: Some("p1".into()),
        priority: Default::default(),
        after: Vec::new(),
        bot: None,
    };
    store.add_local_issue(new.clone()).unwrap();
    new
}

#[tokio::test]
async fn a_worktree_a_task_s_session_asks_for_is_made_in_the_task_s_folder() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let task = task_in(root.path(), folder.path());
    let api = repository(folder.path());
    let place = |base| Place {
        dir: api.clone(),
        worktree: true,
        base,
    };

    let made = make_worktree(root.path(), &place(None), "Parallel Parser")
        .await
        .unwrap();
    let folder = tsumugi_sys::fs::canonicalize(folder.path()).unwrap();
    assert_eq!(made.path, folder.join("api-parallel-parser"));
    let branch = tsumugi_model::project::task_branch(&task.title, &task.id);
    let on = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(&made.path)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&on.stdout).trim(),
        format!("{branch}-parallel-parser")
    );
    // The same name asked for again gets another place and branch.
    let again = make_worktree(root.path(), &place(None), "Parallel Parser")
        .await
        .unwrap();
    assert_eq!(again.path, folder.join("api-parallel-parser-2"));
}

#[tokio::test]
async fn a_worktree_a_task_s_session_asks_for_starts_where_the_session_is() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    task_in(root.path(), folder.path());
    let api = repository(folder.path());
    let git = |dir: &std::path::Path, args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .status()
            .unwrap();
        assert!(status.success());
    };
    // The task's own worktree is a commit ahead of the main checkout.
    let own = tsumugi_vcs::worktree::create_at(&api, &folder.path().join("own"), "task-own", None)
        .await
        .unwrap();
    git(&own.path, &["commit", "-q", "--allow-empty", "-m", "ahead"]);
    let ahead = tsumugi_vcs::worktree::head(&own.path).await.unwrap();
    let place = Place {
        dir: own.path.clone(),
        worktree: true,
        base: None,
    };
    let made = make_worktree(root.path(), &place, "again").await.unwrap();
    assert_eq!(made.base, ahead);
    assert!(
        made.path
            .starts_with(tsumugi_sys::fs::canonicalize(folder.path()).unwrap())
    );
}

#[tokio::test]
async fn a_worktree_asked_for_outside_any_task_is_made_where_a_new_worktree_goes() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    task_in(root.path(), folder.path());
    let api = repository(elsewhere.path());
    let place = Place {
        dir: api.clone(),
        worktree: true,
        base: None,
    };
    let made = make_worktree(root.path(), &place, "review").await.unwrap();
    assert!(!made.path.starts_with(folder.path()));
    assert!(!made.path.starts_with(&api));
    assert_eq!(made.path.file_name().unwrap(), "review");
}
