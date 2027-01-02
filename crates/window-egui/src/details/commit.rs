use super::{log, panels, rows};
use crate::{
    a11y,
    chrome::menu,
    forms::parts::{self, Weight},
    sidebar::Draw,
    theme,
    tokens::{height, radius, space},
};
use eframe::egui::{self, FontId, Frame, Margin, Rect, RichText, Sense, Ui, vec2};
use tsumugi_core::{
    details::{self as d, Key},
    host::Work,
    icons::Icon,
    msg::Msg,
    tree,
};
use tsumugi_model::repository::{Commit, Rev, Revision, Spot};

#[derive(Default)]
pub(super) struct Expansion {
    target: Option<String>,
    open: bool,
}

impl Expansion {
    pub(super) fn for_target(&mut self, target: Option<&str>) -> &mut bool {
        if self.target.as_deref() != target {
            self.target = target.map(str::to_owned);
            self.open = false;
        }
        &mut self.open
    }
}

pub(super) fn message_preview(message: &str) -> (&str, bool) {
    match message.match_indices('\n').nth(5) {
        Some((end, _)) => (&message[..end], true),
        None => (message, false),
    }
}

pub(super) fn back(ui: &mut Ui, draw: &mut Draw<'_>, spot: Option<Spot>) {
    Frame::NONE
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let response = parts::pictured(ui, draw, Weight::Plain, Icon::ChevronLeft, "Back");
                a11y::button(&response, "Back");
                if response.clicked() {
                    draw.out.push(Msg::DetailsBack);
                }
                if let Some(Spot::Diff(_, file)) = spot {
                    let ink = draw.theme.var("--text-2");
                    let text = theme::line(
                        ui.painter(),
                        &file.path,
                        FontId::monospace(12.),
                        ink,
                        ui.available_width(),
                    );
                    let (rect, r) = ui.allocate_exact_size(text.size(), Sense::hover());
                    ui.painter().galley(rect.min, text, ink);
                    r.on_hover_text(file.path);
                }
            });
        });
    panels::divider(ui, draw.theme, 0.);
}

pub(super) fn show(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    work: Option<Work<'_>>,
    c: &Commit,
    revision: Option<&Revision>,
    expanded: &mut bool,
) {
    let theme = draw.theme;
    Frame::NONE
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::SM;
            let (subject, color) = if c.subject.is_empty() {
                ("(no description)", "--text-3")
            } else {
                (c.subject.as_str(), "--text")
            };
            ui.add(
                egui::Label::new(
                    RichText::new(subject)
                        .font(theme::bold(14.))
                        .line_height(Some(20.))
                        .color(theme.var(color)),
                )
                .wrap(),
            );
            log::chips(ui, theme, c);
        });
    let mut copy = false;
    rows::fact_row(ui, draw, "Commit", |ui| {
        let background = ui.painter().add(egui::Shape::Noop);
        let ink = theme.var("--run");
        let r = ui
            .add(
                egui::Label::new(
                    RichText::new(&c.short)
                        .font(FontId::monospace(12.))
                        .line_height(Some(height::FACT))
                        .color(ink),
                )
                .sense(Sense::click())
                .selectable(false),
            )
            .on_hover_text(format!("Click to copy {}", c.id));
        a11y::button(&r, "Copy SHA");
        if r.hovered() {
            ui.painter().set(
                background,
                egui::Shape::rect_filled(
                    r.rect.expand2(vec2(3., 0.)),
                    radius::SM,
                    theme.var("--raised"),
                ),
            );
            ui.painter()
                .hline(r.rect.x_range(), r.rect.bottom() - 3., (1., ink));
        }
        copy = r.clicked();
    });
    if copy {
        draw.out.push(Msg::DetailsKey(Key::LogCopyHash));
    }
    if let Some(r) = revision.filter(|r| !r.author.is_empty()) {
        rows::fact(ui, draw, "Author", &r.author);
    }
    rows::fact(ui, draw, "Date", &c.when);
    if c.parents.len() > 1 {
        let parents = c
            .parents
            .iter()
            .map(|id| id.get(..c.short.len()).unwrap_or(id))
            .collect::<Vec<_>>()
            .join(", ");
        rows::fact_row(ui, draw, "Parents", |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(parents)
                        .font(FontId::monospace(12.))
                        .line_height(Some(height::FACT))
                        .color(theme.var("--text-2")),
                )
                .wrap(),
            );
        });
    }
    if let Some(body) = revision.and_then(|r| panels::summed_up(&r.description).1) {
        ui.add_space(space::SM);
        Frame::NONE
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (preview, cut) = message_preview(body);
                let text = RichText::new(if *expanded { body } else { preview })
                    .size(12.5)
                    .line_height(Some(19.))
                    .color(theme.var("--text-2"));
                ui.add(egui::Label::new(text).wrap().selectable(true));
                if cut {
                    panels::toggle(ui, draw, expanded, "Show full message");
                }
            });
    }
    Frame::NONE
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::MD, space::MD);
                let details = &draw.state.view.details;
                let Some(path) = &details.shown.worktree else {
                    return;
                };
                if parts::compact_with_weight(ui, theme, Weight::Primary, "Open diff", true)
                    .clicked()
                {
                    draw.out.push(Msg::OpenDiff {
                        environment: details.shown.environment.clone(),
                        worktree: path.clone(),
                        spot: Spot::Files(Rev::Commit(c.id.clone())),
                        neovim: false,
                        line: None,
                    });
                }
                let snapshot = work.as_deref();
                let remote = tree::listed(snapshot)
                    .worktrees()
                    .find(|w| &w.worktree.path == path)
                    .and_then(|w| tree::github(snapshot, &w.worktree.repo))
                    .is_some_and(|r| !r.slug.is_empty());
                for (label, key) in [
                    ("Explain", Key::LogExplain),
                    ("GitHub", Key::LogOpenRemote),
                    ("Copy SHA", Key::LogCopyHash),
                ] {
                    if key == Key::LogOpenRemote && !remote {
                        continue;
                    }
                    if parts::compact(ui, theme, label, true).clicked() {
                        draw.out.push(Msg::DetailsKey(key));
                    }
                }
                more(ui, draw, c, work);
            });
        });
}

