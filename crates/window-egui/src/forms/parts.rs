//! What every sheet and settings page is built of, so that they look alike:
//! the frame, sections, rows, fields, choices, buttons, and the state of a
//! change sent to the host.
use crate::theme::ScrollExt;
use crate::tokens::{height, radius, space};
use crate::{client::State, sidebar::Draw, theme, theme::Theme};
use eframe::egui::{self, Color32, FontId, Response, RichText, Sense, Ui, vec2};
use std::{hash::Hash, sync::mpsc};
use tsumugi_core::{actions::Action, keymap::Context, msg::Msg, overlay, profiles};
use tsumugi_model::{EnvironmentId, TryAs};
use tsumugi_protocol::{Answer, Ask};

/// How a sheet takes a key: `editing` says that a field has the keys, which
/// leaves the core those that close the sheet or attach a file.
pub fn input(
    editing: bool,
    view: &tsumugi_core::state::ViewState,
    event: &egui::Event,
    out: &mut Vec<Msg>,
) -> bool {
    if editing {
        let egui::Event::Key { key, modifiers, .. } = event else {
            return false;
        };
        let code = crate::input::key(*key, *modifiers);
        let action = overlay::holder(view)
            .and_then(|holder| overlay::action_over(&view.chrome.keymap, holder, &code));
        let cores = matches!(action, Some(Action::AttachMenu | Action::OverlayClose));
        if *key != egui::Key::Escape && !cores {
            return false;
        }
    }
    crate::part::held(event, out)
}

/// A sheet over the window: its title, what it holds, which scrolls, and
/// what stands under that, as its buttons.
pub struct Sheet<'a> {
    id: &'static str,
    title: &'a str,
    width: f32,
}

/// The space a sheet keeps at each side.
const SIDE: i8 = space::XL as i8;

impl<'a> Sheet<'a> {
    pub fn new(id: &'static str, title: &'a str) -> Self {
        Self {
            id,
            title,
            width: 720.,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    fn content_width(&self, room: f32) -> f32 {
        (self.width.min(room - 32.) - 34.).max(0.)
    }

    /// Draws it, and says whether a press outside or on its cross closes it.
    pub fn show(
        self,
        ctx: &egui::Context,
        draw: &mut Draw<'_>,
        body: impl FnOnce(&mut Ui, &mut Draw<'_>),
        foot: impl FnOnce(&mut Ui, &mut Draw<'_>),
    ) -> bool {
        let room = ctx.content_rect().size();
        let theme = draw.theme;
        let mut closed = false;
        let shown = modal(theme, self.id)
            .frame(modal_frame(theme).inner_margin(egui::Margin::symmetric(0, SIDE)))
            .show(ctx, |ui| {
                // The body scrolls at the sheet's edge: its margin lies inside.
                let sides = egui::Margin::symmetric(SIDE, 0);
                ui.set_width(self.content_width(room.x) + 2. * SIDE as f32);
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                // A line of buttons and words is centred on the buttons.
                ui.spacing_mut().interact_size.y = 28.;
                let inset = egui::Frame::NONE.inner_margin(sides);
                inset.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let cross = 26.;
                        let title = RichText::new(self.title).font(theme::bold(16.));
                        let width = (ui.available_width() - cross - 8.).max(0.);
                        ui.allocate_ui(vec2(width, cross), |ui| {
                            ui.set_min_width(width);
                            ui.add(egui::Label::new(title).truncate());
                        });
                        let icon = tsumugi_core::icons::Icon::X;
                        let (rect, r) = ui.allocate_exact_size(vec2(cross, cross), Sense::click());
                        crate::a11y::button(&r, "Close");
                        if r.hovered() {
                            ui.painter().rect_filled(rect, 6., theme.var("--select"));
                        }
                        let at = egui::Rect::from_center_size(rect.center(), vec2(14., 14.));
                        draw.pictures.icon(ui, icon, at, theme.quiet);
                        closed = r.on_hover_text("Close (Esc)").clicked();
                    })
                });
                ui.add_space(6.);
                egui::ScrollArea::vertical()
                    .id_salt(self.id)
                    .max_height((room.y - 128.).max(120.))
                    .auto_shrink([false, true])
                    .content_margin(sides)
                    .show_scroll(ui, theme, |ui| body(ui, draw));
                ui.add_space(6.);
                inset.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    to_right(ui, "foot", |ui| foot(ui, draw));
                });
            });
        crate::a11y::dialog(&shown.response, self.title);
        closed || shown.should_close()
    }
}

/// A dialog over the dimmed window.
pub fn modal(theme: &Theme, id: impl Hash + std::fmt::Debug) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id))
        .backdrop_color(theme.var("--scrim"))
        .frame(modal_frame(theme))
}

pub fn modal_frame(theme: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.var("--raised"))
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(radius::LG)
        .shadow(egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: theme.var("--shadow"),
        })
        .inner_margin(egui::Margin::symmetric(20, 18))
}

/// A line that ends at the right edge. How wide it is is known from the
/// frame before, so that it is drawn, read and wrapped in its own order.
pub fn to_right<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.make_persistent_id(("to-right", id));
    let known: Option<f32> = ui.data(|d| d.get_temp(id));
    ui.horizontal_wrapped(|ui| {
        let room = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space((room - known.unwrap_or(room)).max(0.));
        ui.spacing_mut().item_spacing.x = gap;
        let (start, top) = (ui.cursor().left(), ui.cursor().top());
        let inner = add(ui);
        let mut width = (ui.min_rect().right() - start).max(0.).ceil();
        // A line that grew wraps in the room it had before: it is measured
        // again from the left edge, or it would stay that narrow.
        if ui.cursor().top() > top + 1. {
            width = room.floor();
        }
        if known != Some(width) {
            ui.data_mut(|d| d.insert_temp(id, width));
            ui.ctx().request_repaint();
        }
        inner
    })
    .inner
}

