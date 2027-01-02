//! The appearance and its themes, which hold for every environment.
use super::widgets::{Cx, open_path};
use crate::forms::parts::{Weight, button, card_failed, row};
use eframe::egui::{Id, Ui};
use tsumugi_core::settings::{Appearance, Settings, ThemeKind};
use tsumugi_model::paths::{home, tilde};

const APPEARANCES: [(Appearance, &str); 3] = [
    (Appearance::System, "System"),
    (Appearance::Light, "Light"),
    (Appearance::Dark, "Dark"),
];

pub fn show(ui: &mut Ui, cx: &mut Cx<'_, '_>, now: &Settings) {
    let theme = cx.theme();
    let hosts = &cx.draw.state.view.hosts;
    let work = hosts.work(cx.env);
    let made = work
        .and_then(|w| w.config.configured.clone())
        .unwrap_or_default();
    let of = |kind: ThemeKind| {
        let listed = made.themes.iter().filter(|t| t.kind == kind);
        let named = listed.map(|t| (t.name.clone(), t.name.clone()));
        named.collect::<Vec<_>>()
    };
    let system = match made.system {
        ThemeKind::Light => "light",
        ThemeKind::Dark => "dark",
    };
    let says = format!(
        "For every environment. System follows each work machine's appearance, this one's now {system}; Light and Dark keep to one theme."
    );
    cx.choice(
        ui,
        "Appearance",
        &says,
        now.appearance,
        APPEARANCES.map(|(a, name)| (a, name.to_string())),
        |s, a| s.appearance = a,
    );
    cx.choice(
        ui,
        "Light theme",
        "The colours while the appearance is light. A theme of your own goes in the themes folder, a file in Ghostty's theme format named as the theme.",
        now.light_theme.clone(),
        of(ThemeKind::Light),
        |s, t| s.light_theme = t,
    );
    cx.choice(
        ui,
        "Dark theme",
        "The colours while the appearance is dark.",
        now.dark_theme.clone(),
        of(ThemeKind::Dark),
        |s, t| s.dark_theme = t,
    );
    let dir = &made.themes_dir;
    let error_id = Id::unique("themes folder");
    let remote = cx.draw.state.is_remote(cx.env);
    let shown = if remote {
        dir.display().to_string()
    } else {
        tilde(dir, &home())
    };
    row(ui, theme, "Themes folder", &shown, |ui| {
        let listed = !remote && !dir.as_os_str().is_empty();
        if button(ui, theme, Weight::Plain, "Open", listed) {
            let opened = std::fs::create_dir_all(dir)
                .map_err(|e| e.to_string())
                .and_then(|()| open_path(dir));
            if let Err(error) = opened {
                ui.data_mut(|d| d.insert_temp(error_id, error));
            }
        }
    });
    if let Some(error) = ui.data_mut(|d| d.get_temp::<String>(error_id)) {
        card_failed(ui, theme, &error);
    }
}
