use eframe::egui;

pub(crate) const SETTLE_EPSILON: f32 = 0.5;

pub(crate) fn enabled(ui: &egui::Ui, setting_on: bool) -> bool {
    setting_on && ui.ctx().input(|i| i.focused) && ui.style().animation_time > 0.
}

pub(crate) fn dt(ui: &egui::Ui) -> f32 {
    ui.input(|i| i.stable_dt).clamp(0., 0.05)
}

pub(crate) fn decay(dt: f32, tau: f32) -> f32 {
    1. - (-dt / tau).exp()
}
