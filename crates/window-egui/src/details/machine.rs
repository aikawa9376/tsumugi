//! How a machine stands, and what can be done about it.
use super::{Draw, Msg, RichText, Ui, a11y, egui, rows};
use tsumugi_core::{
    actions::Action,
    details::{Component, Placed, Tone},
    icons::Icon,
};
use tsumugi_model::{EnvironmentId, time::ago};
use tsumugi_window_shared::{connection::work_machine, link::RemotePhase};

/// What can be done about a machine, in the order it is offered.
pub(super) const BUTTONS: [Component; 3] = [
    Component::EnvironmentRetry,
    Component::EnvironmentPair,
    Component::EnvironmentSettings,
];

/// Its name, how the connection to it stands and where it is.
pub(super) fn card(ui: &mut Ui, draw: &mut Draw<'_>, env: &EnvironmentId, now: u64) {
    let (state, theme) = (draw.state, draw.theme);
    let standing = state.standing(env);
    let remote = state.remote_status(env);
    let name = state.name(env);
    ui.spacing_mut().item_spacing.y = 4.;
    ui.add_space(4.);
    let size = egui::vec2(ui.available_width(), 24.);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
    let y = rect.center().y;
    let mut x = rect.left() + 8.;
    if crate::machines::ui::dot_color(theme, standing.mark).is_some() {
        let at = egui::pos2(x + 4., y);
        crate::machines::ui::paint_dot(ui.painter(), at, theme, standing.mark);
        x += 16.;
    }
    let mark = egui::Rect::from_center_size(egui::pos2(x + 7., y), egui::Vec2::splat(14.));
    (draw.pictures).icon(ui, standing.kind.icon(), mark, theme.var("--text-2"));
    x += 22.;
    let (font, ink) = (crate::theme::bold(15.), theme.var("--text"));
    let room = rect.right() - x;
    (draw.pictures.emoji).line(ui.painter(), egui::pos2(x, y), &name, font, ink, room);
    r.on_hover_text(&name);
    if let Some(remote) = &remote {
        ui.horizontal(|ui| {
            ui.add_space(8.);
            let host = RichText::new(&remote.host).monospace().size(12.);
            ui.add(egui::Label::new(host.color(theme.var("--text-3"))).truncate());
        });
    }
    ui.add_space(8.);
    if let Some(problem) = remote.as_ref().and_then(|r| r.problem.as_ref()) {
        egui::Frame::NONE
            .fill(theme.var("--fail-tint"))
            .stroke((1., theme.var("--fail")))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .outer_margin(egui::Margin::symmetric(8, 0))
            .show(ui, |ui| {
                let text = RichText::new(problem).size(12.);
                ui.label(text.color(theme.var("--text-2")));
            });
    }
    rows::fact(ui, draw, "Status", standing.words());
    if let Some(at) = remote.as_ref().and_then(|r| r.last_work_ms) {
        rows::fact(ui, draw, "Last work", &ago(now.saturating_sub(at)));
    }
    // Only a machine reached from here has an address to tell.
    let machine = remote.as_ref().and_then(|_| work_machine(env));
    if let Some(machine) = machine {
        rows::fact(ui, draw, "Address", &machine.address.to_string());
        rows::fact(ui, draw, "Machine key", &machine.server.to_string());
    }
    ui.add_space(4.);
}

/// The buttons of `env` that apply to it now, side by side while they fit.
pub(super) fn buttons(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    env: &EnvironmentId,
    placed: [Option<&Placed>; 3],
) {
    let remote = draw.state.remote_status(env);
    let retryable = remote.as_ref().is_some_and(|r| {
        r.retryable && matches!(r.phase, RemotePhase::Reconnecting | RemotePhase::Error)
    });
    let shows = [retryable, remote.is_some(), true];
    let does = [
        Action::MachineRetry,
        Action::MachinePair,
        Action::SettingsOpen,
    ];
    let all: Vec<_> = (placed.into_iter().zip(shows).zip(does))
        .filter_map(|((placed, shows), does)| Some((placed.filter(|_| shows)?, does)))
        .collect();
    for (placed, does) in all {
        let theme = draw.theme;
        ui.spacing_mut().item_spacing.y = 4.;
        let size = egui::vec2(ui.available_width(), 32.);
        let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
        let rect = rect.shrink2(egui::vec2(8., 0.));
        let label = placed.label().to_string();
        let (mut fill, ink) = match placed.tone() {
            Tone::Primary => ("--accent-tint", theme.accent),
            Tone::Danger => ("--fail-tint", theme.var("--fail")),
            _ => ("--select", theme.var("--text")),
        };
        if r.hovered() && fill == "--select" {
            fill = "--line-strong";
        }
        ui.painter().rect_filled(rect, 6., theme.var(fill));
        let font = egui::FontId::proportional(13.);
        let icon: Option<Icon> = placed.button_icon();
        let lead = if icon.is_some() { 20. } else { 0. };
        let name = crate::theme::line(ui.painter(), &label, font, ink, rect.width() - 24. - lead);
        let x = rect.center().x - (name.size().x + lead) / 2.;
        let y = rect.center().y;
        if let Some(icon) = icon {
            let at = egui::Rect::from_center_size(egui::pos2(x + 7., y), egui::Vec2::splat(14.));
            (draw.pictures).icon(ui, icon, at, ink);
        }
        let at = egui::pos2(x + lead, y - name.size().y / 2.);
        ui.painter().galley(at, name, ink);
        a11y::button(&r, &label);
        if r.clicked() {
            draw.out.push(Msg::Perform {
                action: does,
                key: None,
                probe: Box::default(),
            });
        }
    }
    ui.add_space(4.);
}