fn more(ui: &mut Ui, draw: &mut Draw<'_>, c: &Commit, work: Option<Work<'_>>) {
    let theme = draw.theme;
    let (rect, r) = ui.allocate_exact_size(egui::Vec2::splat(height::COMPACT), Sense::click());
    let r = r.on_hover_text("More");
    a11y::button(&r, "More");
    ui.painter().rect(
        rect,
        radius::MD,
        theme.var(if r.hovered() { "--select" } else { "--raised" }),
        (1., theme.var("--line")),
        egui::StrokeKind::Inside,
    );
    draw.pictures.icon(
        ui,
        Icon::Dots,
        Rect::from_center_size(rect.center(), vec2(16., 16.)),
        theme.var("--text"),
    );
    let frame = Frame::NONE
        .inner_margin(4)
        .fill(theme.var("--raised"))
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(radius::LG);
    egui::Popup::from_toggle_button_response(&r)
        .id(r.id.with(&c.id))
        .frame(frame)
        .width(208.)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let operation = d::branch(&draw.state.view.details, work).and_then(|b| b.operation);
            for (label, key, verb) in [
                ("New branch from commit", Key::LogBranch, None),
                ("New worktree at commit", Key::LogWorktree, None),
                ("Cherry-pick", Key::LogCherryPick, Some("cherry-pick")),
                ("Revert", Key::LogRevert, Some("revert")),
            ] {
                if key == Key::LogCherryPick {
                    panels::divider(ui, theme, 0.);
                }
                let reason = verb.and_then(|v| d::refusal(v, c, operation));
                let (_, rect) = ui.allocate_space(vec2(ui.available_width(), height::COMPACT));
                let r = menu::row(ui, theme, rect, label, false, reason.is_none());
                let mut ink = theme.var(if key == Key::LogRevert {
                    "--fail"
                } else {
                    "--text"
                });
                if reason.is_some() {
                    ink = ink.gamma_multiply(0.55);
                }
                ui.painter().text(
                    rect.left_center() + vec2(8., 0.),
                    egui::Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(13.),
                    ink,
                );
                if let Some(why) = reason {
                    r.on_hover_text(why);
                } else if r.clicked() {
                    draw.out.push(Msg::DetailsKey(key));
                    ui.close();
                }
            }
        });
}
