//! Sheets that are only read: the keys in force, and a scheduled run's report.
use super::issue;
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

fn keys(ctx: &egui::Context, groups: &[Group], draw: &mut Draw<'_>) -> bool {
    let room = ctx.content_rect().size();
    let total: usize = groups.iter().map(|g| g.rows.len() + 3).sum();
    let mut left = 0;
    let split = groups
        .iter()
        .position(|g| {
            left += g.rows.len() + 3;
            left * 2 >= total
        })
        .map_or(groups.len(), |i| i + 1);
    let modal = egui::Modal::new(egui::Id::unique("keys-help"))
        .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18.))
        .show(ctx, |ui| {
            let width = (room.x - 80.).min(980.);
            ui.set_width(width);
            ui.label(RichText::new("Keyboard Shortcuts").font(theme::bold(18.)));
            ui.separator();
            let height = (room.y - 160.).max(120.);
            draw.state
                .moved
                .area(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    draw.state.moved.go(ui);
                    let column = (width - 50.) * 0.5;
                    ui.horizontal_top(|ui| {
                        for groups in [&groups[..split], &groups[split..]] {
                            ui.vertical(|ui| {
                                ui.set_width(column);
                                for group in groups {
                                    section(ui, group, column, draw);
                                }
                            });
                            ui.add_space(24.);
                        }
                    });
                });
        });
    crate::a11y::dialog(&modal.response, "Keyboard Shortcuts");
    modal.should_close()
}

fn section(ui: &mut Ui, group: &Group, width: f32, draw: &Draw<'_>) {
    let quiet = draw.theme.quiet;
    ui.horizontal(|ui| {
        ui.label(RichText::new(group.context.title()).font(theme::bold(15.)));
        if group.here {
            ui.colored_label(draw.theme.accent, "Here");
        }
    });
    ui.add(egui::Label::new(RichText::new(group.context.hint()).color(quiet)).wrap());
    let ink = ui.visuals().text_color();
    for row in &group.rows {
        let keys: Vec<String> = row
            .keys
            .iter()
            .map(|keys| {
                let (lead, ends) = (keys.lead.join(" "), keys.ends.join(" / "));
                format!("{lead} {ends}").trim().to_owned()
            })
            .collect();
        let keys = keys.join("   ");
        let (rect, response) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
        let font = FontId::monospace(12.);
        let shown = theme::line(ui.painter(), &keys, font, quiet, width * 0.5);
        let repeats = if row.repeats { "  ↻" } else { "" };
        let room = width - shown.size().x - 16.;
        let label = format!("{}{repeats}", row.label);
        let label = theme::line(ui.painter(), &label, FontId::proportional(14.), ink, room);
        let y = |h: f32| rect.center().y - h * 0.5;
        let at = pos2(rect.right() - shown.size().x, y(shown.size().y));
        ui.painter().galley(at, shown.clone(), quiet);
        let at = pos2(rect.left(), y(label.size().y));
        ui.painter().galley(at, label, ink);
        if shown.elided {
            response.on_hover_text(keys);
        }
    }
    ui.add_space(14.);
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
    let modal = egui::Modal::new(egui::Id::unique("report"))
        .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(18.))
        .show(ctx, |ui| {
            ui.set_width((room.x - 80.).min(820.));
            ui.horizontal(|ui| {
                let mut said: Vec<String> = report.bot.iter().cloned().collect();
                said.push(ago(now_ms().saturating_sub(report.at_ms)));
                ui.colored_label(quiet, said.join(" · "));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                    let work = state.view.hosts.work(&sheet.environment);
                    let open = match source(work, report) {
                        Some(Source::Session(_)) => "Open session",
                        Some(Source::Issue(_)) => "Open issue",
                        None => return,
                    };
                    if ui.button(open).clicked() {
                        draw.out.push(Msg::ReportFollow);
                    }
                });
            });
            ui.label(RichText::new(&report.title).font(theme::bold(20.)));
            ui.separator();
            state
                .moved
                .area((room.y - 220.).max(120.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    state.moved.go(ui);
                    match &reading.said {
                        None => {
                            ui.colored_label(quiet, "Reading the report…");
                        }
                        Some(Err(why)) => {
                            ui.colored_label(ui.visuals().error_fg_color, why);
                            if ui.button("Try again").clicked() {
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
