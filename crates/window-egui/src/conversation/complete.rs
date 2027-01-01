use eframe::egui::{self, Key, Modifiers, Ui};
use tsumugi_core::{complete, tree};
use tsumugi_model::Agent;

pub fn token(text: &str) -> Option<(&str, &str)> {
    let at = text.trim_end_matches(|c: char| !c.is_whitespace()).len();
    let (before, word) = text.split_at(at);
    (word.strip_prefix('#').is_some_and(|q| !q.contains('#'))
        || word.starts_with('@')
        || before.is_empty() && word.starts_with(['/', '$']))
    .then_some((before, word))
}
#[derive(Default)]
pub struct Menu {
    query: String,
    revision: u64,
    words: Vec<String>,
    titles: Vec<String>,
    at: usize,
}
impl Menu {
    pub fn refresh(
        &mut self,
        text: &str,
        state: &tsumugi_core::state::ViewState,
        place: &tree::Place,
        agent: Agent,
        revision: u64,
    ) {
        if self.query == text && self.revision == revision {
            return;
        }
        self.revision = revision;
        if self.query != text {
            self.at = 0;
            text.clone_into(&mut self.query);
        }
        self.words.clear();
        self.titles.clear();
        let work = state.hosts.work(&place.environment);
        let Some((_, word)) = token(text) else { return };
        if let Some(needle) = word.strip_prefix('#') {
            let term = needle.to_lowercase();
            (self.words, self.titles) = complete::issues(state)
                .into_iter()
                .filter(|(number, title)| {
                    number.starts_with(word) || title.to_lowercase().contains(&term)
                })
                .take(8)
                .unzip();
        } else if let Some(needle) = word.strip_prefix('@') {
            let files = work
                .and_then(|w| w.place.of(&place.worktree))
                .map(|p| p.files.as_slice())
                .unwrap_or_default();
            self.words = complete::candidates(
                tree::listed(work),
                tree::listed_projects(work),
                Some(place),
                files,
            )
            .into_iter()
            .filter(|c| c.word.starts_with(needle))
            .take(8)
            .map(|c| format!("@{}", c.word))
            .collect();
        } else if let Some(read) = work.and_then(|w| w.prompt.commands.as_ref())
            && read.agent == agent
            && read.dir == place.worktree
        {
            self.words = read
                .commands
                .iter()
                .map(|c| {
                    if c.name.starts_with('$') {
                        c.name.clone()
                    } else {
                        format!("/{}", c.name)
                    }
                })
                .filter(|w| w.starts_with(word))
                .take(8)
                .collect();
        }
        self.at = self.at.min(self.words.len().saturating_sub(1));
    }
    fn pick(&mut self, text: &mut String) {
        if let Some((before, _)) = token(text)
            && let Some(word) = self.words.get(self.at)
        {
            *text = format!("{before}{word} ");
        }
        self.words.clear();
    }
    pub fn show(
        &mut self,
        ui: &Ui,
        text: &mut String,
        id: egui::Id,
        theme: &crate::theme::Theme,
        smooth: bool,
    ) {
        let n = self.words.len();
        if n == 0 {
            return;
        }
        let mut pick = ui.ctx().input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.at = (self.at + 1) % n
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.at = (self.at + n - 1) % n
            }
            i.consume_key(Modifiers::NONE, Key::Tab)
        });
        egui::Area::new(id.with("suggestions"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(ui.min_rect().left_top())
            .show(ui.ctx(), |ui| {
                popup(theme).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let _selection = crate::motion::Selection::new(
                        ui,
                        "completion",
                        id.with(&self.query),
                        smooth,
                    );
                    let title = |i| self.titles.get(i).map_or("", String::as_str);
                    let words = self.words.iter().enumerate();
                    let rows: Vec<_> = words
                        .map(|(i, word)| (word.as_str(), title(i), i == self.at))
                        .collect();
                    if let Some(i) = suggestions(ui, theme, &rows) {
                        self.at = i;
                        pick = true;
                    }
                });
            });
        if pick {
            self.pick(text);
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }
}

pub(super) fn popup(theme: &crate::theme::Theme) -> egui::Frame {
    egui::Frame::NONE
        .fill(theme.var("--raised"))
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(10)
}

pub(super) fn option(ui: &mut Ui, theme: &crate::theme::Theme, name: &str, on: bool) -> bool {
    let (rect, r) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), egui::Sense::click());
    crate::a11y::toggle(&r, on, name);
    if on || r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 6, theme.var("--select"));
    }
    let ink = theme.var("--text");
    let label = crate::theme::line(
        ui.painter(),
        name,
        egui::FontId::proportional(13.),
        ink,
        (rect.width() - 16.).max(1.),
    );
    ui.painter().galley(
        rect.left_center() + egui::vec2(8., -label.size().y / 2.),
        label,
        ink,
    );
    r.clicked()
}

/// Each word with what it is, in two columns, and whether it is the one
/// chosen: which was clicked.
pub(super) fn suggestions(
    ui: &mut Ui,
    theme: &crate::theme::Theme,
    rows: &[(&str, &str, bool)],
) -> Option<usize> {
    const DETAIL: f32 = 420.;
    let ink = theme.var("--text");
    let quiet = theme.var("--text-3");
    let drawn: Vec<_> = rows
        .iter()
        .map(|(word, detail, _)| {
            let painter = ui.painter();
            let word = (*word).to_owned();
            let name = painter.layout_no_wrap(word, egui::FontId::monospace(13.), ink);
            let mut note = egui::text::LayoutJob::simple_singleline(
                (*detail).to_owned(),
                egui::FontId::proportional(12.),
                quiet,
            );
            note.wrap = egui::text::TextWrapping::truncate_at_width(DETAIL);
            (name, painter.layout_job(note))
        })
        .collect();
    let widest = |sizes: &mut dyn Iterator<Item = f32>| sizes.fold(0., f32::max);
    let names = widest(&mut drawn.iter().map(|(name, _)| name.size().x));
    let notes = widest(&mut drawn.iter().map(|(_, note)| note.size().x));
    let gap = if notes > 0. { 12. } else { 0. };
    let mut clicked = None;
    for (i, ((name, note), (word, detail, on))) in drawn.into_iter().zip(rows).enumerate() {
        let size = egui::vec2(names + gap + notes + 24., 30.);
        let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
        crate::a11y::toggle(&r, *on, word);
        if *on {
            crate::motion::Selection::row(
                ui,
                egui::Id::unique((word, detail)),
                rect,
                theme.var("--select"),
                6,
                Some(theme.accent),
            );
        } else if r.hovered() {
            ui.painter().rect_filled(rect, 0, theme.var("--select"));
        }
        let at = |x: f32, high: f32| rect.left_center() + egui::vec2(12. + x, -high / 2.);
        let (name_at, note_at) = (at(0., name.size().y), at(names + gap, note.size().y));
        ui.painter().galley(name_at, name, ink);
        ui.painter().galley(note_at, note, quiet);
        if r.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}
