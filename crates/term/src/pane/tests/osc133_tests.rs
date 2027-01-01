use super::*;
use crate::PromptJump;
#[cfg(unix)]
use crate::RegionSource;

#[tokio::test]
async fn prompt_jumps_queue_one_frame_without_input_permission() {
    let (pane, mut queue) = queued_pane();
    pane.input.set(false);
    for direction in [PromptJump::Previous, PromptJump::Next] {
        pane.jump_prompt(direction);
        let WriteRequest::Frames { frames, input } = queue.try_recv().unwrap().request else {
            panic!("expected a prompt jump");
        };
        assert_eq!(frames.len(), 1);
        assert!(input.is_none());
    }
}

#[tokio::test]
async fn typing_after_a_jump_returns_live_before_the_viewport_arrives() {
    let (pane, mut queue) = queued_pane();
    pane.jump_prompt(PromptJump::Previous);
    pane.type_text("x");
    for needs_ticket in [false, false, true] {
        let WriteRequest::Frames { input, .. } = queue.try_recv().unwrap().request else {
            panic!("expected jump, viewport and typed text");
        };
        assert_eq!(input.is_some(), needs_ticket);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn command_regions_join_soft_wraps_and_keep_real_newlines() {
    let dir = tempfile::Builder::new()
        .prefix("tsumugi-")
        .tempdir_in(tsumugi_sys::local::temp_dir())
        .unwrap();
    let d = daemon(dir.path()).await;
    let id = d.spawn(Spawn {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), r"printf '\033]133;A\007\033]133;B\007cmd\n\033]133;C\007abcdefghijklmnopqrstuvwxyz\nend\n\033]133;D;0\007ready'; sleep 10".into()],
        cwd: std::env::temp_dir(),
        cols: 12,
        rows: 8,
        ..Spawn::default()
    }).await.unwrap();
    let pane = Pane::attach(&d, id, Size::new(12, 8), &Palette::default(), || {})
        .await
        .unwrap();
    for _ in 0..100 {
        if pane.screen().text().iter().any(|s| s.contains("ready")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let output = "abcdefghijklmnopqrstuvwxyz\nend\n";
    assert_eq!(
        pane.region(&d, RegionSource::CommandOutput).await.unwrap(),
        output
    );
    assert_eq!(
        pane.region(&d, RegionSource::LastCommand).await.unwrap(),
        format!("cmd\n{output}")
    );
    d.end(id).await.unwrap();
}
