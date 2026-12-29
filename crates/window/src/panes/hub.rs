//! The hub of the panes the window shows, made once: their daemon, the
//! panes themselves, the theme's palette they are drawn in, and the wakeups
//! that redraw them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use tokio::sync::mpsc;
use tsumugi_protocol::Colours;
use tsumugi_term::Palette;

use super::{close_shell, keep_drawn};
use crate::bridge::AppCtx;
use crate::console::{Hub, Panes};
use crate::content::Tab;
use crate::shell::Local;

/// The palette of `colours`, as the host read them.
pub(crate) fn palette_of(colours: &Colours) -> Palette {
    match colours {
        Colours::Theme { text } => Palette::from_ghostty(text).unwrap_or_default(),
        Colours::Own | Colours::Unreadable { .. } => Palette::default(),
    }
}

/// The hub, made once for the component that calls it and given to the
/// components below it.
pub(crate) fn use_hub(app: AppCtx, local: Local) -> Hub {
    // The theme's palette, which a new theme replaces.
    let palette = use_signal(|| {
        let host = app.host.peek();
        let theme = host
            .work
            .as_ref()
            .and_then(|w| w.config.configured.as_ref());
        theme.map_or_else(Palette::default, |c| palette_of(&c.theme.colours))
    });
    let frames = use_frames(local.frame);
    let hub = use_hook(|| {
        let (wake, woken) = mpsc::unbounded_channel::<Tab>();
        let panes: Panes = Rc::new(RefCell::new(HashMap::new()));
        let drawn = Rc::new(tokio::sync::Notify::new());
        spawn(redraw_woken(
            app,
            local,
            frames,
            panes.clone(),
            drawn.clone(),
            woken,
        ));
        Hub {
            daemons: Rc::new(move |environment| app.daemon_of(environment)),
            panes,
            #[cfg(unix)]
            guis: Rc::new(RefCell::new(HashMap::new())),
            attaching: Rc::new(RefCell::new(HashSet::new())),
            wake,
            drawn,
            palette,
        }
    });
    #[cfg(unix)]
    use_hook({
        let hub = hub.clone();
        move || {
            spawn(super::gui::follow(app, hub));
        }
    });
    use_context_provider({
        let hub = hub.clone();
        move || hub
    });
    hub
}

/// The longest a console's redraws are held back: one frame.
pub(crate) const FRAME: Duration = Duration::from_millis(16);

/// How often the page follows a console the GPU layer draws by itself: for
/// where the caret is, and for what the host is told of the screen.
const CALM: Duration = Duration::from_millis(200);

/// The tabs woken for the next redraw. A wakeup after a quiet frame is
/// answered at once, so a key's echo is not held back; wakeups that follow
/// within a frame of the last redraw wait out the rest of it and come
/// together.
async fn next_wakeups(
    woken: &mut mpsc::UnboundedReceiver<Tab>,
    drawn_at: &mut Option<tokio::time::Instant>,
    elsewhere: impl Fn(&Tab) -> bool,
) -> Option<Vec<Tab>> {
    let mut woke = vec![woken.recv().await?];
    if let Some(at) = *drawn_at {
        loop {
            let calm = woke.iter().all(&elsewhere);
            tokio::select! {
                () = tokio::time::sleep_until(at + if calm { CALM } else { FRAME }) => break,
                Some(tab) = woken.recv() => if !woke.contains(&tab) { woke.push(tab) },
            }
        }
    }
    while let Ok(t) = woken.try_recv() {
        if !woke.contains(&t) {
            woke.push(t);
        }
    }
    *drawn_at = Some(tokio::time::Instant::now());
    Some(woke)
}

#[derive(Clone, Copy)]
struct Frames {
    display: Signal<u64>,
    other: Signal<u64>,
    active_only: Signal<u64>,
    conversation: Signal<u64>,
}

impl Frames {
    fn wake<'a>(
        &mut self,
        active: Option<&Tab>,
        mut woke: Vec<Tab>,
        shown: impl IntoIterator<Item = &'a Tab>,
        conversation: impl Fn(&Tab) -> bool,
    ) -> bool {
        // The conversation prompt still routes keys to an agent dialog.
        if active.is_some_and(|tab| woke.contains(tab) && conversation(tab)) {
            *self.conversation.write() += 1;
        }
        visible_consoles(&mut woke, shown, conversation);
        if woke.is_empty() {
            return false;
        }
        self.redraw(active, &woke);
        true
    }

    fn redraw(&mut self, active: Option<&Tab>, woke: &[Tab]) {
        if !active.is_some_and(|tab| woke.contains(tab)) {
            *self.other.write() += 1;
        } else if woke.len() == 1 {
            *self.active_only.write() += 1;
        }
        *self.display.write() += 1;
    }
}

