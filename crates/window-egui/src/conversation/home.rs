use crate::{pictures::Portrait, sidebar::Draw};
use eframe::egui::{self, Ui};
use tsumugi_core::{
    msg::Msg,
    tree::{self, nav::Item},
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::Ask;
use tsumugi_window_shared::bot_picture;

pub fn allowed(ask: &Ask) -> bool {
    matches!(
        ask,
        Ask::OpenBotChat {
            fresh: false,
            force: false,
            ..
        }
    )
}

pub fn show(ui: &mut Ui, draw: &mut Draw<'_>, env: &EnvironmentId, project: &str, bot: &str) {
    let work = draw.state.hosts.work(env);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.5 - 80.).max(0.));
        if let Some(b) = tree::listed_bot(work, project, bot) {
            let (rect, _) = ui.allocate_exact_size(
                egui::Vec2::splat(bot_picture::HERO as f32),
                egui::Sense::hover(),
            );
            draw.pictures
                .portrait(ui, draw.state, &Portrait::new(env, b), draw.theme, rect);
            ui.heading(&b.name);
            if !b.description.is_empty() {
                ui.label(&b.description);
            }
        } else {
            ui.heading(bot);
        }
        if crate::forms::parts::button(
            ui,
            draw.theme,
            crate::forms::parts::Weight::Primary,
            "Start Home Chat",
            true,
        ) {
            draw.out.push(Msg::OpenRow {
                item: Item::Bot(env.clone(), project.to_owned(), bot.to_owned()),
                how: None,
                take_keys: true,
            });
        }
    });
}
