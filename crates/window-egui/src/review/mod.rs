//! A review keeps line addresses even when the display pairs removals and additions.
use crate::forms::parts;
use crate::theme::ScrollExt;
use crate::tokens::space;
use crate::{a11y, client::State, pane_router, part::Part, sidebar::Draw, syntax};
use eframe::egui::{self, ScrollArea, Ui};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::mpsc,
};
use tsumugi_core::{
    content::{Tab, WindowId},
    diff_view::{self, DiffMode, GuideLayout, Row, Way, aligned::Pane as Side},
    msg::Msg,
    review::{self, Go, Mode, Reading},
    viewers::{Diff, Review, ViewerAction as V},
};
use tsumugi_model::{
    repository::{Change, DiffKind, DiffLine, Listing, Rev, Spot},
    review::{self as notes, Freshness, Judged},
};
use tsumugi_protocol::{Answer, Ask, GitOp};
use tsumugi_window_shared::unsettled;

mod aligned;
mod cards;
mod code;
mod effects;
mod feedback;
pub(crate) use feedback::Feedback;
mod long;
mod pictures;
mod render;
mod ribbons;
mod sheet;
mod toolbar;
pub(crate) use effects::Actions;
#[cfg(test)]
mod tests;

use render::{FILE_H, FOLD_H, LINE_H, Look};

pub fn part() -> Box<dyn Part> {
    Box::<effects::Stage>::default()
}

#[derive(Default)]
pub struct Pane(HashMap<(WindowId, Tab), Page>);