fn settings_card(theme: &Theme) -> egui::Frame {
    egui::Frame::NONE
        .fill(theme.var("--panel"))
        .stroke((1., theme.var("--line")))
        .corner_radius(radius::LG)
}

// Sections are emitted by several independent controls. Reserve the background
// before the first one and fill it once the next heading gives us the bottom.
#[derive(Clone, Copy)]
struct Group {
    background: egui::layers::ShapeIdx,
    area: egui::Rect,
}

fn start_group(ui: &Ui) {
    let group = Group {
        background: ui.painter().add(egui::Shape::Noop),
        area: ui.available_rect_before_wrap(),
    };
    let id = ui.unique_id();
    ui.ctx().data_mut(|data| {
        data.insert_temp(id, group);
        data.insert_temp(open_group(), group);
    });
}

/// Where the card being drawn is kept for its rows, which may be drawn in a
/// `Ui` of their own.
fn open_group() -> egui::Id {
    egui::Id::unique("open-settings-group")
}

fn finish_group(ui: &Ui, theme: &Theme) -> bool {
    let id = ui.unique_id();
    let Some(group) = ui.ctx().data_mut(|data| {
        let group = data.get_temp::<Group>(id);
        data.remove::<Group>(id);
        if group.is_some() {
            data.remove::<Group>(open_group());
        }
        group
    }) else {
        return false;
    };
    let rect = group.area.with_max_y(ui.min_rect().bottom());
    if rect.height() > space::XS {
        ui.painter().set(
            group.background,
            settings_card(theme).paint(rect.shrink(1.)),
        );
    }
    true
}

pub fn settings_groups(ui: &mut Ui, theme: &Theme, rows: impl FnOnce(&mut Ui)) {
    start_group(ui);
    rows(ui);
    finish_group(ui, theme);
}

/// Ends the card of settings drawn so far; what follows is on one of its own.
pub fn next_card(ui: &mut Ui, theme: &Theme) {
    if let Some(group) = ui.data(|data| data.get_temp::<Group>(ui.unique_id()))
        && ui.min_rect().bottom() > group.area.top()
    {
        finish_group(ui, theme);
        ui.add_space(space::LG);
        start_group(ui);
    }
}

/// The heading of what follows in a sheet or page.
pub fn section(ui: &mut Ui, theme: &Theme, title: &str) {
    let grouped = finish_group(ui, theme);
    ui.add_space(space::LG);
    ui.label(
        RichText::new(title)
            .font(theme::bold(13.))
            .color(theme.var("--text")),
    );
    ui.add_space(space::SM);
    if grouped {
        start_group(ui);
    }
}

pub fn unboxed<R>(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    let grouped = finish_group(ui, theme);
    let result = add(ui);
    if grouped {
        start_group(ui);
    }
    result
}

pub fn subsection(ui: &mut Ui, theme: &Theme, title: &str, subtitle: Option<&str>) {
    unboxed(ui, theme, |ui| {
        ui.add_space(space::MD);
        ui.label(
            RichText::new(title)
                .font(theme::bold(12.))
                .color(theme.var("--text-2")),
        );
        if let Some(text) = subtitle {
            note(ui, theme, text);
        }
        ui.add_space(space::SM);
    });
}

fn divider(ui: &Ui, theme: &Theme) -> bool {
    let group = ui.ctx().data(|data| data.get_temp::<Group>(open_group()));
    if let Some(group) = group
        && ui.min_rect().bottom() > group.area.top()
    {
        let y = ui.cursor().top() - ui.spacing().item_spacing.y * 0.5;
        ui.painter().hline(
            group.area.shrink(space::XL).x_range(),
            y,
            (1., theme.var("--divider")),
        );
    }
    group.is_some()
}

fn padded<R>(ui: &mut Ui, vertical: f32, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(space::XL as i8, vertical as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
}

pub fn card_item<R>(
    ui: &mut Ui,
    theme: &Theme,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    divider(ui, theme);
    padded(ui, space::LG, add)
}

pub fn card_item_compact<R>(
    ui: &mut Ui,
    theme: &Theme,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    divider(ui, theme);
    padded(ui, space::BASE, add)
}

/// What belongs to the item above it, so no divider parts the two.
pub fn card_more<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    padded(ui, space::BASE, add)
}

fn message(ui: &mut Ui, color: Color32, text: &str) {
    padded(ui, space::BASE, |ui| {
        ui.add(egui::Label::new(RichText::new(text).size(12.).color(color)).wrap());
    });
}

pub fn card_note(ui: &mut Ui, theme: &Theme, text: &str) {
    message(ui, theme.var("--text-3"), text);
}
pub fn card_failed(ui: &mut Ui, theme: &Theme, text: &str) {
    message(ui, theme.var("--fail"), text);
}
pub fn card_warning(ui: &mut Ui, theme: &Theme, text: &str) {
    message(ui, theme.var("--wait"), text);
}

/// Quiet words that explain what they stand under.
pub fn note(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(12.).color(theme.var("--text-3")));
}

pub fn failed(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(13.).color(theme.var("--fail")));
}

