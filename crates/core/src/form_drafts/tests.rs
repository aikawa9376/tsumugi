use std::path::PathBuf;

use tsumugi_model::Key;

use super::*;
use crate::attach::Input;
use crate::content::Area;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::here;

fn issues() -> Scenario {
    Scenario::new()
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::Perform {
            action: crate::actions::Action::LocalIssues,
            key: None,
            probe: Box::default(),
        })
}

fn typed_in_issues(run: Scenario) -> Scenario {
    run.send(Msg::IssueDraft {
        id: "id-1".into(),
        title: "Fix login".into(),
        body: "It fails".into(),
    })
}

#[test]
fn closing_the_issue_sheet_keeps_what_was_typed_and_attached_for_the_next_one() {
    let run = typed_in_issues(issues())
        .send(Msg::Attach {
            into: Input::LocalIssue,
            paths: vec!["/shot.png".into()],
        })
        .send(Msg::LocalIssuesClose);
    assert!(run.state().overlays.local_issues.is_none());
    let draft = run.state().overlays.drafts.issue();
    assert_eq!(draft.title, "Fix login");
    assert_eq!(draft.body, "It fails");
    assert_eq!(draft.id.as_deref(), Some("id-1"));

    let run = run.send(Msg::Perform {
        action: crate::actions::Action::LocalIssues,
        key: None,
        probe: Box::default(),
    });
    assert_eq!(
        crate::attach::attached(run.state(), Input::LocalIssue),
        [PathBuf::from("/shot.png")]
    );
    assert_eq!(run.state().overlays.drafts.issue().title, "Fix login");
}

#[test]
fn putting_the_issue_sheet_away_with_escape_keeps_it_too() {
    let run = typed_in_issues(issues()).send(Msg::HeldKey(Key::new("Escape")));
    assert!(run.state().overlays.local_issues.is_none());
    assert_eq!(run.state().overlays.drafts.issue().title, "Fix login");
}

#[test]
fn a_saved_or_emptied_issue_leaves_no_draft() {
    let run = typed_in_issues(issues())
        .send(Msg::Attach {
            into: Input::LocalIssue,
            paths: vec!["/shot.png".into()],
        })
        .send(Msg::IssueDraft {
            id: "id-2".into(),
            title: String::new(),
            body: String::new(),
        })
        .send(Msg::AttachClear(Input::LocalIssue))
        .send(Msg::LocalIssuesClose);
    assert_eq!(run.state().overlays.drafts.issue(), &Draft::default());
}

#[test]
fn each_project_keeps_its_own_new_task() {
    let one = |run: Scenario| {
        run.with_state(|state| open_task(state, here(), "p1".into(), true))
            .send(Msg::TaskDraft {
                environment: here(),
                project: "p1".into(),
                id: "t1".into(),
                title: "Rewrite".into(),
                body: "all of it".into(),
            })
            .send(Msg::Attach {
                into: Input::NewTask,
                paths: vec!["/plan.md".into()],
            })
            .send(Msg::NewTaskClose)
    };
    let run = one(Scenario::new());
    assert!(run.state().overlays.new_task.is_none());
    let drafts = &run.state().overlays.drafts;
    assert_eq!(drafts.task(&here(), "p1").title, "Rewrite");
    assert_eq!(drafts.task(&here(), "p2"), Draft::default());

    let run = run.with_state(|state| open_task(state, here(), "p1".into(), true));
    assert_eq!(
        crate::attach::attached(run.state(), Input::NewTask),
        [PathBuf::from("/plan.md")]
    );
    let run = run
        .send(Msg::AttachClear(Input::NewTask))
        .send(Msg::TaskDraft {
            environment: here(),
            project: "p1".into(),
            id: "t1".into(),
            title: String::new(),
            body: String::new(),
        })
        .send(Msg::NewTaskClose);
    assert_eq!(
        run.state().overlays.drafts.task(&here(), "p1"),
        Draft::default()
    );
}