#[derive(Default)]
struct Page {
    pane: review::Pane,
    prepared: Prepared,
    codes: code::Codes,
    comments: Vec<Judged>,
    written: Vec<notes::Written>,
    hide_notes: bool,
    threads: Vec<tsumugi_model::github::LineThread>,
    viewed_marks: Vec<notes::Viewed>,
    local_folded: BTreeSet<String>,
    local_expanded: BTreeSet<String>,
    toggled_sections: HashSet<usize>,
    searching: Option<String>,
    /// The two revisions being written to compare, and the host's answer.
    comparing: Option<String>,
    compared: Option<mpsc::Receiver<Answer>>,
    /// The file the cursor is in.
    here: Option<String>,
    /// How wide the lines were drawn.
    wide: Option<f32>,
    /// How far the lines are scrolled across.
    across: f32,
    sought: String,
    armed_discard: bool,
    pending: Vec<mpsc::Receiver<Answer>>,
    staging: Option<(mpsc::Receiver<Answer>, &'static str)>,
    sent: Option<(mpsc::Receiver<Answer>, review::Preview)>,
    started: bool,
    last: Option<usize>,
}

#[derive(Default)]
struct Prepared {
    source: Vec<DiffLine>,
    full: Vec<DiffLine>,
    unfolded_key: Vec<(String, usize)>,
    stamp: Option<(usize, u64)>,
    draft: Option<notes::GuideDraft>,
    collapsed: BTreeSet<String>,
    viewed_set: BTreeSet<String>,
    toggled_sections: HashSet<usize>,
    digests: HashMap<String, String>,
    stats: HashMap<String, (usize, usize)>,
    /// The files whose lines are code.
    coded: HashSet<String>,
    layout: GuideLayout,
    word_marks: Vec<Vec<(usize, usize)>>,
    /// The lines that took others' place or were replaced.
    changed: Vec<bool>,
    folds: HashMap<usize, u32>,
    numbers: Vec<notes::Numbers>,
    rows: Vec<Row>,
    addresses: Vec<usize>,
    files: Vec<(String, std::ops::Range<usize>)>,
    two_cols: bool,
    aligned_on: bool,
    /// The aligned arrangement of the lines, until something it measured changes.
    laid_out: Option<aligned::Cached>,
    prefix_y: Vec<f32>,
    /// Where each line breaks, when they are wrapped to `wrap` pixels.
    breaks: Vec<Vec<usize>>,
    wrap: Option<u32>,
    widest: f32,
    picture_heights: HashMap<usize, f32>,
    github: Vec<Judged>,
    all_comments: Vec<Judged>,
    standing: Vec<bool>,
    by: Vec<Option<String>>,
    kept: Vec<notes::Written>,
    ending_at: Vec<(usize, usize)>,
    outdated: Vec<usize>,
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

/// Cumulative y-offsets for each displayed row (excluding comment cards),
/// accounting for taller file headers and preceding unchanged-line fold bars.
fn build_prefix_y(
    lines: &[DiffLine],
    rows: &[Row],
    folds: &HashMap<usize, u32>,
    two: bool,
    breaks: &[Vec<usize>],
    pictures: &HashMap<usize, f32>,
) -> Vec<f32> {
    let whole;
    let rows = if two {
        rows
    } else {
        whole = (0..lines.len()).map(Row::Whole).collect::<Vec<_>>();
        &whole
    };
    let mut prefix = Vec::with_capacity(rows.len() + 1);
    let mut y = 0.;
    prefix.push(y);
    for &row in rows {
        let mut h = row_height(row, breaks);
        if let Row::Whole(i) = row {
            if folds.contains_key(&i) {
                h += FOLD_H;
            }
            if lines[i].kind == DiffKind::File {
                h = file_gap(i)
                    + FILE_H
                    + pictures.get(&i).copied().unwrap_or_default()
                    + if folds.contains_key(&i) { FOLD_H } else { 0. };
            }
        }
        y += h;
        prefix.push(y);
    }
    prefix
}

fn file_gap(index: usize) -> f32 {
    if index == 0 { 0. } else { space::BASE }
}

/// How tall a row of lines is with the rows its longest line breaks into.
fn row_height(row: Row, breaks: &[Vec<usize>]) -> f32 {
    let more = |i: usize| breaks.get(i).map_or(0, Vec::len);
    let more = match row {
        Row::Whole(i) => more(i),
        Row::Pair(a, b) => a.map_or(0, more).max(b.map_or(0, more)),
    };
    LINE_H * (1 + more) as f32
}

/// Binary search for the first slot `r in 0..=count` whose bottom reaches `top`.
fn first_visible(count: usize, top: f32, slot_bottom: impl Fn(usize) -> f32) -> usize {
    let mut lo = 0usize;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if slot_bottom(mid) < top {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

fn splice_unfolded(base: &[DiffLine], unfolded_whole: &[(String, Vec<DiffLine>)]) -> Vec<DiffLine> {
    if unfolded_whole.is_empty() {
        return base.to_vec();
    }
    let mut out = base.to_vec();
    for (path, whole) in unfolded_whole {
        let heading = |l: &DiffLine| l.kind == DiffKind::File;
        let Some(start) = out.iter().position(|l| heading(l) && &l.text == path) else {
            continue;
        };
        let end = out[start + 1..]
            .iter()
            .position(heading)
            .map_or(out.len(), |k| start + 1 + k);
        out.splice(start..end, whole.iter().cloned());
    }
    out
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

/// A line shown away from a review.
pub(crate) fn plain_line(ui: &mut Ui, mut of: DiffLine, theme: &crate::theme::Theme) {
    render::prepare_line(&mut of);
    let look = Look {
        lead: false,
        marked: false,
        noted: false,
        changed: false,
    };
    let width = ui.available_width();
    let breaks = long::wrapped(
        ui,
        std::iter::once((of.text.as_str(), true)),
        (width - render::GUTTER_ONE - space::LG).max(1.),
    );
    let size = egui::vec2(width, LINE_H * (1 + breaks[0].len()) as f32);
    let laid = render::Laid {
        breaks: &breaks[0],
        ..Default::default()
    };
    render::diff_line(
        ui,
        size,
        &of,
        Default::default(),
        Some(None),
        laid,
        look,
        theme,
    );
}

fn edit_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("review-comment", id))
}

fn search_id(id: WindowId) -> egui::Id {
    egui::Id::unique(("review-search", id))
}

fn rebuild_comment_index(cache: &mut Prepared, local_comments: &[Judged], rev: &Rev, two: bool) {
    cache.all_comments = local_comments
        .iter()
        .chain(&cache.github)
        .cloned()
        .collect();
    let lines = &cache.layout.lines;
    let reading = Reading::numbered(
        lines,
        "",
        rev,
        &cache.all_comments,
        cache.numbers.as_slice().into(),
    );
    let idx = reading.index();
    let count = if two { cache.rows.len() } else { lines.len() };
    let place = |i: usize| {
        if two {
            cache.addresses.get(i).copied().unwrap_or(count)
        } else {
            i
        }
    };
    cache.ending_at.clear();
    let mut id_to_idx: HashMap<(bool, u64), usize> =
        HashMap::with_capacity(cache.all_comments.len());
    for (k, c) in cache.all_comments.iter().enumerate() {
        id_to_idx.insert((c.comment.is_github(), c.comment.id), k);
    }
    if !cache.all_comments.is_empty() {
        for i in 0..lines.len() {
            for note in idx.ending_at(i) {
                if let Some(&k) = id_to_idx.get(&(note.comment.is_github(), note.comment.id)) {
                    cache.ending_at.push((place(i), k));
                }
            }
        }
    }
    cache.ending_at.sort_by_key(|&(row, k)| (row, k));
    cache.outdated.clear();
    for note in reading.outdated() {
        if note.freshness == Freshness::Outdated
            && let Some(&k) = id_to_idx.get(&(note.comment.is_github(), note.comment.id))
        {
            cache.outdated.push(k);
        }
    }
    cache.standing = idx.standing;
}

impl pane_router::Pane for Pane {
    fn editing(&self, ctx: &egui::Context) -> bool {
        self.0.keys().any(|(id, _)| {
            let fields = [edit_id(*id), search_id(*id), toolbar::field_id(*id)];
            ctx.memory(|m| fields.into_iter().any(|field| m.has_focus(field)))
        })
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
        let work = state.hosts.joined(environment, &state.readings);
        let read_at = |spot: &Spot| {
            let work = work.as_ref()?;
            work.details
                .repository(worktree, spot)?
                .listing
                .as_ref()
                .ok()
        };
        let base = match read_at(&Spot::Branch) {
            Some(Listing::Branch(b)) => b.comparison.merge_base.as_deref(),
            _ => None,
        };
        let files = match read_at(&Spot::Files(rev.clone())) {
            Some(Listing::Files(files)) => Some(files.as_slice()),
            _ => None,
        };
        let page = self.0.entry((id, tab.clone())).or_default();
        let drawn = page.wide.unwrap_or_else(|| ui.available_width());
        toolbar::Shown {
            two_columns: view.columns.two_at(f64::from(drawn)),
            id,
            environment,
            worktree,
            rev,
            view,
            base,
            files,
            opened: matches!(spot.as_ref(), Spot::Diff(..) | Spot::Lines(..)),
        }
        .show(ui, page, &mut actions, draw);
        actions.retain(|a| {
            let quits = *a == V::Close
                && matches!(page.pane.mode, Mode::Browsing)
                && page.searching.is_none();
            if quits {
                let quit = tsumugi_core::actions::Action::WindowQuit;
                draw.out.push(Msg::Window(quit));
            }
            !quits
        });
        let Some(work) = work else {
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
        let base_lines = match &read.listing {
            Ok(Listing::Diff(l)) => l,
            Err(e) => {
                ui.label(e);
                return true;
            }
            _ => return true,
        };
        let listed_changes: Option<&[Change]> = work
            .details
            .repository(worktree, &Spot::Files(rev.clone()))
            .and_then(|r| match &r.listing {
                Ok(Listing::Files(files)) => Some(files.as_slice()),
                _ => None,
            });
        let windows = &state.view.content.windows;
        self.0
            .retain(|(id, tab), _| windows.shows(*id) == Some(tab));
        let page = self.0.entry((id, tab.clone())).or_default();
        let mut written_changed = false;
        let mut comments_changed = false;
        let mut threads_changed = false;
        let mut viewed_changed = false;
        let reload = !page.started || actions.contains(&V::Reload);
        if reload {
            page.started = true;
            page.codes.again();
            if review::shows_written(rev) {
                page.pending.push(ask(
                    state,
                    environment,
                    Ask::Written {
                        worktree: worktree.clone(),
                    },
                ));
            }
            page.pending.push(ask(
                state,
                environment,
                Ask::Review {
                    worktree: worktree.clone(),
                },
            ));
            page.pending.push(ask(
                state,
                environment,
                Ask::Viewed {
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
            Ok(Answer::Written { files }) => {
                page.written = files;
                written_changed = true;
                false
            }
            Ok(Answer::Review { comments }) => {
                page.comments = comments;
                comments_changed = true;
                false
            }
            Ok(Answer::LineThreads { threads }) => {
                page.threads = threads;
                threads_changed = true;
                false
            }
            Ok(Answer::Viewed { marks }) => {
                page.viewed_marks = marks;
                viewed_changed = true;
                false
            }
            Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                draw.out.push(Msg::Notice(text));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            _ => false,
        });
        if let Some((rx, ok_word)) = page.staging.take() {
            match rx.try_recv() {
                Ok(Answer::Done) => page.pane.notice = Some(ok_word.into()),
                Ok(Answer::Failed { text } | Answer::Unconfirmed { text }) => {
                    page.pane.notice = Some(text);
                }
                Err(mpsc::TryRecvError::Empty) => page.staging = Some((rx, ok_word)),
                _ => page.pane.notice = Some("The work host did not answer".into()),
            }
        }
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

        // Collect unfolded whole-file listings so they can be spliced into the diff stream.
        let unfolded_paths = if guided || structural.is_some() {
            Vec::new()
        } else {
            state
                .view
                .content
                .diff_views
                .unfolded(environment, worktree)
        };
        let mut unfolded_whole: Vec<(String, Vec<DiffLine>)> = Vec::new();
        if let Some(files) = listed_changes {
            for path in &unfolded_paths {
                if let Some(ch) = files.iter().find(|f| &f.path == path)
                    && let Some(Ok(Listing::Diff(whole))) = work
                        .details
                        .repository(worktree, &Spot::Whole(rev.clone(), ch.clone()))
                        .map(|r| &r.listing)
                {
                    unfolded_whole.push((path.clone(), whole.clone()));
                }
            }
        }
        let unfolded_key: Vec<(String, usize)> = unfolded_whole
            .iter()
            .map(|(p, l)| (p.clone(), l.len()))
            .collect();

        let guide = state.view.ai.review_guide(environment, worktree, rev);
        let draft = guide.filter(|_| guided).map(|g| &g.guide.draft);
        let cache = &mut page.prepared;
        let stamp = (base_lines.as_ptr() as usize, work.seq.0);
        let source_changed = cache.stamp.is_none()
            || (cache.stamp != Some(stamp) && cache.source != *base_lines)
            || cache.unfolded_key != unfolded_key;
        cache.stamp = Some(stamp);
        if source_changed {
            cache.source.clone_from(base_lines);
            cache.unfolded_key = unfolded_key;
            cache.full = splice_unfolded(base_lines, &unfolded_whole);
            cache.digests = diff_view::file_digests(&cache.full);
            cache.stats = render::file_stats(&cache.full);
            let paths = cache.digests.keys().filter(|path| code::is(path));
            cache.coded = paths.cloned().collect();
            page.codes.keep(&cache.digests);
        }

        let seen = diff_view::viewed(&cache.digests, rev, &page.viewed_marks);
        let mut collapsed = BTreeSet::new();
        for p in &seen {
            if !page.local_expanded.contains(p) {
                collapsed.insert(p.clone());
            }
        }
        for p in &page.local_folded {
            collapsed.insert(p.clone());
        }

        let layout_changed = source_changed
            || viewed_changed
            || cache.draft.as_ref() != draft
            || cache.viewed_set != seen
            || cache.collapsed != collapsed
            || cache.toggled_sections != page.toggled_sections;

        // The lines stand beside the list, as wide as they last were.
        let room = page.wide.unwrap_or_else(|| ui.available_width());
        let two = view.columns.two_at(room as f64) && structural.is_none();
        // Difftastic's view is of one opened file; chosen there, it leaves the others alone.
        let lined = diff_view::DiffView {
            structural: false,
            ..view
        };
        let aligned = two && lined.uses_aligned(f64::from(room));
        // The rows that pair an old line with a new one, padded where one has none.
        let paired = two && !aligned;
        let two_changed = cache.two_cols != two || cache.aligned_on != aligned;

        if layout_changed {
            cache.draft = draft.cloned();
            cache.viewed_set = seen.clone();
            cache.collapsed = collapsed.clone();
            cache.toggled_sections = page.toggled_sections.clone();
            cache.layout = if let Some(d) = draft {
                GuideLayout::new(&cache.full, d, &seen, |sid| {
                    page.toggled_sections.contains(&sid)
                })
            } else {
                let folded_lines = if structural.is_some() || collapsed.is_empty() {
                    cache.full.clone()
                } else {
                    diff_view::fold_viewed(&cache.full, &collapsed)
                };
                GuideLayout {
                    lines: folded_lines,
                    ..Default::default()
                }
            };
            for line in &mut cache.layout.lines {
                render::prepare_line(line);
            }
            let shown = &cache.layout.lines;
            cache.rows = diff_view::rows(shown);
            cache.addresses = addresses(&cache.rows, shown.len());
            cache.numbers = notes::numbered(shown);
            cache.files = diff_view::parts(shown);
            cache.word_marks = if structural.is_some() {
                vec![Vec::new(); shown.len()]
            } else {
                diff_view::word_marks(shown)
            };
            cache.changed = diff_view::changed_lines(shown);
            cache.folds = if guided || structural.is_some() {
                HashMap::new()
            } else {
                diff_view::folds(shown).into_iter().collect()
            };
            if source_changed {
                page.pane.clear_selection();
                if let Spot::Diff(_, f) | Spot::Lines(_, f) = spot.as_ref()
                    && let Some((_, r)) = cache.files.iter().find(|(path, _)| *path == f.path)
                {
                    page.pane.place(r.start)
                }
                page.last = None;
            }
        }
        if layout_changed || two_changed {
            cache.two_cols = two;
            cache.aligned_on = aligned;
            cache.wrap = None;
            cache.prefix_y.clear();
            cache.laid_out = None;
        }
        if two_changed {
            // Another arrangement: the old scroll offset points elsewhere.
            page.last = None;
        }
        if layout_changed || threads_changed {
            cache.github = review::github_threads(&cache.layout.lines, "", rev, &page.threads);
        }
        if layout_changed || comments_changed || threads_changed || two_changed {
            rebuild_comment_index(cache, &page.comments, rev, paired);
        }

        let lines = &cache.layout.lines;
        let pane = &mut page.pane;
        let resume = state.view.resume.of(environment, worktree, rev);
        if guided {
            ui.horizontal_wrapped(|ui| {
                let gen_label = if guide.is_some() {
                    "Regenerate guide"
                } else {
                    "Generate guide"
                };
                let r = parts::compact(ui, draw.theme, gen_label, true);
                a11y::button(&r, gen_label);
                if r.clicked() {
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
                        && parts::compact(
                            ui,
                            draw.theme,
                            &format!("Continue · {}", pos.title),
                            true,
                        )
                        .clicked()
                    {
                        let (environment, worktree, rev) = fields();
                        draw.out.push(Msg::ContinueReview {
                            environment,
                            worktree,
                            rev,
                        })
                    }
                    if let Some(s) = r.since() {
                        if parts::compact(ui, draw.theme, "Reviewed up to here", true).clicked() {
                            let (environment, worktree, rev) = fields();
                            draw.out.push(Msg::ConfirmReviewPoint {
                                environment,
                                worktree,
                                rev,
                            })
                        }
                        if parts::compact(
                            ui,
                            draw.theme,
                            &format!("{} changed", s.files.len()),
                            true,
                        )
                        .clicked()
                        {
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
                                if parts::compact(ui, draw.theme, &f.path, true).clicked()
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

        let reading = Reading::numbered(
            lines,
            "",
            rev,
            &cache.all_comments,
            cache.numbers.as_slice().into(),
        );
        if layout_changed || written_changed {
            cache.by = reading
                .written_by(&page.written)
                .into_iter()
                .map(|by| by.map(str::to_owned))
                .collect();
            cache.kept = reading.written(&page.written);
        }
        let initial_cursor = pane.cursor(&reading);
        let current_path = if let Some(f) = structural {
            Some(f.path.as_str())
        } else if initial_cursor < lines.len() {
            let p = reading.path_at(initial_cursor);
            (!p.is_empty()).then_some(p)
        } else {
            None
        };
        let active_section = if guided {
            cache
                .layout
                .sections
                .iter()
                .find(|s| s.range.contains(&initial_cursor))
                .map(|s| s.id)
        } else {
            None
        };

        page.here = current_path.map(str::to_owned);
        let mut toggle_section: Option<usize> = None;
        if view.files || guided || view.uses_structural() {
            let panel_frame = egui::Frame::NONE
                .fill(draw.theme.var("--side"))
                .stroke((1., draw.theme.var("--divider")));
            // One width for the lists of all diffs, for as long as the window runs.
            let key = egui::Id::unique("review-list-width");
            let kept: Option<f32> = ui.data(|d| d.get_temp(key));
            let most = (ui.available_width() * 0.6).max(120.);
            let wide = kept.unwrap_or(260.).clamp(120., most);
            let panel = egui::Panel::left(("review-list", id))
                .exact_size(wide)
                .frame(panel_frame)
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .content_margin(egui::Margin {
                            right: space::LG as i8,
                            ..Default::default()
                        })
                        .show_scroll(ui, draw.theme, |ui| {
                            if let Some(d) = draft {
                                if !d.summary.is_empty() {
                                    ui.add_space(6.);
                                    egui::Frame::NONE
                                        .inner_margin(egui::Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            crate::details::markdown(ui, &d.summary, draw);
                                        });
                                }
                                if let Some((sid, folded)) = render::guide_list(
                                    ui,
                                    &cache.layout.sections,
                                    active_section,
                                    draw,
                                ) {
                                    if folded {
                                        toggle_section = Some(sid);
                                    }
                                    if let Some(s) =
                                        cache.layout.sections.iter().find(|s| s.id == sid)
                                    {
                                        pane.place(s.range.start);
                                    }
                                    if let Some(position) =
                                        tsumugi_core::review_resume::section_position(d, sid)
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
                            } else if let Some(picked) = render::file_list(
                                ui,
                                listed_changes,
                                &cache.files,
                                &cache.stats,
                                &seen,
                                current_path,
                                draw,
                            ) {
                                if view.uses_structural() {
                                    if let Some(ch) = listed_changes
                                        .and_then(|fs| fs.iter().find(|f| f.path == picked))
                                    {
                                        draw.out.push(Msg::OpenDiff {
                                            environment: environment.clone(),
                                            worktree: worktree.clone(),
                                            spot: Spot::Diff(rev.clone(), ch.clone()),
                                            neovim: false,
                                            line: None,
                                        });
                                    }
                                } else if let Some((_, r)) =
                                    cache.files.iter().find(|(p, _)| *p == picked)
                                {
                                    pane.place(r.start);
                                    if let Some(position) = draft.and_then(|d| {
                                        tsumugi_core::review_resume::path_position(d, &picked)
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
                        });
                });
            let rect = panel.response.rect;
            let edge = rect
                .with_min_x(rect.right() - 3.)
                .with_max_x(rect.right() + 3.);
            let edge = ui
                .interact(edge, ui.scope_id().with("list-edge"), egui::Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if let Some(at) = edge.interact_pointer_pos().filter(|_| edge.dragged()) {
                ui.data_mut(|d| d.insert_temp(key, at.x - rect.left()));
            }
        }
        if let Some(sid) = toggle_section {
            if !page.toggled_sections.remove(&sid) {
                page.toggled_sections.insert(sid);
            }
            ui.ctx().request_repaint();
        }

        let mut toggle_viewed_path: Option<String> = None;
        let mut unfold_path: Option<String> = None;

        let tree = tsumugi_core::tree::listed(Some(work.work()));
        let destinations: Vec<_> = tree
            .worktrees()
            .filter(|w| w.worktree.path == *worktree)
            .flat_map(|w| w.sessions.iter())
            .collect();
        let mut send = false;
        for a in actions {
            if a != V::Diff(Diff::Discard) {
                page.armed_discard = false;
            }
            match (&pane.mode, a) {
                (Mode::Writing { .. }, _) => (),
                (Mode::Previewing(_), V::Close) => pane.cancel(),
                (Mode::Previewing(_), V::ScrollDown | V::ScrollHalfDown) => {
                    pane.choose(1, destinations.len())
                }
                (Mode::Previewing(_), V::ScrollUp | V::ScrollHalfUp) => {
                    pane.choose(-1, destinations.len())
                }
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
                (_, V::Close) if page.searching.is_some() => {
                    page.searching = None;
                }
                (_, V::ScrollDown) => pane.go(&reading, Go::By(1)),
                (_, V::ScrollUp) => pane.go(&reading, Go::By(-1)),
                (_, V::ScrollHalfDown) => pane.go(&reading, Go::By(12)),
                (_, V::ScrollHalfUp) => pane.go(&reading, Go::By(-12)),
                (_, V::ScrollTop) => pane.go(&reading, Go::Top),
                (_, V::ScrollBottom) => pane.go(&reading, Go::Bottom),
                (_, V::Diff(Diff::Hunk(w))) => pane.go(&reading, Go::Hunk(w)),
                (_, V::Diff(Diff::File(w))) => pane.go(&reading, Go::File(w)),
                (_, V::Diff(Diff::Note(w))) => pane.go(&reading, Go::Note(w)),
                (_, V::Diff(Diff::Search)) => {
                    page.searching = Some(page.sought.clone());
                }
                (_, V::Diff(Diff::Found(way))) => {
                    let here = pane.cursor(&reading).min(lines.len().saturating_sub(1));
                    match diff_view::find(lines, here, &page.sought, way) {
                        Some(at) => pane.place(at),
                        None if page.sought.is_empty() => {
                            pane.notice = Some("Search with /".into());
                        }
                        None => {
                            pane.notice = Some(format!("Not found: {}", page.sought));
                        }
                    }
                }
                (_, V::Diff(Diff::Viewed)) if structural.is_none() => {
                    let at = pane.cursor(&reading);
                    if at < lines.len() {
                        let p = reading.path_at(at);
                        if !p.is_empty() {
                            toggle_viewed_path = Some(p.to_owned());
                        }
                    }
                }
                (_, V::Diff(Diff::Unfold)) if structural.is_none() => {
                    if guided {
                        pane.notice = Some("Switch to Files to unfold the whole file".into());
                    } else {
                        let at = pane.cursor(&reading);
                        if at < lines.len() {
                            let p = reading.path_at(at);
                            if !p.is_empty() {
                                unfold_path = Some(p.to_owned());
                            }
                        }
                    }
                }
                (_, V::Diff(Diff::Neovim)) => {
                    let at = pane.cursor(&reading);
                    let path = if at < lines.len() {
                        let p = reading.path_at(at);
                        (!p.is_empty()).then(|| p.to_owned())
                    } else {
                        structural.map(|f| f.path.clone())
                    };
                    let line = if at < lines.len() {
                        let (src, off) = if guided && at < cache.layout.indices.len() {
                            (&cache.full, cache.layout.indices[at])
                        } else {
                            (lines, at)
                        };
                        diff_view::new_line_at(src, off)
                    } else {
                        None
                    };
                    if let Some(p) = path {
                        let change = listed_changes
                            .and_then(|fs| fs.iter().find(|f| f.path == p).cloned())
                            .unwrap_or(Change {
                                status: "M".into(),
                                path: p,
                                from: None,
                            });
                        draw.out.push(Msg::OpenDiff {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            spot: Spot::Diff(rev.clone(), change),
                            neovim: true,
                            line,
                        });
                    }
                }
                (_, V::Diff(d @ (Diff::Stage | Diff::Unstage | Diff::Discard)))
                    if structural.is_none() =>
                {
                    if *rev != Rev::WorkingCopy {
                        pane.notice = Some("Stage from what is not committed: t shows it".into());
                    } else if pane.cursor(&reading) >= lines.len() {
                        pane.notice = Some("Choose lines of the diff".into());
                    } else if d == Diff::Discard && !page.armed_discard {
                        page.armed_discard = true;
                        pane.notice = Some(
                            "Press X again to discard these lines from the worktree; it cannot be undone"
                                .into(),
                        );
                    } else {
                        page.armed_discard = false;
                        let (first, last) = pane.span(&reading);
                        let reverse = d != Diff::Stage;
                        let patch_fn = if guided {
                            diff_view::patch_guided
                        } else {
                            diff_view::patch
                        };
                        match patch_fn(lines, first, last, reverse) {
                            Ok(patch) => {
                                let ok_word = match d {
                                    Diff::Stage => "Staged",
                                    Diff::Unstage => "Unstaged",
                                    _ => "Discarded",
                                };
                                let rx = ask(
                                    state,
                                    environment,
                                    Ask::Git {
                                        worktree: worktree.clone(),
                                        op: GitOp::Apply {
                                            patch,
                                            index: d != Diff::Discard,
                                            reverse,
                                        },
                                    },
                                );
                                page.staging = Some((rx, ok_word));
                            }
                            Err(why) => pane.notice = Some(why.words().into()),
                        }
                    }
                }
                (_, V::Review(r)) if structural.is_none() => match r {
                    Review::Comment => pane.comment(&reading),
                    Review::Edit => pane.edit(&reading),
                    Review::Select => pane.select(&reading),
                    Review::Delete => changes.extend(pane.delete(&reading)),
                    Review::Resolve => changes.extend(pane.resolve(&reading)),
                    Review::Take => {
                        if let Some(c) = pane.take(&reading) {
                            changes.push(c);
                            pane.notice = Some("Taken into your review".into());
                        }
                    }
                    Review::Send => pane.preview(&page.comments),
                    Review::Draft => (),
                },
                _ => (),
            }
        }

        // Inline search bar for the diff.
        if let Some(mut query) = page.searching.take() {
            let mut keep = true;
            let mut jump_way: Option<Way> = None;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Find:")
                        .size(12.)
                        .color(draw.theme.var("--text-2")),
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut query)
                        .id(search_id(id))
                        .hint_text("Search diff…")
                        .desired_width(220.),
                );
                a11y::field(&edit, "Search diff");
                // Asked first: taking the focus back hides that Enter gave it up.
                let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !edit.has_focus() {
                    edit.request_focus();
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    keep = false;
                } else if entered {
                    jump_way = Some(if ui.input(|i| i.modifiers.shift) {
                        Way::Prev
                    } else {
                        Way::Next
                    });
                }
                let prev_r = parts::compact(ui, draw.theme, "Prev", true);
                a11y::button(&prev_r, "Previous match");
                if prev_r.clicked() {
                    jump_way = Some(Way::Prev);
                }
                let next_r = parts::compact(ui, draw.theme, "Next", true);
                a11y::button(&next_r, "Next match");
                if next_r.clicked() {
                    jump_way = Some(Way::Next);
                }
                let close_r = parts::compact(ui, draw.theme, "Close", true);
                a11y::button(&close_r, "Close search");
                if close_r.clicked() {
                    keep = false;
                }
            });
            if let Some(way) = jump_way {
                page.sought = query.clone();
                let here = pane.cursor(&reading).min(lines.len().saturating_sub(1));
                match diff_view::find(lines, here, &page.sought, way) {
                    Some(at) => pane.place(at),
                    None if !page.sought.is_empty() => {
                        pane.notice = Some(format!("Not found: {}", page.sought));
                    }
                    None => {}
                }
            }
            if keep {
                page.searching = Some(query);
            }
        }

        if toolbar::foot(
            ui,
            id,
            pane.notice.as_deref(),
            &cache.all_comments,
            !cache.kept.is_empty(),
            &mut page.hide_notes,
            draw,
        ) {
            ui.ctx()
                .copy_text(notes::exported(&worktree.to_string_lossy(), &cache.kept));
            pane.notice = Some("Copied the lines agents wrote".into());
        }
        let mut cancel = false;
        match &mut pane.mode {
            Mode::Writing { .. } => (),
            Mode::Previewing(preview) => {
                ScrollArea::vertical()
                    .max_height(ui.ctx().content_rect().height() * 0.5)
                    .auto_shrink([false, true])
                    .content_margin(egui::Margin::symmetric(space::LG as i8, space::BASE as i8))
                    .show_scroll(ui, draw.theme, |ui| {
                        ui.label(&preview.text);
                    });
                let foot = egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(space::LG as i8, space::BASE as i8));
                foot.show(ui, |ui| {
                    if let Some(error) = &preview.error {
                        ui.label(egui::RichText::new(error).color(draw.theme.var("--fail")));
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (i, s) in destinations.iter().enumerate() {
                            if parts::option(ui, draw.theme, preview.choice == i, &s.name).clicked()
                            {
                                preview.choice = i
                            }
                        }
                        send |= parts::button(
                            ui,
                            draw.theme,
                            parts::Weight::Primary,
                            "Send review",
                            !preview.busy,
                        );
                        cancel = parts::button(
                            ui,
                            draw.theme,
                            parts::Weight::Plain,
                            "Cancel",
                            !preview.busy,
                        );
                    });
                });
                if send && !cancel && !preview.busy {
                    if let Some(s) = destinations
                        .get(preview.choice)
                        .filter(|s| !s.state.takes_every_key())
                    {
                        let to = Tab::Session(environment.clone(), s.id.clone());
                        let written = unsettled::context(&to, &preview.text, &[]);
                        let request = Ask::SubmitPrompt {
                            session: s.id.clone(),
                            agent: s.agent,
                            text: preview.text.clone(),
                            images: vec![],
                            wait: None,
                        };
                        let (tx, rx) = mpsc::channel();
                        let answer = state.ask_prompt(environment, request, written);
                        state.background(async move {
                            let _ = tx.send(answer.await);
                            Vec::new()
                        });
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
        let count = if paired {
            cache.rows.len()
        } else {
            lines.len()
        };
        let target = if paired {
            cache.addresses.get(cursor).copied()
        } else {
            Some(cursor)
        };
        ui.spacing_mut().item_spacing.y = 0.;
        let width = ui.available_width();
        if page.wide != Some(width) {
            page.wide = Some(width);
            ui.ctx().request_repaint();
        }
        let half = (width * 0.5).floor();
        let room = if aligned {
            aligned::panes(width).0 - render::GUTTER_ONE
        } else if two {
            half - render::GUTTER_ONE
        } else {
            width - render::GUTTER_BOTH
        };
        let room = (room - space::LG).max(1.);
        let wrap = view.wrap.then_some(room as u32);
        let pictures = pictures::for_tab(ui, id, tab);
        let mut pictures = pictures.lock().unwrap();
        if source_changed || reload {
            pictures.clear();
        }
        let images = listed_changes
            .unwrap_or_default()
            .iter()
            .filter(|f| diff_view::is_picture(f))
            .map(|f| (f.path.as_str(), f))
            .collect::<HashMap<_, _>>();
        let hidden = if guided { &seen } else { &collapsed };
        let mut heights = HashMap::new();
        if !images.is_empty() {
            for (path, range) in &cache.files {
                if images.contains_key(path.as_str()) && !hidden.contains(path) {
                    let h = pictures
                        .get_mut(path)
                        .map_or(LINE_H, |pair| pair.height(ui, width, view.pictures));
                    heights.insert(range.start, h);
                }
            }
        }
        let resized = heights != cache.picture_heights;
        cache.picture_heights = heights;
        let rewrap = cache.prefix_y.is_empty() || cache.wrap != wrap;
        if rewrap {
            let texts = || lines.iter().filter(|l| l.kind != DiffKind::File);
            cache.wrap = wrap;
            cache.breaks = match wrap {
                Some(room) => {
                    let texts = lines
                        .iter()
                        .map(|l| (l.text.as_str(), l.kind != DiffKind::File));
                    long::wrapped(ui, texts, room as f32)
                }
                None => Vec::new(),
            };
            cache.widest = match wrap {
                Some(_) => 0.,
                None => long::widest(ui, texts().map(|l| l.text.as_str())),
            };
        }
        if rewrap || resized {
            cache.laid_out = None;
            cache.prefix_y = build_prefix_y(
                lines,
                &cache.rows,
                &cache.folds,
                paired,
                &cache.breaks,
                &cache.picture_heights,
            );
        }
        let across = page.across;
        let stream = ui.available_rect_before_wrap();
        let focus = state.focus_for(tsumugi_core::content::Area::Console, Some(id));
        let place = |i: usize| match paired {
            true => cache.addresses.get(i).copied().unwrap_or(count),
            false => i,
        };

        // Where the card under a row stands, and how wide that is.
        let stands = |row: usize| {
            let pane = if aligned && row < lines.len() {
                aligned::side_of(lines, row)
            } else {
                Side::Banner
            };
            let (left, right) = aligned::panes(width);
            let wide = match pane {
                Side::Left => left,
                Side::Right => right,
                Side::Banner => width,
            };
            (pane, wide)
        };

        // Build cards only for existing comments (O(comments), never O(lines)).
        let mut cards: Vec<cards::Card<'_>> = Vec::with_capacity(
            cache.ending_at.len()
                + cache.outdated.len()
                + usize::from(matches!(pane.mode, Mode::Writing { .. })),
        );
        for &(row, k) in &cache.ending_at {
            if let Some(note) = cache.all_comments.get(k)
                && !(page.hide_notes && note.comment.is_note())
            {
                cards.push(cards::Card::of(
                    ui,
                    note,
                    row,
                    false,
                    stands(row),
                    draw.theme,
                ));
            }
        }
        for (at, &k) in cache.outdated.iter().enumerate() {
            if let Some(note) = cache.all_comments.get(k) {
                let on = cursor == lines.len() + at;
                cards.push(cards::Card::of(
                    ui,
                    note,
                    count,
                    on,
                    stands(count),
                    draw.theme,
                ));
            }
        }
        if let Mode::Writing { .. } = pane.mode {
            let row = place(span.1).min(count);
            cards.push(cards::Card::writing(row, stands(row).0));
        }
        cards.sort_by_key(|card| card.row);
        if aligned {
            aligned::sync(
                &mut cache.laid_out,
                lines,
                &cache.folds,
                &cache.breaks,
                &cache.picture_heights,
                &cards,
            );
        }
        let laid_out = cache.laid_out.as_ref().filter(|_| aligned);

        let mut card_prefix = Vec::with_capacity(cards.len() + 1);
        card_prefix.push(0.0f32);
        for card in &cards {
            card_prefix.push(card_prefix.last().copied().unwrap_or(0.) + card.height);
        }
        let total_cards_h = card_prefix.last().copied().unwrap_or(0.);
        let row_top = |r: usize| -> f32 {
            let base = cache
                .prefix_y
                .get(r)
                .copied()
                .unwrap_or_else(|| cache.prefix_y.last().copied().unwrap_or(0.));
            let before = cards.partition_point(|c| c.row < r);
            base + card_prefix[before]
        };
        let total_h = cache.prefix_y.last().copied().unwrap_or(0.) + total_cards_h;
        let slot_bottom = |r: usize| -> f32 { if r < count { row_top(r + 1) } else { total_h } };

        // The lines stop at their ends: egui would let them past and spring
        // them back.
        ui.spacing_mut().scroll.kinetic.rubber_band = false;
        let mut area = ScrollArea::vertical().auto_shrink([false, false]);
        if page.last != Some(cursor) {
            let tall = ui.available_height();
            let (y, content) = match laid_out {
                Some(cached) => (
                    aligned::scroll_to(&cached.layout, cursor, lines.len(), &cards, tall),
                    aligned::content_height(&cached.layout, lines.len(), &cards),
                ),
                None => (row_top(target.unwrap_or(count).min(count)), total_h),
            };
            // An offset past the end is drawn as it is, and sprung back from.
            let offset = (y - diff_view::aligned::reference_y(tall))
                .min(content - tall)
                .max(0.);
            area = area.vertical_scroll_offset(offset);
        }
        page.last = Some(cursor);

        page.codes.receive();
        let colours = structural.is_none() && syntax::enabled();
        let palette = syntax::palette(draw.theme);
        let sheet = sheet::Sheet {
            reading: &reading,
            lines,
            numbers: &cache.numbers,
            breaks: &cache.breaks,
            marks: &cache.word_marks,
            by: &cache.by,
            standing: &cache.standing,
            changed: if two { &cache.changed } else { &[] },
            stats: &cache.stats,
            pictured: &cache.picture_heights,
            images: &images,
            seen: &seen,
            collapsed: &collapsed,
            codes: &page.codes,
            palette: &palette,
            coded: colours.then_some(&cache.coded),
            focus,
            cursor,
            span,
            across,
            view,
            state,
            environment,
            worktree,
            rev,
        };
        let mut pressed = sheet::Pressed::default();
        let mut said = cards::Said::default();
        area.show_scroll_viewport(ui, draw.theme, |ui, viewport| {
            if let Some(cached) = laid_out {
                let mut out = aligned::Out {
                    mode: &mut pane.mode,
                    edit: edit_id(id),
                    draw: &mut *draw,
                    gallery: &mut pictures,
                    pressed: &mut pressed,
                    said: &mut said,
                };
                aligned::show(
                    ui,
                    viewport,
                    width,
                    &cached.layout,
                    &sheet,
                    &cards,
                    &mut out,
                );
                return;
            }
            ui.set_height(total_h.max(1.));
            let origin = ui.min_rect().min;
            let first = first_visible(count, viewport.top(), slot_bottom);
            for at in first..=count {
                let y = row_top(at);
                if y > viewport.bottom() {
                    break;
                }
                let mut row_h = 0.;
                if at < count {
                    let row = if paired {
                        cache.rows[at]
                    } else {
                        Row::Whole(at)
                    };
                    let mut line_y = y;
                    if let Row::Whole(i) = row
                        && let Some(&hidden) = cache.folds.get(&i)
                    {
                        let rect = egui::Rect::from_min_size(
                            origin + egui::vec2(0., line_y),
                            egui::vec2(width, FOLD_H),
                        );
                        sheet.fold_bar(ui, rect, hidden, i, draw.theme, &mut pressed);
                        line_y += FOLD_H;
                        row_h += FOLD_H;
                    }
                    match row {
                        Row::Whole(i) if lines[i].kind == DiffKind::File => {
                            let gap = file_gap(i);
                            line_y += gap;
                            row_h += gap;
                            let from = origin + egui::vec2(0., line_y);
                            sheet.file(ui, from, width, i, draw, &mut pictures, &mut pressed);
                            row_h += FILE_H;
                            row_h += cache.picture_heights.get(&i).copied().unwrap_or_default();
                        }
                        Row::Whole(i) => {
                            let h = row_height(row, &cache.breaks);
                            let size = egui::vec2(width, h);
                            let rect =
                                egui::Rect::from_min_size(origin + egui::vec2(0., line_y), size);
                            let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            sheet.line(
                                &mut row_ui,
                                size,
                                i,
                                None,
                                sheet.laid(i),
                                draw.theme,
                                &mut pressed,
                            );
                            row_h += h;
                        }
                        Row::Pair(a, b) => {
                            let h = row_height(row, &cache.breaks);
                            let right_w = (width - half).max(0.);
                            for (line, x, wide, old) in
                                [(a, 0., half, true), (b, half, right_w, false)]
                            {
                                let size = egui::vec2(wide, h);
                                let rect =
                                    egui::Rect::from_min_size(origin + egui::vec2(x, line_y), size);
                                let mut side = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                                let Some(i) = line else {
                                    render::empty_cell(&mut side, size, draw.theme);
                                    continue;
                                };
                                let number = cache.numbers[i];
                                let number = if old { number.old } else { number.new };
                                sheet.line(
                                    &mut side,
                                    size,
                                    i,
                                    Some(number),
                                    sheet.laid(i),
                                    draw.theme,
                                    &mut pressed,
                                );
                            }
                            ui.painter().vline(
                                (origin.x + half).round(),
                                (origin.y + line_y)..=(origin.y + line_y + h),
                                (1., draw.theme.var("--line")),
                            );
                            row_h += h;
                        }
                    }
                }
                let mut card_y = y + row_h;
                let start_card = cards.partition_point(|c| c.row < at);
                for card in &cards[start_card..] {
                    if card.row != at {
                        break;
                    }
                    let from = origin + egui::vec2(0., card_y);
                    let rect = egui::Rect::from_min_size(from, egui::vec2(width, card.height));
                    sheet::card(
                        ui,
                        card,
                        rect,
                        &mut pane.mode,
                        edit_id(id),
                        draw.theme,
                        &mut said,
                    );
                    card_y += card.height;
                }
            }
        });
        for path in &pressed.code {
            let digest = cache.digests.get(path).map_or("", String::as_str);
            let from = code::From {
                ctx: ui.ctx(),
                state,
                environment,
                worktree,
                rev,
                changes: listed_changes.unwrap_or_default(),
            };
            page.codes.want(path, digest, &from);
        }
        let toggle_fold_path = pressed.fold;
        toggle_viewed_path = pressed.viewed.or(toggle_viewed_path);
        unfold_path = pressed.unfold.or(unfold_path);
        let clicked = pressed.line;

        page.across = long::across(ui, stream, across, cache.widest - room, draw.theme);
        if let Some(path) = toggle_fold_path {
            if seen.contains(&path) {
                if !page.local_expanded.remove(&path) {
                    page.local_expanded.insert(path);
                }
            } else if !page.local_folded.remove(&path) {
                page.local_folded.insert(path);
            }
            ui.ctx().request_repaint();
        }
        if let Some(path) = toggle_viewed_path {
            let is_viewed = seen.contains(&path);
            page.local_expanded.remove(&path);
            page.local_folded.remove(&path);
            let digest = cache.digests.get(&path).cloned().unwrap_or_default();
            let mark = notes::Viewed {
                rev: rev.clone(),
                path,
                digest,
            };
            page.pending.push(ask(
                state,
                environment,
                Ask::MarkViewed {
                    worktree: worktree.clone(),
                    mark,
                    viewed: !is_viewed,
                },
            ));
        }
        if let Some(path) = unfold_path {
            draw.out.push(Msg::DiffUnfold {
                environment: environment.clone(),
                worktree: worktree.clone(),
                path,
            });
        }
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