/// A setting: its name and what it does at the left, its control at the
/// right.
pub fn row<R>(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    says: &str,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let grouped = divider(ui, theme);
    egui::Frame::NONE
        .fill(if grouped {
            Color32::TRANSPARENT
        } else {
            theme.var("--panel")
        })
        .inner_margin(egui::Margin::symmetric(space::XL as i8, space::LG as i8))
        .show(ui, |ui| {
            let width = ui.available_width();
            let narrow = ui.ctx().content_rect().width() <= 760. || width < 496.;
            let caption = |ui: &mut Ui| {
                ui.vertical(|ui| {
                    ui.set_width(if narrow { width } else { width - 276. });
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.label(RichText::new(label).size(13.).color(theme.var("--text")));
                    if !says.is_empty() {
                        note(ui, theme, says);
                    }
                });
            };
            if narrow {
                caption(ui);
            }
            ui.horizontal(|ui| {
                if !narrow {
                    caption(ui);
                    ui.add_space(8.);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
                    .inner
            })
            .inner
        })
        .inner
}

pub fn boxed(theme: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.var("--raised"))
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(6.)
        .inner_margin(egui::Margin::symmetric(8, 6))
}

/// A named field to write in, of one line or, where `lines` is over 1, of
/// several. `editing` becomes true while it has the keys.
pub fn field(
    ui: &mut Ui,
    theme: &Theme,
    editing: &mut bool,
    label: &str,
    value: &mut String,
    lines: usize,
) -> Response {
    let name = ui.label(RichText::new(label).size(12.).color(theme.var("--text-2")));
    let edit = if lines > 1 {
        egui::TextEdit::multiline(value).desired_rows(lines)
    } else {
        egui::TextEdit::singleline(value).align(egui::Align2::LEFT_CENTER)
    };
    let edit = edit
        .min_size(vec2(0., if lines > 1 { 60. } else { 32. }))
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::ZERO)
        .frame(boxed(theme));
    let response = ui
        .add(edit.font(FontId::proportional(13.)))
        .labelled_by(name.id);
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            6.,
            (1., theme.accent),
            egui::StrokeKind::Inside,
        );
    }
    *editing |= response.has_focus();
    ui.add_space(6.);
    response
}

/// A field for a secret, of one line and masked. What was typed stays in
/// egui's memory for its undo until [`forget`] is called with `id`.
pub fn secret_field(
    ui: &mut Ui,
    theme: &Theme,
    editing: &mut bool,
    id: egui::Id,
    label: &str,
    value: &mut String,
) -> Response {
    let name = ui.label(RichText::new(label).size(12.).color(theme.var("--text-2")));
    let edit = egui::TextEdit::singleline(value)
        .id(id)
        .password(true)
        .min_size(vec2(0., 32.))
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::ZERO)
        .frame(boxed(theme));
    let response = ui
        .add(edit.font(FontId::proportional(13.)))
        .labelled_by(name.id);
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            6.,
            (1., theme.accent),
            egui::StrokeKind::Inside,
        );
    }
    *editing |= response.has_focus();
    ui.add_space(6.);
    response
}

/// Drops what egui kept of the secret field `id`.
pub fn forget(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(id));
}

pub const SWITCH_WIDTH: f32 = 34.;

/// A [`row`] with a [`switch`]: what it was turned to, once pressed.
pub fn toggle(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    says: &str,
    on: bool,
    enabled: bool,
) -> Option<bool> {
    let mut to = on;
    let changed = ui.add_enabled_ui(enabled, |ui| {
        row(ui, theme, label, says, |ui| {
            switch(ui, theme, label, &mut to)
        })
    });
    changed.inner.then_some(to)
}

/// A box to tick, its edge seen while it is empty.
pub fn check(ui: &mut Ui, on: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().icon_width = 16.;
        ui.spacing_mut().icon_spacing = 8.;
        let edge = ui.visuals().weak_text_color();
        ui.visuals_mut().widgets.inactive.bg_stroke = (1., edge).into();
        ui.checkbox(on, text.into())
    })
    .inner
}

/// A list to choose from, which looks like a field while closed. Its rows
/// are `add`'s, one of which closes it when chosen.
pub fn choice<R>(
    ui: &mut Ui,
    theme: &Theme,
    id: egui::Id,
    text: &str,
    size: egui::Vec2,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = size.y;
        ui.spacing_mut().button_padding.x = 8.;
        ui.spacing_mut().icon_width = 10.;
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            state.weak_bg_fill = theme.var("--raised");
            state.bg_stroke = (1., theme.accent).into();
            state.corner_radius = 6.into();
            state.expansion = 0.;
        }
        let closed = &mut widgets.inactive;
        closed.corner_radius = 6.into();
        closed.weak_bg_fill = theme.var("--raised");
        closed.bg_stroke = (1., theme.var("--line-strong")).into();
        let arrow = theme.var("--text-3");
        let shown = egui::ComboBox::from_id_salt(id)
            .selected_text(RichText::new(text).size(13.))
            .width(size.x.min(ui.available_width()))
            .truncate()
            .height(240.)
            .icon(move |ui, rect, _, _| {
                let c = rect.center();
                for x in [-4., 4.] {
                    ui.painter()
                        .line_segment([c + vec2(x, -2.), c + vec2(0., 2.)], (1.5, arrow));
                }
            })
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.spacing_mut().interact_size.y = 24.;
                add(ui)
            });
        if size.y == height::COMPACT && shown.response.gained_focus() {
            shown.response.scroll_to_me(None);
        }
        shown.inner
    })
    .inner
}

/// One of `options`, chosen from a list that opens; a long one is searched
/// by typing. True once another was chosen.
pub fn select<T: PartialEq + Clone>(
    ui: &mut Ui,
    theme: &Theme,
    editing: &mut bool,
    id: impl Hash + std::fmt::Debug,
    value: &mut T,
    options: impl IntoIterator<Item = (T, String)>,
) -> bool {
    select_wide(ui, theme, editing, id, value, options, 220.)
}

