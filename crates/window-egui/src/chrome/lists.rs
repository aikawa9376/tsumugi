//! The other lists of the picker: conversations to resume, what waits to be
//! brought back, and what needed the user. What a key does is the core's.
use super::picker::{PAD, field, line};
use crate::{sidebar::Draw, theme::Theme};
use eframe::egui::{self, Align2, Color32, FontId, Rect, pos2, text::LayoutJob, vec2};
use tsumugi_core::{
    icons::Icon, msg::Msg, notices, picker::interrupted, picker::resume, picker::short,
};
use tsumugi_model::{
    InterruptedKind, Key, NoticeKind, Standing,
    time::{ago, now_ms},
};

struct Row {
    icon: Icon,
    ink: Color32,
    name: String,
    /// What follows the name, quieter, each part in its colour.
    about: Vec<(String, Color32)>,
    badge: String,
    heading: Option<String>,
    faded: bool,
}

pub fn resume(ui: &mut egui::Ui, list: &resume::Resume, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let home = &view.picker.home;
    let quiet = draw.theme.quiet;
    ui.colored_label(quiet, "Resume a conversation");
    field(ui, &list.list, draw);
    ui.horizontal(|ui| {
        if ui
            .button(list.group.label())
            .on_hover_text("Ctrl+g")
            .clicked()
        {
            draw.out.push(Msg::PickerKey(Key {
                ctrl: true,
                ..Key::new("g")
            }));
        }
        if let Some(dir) = &list.dir {
            let scope = if list.every {
                "Every directory".into()
            } else {
                short(dir, home)
            };
            if ui.button(scope).clicked() {
                draw.out.push(Msg::PickerEvery);
            }
        }
    });
    let settings = &view.config.settings;
    let now = now_ms();
    let rows = resume::rows(list, home, view.hosts.work(&list.environment));
    let Some(rows) = rows else {
        ui.weak("Reading the conversations…");
        return;
    };
    let rows = rows.into_iter().map(|row| {
        let open = if row.session.is_some() {
            "open · "
        } else {
            ""
        };
        let who = tsumugi_core::profiles::resumed_as(settings, &row.past);
        let when = ago(now.saturating_sub(row.past.at_ms));
        Row {
            icon: if row.session.is_some() {
                Icon::Message
            } else {
                Icon::TransferIn
            },
            ink: draw.theme.var("--hue-session"),
            about: vec![(short(&row.past.cwd, home), quiet)],
            badge: format!("{open}{who} · {when}"),
            name: row.past.title,
            heading: row.heading,
            faded: false,
        }
    });
    let rows: Vec<Row> = rows.collect();
    let none = "No conversation was kept here";
    table(ui, &rows, list.list.cursor, &list.list.query, none, draw);
}

pub fn interrupted(ui: &mut egui::Ui, list: &interrupted::Waiting, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let home = &view.picker.home;
    ui.colored_label(
        draw.theme.quiet,
        "Bring back what the sessions' daemon took",
    );
    field(ui, &list.list, draw);
    let now = now_ms();
    let rows: Vec<Row> = interrupted::rows(list, home, &view.hosts)
        .into_iter()
        .map(|it| {
            let what = match &it.what {
                InterruptedKind::Session { agent, .. } => agent.label(),
                InterruptedKind::Terminal { .. } => "terminal",
            };
            let (icon, hue) = if it.is_session() {
                (Icon::Message, "--hue-session")
            } else {
                (Icon::Terminal, "--hue-terminal")
            };
            Row {
                icon,
                ink: draw.theme.var(hue),
                name: it.name.clone(),
                about: vec![(short(&it.cwd, home), draw.theme.quiet)],
                badge: format!(
                    "{what} · started {}",
                    ago(now.saturating_sub(it.started_ms))
                ),
                heading: None,
                faded: false,
            }
        })
        .collect();
    let none = "Nothing waits to be brought back";
    table(ui, &rows, list.list.cursor, &list.list.query, none, draw);
}

