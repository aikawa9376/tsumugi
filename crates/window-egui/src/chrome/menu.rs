//! The menu a right click or a `+` opened: what the core offers there, each
//! entry with its keys.
use crate::sidebar::Draw;
use eframe::egui::{self, Align2, FontId, Order, Pos2, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use tsumugi_core::{
    keymap::Context,
    msg::Msg,
    overlay::{
        self,
        context_menu::{Reach, Target},
    },
};

const LINE: f32 = 34.;
const PAD: f32 = 8.;
const WIDTH: f32 = 260.;

/// Opens the menu of `target` at `at`.
pub fn open(at: Pos2, target: Target, out: &mut Vec<Msg>) {
    out.push(Msg::MenuOpen {
        x: at.x.into(),
        y: at.y.into(),
        target,
        reach: Reach::Here,
    });
}

/// Opens the menu of `target` at `at`, with the environment's remote reach so
/// remote workspaces offer Retry, Pair again, and Open remote editor.
pub fn open_for(state: &crate::client::State, at: Pos2, target: Target, out: &mut Vec<Msg>) {
    let reach = match &target {
        Target::Row(item) | Target::Heading(item)
            if matches!(
                item.own(),
                tsumugi_core::tree::nav::Item::Project(..)
                    | tsumugi_core::tree::nav::Item::Workspace(..)
            ) =>
        {
            state.reach(item.environment())
        }
        _ => Reach::Here,
    };
    out.push(Msg::MenuOpen {
        x: at.x.into(),
        y: at.y.into(),
        target,
        reach,
    });
}

fn contexts(target: &Target) -> &'static [Context] {
    match target {
        Target::Agent(..) => &[Context::Global, Context::Agents],
        Target::Tab(_) => &[Context::Global, Context::Console, Context::Tree],
        Target::Attach(_) => &[Context::Prompt, Context::Overlay, Context::Global],
        _ => &[Context::Global, Context::Tree],
    }
}

pub fn show(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let Some(menu) = &view.overlays.menu else {
        return;
    };
    let entries = overlay::menu_entries(menu, &view.hosts);
    let apart = entries.iter().filter(|e| e.apart).count() as f32;
    let size = vec2(WIDTH, entries.len() as f32 * LINE + apart * PAD + PAD);
    let screen = ctx.content_rect();
    let at = pos2(
        (menu.x as f32).min(screen.right() - size.x - 4.).max(4.),
        (menu.y as f32).min(screen.bottom() - size.y - 4.).max(4.),
    );
    let rect = Rect::from_min_size(at, size);
    egui::Area::new(egui::Id::unique("context-menu"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let shade = ui.allocate_rect(screen, Sense::click());
            if (shade.clicked() || shade.secondary_clicked())
                && shade
                    .interact_pointer_pos()
                    .is_some_and(|p| !rect.contains(p))
            {
                draw.out.push(Msg::MenuClose);
            }
            let painter = ui.painter().clone();
            let theme = draw.theme;
            frame(&painter, theme, rect);
            let mut y = rect.top() + PAD * 0.5;
            for (i, entry) in entries.iter().enumerate() {
                if entry.apart {
                    painter.hline(
                        rect.left() + PAD..=rect.right() - PAD,
                        y + PAD * 0.5,
                        (1., theme.var("--line-strong")),
                    );
                    y += PAD;
                }
                let line =
                    Rect::from_min_size(pos2(rect.left() + 4., y), vec2(rect.width() - 8., LINE));
                y += LINE;
                let response = row(ui, theme, line, entry.label, menu.cursor == Some(i), true);
                let mut right = line.right() - PAD;
                if let Some(keys) = view
                    .chrome
                    .keymap
                    .keys_in(contexts(&menu.target), &entry.action)
                {
                    let cap = painter
                        .text(
                            pos2(right - 4., line.center().y),
                            Align2::RIGHT_CENTER,
                            keys,
                            FontId::monospace(11.),
                            theme.var("--text-3"),
                        )
                        .expand2(vec2(4., 2.));
                    painter.rect_stroke(
                        cap,
                        4.,
                        (1., theme.var("--line-strong")),
                        egui::StrokeKind::Outside,
                    );
                    right = cap.left() - 16.;
                }
                if let Some(icon) = entry.action.icon() {
                    let mark = Rect::from_center_size(
                        pos2(line.left() + PAD + 8., line.center().y),
                        vec2(15., 15.),
                    );
                    draw.pictures.icon(ui, icon, mark, theme.var("--text-3"));
                }
                let left = line.left() + PAD + 24.;
                row_label(ui, line, left..right, entry.label, true);
                if response.clicked() {
                    draw.out.push(Msg::MenuRun {
                        target: menu.target.clone(),
                        action: entry.action.clone(),
                    });
                }
            }
        });
}

pub(crate) fn frame(painter: &egui::Painter, theme: &crate::theme::Theme, rect: Rect) {
    painter.add(
        egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: theme.var("--shadow"),
        }
        .as_shape(rect, 10),
    );
    painter.rect(
        rect,
        10,
        theme.var("--raised"),
        (1., theme.var("--line-strong")),
        egui::StrokeKind::Inside,
    );
}

pub(crate) fn row(
    ui: &mut egui::Ui,
    theme: &crate::theme::Theme,
    line: Rect,
    label: &str,
    current: bool,
    enabled: bool,
) -> egui::Response {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let response = ui.interact(
        line,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(Role::MenuItem, enabled, label));
    let painter = ui.painter();
    if (enabled && response.hovered()) || current {
        painter.rect_filled(line, 6, theme.var("--select"));
    }
    response
}

pub(crate) fn row_label(
    ui: &egui::Ui,
    line: Rect,
    text: std::ops::Range<f32>,
    label: &str,
    enabled: bool,
) {
    let painter = ui.painter();
    let ink = if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let label = crate::theme::line(
        painter,
        label,
        FontId::proportional(13.),
        ink,
        (text.end - text.start).max(0.),
    );
    painter.galley(
        pos2(text.start, line.center().y - label.size().y * 0.5),
        label,
        ink,
    );
}