/// As [`select`], `width` wide.
pub fn select_wide<T: PartialEq + Clone>(
    ui: &mut Ui,
    theme: &Theme,
    editing: &mut bool,
    id: impl Hash + std::fmt::Debug,
    value: &mut T,
    options: impl IntoIterator<Item = (T, String)>,
    width: f32,
) -> bool {
    select_sized(ui, theme, editing, id, value, options, vec2(width, 32.))
}

pub fn select_sized<T: PartialEq + Clone>(
    ui: &mut Ui,
    theme: &Theme,
    editing: &mut bool,
    id: impl Hash + std::fmt::Debug,
    value: &mut T,
    options: impl IntoIterator<Item = (T, String)>,
    size: egui::Vec2,
) -> bool {
    let options: Vec<(T, String)> = options.into_iter().collect();
    let chosen = options.iter().find(|(item, _)| item == value);
    let text = chosen.map_or("Choose…", |(_, name)| name.as_str());
    let id = ui.make_persistent_id(id);
    let query_id = id.with("query");
    let mut changed = false;
    choice(ui, theme, id, text, size, |ui| {
        let mut query: String = ui.data_mut(|d| d.get_temp(query_id)).unwrap_or_default();
        if options.len() > 8 {
            let field = ui.add(
                egui::TextEdit::singleline(&mut query)
                    .hint_text("Find")
                    .margin(egui::Margin::ZERO)
                    .frame(boxed(theme)),
            );
            field.request_focus();
            *editing = true;
            ui.data_mut(|d| d.insert_temp(query_id, query.clone()));
        }
        let query = query.to_lowercase();
        for (item, name) in &options {
            if !name.to_lowercase().contains(&query) {
                continue;
            }
            if option(ui, theme, item == value, name).clicked() {
                changed = item != value;
                *value = item.clone();
                ui.data_mut(|d| d.remove::<String>(query_id));
                ui.close();
            }
        }
    });
    changed
}

/// A choice in a list or a band of alternatives.
pub fn option<'a>(
    ui: &mut Ui,
    theme: &Theme,
    on: bool,
    text: impl egui::IntoAtoms<'a>,
) -> Response {
    // Not in a scope: a row that wraps would not take it to its next line.
    let original = ui.style().clone();
    ui.spacing_mut().button_padding = vec2(8., 4.);
    ui.spacing_mut().interact_size.y = 28.;
    let visuals = ui.visuals_mut();
    visuals.selection.bg_fill = theme.var("--select");
    visuals.selection.stroke = (1., theme.accent).into();
    visuals.widgets.hovered.weak_bg_fill = theme.var("--select");
    visuals.widgets.hovered.expansion = 0.;
    let response = ui.add(
        egui::Button::selectable(on, text)
            .corner_radius(4.)
            .min_size(vec2(0., 28.)),
    );
    ui.set_style(original);
    response
}

/// A setting that is on or off, as a switch.
pub fn switch(ui: &mut Ui, theme: &Theme, name: &str, on: &mut bool) -> bool {
    switch_response(ui, theme, name, on).changed()
}

pub fn switch_response(ui: &mut Ui, theme: &Theme, name: &str, on: &mut bool) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(SWITCH_WIDTH, 20.), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, name));
    let ground = theme.var(if *on { "--accent" } else { "--line-strong" });
    let painter = ui.painter();
    painter.rect_filled(rect, 10., ground);
    let x = if *on {
        rect.right() - 10.
    } else {
        rect.left() + 10.
    };
    let knob = if *on {
        theme.var("--on-run")
    } else {
        theme.var("--text")
    };
    painter.circle_filled(egui::pos2(x, rect.center().y), 8., knob);
    if r.has_focus() {
        let edge = (2., theme.accent);
        painter.rect_stroke(rect.expand(2.), 12., edge, egui::StrokeKind::Outside);
    }
    r
}

/// A button's weight: the one thing a sheet is for, one of several, or one
/// that takes something away.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Primary,
    Plain,
    Danger,
}

pub fn button(ui: &mut Ui, theme: &Theme, weight: Weight, label: &str, enabled: bool) -> bool {
    press(
        ui,
        theme,
        weight,
        label,
        enabled,
        ButtonSize::Regular,
        0.,
        None,
    )
    .clicked()
}

/// [`button`] with the key that presses it after its words.
pub fn button_with_key(
    ui: &mut Ui,
    theme: &Theme,
    weight: Weight,
    label: &str,
    key: Option<&str>,
) -> bool {
    press(ui, theme, weight, label, true, ButtonSize::Regular, 0., key).clicked()
}

/// The key of what stands before it, flat.
pub fn key_chip(ui: &mut Ui, theme: &Theme, key: &str) {
    let ink = theme.var("--text-3");
    let text = key_text(ui, key, ink);
    let (rect, r) = ui.allocate_exact_size(chip_size(&text), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, key));
    ui.painter().rect(
        rect,
        radius::SM,
        theme.var("--track"),
        (1., theme.var("--line")),
        egui::StrokeKind::Inside,
    );
    let at = rect.center() - text.size() / 2.;
    ui.painter().galley(at, text, ink);
}

fn key_text(ui: &Ui, key: &str, ink: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(key.to_owned(), FontId::monospace(10.5), ink)
}

fn chip_size(text: &egui::Galley) -> egui::Vec2 {
    vec2((text.size().x + 10.).max(18.), 18.)
}