#[derive(Clone, Copy)]
struct ActiveFrame(Memo<u64>);

#[derive(Clone, Copy)]
struct SplitFrame(Memo<u64>);

#[derive(Clone, Copy)]
struct ConversationWake(Signal<u64>);

fn use_frames(display: Signal<u64>) -> Frames {
    let other = use_signal(|| 0);
    // Discount only wakeups confined to other splits. Direct writes to the
    // display frame still count, even when several redraws arrive together.
    let active = use_memo(move || display() - other());
    use_context_provider(|| ActiveFrame(active));
    let active_only = use_signal(|| 0);
    let split = use_memo(move || display() - active_only());
    use_context_provider(|| SplitFrame(split));
    let conversation = use_signal(|| 0);
    use_context_provider(|| ConversationWake(conversation));
    Frames {
        conversation,
        display,
        other,
        active_only,
    }
}

pub(crate) fn use_active_frame() -> Memo<u64> {
    use_context::<ActiveFrame>().0
}

pub(crate) fn use_split_frame() -> Memo<u64> {
    use_context::<SplitFrame>().0
}

fn visible_consoles<'a>(
    woke: &mut Vec<Tab>,
    shown: impl IntoIterator<Item = &'a Tab>,
    conversation: impl Fn(&Tab) -> bool,
) {
    let consoles: Vec<_> = shown.into_iter().filter(|tab| !conversation(tab)).collect();
    woke.retain(|tab| consoles.contains(&tab));
}

/// Coalesce wakeups into at most one redraw a frame, and only for the panes
/// on screen; another pane is drawn afresh when it is shown. The images a
/// console drew are kept, and a shell that has exited has its windows
/// closed.
async fn redraw_woken(
    app: AppCtx,
    local: Local,
    mut frames: Frames,
    panes: Panes,
    drawn: Rc<tokio::sync::Notify>,
    mut woken: mpsc::UnboundedReceiver<Tab>,
) {
    let mut drawn_at = None;
    while let Some(woke) = next_wakeups(&mut woken, &mut drawn_at, |tab| {
        panes.borrow().get(tab).is_some_and(|p| p.grid_watched())
    })
    .await
    {
        for tab in &woke {
            if let Tab::Session(environment, id) = tab {
                let drawn = panes
                    .borrow()
                    .get(tab)
                    .map(|p| p.take_drawn())
                    .unwrap_or_default();
                if !drawn.is_empty() {
                    keep_drawn(local.gallery, environment.clone(), id.clone(), drawn);
                }
            }
            let remote = app.remote_status_of(tab.environment()).is_some();
            let gone = panes.borrow().get(tab).is_some_and(|p| {
                if remote {
                    p.program_exited()
                } else {
                    p.exited()
                }
            });
            if let (Tab::Terminal(environment, id), true) = (tab, gone) {
                close_shell(app, &panes, environment, *id);
            }
        }
        let content = app.content.peek();
        let Some(layout) = content.windows.current() else {
            continue;
        };
        if frames.wake(
            content.active(),
            woke,
            layout.windows().iter().map(|w| &w.shows),
            |tab| content.conversation(tab),
        ) {
            drawn.notify_one();
        }
    }
}

impl crate::shell::Ui {
    /// Draw every console open in `colours`: what is drawn, and what a
    /// program asking for its colours is told.
    pub(crate) fn repaint(&self, colours: &Colours) {
        let palette = palette_of(colours);
        for pane in self.hub.panes.borrow().values() {
            pane.set_palette(&palette);
        }
        let mut signal = self.hub.palette;
        signal.set(palette);
    }
}

// Leave room for the next GPU wakeup at CALM before rechecking a lone
// leading edge. The daemon may still be catching up on that first read.
const FINAL_CHECK: Duration = Duration::from_millis(225);

