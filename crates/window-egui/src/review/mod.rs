//! A review keeps line addresses even when the display pairs removals and additions.
use crate::{client::State, pane_router, part::Part, sidebar::Draw};
use eframe::egui::{self, ScrollArea, Ui};
use std::{collections::HashMap, sync::mpsc};
use tsumugi_core::{
    content::{Tab, WindowId},
    diff_view::{self, Choice, DiffMode, GuideLayout, Row},
    msg::Msg,
    review::{self, Go, Mode, Reading},
    viewers::{Diff, Review, ViewerAction as V},
};
use tsumugi_model::{
    repository::{DiffKind, DiffLine, Listing, Rev, Spot},
    review::{self as notes, Judged},
};
use tsumugi_protocol::{Answer, Ask};
mod cards;
mod effects;
pub(crate) use effects::Actions;
#[cfg(test)]
mod tests;
pub fn part() -> Box<dyn Part> {
    Box::<effects::Stage>::default()
}

#[derive(Default)]
pub struct Pane(HashMap<(WindowId, Tab), Page>);
#[derive(Default)]
struct Page {
    pane: review::Pane,
    prepared: Prepared,
    comments: Vec<Judged>,
    threads: Vec<tsumugi_model::github::LineThread>,
    pending: Vec<mpsc::Receiver<Answer>>,
    sent: Option<(mpsc::Receiver<Answer>, review::Preview)>,
    started: bool,
    last: Option<usize>,
}
#[derive(Default)]
struct Prepared {
    source: Vec<DiffLine>,
    stamp: Option<(usize, u64)>,
    draft: Option<notes::GuideDraft>,
    layout: GuideLayout,
    numbers: Vec<notes::Numbers>,
    rows: Vec<Row>,
    addresses: Vec<usize>,
    files: Vec<(String, std::ops::Range<usize>)>,
    github: Vec<Judged>,
}
fn addresses(rows: &[Row], n: usize) -> Vec<usize> {
    let mut result = vec![0; n];
    for (at, row) in rows.iter().enumerate() {
        match *row {
            Row::Whole(i) => result[i] = at,
            Row::Pair(a, b) => {
                for i in a.into_iter().chain(b) {
                    result[i] = at
                }
            }
        }
    }
    result
}
fn plain(s: &str) -> String {
    let mut t = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for x in chars.by_ref() {
                if x == 'm' {
                    break;
                }
            }
        } else {
            t.push(c)
        }
    }
    t
}
fn ask(
    state: &State,
    environment: &tsumugi_model::EnvironmentId,
    request: Ask,
) -> mpsc::Receiver<Answer> {
    let (tx, rx) = mpsc::channel();
    state.ask_in(environment, request, move |answer| {
        let _ = tx.send(answer);
        Vec::new()
    });
    rx
}
/// How a line stands in the review.
struct Look {
    lead: bool,
    marked: bool,
    noted: bool,
}

/// One line of the diff: its numbers, then its text over the colour of its
/// kind, from the left and cut where the room ends.
fn line(
    ui: &mut Ui,
    size: egui::Vec2,
    of: &DiffLine,
    number: notes::Numbers,
    look: Look,
    theme: &crate::theme::Theme,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let text = plain(&of.text);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, look.lead, &text));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let ink = theme.var(match of.kind {
        DiffKind::Added => "--done",
        DiffKind::Removed => "--fail",
        DiffKind::File => "--text",
        DiffKind::Hunk => "--coord",
        _ => "--text-2",
    });
    let ground = match of.kind {
        DiffKind::Added | DiffKind::Removed => ink.gamma_multiply(0.08),
        DiffKind::File => theme.var("--raised"),
        _ => egui::Color32::TRANSPARENT,
    };
    painter.rect_filled(rect, 0., ground);
    if look.marked {
        painter.rect_filled(rect, 0., theme.accent.gamma_multiply(0.18));
    } else if look.lead || r.hovered() {
        painter.rect_filled(rect, 0., theme.var("--select"));
    }
    if look.lead || look.noted {
        let edge = if look.lead {
            theme.accent
        } else {
            theme.var("--wait")
        };
        painter.rect_filled(rect.with_max_x(rect.left() + 3.), 0., edge);
    }
    let y = rect.center().y;
    let mono = egui::FontId::monospace(12.);
    let mut x = rect.left() + 12.;
    if !matches!(of.kind, DiffKind::File) {
        for n in [number.old, number.new] {
            x += 32.;
            if let Some(n) = n {
                let at = egui::pos2(x, y);
                let quiet = theme.var("--text-3");
                painter.text(at, egui::Align2::RIGHT_CENTER, n, mono.clone(), quiet);
            }
        }
        x += 10.;
    }
    let font = if of.kind == DiffKind::File {
        crate::theme::bold(13.)
    } else {
        mono
    };
    let text = text.replace('\t', "    ");
    painter.text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, text, font, ink);
    r
}

