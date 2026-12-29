//! Something a sheet reads of the host, once or again and again.
use super::parts::Pending;
use crate::client::State;
use eframe::egui;
use std::time::{Duration, Instant};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask};

pub struct Read<T> {
    pub pending: Pending,
    pub value: Option<T>,
    due: Option<Instant>,
}

/// Read as soon as it is first polled.
impl<T> Default for Read<T> {
    fn default() -> Self {
        Self {
            pending: Pending::default(),
            value: None,
            due: Some(Instant::now()),
        }
    }
}

impl<T> Read<T> {
    pub fn reload(&mut self) {
        self.due = Some(Instant::now());
    }

    /// Reads again once `wait` has passed, unless it was due sooner.
    pub fn again(&mut self, ctx: &egui::Context, wait: Duration) {
        if self.due.is_none() && !self.pending.busy() {
            self.due = Some(Instant::now() + wait);
            ctx.request_repaint_after(wait);
        }
    }

    /// Asks when it is due, and keeps what `take` makes of the answer. True
    /// in the frame a value arrives.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        state: &State,
        env: &EnvironmentId,
        ask: impl FnOnce() -> Ask,
        take: impl FnOnce(Answer) -> Option<T>,
    ) -> bool {
        let mut arrived = false;
        if let Some(value) = self.pending.receive().and_then(take) {
            self.value = Some(value);
            arrived = true;
        }
        if let Some(due) = self.due
            && !self.pending.busy()
        {
            let now = Instant::now();
            if due <= now {
                self.due = None;
                self.pending.send(state, env, ask());
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
        arrived
    }
}