async fn dialog_checks<T: Clone + PartialEq>(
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

/// An agent reports no status for a dialog it opens itself, so the host
/// looks at the active session’s screen even while its conversation is shown.
pub(crate) fn use_redraws_told(app: AppCtx) {
    let frame = use_active_frame();
    let conversation = use_context::<ConversationWake>().0;
    let target = use_memo(move || {
        let content = app.content.read();
        let tab @ Tab::Session(..) = content.active()? else {
            return None;
        };
        Some((tab.clone(), app.agent_of(Some(tab))))
    });
    let changes = use_hook(move || {
        let (changes, receiver) = tokio::sync::watch::channel(None);
        spawn(dialog_checks(receiver, move |(tab, agent)| {
            if let Tab::Session(environment, session) = tab {
                app.tell_host_in(
                    &environment,
                    tsumugi_protocol::Request::Redrawn { session, agent },
                );
            }
        }));
        changes
    });
    use_effect(move || {
        let _ = (frame(), conversation());
        changes.send_replace(target());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::Instant;

    fn tab(n: u128) -> Tab {
        Tab::Terminal(tsumugi_model::EnvironmentId::new("here"), n)
    }

    #[test]
    fn a_conversation_never_counts_as_a_visible_console_even_beside_a_waking_shell() {
        let session = Tab::Session(tsumugi_model::EnvironmentId::new("here"), "a".into());
        let shell = tab(2);
        let mut woke = vec![session.clone(), shell.clone(), tab(3)];
        visible_consoles(&mut woke, [&session, &shell], |t| t == &session);
        assert_eq!(woke, [shell]);
        let mut woke = vec![session.clone()];
        visible_consoles(&mut woke, [&session], |_| true);
        assert!(woke.is_empty());
        woke.push(session.clone());
        visible_consoles(&mut woke, [&session], |_| false);
        assert_eq!(woke, [session]);
    }

    #[test]
    fn only_the_active_conversation_wakes_dialog_checks_without_drawing() {
        let mut dom = VirtualDom::new(|| {
            let frame = use_signal(|| 0);
            let mut frames = use_frames(frame);
            let session = Tab::Session(tsumugi_model::EnvironmentId::new("here"), "a".into());
            let shell = tab(2);
            let shown = [&session, &shell];
            let conversation = |tab: &Tab| tab == &session;
            assert!(!frames.wake(Some(&shell), vec![session.clone()], shown, conversation));
            assert_eq!(*frames.conversation.peek(), 0);
            assert!(!frames.wake(Some(&session), vec![session.clone()], shown, conversation));
            assert_eq!(*frames.conversation.peek(), 1);
            assert_eq!(*frames.display.peek(), 0);
            assert_eq!(*frames.other.peek(), 0);
            assert_eq!(*frames.active_only.peek(), 0);
            assert!(frames.wake(
                Some(&session),
                vec![session.clone(), shell.clone()],
                shown,
                conversation
            ));
            assert_eq!(*frames.conversation.peek(), 2);
            assert_eq!(*frames.display.peek(), 1);
            assert_eq!(*frames.other.peek(), 1);
            assert_eq!(*frames.active_only.peek(), 0);
            rsx! {}
        });
        dom.rebuild_in_place();
    }

    #[test]
    fn a_shell_in_another_split_advances_the_display_but_not_dialog_or_read() {
        use std::cell::Cell;
        type Probe = Rc<Cell<Option<(Frames, Memo<u64>, Memo<u64>)>>>;
        let probe = Probe::default();
        let mut dom = VirtualDom::new(|| {
            let frame = use_signal(|| 0);
            let frames = use_frames(frame);
            use_context::<Probe>().set(Some((frames, use_active_frame(), use_split_frame())));
            rsx! {}
        })
        .with_root_context(probe.clone());
        dom.rebuild_in_place();
        dom.in_runtime(|| {
            let (mut frames, active, split) = probe.get().unwrap();
            let a = Tab::Session(tsumugi_model::EnvironmentId::new("here"), "a".into());
            let b = tab(2);
            frames.redraw(Some(&a), std::slice::from_ref(&b));
            assert_eq!(*frames.display.peek(), 1);
            assert_eq!(*active.read(), 0);

            // A dialog opens, and B writes again before either consumer runs.
            frames.redraw(Some(&a), &[a.clone(), b.clone()]);
            frames.redraw(Some(&a), std::slice::from_ref(&b));
            assert_eq!(*active.read(), 1);

            // A redraw requested directly (such as scrolling) still counts.
            *frames.display.write() += 1;
            frames.redraw(Some(&a), &[b]);
            assert_eq!(*active.read(), 2);
            assert_eq!(*split.read(), 5);
            frames.redraw(Some(&a), std::slice::from_ref(&a));
            assert_eq!(*active.read(), 3);
            assert_eq!(*split.read(), 5);
        });
    }

    #[tokio::test(start_paused = true)]
    async fn dialog_checks_lead_space_and_trail_output_without_delaying_a_quiet_key() {
        let (wake, changes) = tokio::sync::watch::channel(None);
        let (sent, mut checks) = mpsc::unbounded_channel();
        let task = tokio::spawn(dialog_checks(changes, move |id| {
            sent.send((id, Instant::now())).unwrap();
        }));
        let start = Instant::now();
        wake.send_replace(Some(1));
        assert_eq!(checks.recv().await, Some((1, start)));
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            wake.send_replace(Some(1));
        }
        assert_eq!(checks.recv().await, Some((1, start + CALM)));
        tokio::time::sleep(Duration::from_millis(10)).await;
        wake.send_replace(Some(1));
        assert_eq!(checks.recv().await, Some((1, start + CALM * 2)));
        tokio::time::sleep(CALM * 3).await;
        let now = Instant::now();
        wake.send_replace(Some(1));
        assert_eq!(checks.recv().await, Some((1, now)));
        assert_eq!(checks.recv().await, Some((1, now + FINAL_CHECK)));
        drop(wake);
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn dialog_checks_switch_at_once_and_stop_outside_sessions() {
        let (wake, changes) = tokio::sync::watch::channel(None);
        let (sent, mut checks) = mpsc::unbounded_channel();
        let task = tokio::spawn(dialog_checks(changes, move |id| {
            sent.send((id, Instant::now())).unwrap();
        }));
        for id in [1, 2] {
            let now = Instant::now();
            wake.send_replace(Some(id));
            assert_eq!(checks.recv().await, Some((id, now)));
        }
        wake.send_replace(None);
        tokio::time::sleep(CALM * 3).await;
        assert!(checks.try_recv().is_err());
        drop(wake);
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_wakeup_after_a_quiet_frame_is_redrawn_at_once() {
        let (wake, mut woken) = mpsc::unbounded_channel();
        let mut drawn_at = None;
        wake.send(tab(1)).unwrap();
        let start = Instant::now();
        let woke = next_wakeups(&mut woken, &mut drawn_at, |_| false)
            .await
            .unwrap();
        assert_eq!(woke, vec![tab(1)]);
        assert_eq!(start.elapsed(), Duration::ZERO);
        tokio::time::sleep(FRAME * 3).await;
        wake.send(tab(1)).unwrap();
        let start = Instant::now();
        next_wakeups(&mut woken, &mut drawn_at, |_| false)
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn wakeups_within_a_frame_of_a_redraw_wait_it_out_and_come_together() {
        let (wake, mut woken) = mpsc::unbounded_channel();
        let mut drawn_at = None;
        wake.send(tab(1)).unwrap();
        next_wakeups(&mut woken, &mut drawn_at, |_| false)
            .await
            .unwrap();
        let drawn = Instant::now();
        tokio::time::sleep(Duration::from_millis(4)).await;
        wake.send(tab(1)).unwrap();
        wake.send(tab(2)).unwrap();
        let woke = next_wakeups(&mut woken, &mut drawn_at, |_| false)
            .await
            .unwrap();
        assert_eq!(woke, vec![tab(1), tab(2)]);
        assert_eq!(drawn.elapsed(), FRAME);
    }

    #[tokio::test(start_paused = true)]
    async fn a_console_drawn_elsewhere_moves_the_page_rarely_until_another_one_wakes() {
        let (wake, mut woken) = mpsc::unbounded_channel();
        let start = Instant::now();
        let mut drawn_at = Some(start);
        wake.send(tab(1)).unwrap();
        next_wakeups(&mut woken, &mut drawn_at, |t| *t == tab(1))
            .await
            .unwrap();
        assert_eq!(start.elapsed(), CALM);
        let start = Instant::now();
        wake.send(tab(1)).unwrap();
        wake.send(tab(2)).unwrap();
        let woke = next_wakeups(&mut woken, &mut drawn_at, |t| *t == tab(1))
            .await
            .unwrap();
        assert_eq!(woke, vec![tab(1), tab(2)]);
        assert_eq!(start.elapsed(), FRAME);
    }

    #[tokio::test(start_paused = true)]
    async fn a_pane_woken_repeatedly_in_one_frame_is_checked_once() {
        let (wake, mut woken) = mpsc::unbounded_channel();
        for id in [2, 1, 2, 2, 1] {
            wake.send(tab(id)).unwrap();
        }
        let woke = next_wakeups(&mut woken, &mut None, |_| false)
            .await
            .unwrap();
        assert_eq!(woke, vec![tab(2), tab(1)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_channel_ends_the_redraws() {
        let (wake, mut woken) = mpsc::unbounded_channel::<Tab>();
        drop(wake);
        assert!(
            next_wakeups(&mut woken, &mut None, |_| false)
                .await
                .is_none()
        );
    }
}