/// The small button of a row or a band.
pub fn compact(ui: &mut Ui, theme: &Theme, label: &str, enabled: bool) -> egui::Response {
    compact_with_weight(ui, theme, Weight::Plain, label, enabled)
}

pub fn compact_with_weight(
    ui: &mut Ui,
    theme: &Theme,
    weight: Weight,
    label: &str,
    enabled: bool,
) -> egui::Response {
    press(
        ui,
        theme,
        weight,
        label,
        enabled,
        ButtonSize::Compact,
        0.,
        None,
    )
}

/// [`compact`] with its picture before the words.
pub fn pictured(
    ui: &mut Ui,
    draw: &mut crate::sidebar::Draw<'_>,
    weight: Weight,
    icon: tsumugi_core::icons::Icon,
    label: &str,
) -> egui::Response {
    let ink = draw.theme.var(match weight {
        Weight::Primary => "--accent",
        Weight::Plain => "--text-2",
        Weight::Danger => "--fail",
    });
    let r = press(
        ui,
        draw.theme,
        weight,
        label,
        true,
        ButtonSize::Compact,
        19.,
        None,
    );
    let at = r.rect.left_center() + vec2(14.5, 0.);
    let slot = egui::Rect::from_center_size(at, vec2(13., 13.));
    draw.pictures.icon(ui, icon, slot, ink);
    r
}

/// A quiet button of a picture and words, which gets its ink under the pointer.
pub fn link(
    ui: &mut Ui,
    draw: &mut crate::sidebar::Draw<'_>,
    icon: tsumugi_core::icons::Icon,
    label: &str,
) -> egui::Response {
    let font = FontId::proportional(11.);
    let quiet = draw.theme.var("--text-3");
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, quiet);
    let size = vec2(text.size().x + 24., 24.);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let ink = if r.hovered() || r.has_focus() {
        draw.theme.var("--text")
    } else {
        quiet
    };
    if ink != quiet {
        ui.painter()
            .rect_filled(rect, 4., draw.theme.var("--raised"));
    }
    let slot = egui::Rect::from_center_size(rect.left_center() + vec2(10., 0.), vec2(12., 12.));
    draw.pictures.icon(ui, icon, slot, ink);
    let at = rect.left_center() + vec2(20., -text.size().y / 2.);
    ui.painter().galley_with_override_text_color(at, text, ink);
    r
}

enum ButtonSize {
    Regular,
    Compact,
    Band { quiet: bool },
}

pub fn band_width(ui: &Ui, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            label.to_owned(),
            FontId::proportional(crate::tokens::issues::BUTTON_FONT),
            Color32::WHITE,
        )
        .size()
        .x
        + 2. * space::MD
}

pub fn band_button(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    enabled: bool,
    quiet: bool,
    hint: &str,
) -> Response {
    let response = press(
        ui,
        theme,
        Weight::Plain,
        label,
        enabled,
        ButtonSize::Band { quiet },
        0.,
        None,
    );
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response.on_hover_text(hint)
}

#[allow(clippy::too_many_arguments)]
fn press(
    ui: &mut Ui,
    theme: &Theme,
    weight: Weight,
    label: &str,
    enabled: bool,
    kind: ButtonSize,
    lead: f32,
    key: Option<&str>,
) -> egui::Response {
    let band = matches!(kind, ButtonSize::Band { .. });
    let quiet = matches!(kind, ButtonSize::Band { quiet: true });
    let (height, pad, size) = match kind {
        ButtonSize::Band { .. } => (
            height::SELECTION,
            space::MD,
            crate::tokens::issues::BUTTON_FONT,
        ),
        ButtonSize::Compact => (height::COMPACT, 8., 12.),
        ButtonSize::Regular => (32., 12., 13.),
    };
    let (ink, fill) = match weight {
        Weight::Primary => (theme.accent, theme.var("--accent-tint")),
        Weight::Plain => (theme.var("--text"), theme.var("--select")),
        Weight::Danger => (theme.var("--fail"), theme.var("--fail-tint")),
    };
    let font = match weight {
        Weight::Plain => FontId::proportional(size),
        _ => theme::bold(size),
    };
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let key = key.map(|key| key_text(ui, key, ink.gamma_multiply(0.75)));
    let tail = key
        .as_ref()
        .map_or(0., |key| space::BASE + chip_size(key).x);
    let wide = vec2(lead + text.size().x + tail + 2. * pad, height);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(wide, sense);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let faint = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    let hovered = r.hovered() && enabled;
    let plain = weight == Weight::Plain;
    let ink = if quiet && !hovered {
        theme.var("--text-2")
    } else {
        ink
    };
    let fill = match hovered {
        false if quiet => Color32::TRANSPARENT,
        true if quiet => fill,
        true if plain => theme.var("--line-strong"),
        true => fill.lerp_to_gamma(ink, 0.14),
        false => fill,
    };
    let edge = match (r.has_focus(), plain) {
        (true, true) => (1., theme.accent),
        (true, false) => (1.5, ink),
        (false, true) => (0., Color32::TRANSPARENT),
        (false, false) => (1., ink.gamma_multiply(if hovered { 0.7 } else { 0.35 })),
    };
    let painter = ui.painter();
    let (rect, corner) = if band {
        (
            egui::Rect::from_center_size(rect.center(), vec2(rect.width(), height::BAND_BUTTON)),
            radius::SM,
        )
    } else {
        (rect, radius::MD)
    };
    painter.rect(
        rect,
        corner,
        faint(fill),
        (edge.0, faint(edge.1)),
        egui::StrokeKind::Inside,
    );
    if let Some(key) = key {
        let size = chip_size(&key);
        let at = rect.right_center() - vec2(pad + size.x / 2., 0.);
        let chip = egui::Rect::from_center_size(at, size);
        painter.rect_filled(chip, radius::SM, ink.gamma_multiply(0.12));
        painter.galley(chip.center() - key.size() / 2., key, ink);
    }
    let at = rect.left_center() + vec2(pad + lead, -text.size().y / 2.);
    painter.galley_with_override_text_color(at, text, faint(ink));
    r
}

