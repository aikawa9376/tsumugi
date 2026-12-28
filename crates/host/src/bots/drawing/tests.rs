use super::*;

#[test]
fn bot_drawing_belongs_to_the_work_environment() {
    let mut drawings = HashMap::new();
    let a = drawing_slot(&mut drawings, "/a".into(), "bot");
    let b = drawing_slot(&mut drawings, "/b".into(), "bot");
    assert!(!Arc::ptr_eq(&a, &b));
    assert!(Arc::ptr_eq(
        &a,
        &drawing_slot(&mut drawings, "/a".into(), "bot")
    ));
}

#[tokio::test]
async fn bot_drawing_rejects_duplicate_runs_and_stale_decisions() {
    let mut slot = Slot::default();
    assert!(slot.check(None).is_ok());
    let task = tokio::spawn(std::future::pending::<()>());
    slot.current = Some(Drawing {
        run: "first".into(),
        state: State::Working(task.abort_handle()),
    });
    assert!(slot.check(None).is_err());
    assert!(slot.check(Some("first")).is_err());
    assert!(slot.candidate("first").is_err());
    assert!(slot.cancel("other").is_err());
    slot.cancel("first").unwrap();
    assert!(task.await.unwrap_err().is_cancelled());
    slot.current = Some(Drawing {
        run: "second".into(),
        state: State::Ready("png".into()),
    });
    slot.complete("first", Err("late".into()));
    assert!(slot.candidate("first").is_err());
    assert_eq!(slot.candidate("second").unwrap(), "png");
    assert!(slot.check(Some("second")).is_ok());
    slot.cancel("second").unwrap();
    assert!(slot.current.is_none());
}
