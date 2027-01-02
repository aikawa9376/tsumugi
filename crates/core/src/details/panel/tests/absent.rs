use super::*;

fn titles(details: &Details) -> Vec<String> {
    details
        .shown
        .surface()
        .tabs
        .into_iter()
        .map(|t| t.title)
        .collect()
}

#[test]
fn known_empty_tabs_return_with_content_without_moving_status_or_history() {
    let run = Scenario::new()
        .event(work(read("a", with_links(Links::default()))))
        .send(shown(Some("a"), None));
    assert_eq!(
        titles(&run.state().details),
        ["Overview", "Code", "History", "Status"]
    );
    assert!(sight(&run.state().details).overview);
    let run = run
        .send(Msg::DetailsTab(3))
        .event(patch(2).change(DetailsChange::Timeline {
            session: "a".into(),
            entries: working().timeline.unwrap(),
        }));
    assert!(status(&run.state().details));
    assert_eq!(run.state().details.drill.tab(), 4);
    let run = run
        .send(Msg::DetailsTab(3))
        .event(patch(3).change(DetailsChange::Links {
            session: "a".into(),
            links: file_and_url().links.unwrap(),
        }));
    assert_eq!(
        titles(&run.state().details),
        [
            "Overview",
            "Code",
            "Timeline",
            "Resources",
            "History",
            "Status"
        ]
    );
    assert_eq!(run.state().details.drill.tab(), 4);
    assert_eq!(
        sight(&run.state().details).past.unwrap().dir,
        Some("/w".into())
    );
    let run = run
        .send(Msg::DetailsTab(3))
        .event(patch(4).change(DetailsChange::Links {
            session: "a".into(),
            links: Links::default(),
        }));
    assert_eq!(run.state().details.drill, Drill::default());
    let run = run.send(told(Told {
        drawn: vec![Shot::console(1, 1, 1, 5, None)],
    }));
    assert!(
        titles(&run.state().details)
            .iter()
            .any(|s| s == "Resources")
    );
}

#[test]
fn code_tracks_git_and_hidden_components_cannot_redirect_a_jump() {
    let run = Scenario::new()
        .event(
            snapshot().listed(
                listing()
                    .found("/scratch", None)
                    .session(session("scratch").cwd("/scratch")),
            ),
        )
        .send(shown(Some("a"), None))
        .send(Msg::DetailsShowComponent(Component::History))
        .send(shown(Some("scratch"), None));
    let d = &run.state().details;
    assert_eq!(
        titles(d),
        ["Overview", "Conversation", "Resources", "History", "Status"]
    );
    assert!(shows(d, Component::History));
    let run = run.send(Msg::DetailsShowComponent(Component::Log));
    assert!(shows(&run.state().details, Component::History));
    let run = run.send(shown(Some("a"), None));
    assert!(shows(&run.state().details, Component::History));
    assert_eq!(titles(&run.state().details)[1], "Code");
}

#[test]
fn only_pull_requests_have_a_files_tab() {
    use tsumugi_model::github::Listing as Gh;
    let mut d = of_window();
    let row = |listing| Item::GitHubItem(here(), "/r".into(), listing, 1);
    follow_selected(&mut d, Some(&row(Gh::Pulls)));
    settle_tabs(&mut d, None);
    show_component(&mut d, Component::GithubFiles);
    assert!(shows(&d, Component::GithubFiles));
    follow_selected(&mut d, Some(&row(Gh::Issues)));
    settle_tabs(&mut d, None);
    assert_eq!(titles(&d), ["Overview", "Conversation", "Status"]);
    assert_eq!(d.drill.tab(), 0);
}

#[test]
fn equal_titles_keep_their_identity_even_across_subjects() {
    let run = laid_out(
        "[[panel.session.tabs]]
title='First'
components=['session']
[[panel.session.tabs]]
title='Same'
components=['timeline']
[[panel.session.tabs]]
title='Same'
components=['files']",
    );
    let mut d = run.state().details.clone();
    assert_eq!(titles(&d), ["First", "Same", "Status"]);
    show_tab(&mut d, 1);
    retarget(&mut d, |s| s.described = false);
    settle_tabs(&mut d, None);
    retarget(&mut d, |s| s.described = true);
    assert_eq!(d.drill.tab(), 2);
    assert!(shows(&d, Component::Files));
    settle_tabs(&mut d, run.state().hosts.own().versioned_work());
    assert_eq!(d.drill.tab(), 1);
}

#[test]
fn a_task_stays_open_as_earlier_tabs_disappear() {
    let run = scenario()
        .event(work(read("a", working())))
        .send_all([
            shown(Some("a"), None),
            Msg::DetailsTab(TIMELINE),
            Msg::DetailsKey(Key::Last),
            Msg::DetailsKey(Key::Open),
        ])
        .event(patch(2).change(DetailsChange::Links {
            session: "a".into(),
            links: Links::default(),
        }));
    assert_eq!(run.state().details.drill.tab(), 3);
    assert_eq!(run.state().details.drill.task(), Some("c"));
}

#[test]
fn a_rollup_alone_keeps_the_timeline() {
    let run = Scenario::new()
        .event(work(read(
            "a",
            SessionRead {
                timeline: None,
                ..rolled()
            },
        )))
        .send(shown(Some("a"), None));
    assert_eq!(titles(&run.state().details)[2], "Timeline");
}

#[test]
fn a_custom_layout_keeps_the_first_tab_empty_slots_and_the_foot() {
    let run = Scenario::new()
        .event(crate::config::testing::configured(
            "[panel.session]
foot=['timeline']
[[panel.session.tabs]]
title='First'
components=['timeline']
[[panel.session.tabs]]
title='Empty'
components=[]
[[panel.session.tabs]]
title='Maybe'
components=['prompts']
[[panel.session.tabs]]
title='Mixed'
components=['timeline','history']",
        ))
        .event(work(DetailsWork::default()))
        .send(shown(Some("a"), None));
    assert_eq!(
        titles(&run.state().details),
        ["First", "Empty", "Maybe", "Mixed", "Status"]
    );
    let run = run.event(patch(2).change(DetailsChange::Links {
        session: "a".into(),
        links: Links::default(),
    }));
    let d = &run.state().details;
    assert_eq!(titles(d), ["First", "Empty", "Mixed", "Status"]);
    assert_eq!(d.shown.surface().foot[0].component, Component::Timeline);
    assert_eq!(d.shown.layout.surface(Subject::Session).tabs.len(), 4);
}

#[test]
fn pins_and_prompts_independently_restore_their_tabs() {
    let run = Scenario::new()
        .event(
            work(read("a", with_links(Links::default())))
                .with(|w| w.tree.resources = vec![resource("/w", "/w/file")]),
        )
        .send(shown(Some("a"), None));
    assert_eq!(
        titles(&run.state().details),
        ["Overview", "Code", "Resources", "History", "Status"]
    );
    let run = run.event(patch(2).change(DetailsChange::Links {
        session: "a".into(),
        links: Links {
            prompts: vec![tsumugi_model::links::Prompt {
                turn: 1,
                text: "look".into(),
                at_ms: None,
            }],
            ..Default::default()
        },
    }));
    assert_eq!(titles(&run.state().details)[2], "Conversation");
}
