use super::images::through_gateway_mutations_at;
use super::*;
use crate::projects::{ProjectChange, ProjectOutcome};

#[tokio::test]
async fn the_phone_creates_edits_archives_and_restores_a_project_through_the_gateway() {
    let id = "p".to_string();
    let name = "Desk".to_string();
    let description = "Notes".to_string();
    let changes = [
        ProjectChange::Create {
            id: id.clone(),
            name: " Desk ".into(),
            description: description.clone(),
        },
        ProjectChange::Edit {
            id: id.clone(),
            name: "Desk ".into(),
            description: String::new(),
        },
        ProjectChange::Archive {
            id: id.clone(),
            archived: true,
        },
        ProjectChange::Archive {
            id: id.clone(),
            archived: false,
        },
    ];
    let asks = [
        Ask::CreateProject {
            id: id.clone(),
            name: name.clone(),
            description,
        },
        Ask::EditProject {
            id: id.clone(),
            name,
            description: String::new(),
        },
        Ask::ArchiveProject {
            id: id.clone(),
            archived: true,
        },
        Ask::ArchiveProject {
            id,
            archived: false,
        },
    ];
    for (change, ask) in changes.into_iter().zip(asks) {
        let result = through_gateway_mutations_at(
            SPOKEN[0],
            vec![(ask, Answer::Done)],
            move |remote, identity| async move {
                change_project(&remote, &identity, change, || true).await
            },
        )
        .await;
        assert_eq!(result, ProjectOutcome::Done);
    }
}

#[test]
fn a_blank_project_name_is_refused_before_sending() {
    for change in [
        ProjectChange::Create {
            id: "p".into(),
            name: " ".into(),
            description: String::new(),
        },
        ProjectChange::Edit {
            id: "p".into(),
            name: String::new(),
            description: String::new(),
        },
    ] {
        assert!(change.ask().is_err());
    }
}

#[tokio::test]
async fn a_changed_route_stops_the_ask_and_a_refusal_or_missing_confirmation_keeps_its_reason() {
    let change = |still, answers| {
        through_gateway_mutations_at(SPOKEN[0], answers, move |remote, identity| async move {
            change_project(
                &remote,
                &identity,
                ProjectChange::Archive {
                    id: "p".into(),
                    archived: true,
                },
                || still,
            )
            .await
        })
    };
    assert!(matches!(
        change(false, vec![]).await,
        ProjectOutcome::Failed { .. }
    ));
    let ask = Ask::ArchiveProject {
        id: "p".into(),
        archived: true,
    };
    let why = "Gone".to_string();
    assert_eq!(
        change(
            true,
            vec![(ask.clone(), Answer::Failed { text: why.clone() })]
        )
        .await,
        ProjectOutcome::Refused { why: why.clone() }
    );
    assert_eq!(
        change(true, vec![(ask, Answer::Unconfirmed { text: why.clone() })]).await,
        ProjectOutcome::Unconfirmed { why }
    );
}