pub fn notices(ui: &mut egui::Ui, list: &notices::Listing, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let quiet = draw.theme.quiet;
    ui.colored_label(quiet, "What needed you");
    field(ui, &list.list, draw);
    let now = now_ms();
    let rows: Vec<Row> = notices::rows(&view.notices, &view.hosts, &list.list.query)
        .into_iter()
        .map(|row| {
            let standing = match row.standing {
                Standing::Current => "now",
                Standing::Past => "past",
                Standing::Ended => "ended",
            };
            let (icon, ink) = notice(row.notice.kind, draw.theme);
            let mark = if row.read { "" } else { "• " };
            Row {
                icon,
                ink,
                name: format!("{mark}{}", row.notice.name),
                about: vec![
                    (format!("{} · ", row.notice.workspace), quiet),
                    (row.notice.kind.word().to_string(), ink),
                    (
                        format!(" · {}", crate::emoji::plain(&row.notice.reason)),
                        quiet,
                    ),
                ],
                badge: format!("{standing} · {}", ago(now.saturating_sub(row.notice.at_ms))),
                heading: None,
                faded: row.read,
            }
        })
        .collect();
    let none = "Nothing needed you yet";
    table(ui, &rows, list.list.cursor, &list.list.query, none, draw);
}

fn notice(kind: NoticeKind, theme: &Theme) -> (Icon, Color32) {
    use tsumugi_core::standing::Tone;
    match kind {
        NoticeKind::Waiting => (Icon::Bell, theme.tone(Tone::Attention)),
        NoticeKind::Failed => (Icon::AlertTriangle, theme.tone(Tone::Error)),
        NoticeKind::Done => (Icon::Check, theme.tone(Tone::Done)),
    }
}

fn table(
    ui: &mut egui::Ui,
    rows: &[Row],
    cursor: usize,
    query: &str,
    none: &str,
    draw: &mut Draw<'_>,
) {
    ui.add_space(4.);
    let height = (ui.ctx().content_rect().height() * 0.6).max(160.);
    egui::ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if rows.is_empty() {
                ui.weak(if query.is_empty() {
                    none
                } else {
                    "Nothing matches"
                });
            }
            for (i, row) in rows.iter().enumerate() {
                if let Some(heading) = &row.heading {
                    ui.add_space(8.);
                    ui.colored_label(draw.theme.quiet, heading);
                }
                let (rect, clicked) = line(ui, i, i == cursor, &row.name, draw.theme);
                if clicked {
                    draw.out.push(Msg::PickerChoose(i));
                }
                if ui.is_rect_visible(rect) {
                    paint(ui, rect, row, draw);
                }
            }
        });
}

fn paint(ui: &mut egui::Ui, rect: Rect, row: &Row, draw: &mut Draw<'_>) {
    let y = rect.center().y;
    let slot = Rect::from_center_size(pos2(rect.left() + PAD + 8., y), vec2(16., 16.));
    draw.pictures.icon(ui, row.icon, slot, row.ink);
    let badge = ui.painter().text(
        pos2(rect.right() - PAD, y),
        Align2::RIGHT_CENTER,
        &row.badge,
        FontId::proportional(12.),
        draw.theme.quiet,
    );
    let ink = if row.faded {
        draw.theme.quiet
    } else {
        ui.visuals().text_color()
    };
    let mut job = LayoutJob::default();
    let mut say = |text: &str, size: f32, ink| {
        let format = egui::text::TextFormat::simple(FontId::proportional(size), ink);
        job.append(text, 0., format);
    };
    say(&crate::emoji::plain(&row.name), 14., ink);
    say("  ", 12., ink);
    for (text, ink) in &row.about {
        say(text, 12., *ink);
    }
    let left = rect.left() + PAD + 28.;
    job.wrap = egui::text::TextWrapping::truncate_at_width((badge.left() - PAD - left).max(1.));
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(pos2(left, y - galley.size().y * 0.5), galley, ink);
}
