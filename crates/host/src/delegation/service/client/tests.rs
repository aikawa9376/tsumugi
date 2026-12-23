use super::*;
use crate::delegation::service::fixtures::conversation_watch;

fn command_of(json: serde_json::Value) -> Command {
    serde_json::from_value(json).unwrap()
}

#[tokio::test]
async fn a_client_files_an_issue_that_says_where_it_came_from_in_the_directory_it_names() {
    let (dir, context, _, _) = conversation_watch("lead");
    let asked = command_of(serde_json::json!({
        "op": "create_local_issue",
        "title": "Look at the flaky test",
        "body": "It fails on Tuesdays.",
        "dir": dir.path(),
    }));
    let saved = dispatch(&context, Grant::Write, asked).await.unwrap();
    let saved: tsumugi_model::LocalIssue = serde_json::from_value(saved).unwrap();
    assert!(saved.body.starts_with(FROM_A_CLIENT), "{}", saved.body);
    assert!(
        saved.body.ends_with("It fails on Tuesdays."),
        "{}",
        saved.body
    );
    assert_eq!(saved.state, tsumugi_model::LocalIssueState::Open);
    let listed = dispatch(
        &context,
        Grant::Read,
        command_of(serde_json::json!({"op": "local_issues"})),
    )
    .await
    .unwrap();
    assert_eq!(listed["issues"].as_array().unwrap().len(), 1, "{listed}");
}

#[tokio::test]
async fn a_client_has_no_directory_so_it_names_one_in_full_or_a_project() {
    let (_dir, context, _, _) = conversation_watch("lead");
    for asked in [
        serde_json::json!({"op": "create_local_issue", "title": "t", "body": "b"}),
        serde_json::json!({"op": "create_local_issue", "title": "t", "body": "b", "dir": "src"}),
        serde_json::json!({"op": "local_issues", "dir": "src"}),
        serde_json::json!({"op": "resources"}),
        serde_json::json!({"op": "resources", "dir": "src"}),
        serde_json::json!({"op": "bots"}),
    ] {
        let outcome = dispatch(&context, Grant::Write, command_of(asked.clone())).await;
        assert_eq!(outcome.unwrap_err().code, Code::Invalid, "{asked}");
    }
    let saved = context.call(|store| store.local_issues()).await.unwrap();
    assert!(saved.is_empty(), "nothing was saved: {saved:?}");
}

#[tokio::test]
async fn a_client_cannot_switch_a_home_chat_and_finds_a_bot_by_its_project_or_whole_id_alone() {
    let (_dir, context, _, _) = conversation_watch("lead");
    context
        .call(|store| {
            store.create_project("p1", "EC", "")?;
            store.create_bot("b1aaaaaa", "p1", "Reviewer", "", None, None)
        })
        .await
        .unwrap();
    let chat = |json: serde_json::Value| async {
        dispatch(&context, Grant::Write, command_of(json))
            .await
            .unwrap_err()
    };
    let switching = chat(
        serde_json::json!({"op": "bot_chat", "bot": "Reviewer", "project": "EC", "new": true}),
    )
    .await;
    assert_eq!(switching.code, Code::Refused);
    let by_name = chat(serde_json::json!({"op": "bot_chat", "bot": "Reviewer"})).await;
    assert_eq!(
        by_name.code,
        Code::NotFound,
        "outside a project a name says too little"
    );
    let listed = dispatch(
        &context,
        Grant::Read,
        command_of(serde_json::json!({"op": "bots", "project": "EC"})),
    )
    .await
    .unwrap();
    assert_eq!(listed["bots"][0]["name"], "Reviewer", "{listed}");
}

#[tokio::test]
async fn the_projects_a_client_lists_carry_their_repositories_on_this_machine_alone() {
    let (dir, context, _, _) = conversation_watch("lead");
    let repo = dir.path().join("api");
    std::fs::create_dir_all(&repo).unwrap();
    let kept = repo.clone();
    context
        .call(move |store| {
            store.create_project("p1", "EC", "shop")?;
            store.add_project_repository("p1", "api", &kept, None)
        })
        .await
        .unwrap();
    let listed = dispatch(&context, Grant::Read, Command::Projects)
        .await
        .unwrap();
    let project = &listed["projects"][0];
    assert_eq!(project["name"], "EC");
    assert_eq!(project["repositories"][0]["name"], "api");
    assert_eq!(project["repositories"][0]["path"], serde_json::json!(repo));
}

#[tokio::test]
async fn a_read_only_client_can_see_usage_for_just_one_profile() {
    let (_dir, context, _, _) = conversation_watch("lead");
    let profile = crate::settings::current().profiles[0].id.to_string();
    let command = command_of(serde_json::json!({"op":"usage_stats","profile":profile,"days":7}));
    let answer = dispatch(&context, Grant::Read, command).await.unwrap();
    assert_eq!(answer.as_array().unwrap().len(), 1);
    assert_eq!(answer[0]["profile"], profile);
    let usage = &answer[0]["usage"];
    assert!(usage["groups"].is_array());
    assert_eq!(usage["reserved"], 0.);
    assert!(usage["effective_left"].is_null());
}
