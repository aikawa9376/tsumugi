use crate::sidebar::Draw;
use eframe::egui;
use tsumugi_core::{icons::Icon, msg::Msg, overlay::interrupted_banner};

#[test]
fn banner_names_only_interrupted_kinds() {
    assert_eq!(counts(0, 1), "1 terminal");
    assert_eq!(counts(2, 1), "2 sessions and 1 terminal");
    assert_eq!(counts(1, 0), "1 session");
}

fn counts(sessions: usize, terminals: usize) -> String {
    [(sessions, "session"), (terminals, "terminal")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, kind)| format!("{n} {kind}{}", if n == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" and ")
}

pub fn show(ui: &mut egui::Ui, draw: &mut Draw<'_>) {
    let v = &draw.state.view;
    let Some((environment, waiting)) =
        interrupted_banner(&v.config.settings, &v.hosts, &v.overlays.banner)
    else {
        return;
    };
    let sessions = waiting.iter().filter(|s| s.is_session()).count();
    let what = counts(sessions, waiting.len() - sessions);
    let host = if environment == v.hosts.environment {
        String::new()
    } else {
        format!(" of {}", draw.state.name(&environment))
    };
    let title = format!("The sessions' daemon{host} went, taking {what}");
    let theme = draw.theme;
    let wait = theme.var("--wait");
    let margin = egui::Margin {
        left: 16,
        right: 16,
        top: 0,
        bottom: 6,
    };
    let frame = egui::Frame::NONE
        .outer_margin(margin)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .stroke((1., wait))
        .corner_radius(10)
        .fill(theme.var("--raised"));
    let note = "Agents resume their conversations; shells open again where they ran.";
    egui::Panel::bottom("interrupted")
        .exact_size(50.)
        .frame(frame)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(16., 16.), egui::Sense::hover());
                draw.pictures.icon(ui, Icon::Restore, rect, wait);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let back = egui::RichText::new("Bring Back").color(theme.var("--on-accent"));
                    if ui.add(egui::Button::new(back).fill(theme.accent)).clicked() {
                        draw.out.push(Msg::BringBackAll);
                    }
                    if ui.button("Choose…").clicked() {
                        draw.out.push(Msg::InterruptedOpen(environment));
                    }
                    if ui.button("Let Go").clicked() {
                        draw.out.push(Msg::LetGoAll);
                    }
                    if ui.button("Later").clicked() {
                        draw.out.push(Msg::InterruptedLater);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&title)
                                    .font(crate::theme::bold(13.))
                                    .color(wait),
                            )
                            .truncate(),
                        )
                        .on_hover_text(title);
                        if ui.available_width() > 80. {
                            ui.add(egui::Label::new(note).truncate());
                        }
                    });
                });
            });
        });
}
