use super::images::{through_gateway_mutations_at, through_gateway_reads_at};
use super::*;
use crate::link::manage::Sent;
use tsumugi_model::skills::SkillInventory;
use tsumugi_protocol::{CATCH_UP, MCP_SERVERS, SKILLS, TASK_OVERLAPS};

fn hello(speaks: Vec<Version>) -> Hello {
    Hello {
        speaks,
        build: "test".into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    }
}

async fn read_at(version: Version, asks: Vec<(Ask, Answer)>, still: bool) -> Sent {
    through_gateway_reads_at(version, asks, move |remote, identity| async move {
        skills::read(&remote, &identity, Ask::ListSkills, || still).await
    })
    .await
}

fn change() -> Ask {
    Ask::ChangeShippedSkills {
        skills: vec!["start-session".into()],
        places: vec!["claude".into()],
        update: false,
        force: false,
    }
}

async fn change_at(version: Version, asks: Vec<(Ask, Answer)>, still: bool) -> Sent {
    through_gateway_mutations_at(version, asks, move |remote, identity| async move {
        skills::change(&remote, &identity, change(), || still).await
    })
    .await
}

#[test]
fn the_skills_asks_need_version_62_advertised_and_not_only_negotiated() {
    let mut host = hello(vec![CATCH_UP, TASK_OVERLAPS]);
    assert!(!skills::supported(&host, SKILLS));
    // A host that negotiated 62 but does not advertise it is not asked.
    assert!(!skills::supported(&host, MCP_SERVERS));
    host.speaks.push(SKILLS);
    assert!(skills::supported(&host, SKILLS));
    assert!(!skills::supported(&host, TASK_OVERLAPS));
}

#[tokio::test]
async fn a_host_at_61_is_sent_no_skills_ask_of_any_kind() {
    let before = Version(SKILLS.0 - 1);
    assert!(matches!(
        read_at(before, Vec::new(), true).await,
        Sent::Unsupported
    ));
    // Not even the epoch of a stamped change is asked of it.
    let change = through_gateway_reads_at(before, Vec::new(), |remote, identity| async move {
        skills::change(&remote, &identity, change(), || true).await
    })
    .await;
    assert!(matches!(change, Sent::Unsupported));
}

#[tokio::test]
async fn a_host_at_62_answers_the_reads_and_the_stamped_changes() {
    let inventory = Answer::Skills(SkillInventory::default());
    let Sent::Answer(answer) =
        read_at(SKILLS, vec![(Ask::ListSkills, inventory.clone())], true).await
    else {
        panic!("not answered")
    };
    assert_eq!(answer, inventory);
    let done = Answer::ShippedSkills {
        outcomes: Vec::new(),
    };
    let Sent::Answer(answer) = change_at(SKILLS, vec![(change(), done.clone())], true).await else {
        panic!("not answered")
    };
    assert_eq!(answer, done);
}

#[tokio::test]
async fn a_host_at_64_still_answers_the_skills_asks() {
    assert!(matches!(
        read_at(
            MCP_SERVERS,
            vec![(Ask::ListSkills, Answer::Skills(SkillInventory::default()))],
            true
        )
        .await,
        Sent::Answer(Answer::Skills(_))
    ));
}

#[tokio::test]
async fn a_connection_that_changed_before_the_ask_sends_nothing() {
    assert!(matches!(
        read_at(SKILLS, Vec::new(), false).await,
        Sent::Unsent(_)
    ));
    // The change was not stamped and sent either: no ask follows the epoch.
    assert!(matches!(
        change_at(SKILLS, Vec::new(), false).await,
        Sent::Unsent(_)
    ));
}

#[tokio::test]
async fn a_host_that_refuses_a_stamped_change_is_a_failure_and_not_a_lost_answer() {
    let failed = Answer::Failed {
        text: "Choose a place".into(),
    };
    let Sent::Answer(answer) = change_at(SKILLS, vec![(change(), failed.clone())], true).await
    else {
        panic!("not answered")
    };
    assert_eq!(answer, failed);
}

#[test]
fn skill_updates_need_version_101_advertised_and_negotiated() {
    let updates = tsumugi_protocol::SKILL_UPDATES;
    let mut host = hello(vec![SKILLS]);
    assert!(!skills::updates_supported(&host, updates));
    host.speaks.push(updates);
    assert!(!skills::updates_supported(&host, SKILLS));
    assert!(skills::updates_supported(&host, updates));
}

#[test]
fn taking_a_queued_message_requires_explicit_support() {
    let new = tsumugi_protocol::TAKE_QUEUED;
    let old = tsumugi_protocol::SKILL_UPDATES;
    assert!(!actions::can_take_queued(new, &[old]));
    assert!(!actions::can_take_queued(old, &[new]));
    assert!(actions::can_take_queued(new, &[new]));
}
