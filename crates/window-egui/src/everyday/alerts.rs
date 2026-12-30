use crate::client::State;
use eframe::egui;
use std::fs::{self, File};
use tsumugi_model::paths;
use tsumugi_window_shared::{
    alerts::{notify_waiting, open_numbers},
    window_socket::BESIDE,
};

#[derive(Default)]
pub struct Alerts {
    pub pending: Vec<(String, String)>,
    owner: Option<File>,
}
pub fn eligible(focused: bool, legacy: usize) -> bool {
    !focused && legacy == 0
}
impl Alerts {
    fn claim(&mut self) -> std::io::Result<()> {
        if self.owner.is_none() {
            let file = super::path("notifications.lock");
            fs::create_dir_all(file.parent().unwrap())?;
            let lock = File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(file)?;
            lock.try_lock()?;
            self.owner = Some(lock);
        }
        Ok(())
    }
    pub fn send(&mut self, ctx: &egui::Context, state: &State) {
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let Some(runtime) = &state.runtime else {
            return;
        };
        // A legacy window already elects one sender among its live sockets.
        let desktop = crate::DESKTOP.get().is_some();
        if !desktop && self.claim().is_err() {
            return;
        }
        // What the input holds is of the last frame drawn: a window out of
        // sight draws none.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(i.focused));
        runtime.spawn(async move {
            let windows = paths::windows_dir(&paths::instance_state());
            let send = if desktop {
                use tsumugi_window_shared::window_socket::{first_open, number};
                !focused && first_open(&windows, number())
            } else {
                let legacy = open_numbers(&windows)
                    .into_iter()
                    .filter(|n| *n < BESIDE)
                    .count();
                eligible(focused, legacy)
            };
            if send {
                for (name, why) in pending {
                    notify_waiting(&name, &why).await
                }
            }
        });
    }
}
