//! The other lists of the picker: conversations to resume, what waits to be
//! brought back, and what needed the user. What a key does is the core's.
use super::picker::{PAD, field, inset, line_response};
use crate::theme::ScrollExt;
use crate::{sidebar::Draw, theme::Theme};
use eframe::egui::{self, Align2, Color32, FontId, Rect, pos2, text::LayoutJob, vec2};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_core::{
    icons::Icon,
    msg::Msg,
    notices,
    picker::{
        commands::{self, Editing, Field, Stage, Typed},
        interrupted, layouts, resume, short,
    },
};
use tsumugi_model::{
    InterruptedKind, Key, NoticeKind, Past, Preview, Speaker, Standing,
    time::{ago, now_ms},
};
use tsumugi_protocol::{Answer, Ask};

/// What the conversation under the cursor says: read once the cursor rests on
/// it, so that moving through the rows reads none of those passed.
#[derive(Default)]
pub struct Glimpse {
    of: Option<Past>,
    since: Option<Instant>,
    asked: Option<mpsc::Receiver<Option<Preview>>>,
    said: Option<Option<Preview>>,
}

const REST: Duration = Duration::from_millis(150);

impl Glimpse {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        draw: &Draw<'_>,
        environment: &tsumugi_model::EnvironmentId,
        past: Option<Past>,
    ) {
        if self.of != past {
            *self = Self {
                of: past,
                since: Some(Instant::now()),
                ..Self::default()
            };
        }
        if let (Some(past), Some(since)) = (&self.of, self.since) {
            let rested = since.elapsed();
            if rested < REST {
                ui.request_repaint_after(REST - rested);
            } else if let (Some(link), Some(runtime)) =
                (draw.state.link_in(environment), &draw.state.runtime)
            {
                self.since = None;
                let answer = link.ask(Ask::PastPreview {
                    past: Box::new(past.clone()),
                });
                let (tx, rx) = mpsc::channel();
                let ctx = ui.ctx().clone();
                self.asked = Some(rx);
                runtime.spawn(async move {
                    let preview = match answer.await {
                        Answer::PastPreview { preview } => preview,
                        _ => None,
                    };
                    let _ = tx.send(preview);
                    ctx.request_repaint();
                });
            }
        }
        if let Some(Ok(preview)) = self.asked.as_ref().map(mpsc::Receiver::try_recv) {
            self.asked = None;
            self.said = Some(preview);
        }
        let quiet = draw.theme.quiet;
        let height = super::picker::list_room(ui.ctx().content_rect().height()) * 0.4;
        egui::ScrollArea::vertical()
            .id_salt("glimpse")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .content_margin(super::picker::LIST_MARGIN)
            .show_scroll(ui, draw.theme, |ui| match &self.said {
                None => {}
                Some(None) => {
                    ui.colored_label(quiet, "Nothing to show of this conversation");
                }
                Some(Some(preview)) => {
                    if !preview.first.is_empty() {
                        ui.colored_label(quiet, "First prompt");
                        ui.label(crate::emoji::plain(&preview.first));
                        ui.add_space(6.);
                    }
                    if !preview.recent.is_empty() {
                        ui.colored_label(quiet, "Latest");
                    }
                    for turn in &preview.recent {
                        let who = match turn.speaker {
                            Speaker::User => "You",
                            Speaker::Agent => "Agent",
                        };
                        ui.colored_label(draw.theme.accent, who);
                        ui.label(crate::emoji::plain(&turn.text));
                    }
                }
            });
    }
}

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
    super::picker::title(ui, "Resume a conversation");
    field(ui, &list.list, draw);
    inset(ui, |ui| {
        ui.horizontal(|ui| {
            if crate::forms::parts::compact(ui, draw.theme, list.group.label(), true)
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
                if crate::forms::parts::compact(ui, draw.theme, &scope, true).clicked() {
                    draw.out.push(Msg::PickerEvery);
                }
            }
        });
    });
    let settings = &view.config.settings;
    let now = now_ms();
    let rows = resume::rows(list, home, view.hosts.work(&list.environment));
    let Some(rows) = rows else {
        inset(ui, |ui| {
            ui.weak("Reading the conversations…");
        });
        return;
    };
    let under = rows.get(list.list.cursor).map(|row| row.past.clone());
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
    table(
        ui,
        &rows,
        list.list.cursor,
        &list.list.query,
        none,
        0.6,
        draw,
    );
    ui.separator();
    let mut glimpse = draw.state.glimpse.borrow_mut();
    glimpse.show(ui, draw, &list.environment, under);
}

