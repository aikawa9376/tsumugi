//! Sheets that are only read: the keys in force, and a scheduled run's report.
use super::issue;
use crate::theme::ScrollExt;
use crate::{sidebar::Draw, theme};
use eframe::egui::{self, FontId, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use std::sync::mpsc;
use tsumugi_core::{
    keymap::help::{self, Group},
    msg::Msg,
    report::{ReportSheet, Source, source},
    viewers::Scroll,
};
use tsumugi_model::time::{ago, now_ms};
use tsumugi_protocol::{Answer, Ask};

const LINE: f32 = 40.;

/// How far the keys asked the sheet open to go: lines, or half pages.
#[derive(Default)]
pub struct Moved(std::cell::Cell<(f32, f32)>, std::cell::Cell<bool>);

impl Moved {
    pub fn lines(&self, lines: i32) {
        let (l, p) = self.0.get();
        self.0.set((l + lines as f32, p));
    }

    pub fn by(&self, scroll: Scroll) {
        let (l, p) = self.0.get();
        match scroll {
            Scroll::Lines(n) => self.lines(n),
            Scroll::HalfPages(n) => self.0.set((l, p + n as f32)),
            _ => {}
        }
    }

    /// The box a sheet's words are scrolled in, at its top once it opens.
    pub(super) fn area(&self, height: f32) -> ScrollArea {
        let area = ScrollArea::vertical().max_height(height);
        if self.1.replace(true) {
            area
        } else {
            area.vertical_scroll_offset(0.)
        }
    }

    pub(super) fn go(&self, ui: &mut Ui) {
        let (lines, pages) = self.0.take();
        let by = lines * LINE + pages * ui.clip_rect().height() * 0.5;
        if by != 0. {
            ui.scroll_with_delta(vec2(0., -by));
        }
    }
}

/// The words of a report, read of the host once its sheet opens.
#[derive(Default)]
pub struct Reading {
    of: Option<u64>,
    asked: Option<mpsc::Receiver<Result<String, String>>>,
    said: Option<Result<String, String>>,
}

pub fn show(ctx: &egui::Context, draw: &mut Draw<'_>) {
    super::switcher::show(ctx, draw);
    let state = draw.state;
    if let Some(here) = &state.view.chrome.keys_help {
        let groups = help::groups(&state.view.chrome.keymap, here);
        if keys(ctx, &groups, draw) {
            draw.out.push(Msg::KeysHelpClose);
        }
    }
    let over = &state.view.overlays;
    if state.view.chrome.keys_help.is_none() && over.report.is_none() && over.ended.is_none() {
        state.moved.1.set(false);
    }
    let mut reading = state.report.borrow_mut();
    match &state.view.overlays.report {
        Some(sheet) => {
            if report(ctx, sheet, &mut reading, draw) {
                draw.out.push(Msg::ReportClose);
            }
        }
        None if reading.of.is_some() => *reading = Reading::default(),
        None => {}
    }
}

pub(super) fn frame(theme: &theme::Theme) -> egui::Frame {
    egui::Frame::NONE
        .fill(theme.var("--raised"))
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(10)
        .inner_margin(16.)
}

pub(super) fn inset(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(16, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn columns(width: f32) -> usize {
    (((width + 24.) / 424.).floor() as usize).max(1)
}

fn keys(ctx: &egui::Context, groups: &[Group], draw: &mut Draw<'_>) -> bool {
    let room = ctx.content_rect().size();
    let total: usize = groups.iter().map(|g| g.rows.len() + 3).sum();
    let modal = crate::forms::parts::modal(draw.theme, "keys-help")
        .frame(
            crate::forms::parts::modal_frame(draw.theme)
                .inner_margin(egui::Margin::symmetric(0, 16)),
        )
        .show(ctx, |ui| {
            let width = (room.x - 32.).clamp(120., 1600.) - 34.;
            ui.set_width(width + 32.);
            inset(ui, |ui| {
                ui.label(RichText::new("Keyboard Shortcuts").font(theme::bold(16.)));
                ui.separator();
            });
            let height = (room.y - 112.).max(120.);
            draw.state
                .moved
                .area(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .content_margin(egui::Margin::symmetric(16, 0))
                .show_scroll(ui, draw.theme, |ui| {
                    draw.state.moved.go(ui);
                    let count = columns(width);
                    let column = (width - 24. * (count - 1) as f32) / count as f32;
                    ui.spacing_mut().item_spacing.x = 24.;
                    ui.horizontal_top(|ui| {
                        let mut at = 0;
                        let mut used = 0;
                        for i in 1..=count {
                            ui.vertical(|ui| {
                                ui.set_width(column);
                                ui.spacing_mut().item_spacing = vec2(8., 0.);
                                while at < groups.len() && used * count < total * i {
                                    let group = &groups[at];
                                    section(ui, group, column, draw);
                                    used += group.rows.len() + 3;
                                    at += 1;
                                }
                            });
                        }
                    });
                });
        });
    crate::a11y::dialog(&modal.response, "Keyboard Shortcuts");
    modal.should_close()
}

fn section(ui: &mut Ui, group: &Group, width: f32, draw: &mut Draw<'_>) {
    let quiet = draw.theme.var("--text-3");
    ui.add_space(4.);
    ui.horizontal(|ui| {
        ui.set_height(28.);
        ui.label(
            RichText::new(draw.state.view.chrome.keymap.title(group.context))
                .font(theme::bold(13.)),
        );
        if group.here {
            egui::Frame::NONE
                .fill(draw.theme.var("--accent-tint"))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new("Here").size(10.).color(draw.theme.accent));
                });
        }
    });
    ui.add(egui::Label::new(RichText::new(group.context.hint()).size(12.).color(quiet)).wrap());
    ui.add_space(6.);
    let ink = draw.theme.var("--text");
    let key_width = (width - 248.).clamp(60., width.max(120.) * 0.5);
    for row in &group.rows {
        let (rect, response) = ui.allocate_exact_size(vec2(width, 28.), Sense::hover());
        if !ui.is_rect_visible(rect) {
            continue;
        }
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, 6, draw.theme.var("--select"));
        }
        if let Some(icon) = row.icon {
            draw.pictures.icon(
                ui,
                icon,
                egui::Rect::from_center_size(rect.left_center() + vec2(14., 0.), vec2(16., 16.)),
                quiet,
            );
        }
        let repeats = if row.repeats { "  ↻" } else { "" };
        let label = theme::line(
            ui.painter(),
            &format!("{}{repeats}", row.label),
            FontId::proportional(13.),
            ink,
            width - key_width - 40.,
        );
        ui.painter().galley(
            pos2(rect.left() + 28., rect.center().y - label.size().y * 0.5),
            label.clone(),
            ink,
        );
        let slot = rect.with_min_x(rect.right() - key_width);
        let mut keys = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(slot)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        keys.shrink_clip_rect(slot);
        keys.spacing_mut().item_spacing.x = 6.;
        for sequence in &row.keys {
            if !sequence.lead.is_empty() {
                theme::keycap(&mut keys, &sequence.lead.join(" "), draw.theme);
            }
            for (i, end) in sequence.ends.iter().enumerate() {
                if i > 0 {
                    keys.label(RichText::new("/").size(11.).color(quiet));
                }
                theme::keycap(&mut keys, end, draw.theme);
            }
        }
        if label.elided || keys.min_rect().width() > key_width {
            let all = row
                .keys
                .iter()
                .map(|k| format!("{} {}", k.lead.join(" "), k.ends.join(" / ")))
                .collect::<Vec<_>>()
                .join("   ");
            response.on_hover_text(format!("{}   {all}", row.label));
        }
    }
    ui.add_space(16.);
}

