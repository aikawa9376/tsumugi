use std::collections::BTreeSet;

use serde_json::json;
use tsumugi_model::testing::{project, session};
use tsumugi_model::{Rest, State, Wait};
use tsumugi_protocol::testing::listed;

use super::*;
use crate::delegation::protocol::{Command, Grant};
use crate::delegation::service::fixtures::{conversation_watch, register};
use crate::delegation::store::BotChange;

fn task(id: &str, project: &str, state: &str) -> LocalIssue {
    serde_json::from_value(json!({
        "id": id, "number": 1, "dir": format!("/tasks/{id}"), "title": format!("Title of {id}"),
        "body": "The whole request", "state": state, "project": project,
    }))
    .unwrap()
}

/// A shop with a repository and a task, a home with a bot alone, and an
/// archived project.
fn work() -> TreeWork {
    TreeWork {
        projects: vec![
            project("shop", "Shop").repo("/src/shop").build(),
            project("home", "Home")
                .bot("b", "Concierge", "/bots/b")
                .build(),
            project("old", "Old").archived().build(),
        ],
        local_issues: vec![
            task("saved", "shop", "open"),
            task("queued", "shop", "queued"),
            task("lead", "shop", "waiting"),
            task("over", "shop", "done"),
            task("failed", "shop", "failed"),
            task("stale", "old", "open"),
        ],
        replies: Some(BTreeSet::new()),
        listed: Some(Box::new(
            listed()
                .outside_git()
                .sessions([
                    session("code").cwd("/src/shop").state(State::Working),
                    session("lead")
                        .cwd("/tasks/lead")
                        .state(State::Waiting(Wait::Permission)),
                    session("asleep").cwd("/src/shop").rest(Rest::Hibernated),
                    session("chat").cwd("/bots/b").state(State::Working),
                    session("else").cwd("/elsewhere").state(State::Working),
                ])
                .build(),
        )),
        ..TreeWork::default()
    }
}

#[test]
fn the_summary_names_the_projects_not_archived_with_their_sessions_waits_and_tasks_and_nothing_else()
 {
    let told = serde_json::to_value(summary_of(&work())).unwrap();
    assert_eq!(
        told,
        json!({"projects": [
            {
                "name": "Shop",
                "sessions": {"running": 2, "waiting": 1},
                "tasks": {
                    "open": {"count": 2, "titles": ["Title of saved", "Title of queued"]},
                    "running": {"count": 1, "titles": ["Title of lead"]},
                },
            },
            {
                "name": "Home",
                "sessions": {"running": 1, "waiting": 0},
                "tasks": {
                    "open": {"count": 0, "titles": []},
                    "running": {"count": 0, "titles": []},
                },
            },
        ]})
    );
}

#[test]
fn a_long_list_of_tasks_gives_its_first_titles_and_its_full_number_and_leaves_out_what_was_taken_off()
 {
    let mut work = work();
    work.local_issues = (0..TITLES + 5)
        .map(|n| task(&format!("t{n}"), "shop", "open"))
        .collect();
    work.local_issues[0].hidden = true;
    let open = &summary_of(&work).projects[0].tasks.open;
    assert_eq!((open.count, open.titles.len()), (TITLES + 4, TITLES));
    assert_eq!(open.titles[0], "Title of t1");
}

/// Lets the bot `id` read every project, or its own alone.
async fn lets(context: &Context, id: &'static str, on: bool) {
    let change = BotChange {
        cross_project_read: Some(on),
        ..Default::default()
    };
    context
        .call(move |store| store.change_bot(id, change))
        .await
        .unwrap();
}

#[tokio::test]
async fn only_a_session_that_runs_as_a_bot_the_user_lets_is_told_and_turning_it_off_refuses_the_next_call()
 {
    let (dir, context, plain, _) = conversation_watch("summary");
    let environment = crate::environment::Environment::at("task", dir.path()).unwrap();
    crate::environment::run(Some(environment), async {
        let home = tsumugi_model::bot::home(&crate::projects::projects_root(), "p1", "b1");
        let opened_by_it = dir.path().join("worktree");
        let (chat, lead, worker) = context
            .call(move |store| {
                store.create_project("p1", "Home", "")?;
                store.create_project("p2", "Shop", "")?;
                store.create_bot("b1", "p1", "Concierge", "", None, None)?;
                let agent = tsumugi_model::Agent::Codex;
                let chat = register(store, agent, "Home Chat", &home);
                let lead = register(store, agent, "Lead", &opened_by_it);
                let worker = register(store, agent, "Worker", &opened_by_it);
                Ok((store.known(chat)?, store.known(lead)?, store.known(worker)?))
            })
            .await
            .unwrap();
        let refused = |error: Error| {
            assert_eq!(error.code, Code::Refused);
            assert!(error.message.contains("Read all projects' progress"));
        };
        refused(summary(&context, &chat).await.unwrap_err());

        lets(&context, "b1", true).await;
        let told = summary(&context, &chat).await.unwrap();
        assert_eq!(told["projects"][1]["name"], "Shop", "{told}");
        refused(summary(&context, &plain).await.unwrap_err());
        refused(summary(&context, &worker).await.unwrap_err());
        assert!(
            context
                .call(move |store| may_read(store, Some("b1"), &lead))
                .await
                .unwrap(),
            "a session started as the bot"
        );

        lets(&context, "b1", false).await;
        refused(summary(&context, &chat).await.unwrap_err());
    })
    .await;
}

#[tokio::test]
async fn an_external_client_cannot_read_what_the_user_let_a_bot_read() {
    let (_dir, context, _, _) = conversation_watch("summary");
    let refused = super::super::client::dispatch(&context, Grant::Start, Command::ProjectsSummary)
        .await
        .unwrap_err();
    assert_eq!(refused.code, Code::Refused);
}