pub fn interrupted(ui: &mut egui::Ui, list: &interrupted::Waiting, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let home = &view.picker.home;
    super::picker::title(ui, "Bring back what the sessions' daemon took");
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
                (Icon::Terminal2, "--hue-port")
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
    table(
        ui,
        &rows,
        list.list.cursor,
        &list.list.query,
        none,
        1.,
        draw,
    );
}

pub fn notices(ui: &mut egui::Ui, list: &notices::Listing, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let quiet = draw.theme.quiet;
    super::picker::title(ui, "What needed you");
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
    table(
        ui,
        &rows,
        list.list.cursor,
        &list.list.query,
        none,
        1.,
        draw,
    );
}

fn confirm(ui: &mut egui::Ui, does: &str, draw: &mut Draw<'_>) {
    ui.add_space(10.);
    inset(ui, |ui| {
        ui.horizontal(|ui| {
            if crate::forms::parts::compact(ui, draw.theme, does, true)
                .on_hover_text("Enter")
                .clicked()
            {
                draw.out.push(Msg::PickerKey(Key::new("Enter")));
            }
            if crate::forms::parts::compact(ui, draw.theme, "Back", true)
                .on_hover_text("Esc")
                .clicked()
            {
                draw.out.push(Msg::PickerKey(Key::new("Escape")));
            }
        });
    });
}

