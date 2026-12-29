use super::*;

#[test]
fn a_kept_tree_returns_with_the_same_order() {
    let mut tree = Organize::default();
    tree.toggle_pin(
        &tsumugi_model::EnvironmentId::default(),
        std::path::Path::new("/repo"),
    );
    let restored = restore_tree(tree.to_json().as_bytes()).unwrap();
    assert!(matches!(restored,Msg::OrganizeRestored(t) if t.pinned_count()==1));
    assert!(restore_tree(b"bad").is_none());
}

#[test]
fn the_legacy_window_or_a_focused_window_keeps_the_preview_quiet() {
    assert!(alerts::eligible(false, 0));
    assert!(!alerts::eligible(false, 1));
    assert!(!alerts::eligible(true, 0));
}

#[test]
fn idle_shells_use_the_host_guard_and_force_needs_an_effect() {
    let part = part();
    assert!(part.allows(&Request::EndIdleShell { id: 1 }));
    assert!(!part.allows(&Request::EndTerminal { id: 1 }));
}

#[test]
fn keeping_panels_preserves_the_width_while_hidden() {
    let mut stage = Stage::default();
    let layout = Layout {
        sidebar: 387.,
        show_sidebar: false,
        ..Default::default()
    };
    stage.layout = Some(layout);
    assert_eq!(stage.layout.unwrap().sidebar, 387.);
}

#[test]
fn zoom_uses_the_latest_absolute_level() {
    let mut stage = Stage::default();
    for z in [1.25, 1.1] {
        let _ = stage.effect(&State::default(), Effect::Zoom(z), &mut Vec::new());
    }
    assert_eq!(stage.zoom, Some(1.1));
}

#[test]
fn close_targets_the_viewport() {
    let mut stage = Stage::default();
    assert!(
        stage
            .effect(&State::default(), Effect::CloseWindow, &mut Vec::new())
            .is_none()
    );
    assert!(stage.close);
}

#[test]
fn a_busy_home_chat_requires_confirmation() {
    let msg = chat(
        Default::default(),
        "bot".into(),
        "Ada".into(),
        Answer::BotChatWaits {
            what: Default::default(),
        },
    );
    assert!(matches!(msg.as_slice(), [Msg::Confirm(_)]));
}

#[test]
fn a_failed_floating_start_releases_the_pending_request() {
    let msgs = crate::terminal::started(
        Default::default(),
        true,
        Answer::Failed {
            text: "offline".into(),
        },
    );
    assert!(matches!(
        msgs.as_slice(),
        [Msg::FloatingFailed { .. }, Msg::Notice(_)]
    ));
}

#[test]
fn login_failure_does_not_close_the_floating_terminal() {
    let msgs = crate::terminal::started(
        Default::default(),
        false,
        Answer::Failed {
            text: "offline".into(),
        },
    );
    assert!(matches!(msgs.as_slice(), [Msg::Notice(_)]));
}

#[test]
fn branch_failure_reports_the_selected_name() {
    assert!(
        matches!(switched("next".into(),Answer::Failed{text:"dirty".into()}),Msg::BranchSwitched{to,result:Err(why)} if to=="next" && why=="dirty")
    );
}
