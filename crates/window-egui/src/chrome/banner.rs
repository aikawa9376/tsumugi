use crate::theme::ScrollExt;
use crate::{
    forms::parts::{self, Weight},
    sidebar::Draw,
};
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

/// A daemon this window cannot work with, before what one took with it.
fn daemon(ui: &mut egui::Ui, draw: &mut Draw<'_>) {
    let v = &draw.state.view;
    let Some((environment, note)) = v.overlays.banner.shown() else {
        return;
    };
    let title = if *environment == v.hosts.environment {
        "This window cannot work with the running sessions' daemon".to_string()
    } else {
        let host = draw.state.name(environment);
        format!("This window cannot work with the sessions' daemon of {host}")
    };
    let theme = draw.theme;
    let said = format!("{note} Restarting it ends every session it holds.");
    let frame = daemon_frame(theme.var("--wait"), theme.var("--raised"));
    egui::Panel::bottom("daemon")
        .exact_size(52.)
        .frame(frame)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if parts::button(ui, theme, Weight::Danger, "Restart…", true) {
                    let ask =
                        tsumugi_core::overlay::confirm::Ask::RestartDaemon(environment.clone());
                    draw.out.push(Msg::Confirm(Box::new(ask)));
                }
                if parts::compact(ui, theme, "Later", true).clicked() {
                    draw.out.push(Msg::BannerClose);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(16., 16.), egui::Sense::hover());
                    let wait = theme.var("--wait");
                    draw.pictures.icon(ui, Icon::ServerBolt, rect, wait);
                    let title = egui::RichText::new(title).font(crate::theme::bold(12.));
                    ui.add(egui::Label::new(title.color(wait)).truncate());
                    if ui.available_width() > 80. {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&said)
                                    .size(12.)
                                    .color(theme.var("--text-2")),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&said);
                    }
                });
            });
        });
}

pub fn show(ui: &mut egui::Ui, draw: &mut Draw<'_>) {
    settings(ui, draw);
    daemon(ui, draw);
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
    let frame = daemon_frame(wait, theme.var("--raised"));
    let note = "Agents resume their conversations; shells open again where they ran.";
    egui::Panel::bottom("interrupted")
        .exact_size(52.)
        .frame(frame)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.horizontal_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(16., 16.), egui::Sense::hover());
                draw.pictures.icon(ui, Icon::Restore, rect, wait);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if parts::button(ui, theme, Weight::Primary, "Bring Back", true) {
                        draw.out.push(Msg::BringBackAll);
                    }
                    if parts::compact(ui, theme, "Choose…", true).clicked() {
                        draw.out.push(Msg::InterruptedOpen(environment));
                    }
                    if parts::compact(ui, theme, "Let Go", true).clicked() {
                        draw.out.push(Msg::LetGoAll);
                    }
                    if parts::compact(ui, theme, "Later", true).clicked() {
                        draw.out.push(Msg::InterruptedLater);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&title)
                                    .font(crate::theme::bold(12.))
                                    .color(wait),
                            )
                            .truncate(),
                        )
                        .on_hover_text(title);
                        if ui.available_width() > 80. {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(note)
                                        .size(12.)
                                        .color(theme.var("--text-2")),
                                )
                                .truncate(),
                            )
                            .on_hover_text(note);
                        }
                    });
                });
            });
        });
}

#[test]
fn environment_warning_clears_when_the_file_is_fixed() {
    use tsumugi_protocol::{ConfigFile, FileText};
    let file = |text: &str| ConfigFile {
        path: "settings.toml".into(),
        text: FileText::Read { text: text.into() },
    };
    let mut warning = Warning::default();
    assert!(warning.read(Some(&file("zoom = "))).is_some());
    assert!(warning.read(Some(&file("zoom = 1.5"))).is_none());
}

#[derive(Clone, Default)]
struct Warning {
    file: Option<tsumugi_protocol::ConfigFile>,
    error: Option<String>,
}

impl Warning {
    fn read(&mut self, file: Option<&tsumugi_protocol::ConfigFile>) -> Option<String> {
        if self.file.as_ref() != file {
            self.file = file.cloned();
            self.error = file.and_then(|f| tsumugi_core::settings::Settings::read(f).err());
        }
        self.error.clone()
    }
}

fn settings(ui: &mut egui::Ui, draw: &Draw<'_>) {
    let v = &draw.state.view;
    let tell = |ui: &mut egui::Ui, id: &'static str, colour: &str, text: String| {
        let label = ui.painter().layout(
            text,
            egui::TextStyle::Body.resolve(ui.style()),
            draw.theme.var(colour),
            (ui.available_width() - 24.).max(1.),
        );
        let height = warning_height(label.size().y, ui.ctx().content_rect().height());
        egui::Panel::top(id)
            .resizable(false)
            .exact_size(height)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 12)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .min_scrolled_height(0.)
                    .max_height((height - 24.).max(1.))
                    .content_margin(egui::Margin::symmetric(12, 0))
                    .show_scroll(ui, draw.theme, |ui| {
                        ui.add(egui::Label::new(label).selectable(true));
                    });
            });
    };
    if let Some(error) = &v.config.settings_error {
        tell(
            ui,
            "settings-error",
            "--fail",
            format!("{error}. Fix the configuration file before saving settings."),
        );
    }
    if let Some(note) = tsumugi_core::profiles::unshared_notice(&v.config.settings) {
        tell(ui, "settings-notice", "--wait", note);
    }
    let env = &v.details.shown.environment;
    if v.chrome.panels.layout.show_details && env != &v.hosts.environment {
        let file = v.hosts.work(env).and_then(|w| w.config.settings.as_ref());
        let error = ui.data_mut(|data| {
            data.get_temp_mut_or_default::<Warning>(egui::Id::unique("environment-settings"))
                .read(file)
        });
        if let Some(error) = error {
            tell(
                ui,
                "environment-error",
                "--fail",
                format!(
                    "The settings of {} cannot be read: {error}",
                    draw.state.name(env)
                ),
            );
        }
    }
}

#[test]
fn daemon_frame_leaves_room_for_a_button_and_the_footer_gap() {
    let frame = daemon_frame(egui::Color32::WHITE, egui::Color32::BLACK);
    assert_eq!(frame.outer_margin.bottom, 6);
    assert_eq!(frame.outer_margin.top, 0);
    assert_eq!(frame.inner_margin, egui::Margin::symmetric(12, 6));
}

fn daemon_frame(wait: egui::Color32, raised: egui::Color32) -> egui::Frame {
    let margin = egui::Margin {
        left: 16,
        right: 16,
        top: 0,
        bottom: 6,
    };
    egui::Frame::NONE
        .outer_margin(margin)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .stroke((1., wait))
        .corner_radius(10)
        .fill(raised)
}

#[test]
fn a_long_settings_problem_leaves_the_work_visible() {
    assert_eq!(warning_height(16., 800.), 40.);
    assert_eq!(warning_height(800., 800.), 240.);
}

fn warning_height(text: f32, window: f32) -> f32 {
    (text.ceil() + 24.).min((window * 0.3).round())
}
