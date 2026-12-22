use super::*;
use crate::overlay::{Holder, holder};
use crate::scenario::Scenario;
use crate::testing::{here, listing, session};
use tsumugi_model::Key;

fn report(id: u64) -> Report {
    Report {
        id,
        title: "Morning brief".into(),
        at_ms: 1,
        project: Some("p".into()),
        bot: Some("Planner".into()),
        issue: Some("i".into()),
        session: Some("abcd".into()),
        sequence: id,
        unread: true,
    }
}

fn issue_of(id: &str) -> tsumugi_model::LocalIssue {
    serde_json::from_value(serde_json::json!({
        "id": id, "number": 1, "dir": "/r", "title": "Brief", "body": "", "state": "done",
        "session": null, "error": null,
    }))
    .unwrap()
}

fn listed(written: bool, issue: bool) -> Scenario {
    let mut writer = session("writer").build();
    writer.code = written.then(|| "abcd".parse().unwrap());
    Scenario::new()
        .event(listing([writer]).with(|work| {
            work.tree.reports = vec![report(2), report(1)];
            if issue {
                work.tree.local_issues = vec![issue_of("i")];
            }
        }))
        .send(Msg::ReportShow(here(), 1))
}

#[test]
fn a_report_opens_in_its_sheet_holds_the_keys_and_closes_with_escape() {
    let run = listed(true, true);
    let sheet = run.state().overlays.report.as_ref().unwrap();
    assert_eq!((&sheet.environment, sheet.report.id), (&here(), 1));
    assert_eq!(holder(run.state()), Some(Holder::Report));
    for (key, scroll) in [
        (Key::new("ArrowDown"), Scroll::Lines(1)),
        (Key::new("d").ctrl(), Scroll::HalfPages(1)),
        (Key::new("u").ctrl(), Scroll::HalfPages(-1)),
    ] {
        let mut state = run.state().clone();
        let effects = update::step(&mut state, Msg::HeldKey(key));
        assert_eq!(effects, [Effect::ScrollReport(scroll)]);
    }
    let closed = run.send(Msg::HeldKey(Key::new("Escape")));
    assert_eq!(closed.state().overlays.report, None);
}

#[test]
fn a_report_that_is_gone_opens_nothing() {
    let run = listed(true, true)
        .send(Msg::ReportClose)
        .send(Msg::ReportShow(here(), 9));
    assert_eq!(run.state().overlays.report, None);
}

#[test]
fn a_report_leads_to_its_listed_session_and_else_to_its_issue() {
    let of = |run: &Scenario| source(run.state().hosts.work(&here()), &report(1));
    let run = listed(true, true);
    assert_eq!(of(&run), Some(Source::Session("writer".into())));
    let run = run.send(Msg::HeldKey(Key::new("Enter")));
    assert_eq!(run.state().overlays.report, None);
    assert_eq!(
        run.state().content.active(),
        Some(&crate::content::Tab::Session(here(), "writer".into()))
    );

    let run = listed(false, true);
    assert_eq!(of(&run), Some(Source::Issue("i".into())));
    let run = run.send(Msg::ReportFollow);
    assert!(run.state().overlays.local_issues.is_some());

    let run = listed(false, false);
    assert_eq!(of(&run), None);
    let run = run.send(Msg::ReportFollow);
    assert!(run.state().overlays.report.is_some());
}