/// The key that closes what is open, drawn at the end of a sheet's foot.
pub fn closes(ui: &mut Ui, draw: &Draw<'_>) {
    let keymap = &draw.state.view.chrome.keymap;
    if let Some(keys) = keymap.keys_for(Context::Overlay, &Action::OverlayClose) {
        theme::keycap(ui, &keys, draw.theme);
        note(ui, draw.theme, "close");
    }
}

/// A change sent to the host, until it answers.
#[derive(Default)]
pub struct Pending {
    receiver: Option<mpsc::Receiver<Answer>>,
    error: Option<String>,
}

impl Pending {
    pub fn busy(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn send(&mut self, state: &State, env: &EnvironmentId, ask: Ask) {
        if self.receiver.is_some() {
            return;
        }
        if !state.connected_in(env) {
            self.error = Some("This work host is not connected here.".into());
            return;
        }
        self.error = None;
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        state.ask_in(env, ask, move |answer| {
            let _ = tx.send(answer);
            Vec::new()
        });
    }

    /// The host's answer, once; a refusal is kept to be shown.
    pub fn receive(&mut self) -> Option<Answer> {
        let answer = match self.receiver.as_ref()?.try_recv() {
            Ok(answer) => Some(answer),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.receiver = None;
        self.error = Some(match answer {
            Some(Answer::Failed { text } | Answer::Unconfirmed { text }) => text,
            Some(answer) => return Some(answer),
            None => "The work host did not answer.".into(),
        });
        None
    }

    /// Whether the host just confirmed the change.
    pub fn done(&mut self) -> bool {
        match self.receive() {
            Some(Answer::Done) => true,
            Some(_) => {
                self.error = Some("The host did not confirm this change.".into());
                false
            }
            None => false,
        }
    }

    pub fn status(&self, ui: &mut Ui, theme: &Theme) {
        if let Some(error) = &self.error {
            failed(ui, theme, error);
        }
        if self.busy() {
            note(ui, theme, "Waiting for the work host…");
        }
    }
}

/// What each of `roles` starts with, a column for each under its name.
pub fn launches<const N: usize>(
    ui: &mut Ui,
    draw: &Draw<'_>,
    editing: &mut bool,
    env: &EnvironmentId,
    roles: [(&str, &mut TryAs); N],
) {
    ui.add_space(4.);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 24.;
        ui.columns(N, |columns| {
            for (ui, (role, pick)) in columns.iter_mut().zip(roles) {
                ui.spacing_mut().item_spacing = vec2(8., 8.);
                ui.label(RichText::new(role).font(theme::bold(12.)));
                picks(ui, draw, editing, env, role, pick, true);
            }
        });
    });
}

/// A field under a short name at its left, `width` wide with it.
fn labelled(ui: &mut Ui, theme: &Theme, label: &str, add: impl FnOnce(&mut Ui, f32)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(44., 32.), Sense::hover());
        let font = egui::FontId::proportional(12.);
        let ink = theme.var("--text-2");
        let (at, align) = (rect.left_center(), egui::Align2::LEFT_CENTER);
        ui.painter().text(at, align, label, font, ink);
        let width = ui.available_width();
        add(ui, width);
    });
}

/// The profile, model and effort something starts with, each its default
/// when none is chosen.
pub fn launch(
    ui: &mut Ui,
    draw: &Draw<'_>,
    editing: &mut bool,
    env: &EnvironmentId,
    role: &str,
    pick: &mut TryAs,
) -> bool {
    picks(ui, draw, editing, env, role, pick, false)
}

fn picks(
    ui: &mut Ui,
    draw: &Draw<'_>,
    editing: &mut bool,
    env: &EnvironmentId,
    role: &str,
    pick: &mut TryAs,
    column: bool,
) -> bool {
    use tsumugi_window_shared::launch::{effort_choices, models_of};
    let (view, theme) = (&draw.state.view, draw.theme);
    let settings = view.hosts.settings(env, &view.config.settings);
    let list = profiles::startable(settings);
    let work = view.hosts.work(env);
    let catalog = work.map_or(&[][..], |w| w.profile_models.as_slice());
    let default = || std::iter::once((None, String::from("Default")));
    let mut changed = false;
    ui.push_id(role, |ui| {
        // Three beside each other where there is room for them.
        let width = (ui.available_width() / 3. - 8.).clamp(140., 220.);
        let lay = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            if column {
                ui.vertical(|ui| add(ui));
            } else {
                ui.horizontal_wrapped(|ui| add(ui));
            }
        };
        let one = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui, f32)| {
            if column {
                labelled(ui, theme, label, |ui, width| add(ui, width));
            } else {
                add(ui, width);
            }
        };
        lay(ui, &mut |ui| {
            let leads = role == "Leader";
            let choices = list
                .iter()
                .filter(|p| !leads || p.agent() != tsumugi_model::Agent::Generic)
                .map(|p| (Some(p.id.to_string()), profiles::offered_as(p)));
            let profiles: Vec<_> = default().chain(choices).collect();
            one(ui, "Agent", &mut |ui, width| {
                let (id, of) = ("profile", profiles.clone());
                if select_wide(ui, theme, editing, id, &mut pick.profile, of, width) {
                    (pick.model, pick.effort) = (None, None);
                    changed = true;
                }
            });
            let fallback = settings.profile_of(settings.default_agent());
            let named = pick.profile.as_deref();
            let profile = list.iter().find(|p| Some(p.id.as_str()) == named);
            let profile = profile.unwrap_or(&fallback);
            let models = models_of(catalog, &profile.id, Some(profile.agent()));
            let models = models.iter().map(|m| (Some(m.id.clone()), m.name.clone()));
            let models: Vec<_> = default().chain(models).collect();
            one(ui, "Model", &mut |ui, width| {
                let (id, of) = ("model", models.clone());
                if select_wide(ui, theme, editing, id, &mut pick.model, of, width) {
                    pick.effort = None;
                    changed = true;
                }
            });
            let model = pick.model.as_deref().unwrap_or_default();
            let efforts = effort_choices(catalog, &profile.id, profile.agent(), model);
            if column || !efforts.is_empty() {
                let efforts = efforts.into_iter().map(|(id, name)| (Some(id), name));
                let efforts: Vec<_> = default().chain(efforts).collect();
                one(ui, "Effort", &mut |ui, width| {
                    let (id, of) = ("effort", efforts.clone());
                    changed |= select_wide(ui, theme, editing, id, &mut pick.effort, of, width);
                });
            }
        });
    });
    changed
}

