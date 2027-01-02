use crate::client::State;
use eframe::egui;
use tsumugi_model::paths;
use tsumugi_window_shared::{
    alerts::notify_waiting,
    window_socket::{first_open, number},
};

#[derive(Default)]
pub struct Alerts {
    pub pending: Vec<(String, String)>,
}

impl Alerts {
    pub fn send(&mut self, ctx: &egui::Context, state: &State) {
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let Some(runtime) = &state.runtime else {
            return;
        };
        // What the input holds is of the last frame drawn: a window out of
        // sight draws none.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(i.focused));
        runtime.spawn(async move {
            let windows = paths::windows_dir(&paths::instance_state());
            // One of the open windows tells it.
            if !focused && first_open(&windows, number()) {
                for (name, why) in pending {
                    notify_waiting(&name, &why).await
                }
            }
        });
    }
}
