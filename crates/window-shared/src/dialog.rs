use std::time::Duration;

/// How often the page follows a console the GPU layer draws by itself: for
/// where the caret is, and for what the host is told of the screen.
pub const CALM: Duration = Duration::from_millis(200);

// Leave room for the next GPU wakeup at CALM before rechecking a lone
// leading edge. The daemon may still be catching up on that first read.
pub const FINAL_CHECK: Duration = Duration::from_millis(225);

pub async fn dialog_checks<T: Clone + PartialEq>(
    mut changes: tokio::sync::watch::Receiver<Option<T>>,
    mut tell: impl FnMut(T),
) {
    use tokio::time::{Instant, sleep_until};

    let mut last: Option<(T, Instant, Instant)> = None;
    let mut due = None;
    loop {
        let changed = match due {
            None => changes.changed().await,
            Some(deadline) => tokio::select! {
                changed = changes.changed() => changed,
                () = sleep_until(deadline) => {
                    if let Some((target, _, sent)) = &mut last {
                        tell(target.clone());
                        *sent = Instant::now();
                    }
                    due = None;
                    continue;
                }
            },
        };
        if changed.is_err() {
            return;
        }
        let Some(target) = changes.borrow_and_update().clone() else {
            last = None;
            due = None;
            continue;
        };
        let now = Instant::now();
        // Count quiet from the change itself. A trailing check must never
        // add another interval to the GPU's own coalescing delay.
        if let Some((previous, woke, sent)) = &mut last
            && *previous == target
            && now < *woke + CALM
        {
            *woke = now;
            due = Some(*sent + CALM);
        } else {
            tell(target.clone());
            last = Some((target, now, now));
            due = Some(now + FINAL_CHECK);
        }
    }
}