fn report(
    ctx: &egui::Context,
    sheet: &ReportSheet,
    reading: &mut Reading,
    draw: &mut Draw<'_>,
) -> bool {
    let state = draw.state;
    let report = &sheet.report;
    if reading.of != Some(report.id) {
        *reading = Reading {
            of: Some(report.id),
            ..Reading::default()
        };
        if let (Some(link), Some(runtime)) = (state.link_in(&sheet.environment), &state.runtime) {
            let answer = link.ask(Ask::ReadReport { id: report.id });
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            reading.asked = Some(rx);
            runtime.spawn(async move {
                let _ = tx.send(match answer.await {
                    Answer::Report(report) => Ok(report.body),
                    Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                    _ => Err("The work host returned an unexpected reply".into()),
                });
                ctx.request_repaint();
            });
        } else {
            reading.said = Some(Err("This window cannot reach the work host".into()));
        }
    }
    if let Some(Ok(said)) = reading.asked.as_ref().map(mpsc::Receiver::try_recv) {
        reading.asked = None;
        reading.said = Some(said);
    }
    let room = ctx.content_rect().size();
    let quiet = draw.theme.quiet;
    let mut close = false;
    let modal = crate::forms::parts::modal(draw.theme, "report")
        .frame(
            crate::forms::parts::modal_frame(draw.theme)
                .inner_margin(egui::Margin::symmetric(0, 16)),
        )
        .show(ctx, |ui| {
            ui.set_width((room.x - 80.).min(820.) + 32.);
            inset(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut said: Vec<String> = report.bot.iter().cloned().collect();
                    said.push(ago(now_ms().saturating_sub(report.at_ms)));
                    ui.colored_label(quiet, said.join(" · "));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close =
                            crate::forms::parts::compact(ui, draw.theme, "Close", true).clicked();
                        let work = state.view.hosts.work(&sheet.environment);
                        let open = match source(work, report) {
                            Some(Source::Session(_)) => "Open session",
                            Some(Source::Issue(_)) => "Open issue",
                            None => return,
                        };
                        if crate::forms::parts::compact(ui, draw.theme, open, true).clicked() {
                            draw.out.push(Msg::ReportFollow);
                        }
                    });
                });
                ui.label(RichText::new(&report.title).font(theme::bold(16.)));
                ui.separator();
            });
            state
                .moved
                .area((room.y - 220.).max(120.))
                .auto_shrink([false, true])
                .content_margin(egui::Margin::symmetric(16, 0))
                .show_scroll(ui, draw.theme, |ui| {
                    state.moved.go(ui);
                    match &reading.said {
                        None => {
                            ui.colored_label(quiet, "Reading the report…");
                        }
                        Some(Err(why)) => {
                            ui.colored_label(ui.visuals().error_fg_color, why);
                            if crate::forms::parts::compact(ui, draw.theme, "Try again", true)
                                .clicked()
                            {
                                *reading = Reading::default();
                            }
                        }
                        Some(Ok(body)) => issue::body(ui, body, draw),
                    }
                });
        });
    crate::a11y::dialog(&modal.response, &report.title);
    close || modal.should_close()
}

#[test]
fn shortcut_columns_leave_room_for_the_gutters() {
    assert_eq!(columns(400.), 1);
    assert_eq!(columns(823.), 1);
    assert_eq!(columns(824.), 2);
    assert_eq!(columns(1566.), 3);
}
