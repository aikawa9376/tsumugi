//! The line of a session's model: its agent's mark, the model and the
//! reasoning effort.

use crate::{
    sidebar::Draw,
    tokens::{height, space},
};
use eframe::egui::{self, RichText, Sense, TextStyle, TextWrapMode, Ui, vec2};
use tsumugi_core::icons::Icon;
use tsumugi_model::Agent;

const MARK: f32 = 14.;
const GAUGE: f32 = 13.;
/// The height of the effort where it has a line of its own.
const SECOND: f32 = 20.;
/// The least room a model's name is worth drawing in beside the effort.
const LEAST_NAME: f32 = 56.;

/// The room left for the model's name with the effort beside it, `None`
/// where the effort goes below.
fn name_room(available: f32, mark: f32, effort: f32) -> Option<f32> {
    let room = available - mark - space::BASE - effort;
    (room >= LEAST_NAME).then_some(room)
}

pub(super) fn show(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    agent: Agent,
    model: Option<&str>,
    effort: Option<&str>,
) {
    if model.is_none() && effort.is_none() {
        return;
    }
    let theme = draw.theme;
    let marked = agent != Agent::Generic;
    let key = if model.is_none() && !marked {
        "Effort"
    } else {
        "Model"
    };
    super::rows::row_from(ui, theme, space::BASE, key, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let width = |ui: &Ui, text: &str, size: f32| {
                egui::WidgetText::from(RichText::new(text).size(size))
                    .into_galley(
                        ui,
                        Some(TextWrapMode::Extend),
                        f32::INFINITY,
                        TextStyle::Body,
                    )
                    .size()
                    .x
                    .ceil()
            };
            let available = ui.available_width();
            let mark = if marked { MARK + space::MD } else { 0. };
            let effort_width =
                effort.map_or(0., |effort| GAUGE + space::SM + width(ui, effort, 12.));
            let beside = match (model, effort) {
                (Some(_), Some(_)) => name_room(available, mark, effort_width),
                _ => Some(available - mark),
            };
            let tip = match model {
                Some(model) if marked => format!("{} · {model}", agent.label()),
                Some(model) => model.to_owned(),
                None => agent.label().to_owned(),
            };
            ui.horizontal_top(|ui| {
                if marked {
                    let (rect, r) =
                        ui.allocate_exact_size(vec2(MARK, height::FACT), Sense::hover());
                    let rect = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(MARK));
                    draw.pictures.agent(ui, agent, rect, theme.var("--text-2"));
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Label, true, agent.label())
                    });
                    r.on_hover_text(&tip);
                    ui.add_space(if model.is_some() {
                        space::MD
                    } else {
                        space::BASE
                    });
                }
                if let Some(model) = model {
                    let room = beside.unwrap_or(available - mark).max(0.);
                    let room = width(ui, model, 13.).min(room);
                    ui.allocate_ui(vec2(room, height::FACT), |ui| {
                        let text = RichText::new(model)
                            .size(13.)
                            .line_height(Some(height::FACT))
                            .color(theme.var("--text"));
                        ui.add(
                            egui::Label::new(text)
                                .truncate()
                                .selectable(true)
                                .show_tooltip_when_elided(false),
                        )
                        .on_hover_text(&tip);
                    });
                    if beside.is_some() && effort.is_some() {
                        ui.add_space(space::BASE);
                    }
                }
                if let Some(effort) = effort.filter(|_| beside.is_some()) {
                    gauge(ui, draw, effort, height::FACT);
                }
            });
            if let Some(effort) = effort.filter(|_| beside.is_none()) {
                ui.horizontal_top(|ui| gauge(ui, draw, effort, SECOND));
            }
        });
    });
}

fn gauge(ui: &mut Ui, draw: &mut Draw<'_>, effort: &str, line: f32) {
    let theme = draw.theme;
    let tip = format!("Reasoning effort: {effort}");
    let (rect, r) = ui.allocate_exact_size(vec2(GAUGE, line), Sense::hover());
    let rect = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(GAUGE));
    draw.pictures
        .icon(ui, Icon::Gauge, rect, theme.var("--text-3"));
    r.on_hover_text(&tip);
    ui.add_space(space::SM);
    let text = RichText::new(effort)
        .size(12.)
        .line_height(Some(line))
        .color(theme.var("--text-2"));
    let text = egui::Label::new(text)
        .selectable(true)
        .show_tooltip_when_elided(false);
    // Beside the name it has the room it asked for.
    let text = if line == SECOND {
        text.truncate()
    } else {
        text.extend()
    };
    ui.add(text).on_hover_text(&tip);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effort_stays_beside_the_name_until_the_name_has_no_room() {
        let mark = MARK + space::MD;
        // 20 for the mark, 8 between, 50 for the effort.
        assert_eq!(name_room(250., mark, 50.), Some(172.));
        assert_eq!(name_room(134., mark, 50.), Some(56.));
        assert_eq!(name_room(133., mark, 50.), None);
        assert_eq!(name_room(114., 0., 50.), Some(56.));
    }
}
