use super::*;

#[test]
fn a_quiet_display_starts_immediately_and_bursts_wait_for_the_next_refresh() {
    let start = Instant::now();
    let mut clock = FrameClock::default();
    assert_eq!(clock.delay(start, 60_000), Duration::ZERO);
    clock.submitted(start);
    assert_eq!(clock.delay(start, 50_000), Duration::from_millis(20));
    let later = start + Duration::from_millis(4);
    assert_eq!(clock.delay(later, 100_000), Duration::from_millis(6));
    assert_eq!(clock.delay(later, 0), clock.delay(later, 60_000));
    assert_eq!(
        clock.delay(start + Duration::from_secs(1), 60_000),
        Duration::ZERO
    );
}

#[test]
fn losing_a_surface_returns_to_the_page_and_temporary_failures_are_bounded() {
    assert!(!retry(&SurfaceError::Lost, Duration::ZERO));
    assert!(!retry(&SurfaceError::OutOfMemory, Duration::ZERO));
    assert!(!retry(
        &SurfaceError::Other("validation".into()),
        Duration::ZERO
    ));
    for error in [SurfaceError::Timeout, SurfaceError::Outdated] {
        assert!(retry(&error, Duration::from_millis(300)));
        assert!(!retry(&error, SETTLE));
    }
}
