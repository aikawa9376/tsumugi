use super::*;
use std::sync::LazyLock;
use tsumugi_core::settings::Osc52;

static MACHINE: LazyLock<Option<String>> = LazyLock::new(tsumugi_sys::host_name);

pub(super) fn clipboard(policy: Osc52, text: Option<String>) -> Option<String> {
    text.filter(|_| policy == Osc52::Write)
}

pub(super) struct Watch {
    pending: Arc<AtomicBool>,
    title: Arc<AtomicBool>,
    next: std::cell::Cell<Option<Instant>>,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            pending: Arc::new(AtomicBool::new(true)),
            title: Arc::new(AtomicBool::new(true)),
            next: Default::default(),
        }
    }
}

impl Watch {
    /// Whether the next title may be shown; egui wakes a little before the time
    /// it is asked for, so a pass that comes too early asks again.
    fn due(&self, ctx: &egui::Context, now: Instant) -> bool {
        let left = self
            .next
            .get()
            .map_or(Duration::ZERO, |next| next.saturating_duration_since(now));
        if !left.is_zero() {
            ctx.request_repaint_after(left);
        }
        left.is_zero()
    }

    fn receive(
        &self,
        ctx: &egui::Context,
        policy: Osc52,
        view: &ViewState,
        tab: &Tab,
        pane: &Pane,
        out: &mut Vec<Msg>,
    ) {
        let now = Instant::now();
        let title = if let Tab::Terminal(env, id) = tab
            && self.title.load(Ordering::Relaxed)
            && !tsumugi_core::tree::terminals(view.hosts.work(env))
                .iter()
                .any(|t| t.id == *id && t.name_given)
            && self.due(ctx, now)
        {
            self.title.store(false, Ordering::Relaxed);
            let pending = self.title.clone();
            let wake = ctx.clone();
            let next = now + Duration::from_millis(250);
            let title = pane.take_title(move || {
                pending.store(true, Ordering::Relaxed);
                wake.request_repaint_after(next.saturating_duration_since(Instant::now()));
            });
            self.next.set(Some(next));
            title
        } else {
            None
        };
        if !self.pending.swap(false, Ordering::Relaxed) && title.is_none() {
            return;
        }
        let pending = self.pending.clone();
        let wake = ctx.clone();
        let signals = pane.take_signals(move || {
            pending.store(true, Ordering::Relaxed);
            wake.request_repaint();
        });
        if let Some(text) = clipboard(policy, signals.clipboard) {
            ctx.copy_text(text);
        }
        let attention = signals.attention && matches!(tab, Tab::Terminal(..));
        if title.is_some() || signals.cwd.is_some() || attention {
            out.push(Msg::TerminalSignal {
                tab: tab.clone(),
                machine: signals.cwd.as_ref().and_then(|_| MACHINE.as_ref().cloned()),
                cwd: signals.cwd,
                title,
                attention,
            });
        }
    }
}

impl Hub {
    pub(crate) fn signals(&self, ctx: &egui::Context, policy: Osc52, view: &ViewState) -> Vec<Msg> {
        let mut store = self.0.borrow_mut();
        let mut out = Vec::new();
        for (tab, ready) in &store.ready {
            ready
                .signals
                .receive(ctx, policy, view, tab, &ready.pane, &mut out);
        }
        for (tab, entry) in &mut store.entries {
            if entry.pane.is_none()
                && let Ok(result) = entry.attached.try_recv()
            {
                match result {
                    Ok(pane) => entry.pane = Some(pane),
                    Err(err) => entry.fail(err),
                }
            }
            if let Some(pane) = &entry.pane {
                entry
                    .signals
                    .receive(ctx, policy, view, tab, pane, &mut out);
            }
        }
        out
    }
}