/// A line shown away from a review.
pub(crate) fn plain_line(ui: &mut Ui, of: &DiffLine, theme: &crate::theme::Theme) {
    let look = Look {
        lead: false,
        marked: false,
        noted: false,
    };
    let size = egui::vec2(ui.available_width(), 18.);
    line(ui, size, of, Default::default(), look, theme);
}

fn edit_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("review-comment", id))
}
impl pane_router::Pane for Pane {
    fn editing(&self, ctx: &egui::Context) -> bool {
        self.0
            .keys()
            .any(|(id, _)| ctx.memory(|m| m.has_focus(edit_id(*id))))
    }
    fn show(&mut self, ui: &mut Ui, id: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool {
        let Tab::Diff {
            environment,
            worktree,
            spot,
        } = tab
        else {
            return false;
        };
        let state = draw.state;
        if !state.reaches(environment) {
            ui.label("This host is unavailable");
            return true;
        }
        let rev = match spot.as_ref() {
            Spot::Files(r)
            | Spot::Diff(r, _)
            | Spot::Lines(r, _)
            | Spot::Stream(r)
            | Spot::Whole(r, _) => r,
            _ => &Rev::WorkingCopy,
        };
        let view = state.view.content.diff_views.of(environment, worktree);
        let guided = view.mode == DiffMode::Guide;
        let fields = || (environment.clone(), worktree.clone(), rev.clone());
        let mut actions = Actions::take(ui, id, tab);
        ui.horizontal_wrapped(|ui| {
            for (title, choice, on) in [
                ("Files", Choice::Files, view.files),
                ("Guide", Choice::Mode, guided),
                ("Structural", Choice::Structural, view.uses_structural()),
                (
                    "Columns",
                    Choice::Columns,
                    view.columns.two_at(ui.available_width() as f64),
                ),
            ] {
                if ui.selectable_label(on, title).clicked() {
                    actions.push(V::Diff(Diff::Choose(if title == "Files" && guided {
                        Choice::Mode
                    } else {
                        choice
                    })))
                }
            }
            if !view.uses_structural() {
                for (title, action) in [
                    ("Comment", Review::Comment),
                    ("Review & send", Review::Send),
                ] {
                    if ui.button(title).clicked() {
                        actions.push(V::Review(action))
                    }
                }
            }
        });
        actions.retain(|a| match a {
            V::Diff(Diff::Choose(choice)) => {
                draw.out.push(Msg::DiffView {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    choice: *choice,
                });
                false
            }
            V::Close
                if !self
                    .0
                    .get(&(id, tab.clone()))
                    .is_some_and(|p| !matches!(p.pane.mode, Mode::Browsing)) =>
            {
                draw.out
                    .push(Msg::Window(tsumugi_core::actions::Action::WindowQuit));
                false
            }
            _ => true,
        });
        let Some(work) = state.hosts.joined(environment, &state.readings) else {
            ui.spinner();
            return true;
        };
        let structural = match spot.as_ref() {
            Spot::Diff(_, f) | Spot::Lines(_, f) if view.uses_structural() => Some(f),
            _ => None,
        };
        let source = structural.map_or_else(
            || Spot::Stream(rev.clone()),
            |f| Spot::Diff(rev.clone(), f.clone()),
        );
        let Some(read) = work.details.repository(worktree, &source) else {
            ui.spinner();
            return true;
        };
        let lines = match &read.listing {
            Ok(Listing::Diff(l)) => l,
            Err(e) => {
                ui.label(e);
                return true;
            }
            _ => return true,
        };
        let windows = &state.view.content.windows;
        self.0
            .retain(|(id, tab), _| windows.shows(*id) == Some(tab));
        let page = self.0.entry((id, tab.clone())).or_default();
        let mut threads_changed = false;
        if !page.started || actions.contains(&V::Reload) {
            page.started = true;
            page.pending.push(ask(
                state,
                environment,
                Ask::Review {
                    worktree: worktree.clone(),
                },
            ));
            if matches!(rev, Rev::Branch(_) | Rev::Base(_)) {
                page.pending.push(ask(
                    state,
                    environment,
                    Ask::LineThreads {
                        worktree: worktree.clone(),
                    },
                ))
            }
            let (environment, worktree, rev) = fields();
            draw.out.push(Msg::ReadReviewGuide {
                environment,
                worktree,
                rev,
            });
        }
        let mut changes = vec![];
        page.pending.retain(|rx| match rx.try_recv() {
            Ok(Answer::Review { comments }) => {
                page.comments = comments;
                false
            }
            Ok(Answer::LineThreads { threads }) => {
                page.threads = threads;
                threads_changed = true;
                false
            }
            Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                draw.out.push(Msg::Notice(text));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            _ => false,
        });
        if let Some((rx, preview)) = page.sent.take() {
            match rx.try_recv() {
                Ok(Answer::Done) => {
                    changes.push(notes::Change::Sent {
                        ids: preview.sent_ids(&page.comments),
                    });
                    page.pane.cancel();
                    page.pane.notice = Some("Review sent".into())
                }
                Err(mpsc::TryRecvError::Empty) => page.sent = Some((rx, preview)),
                Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                    page.pane.sending(false, Some(text))
                }
                _ => page
                    .pane
                    .sending(false, Some("The host did not confirm delivery".into())),
            }
        }
        let guide = state.view.ai.review_guide(environment, worktree, rev);
        let draft = guide.filter(|_| guided).map(|g| &g.guide.draft);
        let cache = &mut page.prepared;
        let stamp = (lines.as_ptr() as usize, work.seq.0);
        let changed = cache.stamp.is_none()
            || (cache.stamp != Some(stamp) && cache.source != *lines)
            || cache.draft.as_ref() != draft;
        cache.stamp = Some(stamp);
        if changed {
            cache.source.clone_from(lines);
            cache.draft = draft.cloned();
            cache.layout = if let Some(d) = draft {
                GuideLayout::new(lines, d, &Default::default(), |_| false)
            } else {
                GuideLayout {
                    lines: lines.clone(),
                    ..Default::default()
                }
            };
            let shown = &cache.layout.lines;
            cache.rows = diff_view::rows(shown);
            cache.addresses = addresses(&cache.rows, shown.len());
            cache.numbers = notes::numbered(shown);
            cache.files = diff_view::parts(shown);
            page.pane.clear_selection();
            if let Spot::Diff(_, f) | Spot::Lines(_, f) = spot.as_ref()
                && let Some((_, r)) = cache.files.iter().find(|(path, _)| *path == f.path)
            {
                page.pane.place(r.start)
            }
            page.last = None;
        }
        let lines = &cache.layout.lines;
        if changed || threads_changed {
            cache.github = review::github_threads(lines, "", rev, &page.threads)
        }
        let pane = &mut page.pane;
        let resume = state.view.resume.of(environment, worktree, rev);
        if guided {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if guide.is_some() {
                        "Regenerate guide"
                    } else {
                        "Generate guide"
                    })
                    .clicked()
                {
                    let (environment, worktree, rev) = fields();
                    draw.out.push(Msg::GenerateReviewGuide {
                        environment,
                        worktree,
                        rev,
                    })
                }
                if let Some(g) = state.view.ai.review_guide_view(environment, worktree, rev) {
                    if g.loading || g.generating {
                        ui.spinner();
                    }
                    if let Some(e) = &g.error {
                        ui.label(e);
                    }
                }
                if let Some(r) = resume {
                    if let Some(pos) = r.offer()
                        && ui.button(format!("Continue · {}", pos.title)).clicked()
                    {
                        let (environment, worktree, rev) = fields();
                        draw.out.push(Msg::ContinueReview {
                            environment,
                            worktree,
                            rev,
                        })
                    }
                    if let Some(s) = r.since() {
                        if ui.button("Reviewed up to here").clicked() {
                            let (environment, worktree, rev) = fields();
                            draw.out.push(Msg::ConfirmReviewPoint {
                                environment,
                                worktree,
                                rev,
                            })
                        }
                        if ui.button(format!("{} changed", s.files.len())).clicked() {
                            let (environment, worktree, rev) = fields();
                            draw.out.push(Msg::ShowReviewChanges {
                                environment,
                                worktree,
                                rev,
                                open: !r.changes_open(),
                            })
                        }
                        if r.changes_open() {
                            for f in &s.files {
                                if ui.button(&f.path).clicked()
                                    && let Some((_, range)) =
                                        cache.files.iter().find(|(p, _)| p == &f.path)
                                {
                                    pane.place(range.start)
                                }
                            }
                        }
                    }
                    if let Some(n) = r.notice() {
                        ui.label(n);
                    }
                    if let Some(pos) = r.jump()
                        && let Some(section) = cache
                            .layout
                            .sections
                            .iter()
                            .find(|s| s.id == pos.section as usize)
                    {
                        let at = cache
                            .files
                            .iter()
                            .find(|(p, r)| {
                                Some(p) == pos.path.as_ref() && section.range.contains(&r.start)
                            })
                            .map_or(section.range.start, |(_, r)| r.start);
                        pane.place(at);
                        let (environment, worktree, rev) = fields();
                        draw.out.push(Msg::ReviewJumped {
                            environment,
                            worktree,
                            rev,
                        });
                    }
                }
            });
        }
        if view.files || guided || view.uses_structural() {
            egui::Panel::left(("review-list", id))
                .default_size(225.)
                .show(ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        if let Some(d) = draft {
                            crate::details::markdown(ui, &d.summary, draw);
                            for s in &cache.layout.sections {
                                if ui.button(&s.title).clicked() {
                                    pane.place(s.range.start);
                                    if let Some(position) =
                                        tsumugi_core::review_resume::section_position(d, s.id)
                                    {
                                        let (environment, worktree, rev) = fields();
                                        draw.out.push(Msg::MoveReviewPosition {
                                            environment,
                                            worktree,
                                            rev,
                                            position,
                                        })
                                    }
                                }
                                ui.weak(&s.explanation);
                            }
                        }
                        if view.uses_structural() {
                            if let Some(Ok(Listing::Files(files))) = work
                                .details
                                .repository(worktree, &Spot::Files(rev.clone()))
                                .map(|r| &r.listing)
                            {
                                for f in files {
                                    if ui
                                        .selectable_label(structural == Some(f), &f.path)
                                        .clicked()
                                    {
                                        draw.out.push(Msg::OpenDiff {
                                            environment: environment.clone(),
                                            worktree: worktree.clone(),
                                            spot: Spot::Diff(rev.clone(), f.clone()),
                                            neovim: false,
                                            line: None,
                                        })
                                    }
                                }
                            }
                        } else {
                            for (path, r) in &cache.files {
                                if ui.button(path).clicked() {
                                    pane.place(r.start);
                                    if let Some(position) = draft.and_then(|d| {
                                        tsumugi_core::review_resume::path_position(d, path)
                                    }) {
                                        let (environment, worktree, rev) = fields();
                                        draw.out.push(Msg::MoveReviewPosition {
                                            environment,
                                            worktree,
                                            rev,
                                            position,
                                        })
                                    }
                                }
                            }
                        }
                    });
                });
        }
        let comments: Vec<_> = page.comments.iter().chain(&cache.github).cloned().collect();
        let reading = Reading::numbered(lines, "", rev, &comments, cache.numbers.as_slice().into());
        let tree = tsumugi_core::tree::listed(Some(work.work()));
        let destinations: Vec<_> = tree
            .worktrees()
            .filter(|w| w.worktree.path == *worktree)
            .flat_map(|w| w.sessions.iter())
            .collect();
        let mut send = false;
        for a in actions {
            match (&pane.mode, a) {
                (Mode::Writing { .. }, _) => (),
                (Mode::Previewing(_), V::Close) => pane.cancel(),
                (Mode::Previewing(_), V::ScrollDown) => pane.choose(1, destinations.len()),
                (Mode::Previewing(_), V::ScrollUp) => pane.choose(-1, destinations.len()),
                (Mode::Previewing(_), V::Review(Review::Send)) => send = true,
                (_, V::Review(Review::Draft)) => {
                    let prompt = notes::prompt(&page.comments);
                    if !prompt.is_empty() {
                        draw.out.push(Msg::DraftWritten {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            prompt,
                        });
                        pane.cancel()
                    }
                }
                (Mode::Previewing(_), _) => (),
                (_, V::ScrollDown) => pane.go(&reading, Go::By(1)),
                (_, V::ScrollUp) => pane.go(&reading, Go::By(-1)),
                (_, V::ScrollHalfDown) => pane.go(&reading, Go::By(12)),
                (_, V::ScrollHalfUp) => pane.go(&reading, Go::By(-12)),
                (_, V::ScrollTop) => pane.go(&reading, Go::Top),
                (_, V::ScrollBottom) => pane.go(&reading, Go::Bottom),
                (_, V::Diff(Diff::Hunk(w))) => pane.go(&reading, Go::Hunk(w)),
                (_, V::Diff(Diff::File(w))) => pane.go(&reading, Go::File(w)),
                (_, V::Diff(Diff::Note(w))) => pane.go(&reading, Go::Note(w)),
                (_, V::Review(r)) if structural.is_none() => match r {
                    Review::Comment => pane.comment(&reading),
                    Review::Edit => pane.edit(&reading),
                    Review::Select => pane.select(&reading),
                    Review::Delete => changes.extend(pane.delete(&reading)),
                    Review::Resolve => changes.extend(pane.resolve(&reading)),
                    Review::Take => changes.extend(pane.take(&reading)),
                    Review::Send => pane.preview(&page.comments),
                    Review::Draft => (),
                },
                _ => (),
            }
        }
        if let Some(n) = &pane.notice {
            ui.label(n);
        }
        let mut cancel = false;
        match &mut pane.mode {
            Mode::Writing { .. } => (),
            Mode::Previewing(preview) => {
                ScrollArea::vertical().max_height(145.).show(ui, |ui| {
                    ui.label(&preview.text);
                });
                if let Some(error) = &preview.error {
                    ui.label(error);
                }
                ui.horizontal_wrapped(|ui| {
                    for (i, s) in destinations.iter().enumerate() {
                        if ui.selectable_label(preview.choice == i, &s.name).clicked() {
                            preview.choice = i
                        }
                    }
                    send |= ui
                        .add_enabled(!preview.busy, egui::Button::new("Send review"))
                        .clicked();
                    cancel = ui
                        .add_enabled(!preview.busy, egui::Button::new("Cancel"))
                        .clicked();
                });
                if send && !cancel && !preview.busy {
                    if let Some(s) = destinations
                        .get(preview.choice)
                        .filter(|s| !s.state.takes_every_key())
                    {
                        let rx = ask(
                            state,
                            environment,
                            Ask::SubmitPrompt {
                                session: s.id.clone(),
                                agent: s.agent,
                                text: preview.text.clone(),
                                images: vec![],
                                wait: None,
                            },
                        );
                        page.sent = Some((rx, preview.clone()));
                        preview.busy = true;
                    } else {
                        preview.error = Some("Choose a session that is ready for input".into());
                    }
                }
            }
            Mode::Browsing => (),
        }
        if cancel {
            pane.cancel()
        }
        let cursor = pane.cursor(&reading);
        let span = pane.span(&reading);
        let two = view.columns.two_at(ui.available_width() as f64) && structural.is_none();
        let count = if two { cache.rows.len() } else { lines.len() };
        let target = if two {
            cache.addresses.get(cursor).copied()
        } else {
            Some(cursor)
        };
        let height = 20.;
        ui.spacing_mut().item_spacing.y = 0.;
        let width = ui.available_width();
        // What stands between the rows: the comments under the lines they end
        // at, those whose lines are gone after the last, and the box one is
        // written in.
        let place = |i: usize| match two {
            true => cache.addresses.get(i).copied().unwrap_or(count),
            false => i,
        };
        let mut cards: Vec<cards::Card<'_>> = Vec::new();
        if !comments.is_empty() {
            let ending = reading.index();
            for i in 0..lines.len() {
                for note in ending.ending_at(i) {
                    cards.push(cards::Card::of(
                        ui,
                        note,
                        place(i),
                        false,
                        width,
                        draw.theme,
                    ));
                }
            }
            for (at, note) in reading.outdated().into_iter().enumerate() {
                let on = cursor == lines.len() + at;
                cards.push(cards::Card::of(ui, note, count, on, width, draw.theme));
            }
        }
        if let Mode::Writing { .. } = pane.mode {
            cards.push(cards::Card::writing(place(span.1).min(count)));
        }
        cards.sort_by_key(|card| card.row);
        let top = |row: usize| {
            let above = cards.iter().take_while(|c| c.row < row);
            row as f32 * height + above.map(|c| c.height).sum::<f32>()
        };
        let mut area = ScrollArea::vertical().auto_shrink([false, false]);
        if page.last != Some(cursor) {
            let at = target.unwrap_or(count);
            let offset = (top(at) - ui.available_height() * 0.35).max(0.);
            area = area.vertical_scroll_offset(offset);
        }
        page.last = Some(cursor);
        let mut clicked = None;
        let mut said = cards::Said::default();
        area.show_viewport(ui, |ui, seen| {
            ui.set_height(top(count + 1) - height);
            let origin = ui.min_rect().min;
            let mut above = 0.;
            let mut next = cards.iter().peekable();
            for at in 0..=count {
                let y = at as f32 * height + above;
                if at < count && y + height >= seen.top() && y <= seen.bottom() {
                    let row = if two { cache.rows[at] } else { Row::Whole(at) };
                    let mut cell = |i: Option<usize>, x: f32, width: f32| {
                        let Some(i) = i else { return };
                        let look = Look {
                            lead: i == cursor,
                            marked: span.0 != span.1 && (span.0..=span.1).contains(&i),
                            noted: !reading.standing_on(i).is_empty(),
                        };
                        let size = egui::vec2(width, height);
                        let rect = egui::Rect::from_min_size(origin + egui::vec2(x, y), size);
                        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                        let r = line(&mut ui, size, &lines[i], cache.numbers[i], look, draw.theme);
                        if r.clicked() {
                            clicked = Some(i)
                        }
                    };
                    let half = (width * 0.5).floor();
                    match row {
                        Row::Whole(i) => cell(Some(i), 0., width),
                        Row::Pair(a, b) => {
                            cell(a, 0., half);
                            cell(b, half, half)
                        }
                    }
                }
                while let Some(card) = next.next_if(|c| c.row == at) {
                    let below = if at < count { height } else { 0. };
                    let from = origin + egui::vec2(0., at as f32 * height + above + below);
                    above += card.height;
                    let rect = egui::Rect::from_min_size(from, egui::vec2(width, card.height));
                    if ui.clip_rect().intersects(rect) || card.note.is_none() {
                        card.show(ui, rect, &mut pane.mode, edit_id(id), draw.theme, &mut said);
                    }
                }
            }
        });
        if said.cancel {
            pane.cancel()
        } else if said.save {
            changes.extend(pane.finish(rev))
        }
        for change in changes {
            page.pending.push(ask(
                state,
                environment,
                Ask::ChangeReview {
                    worktree: worktree.clone(),
                    change: Box::new(change),
                },
            ))
        }
        if let Some(i) = clicked {
            pane.place(i);
            draw.out.push(Msg::WindowFocus(id));
            ui.ctx().request_repaint()
        }
        true
    }
}
