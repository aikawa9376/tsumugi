use super::*;
use tsumugi_model::testing::session;

#[tokio::test]
async fn a_worktree_with_an_agent_in_a_turn_cannot_be_rewound() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap()
            .success()
    );
    let (root, _) = location(dir.path()).await.unwrap();
    let child = root.join("child");
    std::fs::create_dir(&child).unwrap();
    let id = SessionId::new();
    let mut sessions = [
        session("selected").cwd(&root).build(),
        session("other").cwd(&child).build(),
    ];
    sessions[0].delegation = Some(id);
    sessions[0].state = State::Done;
    for state in [
        State::Working,
        State::Background,
        State::Waiting(tsumugi_model::Wait::Permission),
    ] {
        sessions[1].state = state;
        assert!(ready_in(&sessions, "selected", &root).await.is_err());
    }
    sessions[1].state = State::Done;
    assert_eq!(ready_in(&sessions, "selected", &root).await.unwrap(), id);
    assert!(ready_in(&sessions, "missing", &root).await.is_err());
}
