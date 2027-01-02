//! What an ended session was, did and said.
use crate::theme::ScrollExt;
use crate::{emoji::plain, sidebar::Draw, theme};
use eframe::egui::{self, Color32, Label, RichText, Ui};
use tsumugi_core::{
    ended::{AiSummary, EndedSheet, Read, issue},
    msg::Msg,
    tone,
};
use tsumugi_model::{
    Speaker,
    ended::{EndedSession, Resumable},
    time::{ago, now_ms},
};

pub fn show(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let state = draw.state;
    let Some(sheet) = &state.view.overlays.ended else {
        return;
    };
    let title = match sheet.told() {
        Some(session) => plain(&session.name),
        None => format!("Session {}", sheet.code),
    };
    let room = ctx.content_rect().size();
    let modal = crate::forms::parts::modal(draw.theme, "ended")
        .frame(
            crate::forms::parts::modal_frame(draw.theme)
                .inner_margin(egui::Margin::symmetric(0, 16)),
        )
        .show(ctx, |ui| {
            ui.set_width((room.x - 80.).min(820.) + 32.);
            super::sheets::inset(ui, |ui| {
                ui.label(RichText::new(&title).font(theme::bold(16.)));
                ui.separator();
            });
            state
                .moved
                .area((room.y - 240.).max(120.))
                .auto_shrink([false, true])
                .content_margin(egui::Margin::symmetric(16, 0))
                .show_scroll(ui, draw.theme, |ui| {
                    state.moved.go(ui);
                    match &sheet.read {
                        Read::Asked => {
                            ui.weak("Reading what is kept of it…");
                        }
                        Read::Failed(why) => {
                            ui.colored_label(ui.visuals().error_fg_color, why);
                            if crate::forms::parts::compact(ui, draw.theme, "Try again", true)
                                .clicked()
                            {
                                draw.out.push(Msg::EndedRetry);
                            }
                        }
                        Read::Told(session) => {
                            written(ui, &sheet.ai, draw);
                            told(ui, session, draw);
                        }
                    }
                });
            if let Some(session) = sheet.told() {
                super::sheets::inset(ui, |ui| {
                    ui.separator();
                    actions(ui, sheet, session, draw);
                });
            }
        });
    crate::a11y::dialog(&modal.response, &title);
    if modal.should_close() {
        draw.out.push(Msg::EndedClose);
    }
}

fn actions(ui: &mut Ui, sheet: &EndedSheet, session: &EndedSession, draw: &mut Draw<'_>) {
    if let Resumable::Refused { why } = &session.resume {
        ui.colored_label(draw.theme.quiet, format!("Cannot be resumed. {why}"));
    }
    ui.horizontal(|ui| {
        if sheet.can_resume()
            && crate::forms::parts::compact(ui, draw.theme, "Resume", true).clicked()
        {
            draw.out.push(Msg::EndedResume);
        }
        if sheet.can_summarize() && !matches!(sheet.ai, AiSummary::Written(_)) {
            let writing = sheet.ai == AiSummary::Writing;
            let does = if writing {
                "Summarizing…"
            } else {
                "Summarize with AI"
            };
            if crate::forms::parts::compact(ui, draw.theme, does, !writing).clicked() {
                draw.out.push(Msg::EndedSummarize);
            }
        }
        if let Some(issue) = issue(sheet, &draw.state.view.hosts) {
            let open = crate::forms::parts::compact(
                ui,
                draw.theme,
                &format!("Open issue #{}", issue.number),
                true,
            );
            if open.on_hover_text(&issue.title).clicked() {
                draw.out.push(Msg::EndedIssue);
            }
        }
        if crate::forms::parts::compact(ui, draw.theme, "Close", true).clicked() {
            draw.out.push(Msg::EndedClose);
        }
    });
}

fn part(ui: &mut Ui, name: &str, ink: Color32) {
    ui.add_space(10.);
    ui.label(RichText::new(name).font(theme::bold(13.)).color(ink));
}

/// What a model wrote of the session, above its record.
fn written(ui: &mut Ui, ai: &AiSummary, draw: &Draw<'_>) {
    if *ai == AiSummary::None {
        return;
    }
    part(ui, "AI summary", draw.theme.accent);
    match ai {
        AiSummary::None => {}
        AiSummary::Writing => {
            ui.weak("Summarizing what it did…");
        }
        AiSummary::Written(text) => {
            ui.label(plain(text));
        }
        AiSummary::Failed(why) => {
            let ink = ui.visuals().error_fg_color;
            ui.colored_label(ink, format!("Could not summarize it. {why}"));
        }
    }
}

fn told(ui: &mut Ui, session: &EndedSession, draw: &Draw<'_>) {
    let quiet = draw.theme.quiet;
    ui.horizontal_wrapped(|ui| {
        let end = session.end;
        ui.colored_label(draw.theme.tone(tone::end(end)), end.word());
        ui.colored_label(quiet, format!("{} · {}", session.code, session.line()));
    });
    if let Some(report) = &session.report {
        part(ui, "Report", quiet);
        ui.label(plain(&report.summary));
        for file in &report.files {
            ui.label(RichText::new(format!("• {file}")).monospace().color(quiet));
        }
    }
    let when = |at: u64| ago(now_ms().saturating_sub(at));
    ui.add_space(10.);
    egui::Grid::new("ended-facts")
        .spacing([18., 4.])
        .show(ui, |ui| {
            let mut fact = |name: &str, said: String| {
                ui.colored_label(quiet, name);
                ui.label(said);
                ui.end_row();
            };
            fact("Directory", session.cwd.display().to_string());
            fact("Started", when(session.started_ms));
            if let Some(at) = session.ended_ms {
                fact("Ended", when(at));
            }
        });
    let steps = session.steps();
    if !steps.is_empty() {
        part(ui, "Timeline", quiet);
    }
    for step in steps {
        ui.horizontal(|ui| {
            ui.add_space(16. * step.depth as f32);
            let ink = draw.theme.tone(tone::task_status(step.status));
            ui.colored_label(ink, step.symbol.to_string());
            ui.add(Label::new(plain(&step.title)).wrap());
        });
    }
    if let Some(tail) = &session.exit_tail {
        part(ui, "Last on its screen", quiet);
        ui.monospace(tail);
    }
    if let Some(preview) = &session.preview {
        part(ui, "Conversation", quiet);
        let mut turn = |who: &str, text: &str| {
            ui.colored_label(draw.theme.accent, who);
            ui.label(plain(text));
        };
        if !preview.first.is_empty() {
            turn("First prompt", &preview.first);
        }
        for said in &preview.recent {
            let who = match said.speaker {
                Speaker::User => "You",
                Speaker::Agent => "Agent",
            };
            turn(who, &said.text);
        }
    }
}