/// A bot of the project `project`, or none.
pub fn bot(
    ui: &mut Ui,
    draw: &Draw<'_>,
    editing: &mut bool,
    env: &EnvironmentId,
    project: &str,
    picked: &mut Option<String>,
) -> bool {
    let work = draw.state.view.hosts.work(env);
    let project = work.and_then(|w| w.tree.projects.iter().find(|p| p.id == project));
    let Some(project) = project else {
        return false;
    };
    let bots = project.bots.iter();
    let bots = bots.map(|b| (Some(b.id.clone()), crate::emoji::plain(&b.name)));
    let options = std::iter::once((None, "No bot".into())).chain(bots);
    let mut changed = false;
    labelled(ui, draw.theme, "As bot", |ui, width| {
        changed = select_wide(ui, draw.theme, editing, "bot", picked, options, width);
    });
    changed
}

/// The files attached to what is written in `input`, and the button that
/// attaches more.
pub fn attachments(ui: &mut Ui, draw: &mut Draw<'_>, input: tsumugi_core::attach::Input) {
    let paths = tsumugi_core::attach::attached(&draw.state.view, input);
    ui.horizontal_wrapped(|ui| {
        if button(ui, draw.theme, Weight::Plain, "Attach…", true) {
            draw.out.push(Msg::Perform {
                action: Action::AttachMenu,
                key: None,
                probe: Box::default(),
            });
        }
        let size = egui::vec2(76., 60.);
        if let Some(path) = crate::conversation::tiles::show(ui, draw, paths, size, true) {
            draw.out.push(Msg::Detach { from: input, path });
        }
        if !paths.is_empty() && button(ui, draw.theme, Weight::Plain, "Clear", true) {
            draw.out.push(Msg::AttachClear(input));
        }
    });
}

/// When something runs again and again, as it is written in a sheet.
pub struct Timing {
    pub preset: String,
    pub time: String,
    pub days: String,
    pub zone: String,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            preset: "daily".into(),
            time: "09:00".into(),
            days: String::new(),
            zone: "UTC".into(),
        }
    }
}