pub fn layouts(ui: &mut egui::Ui, list: &layouts::Layouts, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let quiet = draw.theme.quiet;
    let machine = draw.state.name(&list.place.environment);
    super::picker::title(ui, &format!("Saved layouts · {machine}"));
    match &list.stage {
        layouts::Stage::List => {
            field(ui, &list.list, draw);
            let place = short(&list.place.worktree, &view.picker.home);
            inset(ui, |ui| {
                ui.colored_label(
                    quiet,
                    format!("Open in {place} · Choosing a layout runs its commands"),
                );
            });
            let layouts = layouts::rows(list, &view.hosts);
            let rows = layouts
                .iter()
                .map(|l| {
                    let panes = l.body.tabs[0].root.panes();
                    let about = panes
                        .iter()
                        .filter_map(|p| p.script.as_ref())
                        .flat_map(|s| s.lines())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    Row {
                        icon: Icon::Terminal2,
                        ink: draw.theme.var("--hue-port"),
                        name: l.label.clone(),
                        about: vec![(about, quiet)],
                        badge: if panes.len() == 1 {
                            "1 pane".into()
                        } else {
                            format!("{} panes", panes.len())
                        },
                        heading: None,
                        faded: false,
                    }
                })
                .collect::<Vec<_>>();
            let cursor = list.list.cursor.min(rows.len().saturating_sub(1));
            table(
                ui,
                &rows,
                cursor,
                &list.list.query,
                "Press Ctrl+Shift+N to save this tab",
                0.5,
                draw,
            );
            if let Some(layout) = layouts.get(cursor) {
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("layout-preview")
                    .max_height(super::picker::list_room(ui.ctx().content_rect().height()) * 0.4)
                    .content_margin(super::picker::LIST_MARGIN)
                    .show_scroll(ui, draw.theme, |ui| {
                        ui.strong(&layout.label);
                        ui.monospace(layouts::preview(layout));
                    });
            }
        }
        layouts::Stage::Name { layout, error, .. } => {
            inset(ui, |ui| {
                ui.colored_label(quiet, "Layout name");
                let mut name = layout.label.clone();
                let response = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .id(egui::Id::unique("layout-name"))
                        .margin(8.)
                        .desired_width(f32::INFINITY),
                );
                crate::a11y::field(&response, "Layout name");
                if !response.has_focus() {
                    response.request_focus();
                }
                if name != layout.label {
                    draw.out.push(Msg::LayoutName(name));
                }
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
            code(ui, draw.theme, &layouts::preview(layout));
        }
        layouts::Stage::Delete(layout) => {
            inset(ui, |ui| {
                ui.strong(format!("Delete “{}”?", layout.label));
            });
            code(ui, draw.theme, &layouts::preview(layout));
            confirm(ui, "Delete", draw);
        }
    }
}

/// The commands the project keeps, and one of them to run, write or delete.
pub fn commands(ui: &mut egui::Ui, list: &commands::Commands, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let quiet = draw.theme.quiet;
    let machine = draw.state.name(&list.place.environment);
    super::picker::title(ui, &format!("Saved commands · {machine}"));
    match &list.stage {
        Stage::List => {
            field(ui, &list.list, draw);
            let place = short(&list.place.worktree, &view.picker.home);
            inset(ui, |ui| {
                ui.colored_label(
                quiet,
                format!(
                    "Runs in {place} · Ctrl+Shift+N adds, Ctrl+Shift+E edits, Ctrl+Shift+D deletes"
                ),
            );
            });
            let rows: Vec<Row> = commands::rows(list, &view.hosts)
                .into_iter()
                .map(|command| Row {
                    icon: Icon::Terminal2,
                    ink: draw.theme.var("--hue-port"),
                    name: command.label.clone(),
                    about: vec![(
                        command.command.lines().next().unwrap_or_default().into(),
                        quiet,
                    )],
                    badge: String::new(),
                    heading: None,
                    faded: false,
                })
                .collect();
            let none = "No command is saved for this project. Press Ctrl+Shift+N to add one";
            table(
                ui,
                &rows,
                list.list.cursor,
                &list.list.query,
                none,
                1.,
                draw,
            );
        }
        Stage::Run(command) => {
            let shown = commands::preview(list, command, &view.hosts);
            inset(ui, |ui| {
                ui.strong(&shown.label);
            });
            code(ui, draw.theme, &shown.command);
            inset(ui, |ui| {
                ui.colored_label(quiet, format!("Directory  {}", shown.directory.display()));
                ui.colored_label(quiet, format!("Runs on  {machine}"));
            });
            confirm(ui, "Run", draw);
        }
        Stage::Delete(command) => {
            inset(ui, |ui| {
                ui.strong(format!("Delete “{}”?", command.label));
            });
            code(ui, draw.theme, &command.command);
            confirm(ui, "Delete", draw);
        }
        Stage::Edit(editing) => inset(ui, |ui| write(ui, editing, draw)),
    }
}

fn code(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add_space(6.);
    egui::ScrollArea::vertical()
        .id_salt("command")
        .max_height(240.)
        .content_margin(super::picker::LIST_MARGIN)
        .show_scroll(ui, theme, |ui| ui.monospace(text));
    ui.add_space(6.);
}

fn write(ui: &mut egui::Ui, editing: &Editing, draw: &mut Draw<'_>) {
    let quiet = draw.theme.quiet;
    let (mut label, mut command) = (editing.label.clone(), editing.command.clone());
    ui.colored_label(quiet, "Label");
    let named = ui.add(
        egui::TextEdit::singleline(&mut label)
            .margin(8.)
            .desired_width(f32::INFINITY),
    );
    ui.colored_label(quiet, "Command");
    let written = ui.add(
        egui::TextEdit::multiline(&mut command)
            .margin(8.)
            .desired_rows(6)
            .font(FontId::monospace(13.))
            .desired_width(f32::INFINITY),
    );
    let on = match editing.field {
        Field::Label => named,
        Field::Command => written,
    };
    if !on.has_focus() {
        on.request_focus();
    }
    if label != editing.label {
        draw.out.push(Msg::CommandsTyped(Typed::Label(label)));
    }
    if command != editing.command {
        draw.out.push(Msg::CommandsTyped(Typed::Command(command)));
    }
    if let Some(error) = &editing.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    ui.add_space(8.);
    ui.colored_label(
        quiet,
        "Tab goes to the command, Ctrl+s keeps it, Esc goes back",
    );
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
    share: f32,
    draw: &mut Draw<'_>,
) {
    ui.add_space(4.);
    let height = super::picker::list_room(ui.ctx().content_rect().height()) * share;
    egui::ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .content_margin(super::picker::LIST_MARGIN)
        .show_scroll(ui, draw.theme, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let _selection = crate::motion::Selection::new(
                ui,
                "picker",
                egui::Id::unique((none, query)),
                draw.state.view.config.settings.smooth_selection,
            );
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
                let (rect, response) = line_response(
                    ui,
                    || egui::Id::unique((&row.name, &row.heading, &row.badge)),
                    i,
                    i == cursor,
                    &row.name,
                    draw.theme,
                );
                if response.clicked() {
                    draw.out.push(Msg::PickerChoose(i));
                }
                if i != cursor
                    && response.hovered()
                    && let Some(tsumugi_core::picker::Picking::Layouts(list)) =
                        &draw.state.view.picker.open
                    && let Some(layout) = layouts::rows(list, &draw.state.view.hosts).get(i)
                {
                    response.on_hover_text(layouts::preview(layout));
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
    say(&crate::emoji::plain(&row.name), 13., ink);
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
