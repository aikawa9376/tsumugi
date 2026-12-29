use crate::sidebar::Draw;
use eframe::egui::{self, ViewportCommand as Command, vec2};
use tsumugi_core::{
    actions::{ACTIONS, Action},
    icons::Icon,
    msg::Msg,
    tree,
};

#[test]
fn switches_use_core_actions() {
    assert!(matches!(
        perform(Action::TreeToggle),
        Msg::Perform {
            action: Action::TreeToggle,
            key: None,
            ..
        }
    ));
}

fn perform(action: Action) -> Msg {
    Msg::Perform {
        action,
        key: None,
        probe: Box::default(),
    }
}

fn button(ui: &mut egui::Ui, d: &mut Draw<'_>, icon: Icon, title: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(30., 30.), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if r.hovered() {
        ui.painter().rect_filled(rect, 5., d.theme.var("--select"));
    }
    d.pictures
        .icon(ui, icon, rect.shrink(7.), d.theme.var("--text-2"));
    r.on_hover_text(title).clicked()
}

fn brand(ui: &mut egui::Ui, d: &mut Draw<'_>) {
    use resvg::{tiny_skia, usvg};
    let px = (23. * ui.ctx().pixels_per_point()).round() as u32;
    let id = ui.make_persistent_id(("brand", px));
    let logo = ui
        .data(|data| data.get_temp::<egui::TextureHandle>(id))
        .or_else(|| {
            let tree = usvg::Tree::from_str(
                include_str!("../../../../assets/logo/tsumugi-icon.svg"),
                &usvg::Options::default(),
            )
            .ok()?;
            let mut image = tiny_skia::Pixmap::new(px, px)?;
            let scale = px as f32 / tree.size().width();
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut image.as_mut(),
            );
            let texture = ui.ctx().load_texture(
                "Tsumugi",
                egui::ColorImage::from_rgba_premultiplied([px as usize; 2], image.data()),
                Default::default(),
            );
            ui.data_mut(|data| data.insert_temp(id, texture.clone()));
            Some(texture)
        });
    if let Some(tex) = logo {
        ui.image((tex.id(), vec2(23., 23.)));
    }
    ui.menu_button("Tsumugi ⌄", |ui| {
        egui::ScrollArea::vertical()
            .max_height(440.)
            .show(ui, |ui| {
                for spec in ACTIONS {
                    if let Some(label) = spec.bar
                        && ui.button(label).clicked()
                    {
                        d.out.push(perform(spec.action.clone()));
                        ui.close();
                    }
                }
            });
    });
}

pub fn show(ui: &mut egui::Ui, d: &mut Draw<'_>) {
    let state = d.state;
    let hosts = &state.hosts;
    let showing = state.view.content.showing();
    let env = hosts.environment_of(showing.tab.as_ref());
    egui::Panel::top("header")
        .exact_size(36.)
        .frame(
            egui::Frame::NONE
                .fill(d.theme.var("--side"))
                .inner_margin(egui::Margin {
                    left: 14,
                    right: 10,
                    top: 0,
                    bottom: 0,
                }),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                brand(ui, d);
                if button(ui, d, Icon::LayoutSidebar, "Toggle sidebar") {
                    d.out.push(perform(Action::TreeToggle));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, d, Icon::X, "Close window") {
                        ui.ctx().send_viewport_cmd(Command::Close);
                    }
                    if button(ui, d, Icon::Square, "Maximize or restore") {
                        let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                        ui.ctx().send_viewport_cmd(Command::Maximized(!max));
                    }
                    if ui.button("−").on_hover_text("Minimize").clicked() {
                        ui.ctx().send_viewport_cmd(Command::Minimized(true));
                    }
                    if button(ui, d, Icon::Settings, "Settings") {
                        d.out.push(perform(Action::SettingsOpen));
                    }
                    if button(ui, d, Icon::LayoutSidebarRight, "Toggle details") {
                        d.out.push(perform(Action::DetailsToggle));
                    }
                    let key = ui.make_persistent_id("working");
                    let working = ui.data_mut(|data| {
                        let (rev, count) = data.get_temp_mut_or(key, (None, 0usize));
                        if *rev != Some(state.revision) {
                            *rev = Some(state.revision);
                            *count = hosts
                                .each()
                                .map(|(_, h)| tree::working(h.work.as_ref()))
                                .sum();
                        }
                        *count
                    });
                    let waiting = state.view.tree.waiting().len();
                    if working > 0 && ui.available_width() > 170. {
                        ui.colored_label(d.theme.var("--run"), format!("{working} working"));
                    }
                    if waiting > 0
                        && ui
                            .button(
                                egui::RichText::new(format!("{waiting} waiting"))
                                    .color(d.theme.var("--wait")),
                            )
                            .clicked()
                    {
                        d.out.push(perform(Action::WaitingNext));
                    }
                    let rect = ui.available_rect_before_wrap();
                    if rect.width() < 20. {
                        return;
                    }
                    if ui
                        .interact(
                            rect,
                            ui.make_persistent_id("move-window"),
                            egui::Sense::drag(),
                        )
                        .drag_started()
                    {
                        ui.ctx().send_viewport_cmd(Command::StartDrag);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                        if !state.connected() {
                            ui.weak("Disconnected");
                        }
                        ui.label(state.name(env));
                        if let Some(c) = tree::crumbs(
                            &showing,
                            hosts.work(env),
                            tree::listed_issues(hosts.own().work.as_ref()),
                        ) {
                            let mut crumb = |icon, name: String| {
                                for (mark, size) in [(Icon::ChevronRight, 12.), (icon, 14.)] {
                                    let (slot, _) = ui.allocate_exact_size(
                                        vec2(size, size),
                                        egui::Sense::hover(),
                                    );
                                    d.pictures.icon(ui, mark, slot, d.theme.var("--text-3"));
                                }
                                if ui
                                    .add(
                                        egui::Button::new(crate::emoji::plain(&name))
                                            .frame(false)
                                            .truncate(),
                                    )
                                    .clicked()
                                {
                                    d.out.push(perform(Action::TreeRevealCurrent));
                                }
                            };
                            if let Some((name, scratch)) = c.workspace {
                                crumb(if scratch { Icon::Notes } else { Icon::Folder }, name);
                            }
                            crumb(
                                if c.bot {
                                    Icon::MessagePlus
                                } else {
                                    Icon::GitBranch
                                },
                                c.named.unwrap_or_else(|| {
                                    tsumugi_core::content::file_name(&c.worktree)
                                }),
                            );
                            if !c.target.is_empty() {
                                ui.add(egui::Label::new(c.target).truncate());
                            }
                        }
                    });
                });
            });
        });
}
