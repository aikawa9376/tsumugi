use super::*;
use std::sync::LazyLock;
use tsumugi_core::settings::Osc52;

static MACHINE: LazyLock<Option<String>> = LazyLock::new(tsumugi_sys::host_name);

pub(super) fn clipboard(policy: Osc52, text: Option<String>) -> Option<String> {
    text.filter(|_| policy == Osc52::Write)
}

pub(super) struct Watch(Arc<AtomicBool>);

impl Default for Watch {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}

impl Watch {
    fn receive(
        &self,
        ctx: &egui::Context,
        policy: Osc52,
        tab: &Tab,
        pane: &Pane,
        out: &mut Vec<Msg>,
    ) {
        if !self.0.swap(false, Ordering::Relaxed) {
            return;
        }
        let pending = self.0.clone();
        let wake = ctx.clone();
        let signals = pane.take_signals(move || {
            pending.store(true, Ordering::Relaxed);
            wake.request_repaint();
        });
        if let Some(text) = clipboard(policy, signals.clipboard) {
            ctx.copy_text(text);
        }
        let attention = signals.attention && matches!(tab, Tab::Terminal(..));
        if signals.cwd.is_some() || attention {
            out.push(Msg::TerminalSignal {
                tab: tab.clone(),
                machine: signals.cwd.as_ref().and_then(|_| MACHINE.as_ref().cloned()),
                cwd: signals.cwd,
                attention,
            });
        }
    }
}

impl Hub {
    pub(crate) fn signals(&self, ctx: &egui::Context, policy: Osc52) -> Vec<Msg> {
        let mut store = self.0.borrow_mut();
        let mut out = Vec::new();
        for (tab, ready) in &store.ready {
            ready
                .signals
                .receive(ctx, policy, tab, &ready.pane, &mut out);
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
                entry.signals.receive(ctx, policy, tab, pane, &mut out);
            }
        }
        out
    }
}