impl Timing {
    /// Draws its fields, and answers the cadence and time zone they name.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        editing: &mut bool,
    ) -> Option<(tsumugi_model::Cadence, String)> {
        let presets = ["once", "every", "hourly", "daily", "weekdays", "weekly"];
        let presets = presets.map(|p| (p.to_string(), p.to_string()));
        select(ui, theme, editing, "repeat", &mut self.preset, presets);
        let asks = match self.preset.as_str() {
            "once" => "Date and time",
            "every" => "Interval (30m, 2h)",
            _ => "Time (HH:MM)",
        };
        field(ui, theme, editing, asks, &mut self.time, 1);
        if self.preset == "weekly" {
            field(ui, theme, editing, "Weekdays (mon,wed)", &mut self.days, 1);
        }
        field(ui, theme, editing, "Time zone", &mut self.zone, 1);
        match self.cadence() {
            Ok(cadence) if !self.zone.trim().is_empty() => Some((cadence, self.zone.clone())),
            Ok(_) => None,
            Err(error) => {
                note(ui, theme, &error);
                None
            }
        }
    }

    fn cadence(&self) -> Result<tsumugi_model::Cadence, String> {
        if self.preset == "once" {
            tsumugi_model::Cadence::once(&self.time)
        } else {
            tsumugi_model::Cadence::compose(&self.preset, &self.time, &self.days)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_wrap_whole_to_the_next_line() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let mut drawn = ctx.run_ui(Default::default(), |ui| {
            ui.set_max_width(200.);
            let right = ui.max_rect().right();
            ui.horizontal_wrapped(|ui| {
                let all: Vec<_> = (0..12)
                    .map(|i| option(ui, &theme, false, format!("child-{i}")).rect)
                    .collect();
                assert!(all.iter().all(|r| r.right() <= right && r.height() < 30.));
                assert!(all.last().unwrap().top() > all[0].bottom());
            });
        });
        drawn.textures_delta.clear();
    }

    #[test]
    fn empty_settings_groups_leave_no_panel_or_gap() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let mut drawn = ctx.run_ui(Default::default(), |ui| {
            let top = ui.cursor().top();
            settings_groups(ui, &theme, |ui| {
                next_card(ui, &theme);
                unboxed(ui, &theme, |ui| {
                    assert_eq!(ui.cursor().top(), top);
                    ui.label("Toolbar");
                });
                subsection(ui, &theme, "Category", Some("Folder"));
            });
            assert!(!finish_group(ui, &theme));
        });
        drawn.textures_delta.clear();
        assert!(!drawn.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.stroke.color == theme.var("--line")
        )));
    }

    #[test]
    fn settings_items_resume_after_unboxed_content() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let mut drawn = ctx.run_ui(Default::default(), |ui| {
            settings_groups(ui, &theme, |ui| {
                unboxed(ui, &theme, |ui| {
                    ui.label("Toolbar");
                });
                for padding in [space::LG, space::BASE] {
                    let start = ui.available_rect_before_wrap().min;
                    let content = |ui: &mut Ui| {
                        assert_eq!(ui.cursor().min, start + egui::vec2(space::XL, padding));
                        ui.label("Item");
                    };
                    if padding == space::LG {
                        card_item(ui, &theme, content);
                    } else {
                        card_item_compact(ui, &theme, content);
                    }
                }
                assert!(finish_group(ui, &theme));
            });
        });
        drawn.textures_delta.clear();
    }

    #[test]
    fn settings_card_uses_the_panel_and_a_thin_outline() {
        let theme = Theme::apply(&egui::Context::default(), &tsumugi_term::Palette::default());
        let frame = settings_card(&theme);
        assert_eq!(frame.fill, theme.var("--panel"));
        assert_eq!(frame.stroke, egui::Stroke::new(1., theme.var("--line")));
        assert_eq!(frame.corner_radius, egui::CornerRadius::same(10));
    }
    #[test]
    fn sheet_width_includes_the_border_and_keeps_room_outside() {
        let sheet = Sheet::new("test", "Test");
        assert_eq!(sheet.content_width(1000.), 686.);
        assert_eq!(sheet.content_width(600.), 534.);
    }

    #[test]
    fn a_line_at_the_right_edge_that_grows_stays_one_line() {
        let ctx = egui::Context::default();
        let mut rects = Vec::new();
        for count in [1, 1, 5, 5, 5, 5] {
            rects.clear();
            let mut drawn = ctx.run_ui(Default::default(), |ui| {
                ui.set_max_width(400.);
                to_right(ui, "grows", |ui| {
                    for _ in 0..count {
                        let size = vec2(50., 20.);
                        rects.push(ui.allocate_exact_size(size, Sense::hover()).0);
                    }
                });
            });
            drawn.textures_delta.clear();
        }
        let (first, last) = (rects[0], rects[rects.len() - 1]);
        assert_eq!(first.top(), last.top(), "{rects:?}");
        assert!(last.right() - first.left() < 300., "{rects:?}");
        assert!(last.right() > 390., "{rects:?}");
    }

    #[test]
    fn destructive_row_actions_keep_their_tint_at_compact_height() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let mut drawn = ctx.run_ui(Default::default(), |ui| {
            let action = compact_with_weight(ui, &theme, Weight::Danger, "Discard", true);
            assert_eq!(action.rect.height(), 28.);
            let band = band_button(ui, &theme, "Clear", true, true, "Clear (Esc)");
            assert_eq!(band.rect.height(), 30.);
            assert_eq!(band.rect.width(), band_width(ui, "Clear"));
        });
        drawn.textures_delta.clear();
        assert!(drawn.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.rect.height() == 28. && rect.fill == theme.var("--fail-tint")
        )));
    }

    #[test]
    fn a_buttons_key_stands_in_a_flat_chip_after_its_words() {
        let ctx = egui::Context::default();
        let theme = Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let (mut bare, mut keyed) = (egui::Rect::NOTHING, egui::Rect::NOTHING);
        let mut drawn = ctx.run_ui(Default::default(), |ui| {
            let one = |ui: &mut Ui, key| {
                let weight = Weight::Danger;
                ui.scope(|ui| button_with_key(ui, &theme, weight, "End", key))
                    .response
                    .rect
            };
            bare = one(ui, None);
            keyed = one(ui, Some("y"));
        });
        drawn.textures_delta.clear();
        assert_eq!(keyed.height(), 32.);
        assert!((keyed.width() - bare.width() - space::BASE - 18.).abs() < 1.);
        let fills: Vec<_> = drawn
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) => Some((rect.rect, rect.fill)),
                _ => None,
            })
            .collect();
        let ink = theme.var("--fail");
        let chip = fills
            .iter()
            .find(|(_, fill)| *fill == ink.gamma_multiply(0.12));
        assert_eq!(chip.unwrap().0.right(), keyed.right() - 12.);
        assert!(fills.iter().all(|(_, fill)| *fill != ink));
    }

    fn press(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn a_field_keeps_every_key_but_the_one_that_closes_the_sheet() {
        let view = Default::default();
        let mut out = vec![];
        assert!(!input(true, &view, &press(egui::Key::Enter), &mut out));
        assert!(!input(true, &view, &press(egui::Key::J), &mut out));
        assert!(out.is_empty());
        assert!(input(true, &view, &press(egui::Key::Escape), &mut out));
        assert!(matches!(&out[..], [Msg::HeldKey(_)]));
    }

    #[test]
    fn a_timing_names_a_cadence_or_says_what_is_wrong() {
        let mut timing = Timing::default();
        assert!(timing.cadence().is_ok());
        timing.time = "soon".into();
        assert!(timing.cadence().is_err());
    }
}
