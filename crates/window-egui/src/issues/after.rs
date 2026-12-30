//! What an issue follows and what follows it: the tree opened a level at a
//! time, and the edit of the issues it directly follows. The core decides the
//! rows, the candidates and the verdict.
use super::{Listed, answered, ask};
use crate::{emoji::plain, forms::parts, sidebar::Draw};
use eframe::egui::Ui;
use std::{collections::HashSet, sync::mpsc};
use tsumugi_core::{
    msg::Msg,
    predecessors::{self, Draft, Side, Verdict},
    tone,
};
use tsumugi_model::LocalIssue;
use tsumugi_protocol::Answer;

/// How many candidates are listed at once; the search narrows them.
const CANDIDATES_SHOWN: usize = 8;

#[derive(Default)]
pub(super) struct After {
    before: bool,
    following: bool,
    /// The rows opened, each by the ids down to it.
    opened: HashSet<(bool, Vec<String>)>,
    edit: Option<Editing>,
}

struct Editing {
    draft: Draft,
    query: String,
    confirming: bool,
    waiting: Option<mpsc::Receiver<Answer>>,
    refusal: Option<String>,
    stale: bool,
}

fn tag(number: u64) -> String {
    if number == 0 {
        String::new()
    } else {
        format!("#{number} ")
    }
}

/// An issue named for a line, or the id of one that is gone.
fn name(all: &[LocalIssue], id: &str) -> String {
    all.iter().find(|issue| issue.id == id).map_or_else(
        || id.to_string(),
        |issue| format!("{}{}", tag(issue.number), plain(&issue.title)),
    )
}

impl After {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
        editing: &mut bool,
    ) {
        let theme = draw.theme;
        let can_edit = predecessors::can_edit(&draw.state.view.hosts, listed.env);
        ui.horizontal(|ui| {
            ui.label(eframe::egui::RichText::new("Dependencies").font(crate::theme::bold(12.)));
            if !can_edit {
                parts::note(
                    ui,
                    theme,
                    "The work machine needs an update to edit what an issue follows",
                );
            } else if self.edit.is_none()
                && parts::to_right(ui, "edit", |ui| {
                    let edit = parts::compact(ui, theme, "Edit", true);
                    crate::a11y::button(&edit, "Edit dependencies");
                    edit.clicked()
                })
            {
                self.edit = Some(Editing {
                    draft: Draft::of(issue),
                    query: String::new(),
                    confirming: false,
                    waiting: None,
                    refusal: None,
                    stale: false,
                });
            }
        });
        if can_edit
            && let Some(edit) = &mut self.edit
            && edit.show(ui, draw, listed, issue, editing)
        {
            self.edit = None;
        }
        let navigate = self.edit.is_none();
        for side in [Side::Before, Side::After] {
            let (label, none, open) = match side {
                Side::Before => ("Follows", "It follows no issue.", &mut self.before),
                Side::After => ("Followed by", "No issue follows it.", &mut self.following),
            };
            let path = vec![issue.id.clone()];
            let count = predecessors::rows(listed.all, &issue.id, side, &path).len();
            if super::disclosure(ui, draw, &format!("{label} ({count})"), *open).clicked() {
                *open = !*open;
            }
            if !*open {
                continue;
            }
            if count == 0 {
                parts::note(ui, theme, none);
            } else {
                tree(ui, draw, listed, side, &path, navigate, &mut self.opened);
            }
        }
    }
}

/// The rows on `side` of the last issue of `path`, each opening to its own.
fn tree(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    listed: &Listed<'_>,
    side: Side,
    path: &[String],
    navigate: bool,
    opened: &mut HashSet<(bool, Vec<String>)>,
) {
    let theme = draw.theme;
    let Some(parent) = path.last() else {
        return;
    };
    for row in predecessors::rows(listed.all, parent, side, path) {
        let mut below = path.to_vec();
        below.push(row.id.clone());
        let key = (matches!(side, Side::Before), below);
        let expandable = row.more > 0 && !row.repeated;
        let open = opened.contains(&key);
        ui.horizontal(|ui| {
            ui.add_space(14. * path.len() as f32);
            if expandable {
                let toggle = super::disclosure(ui, draw, "", open).on_hover_text(if open {
                    "Hide what hangs from it"
                } else {
                    "Show what hangs from it"
                });
                crate::a11y::toggle(&toggle, open, &row.title);
                if toggle.clicked() && !opened.remove(&key) {
                    opened.insert(key.clone());
                }
            } else {
                ui.add_space(18.);
            }
            let title = format!("{}{}", tag(row.number), plain(&row.title));
            if navigate {
                if ui
                    .link(title)
                    .on_hover_text("Open the details of this issue")
                    .clicked()
                {
                    draw.out
                        .push(Msg::LocalIssueVisit(listed.env.clone(), row.id.clone()));
                }
            } else {
                ui.label(title);
            }
            ui.colored_label(theme.tone(row.tone), &row.standing);
            if row.blocking {
                let holding = match side {
                    Side::Before => "holds it back",
                    Side::After => "held back by it",
                };
                parts::note(ui, theme, holding);
            }
            if row.repeated {
                parts::note(ui, theme, "shown above");
            }
        });
        if open && expandable {
            tree(ui, draw, listed, side, &key.1, navigate, opened);
        }
    }
}

impl Editing {
    /// Draws the edit; true once it is over.
    fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
        editing: &mut bool,
    ) -> bool {
        if let Some(answer) = answered(&mut self.waiting) {
            match predecessors::verdict(answer) {
                Verdict::Saved => return true,
                // Nothing was saved: the draft stays for another try.
                Verdict::Refused { text, stale } => {
                    self.refusal = Some(text);
                    self.stale = stale;
                    self.confirming = false;
                }
            }
        }
        let theme = draw.theme;
        let busy = self.waiting.is_some();
        let changes = self.draft.changes();
        let stale = self.stale || self.draft.is_stale(issue);
        let plain_button = parts::Weight::Plain;
        parts::note(
            ui,
            theme,
            "Saving does not start work. A queued issue may start once what it waits for is done \
             or closed.",
        );
        if stale {
            parts::failed(ui, theme, "What this issue follows was changed elsewhere.");
            if parts::button(ui, theme, plain_button, "Load the latest", !busy) {
                self.draft.reload(issue);
                self.refusal = None;
                self.stale = false;
                self.confirming = false;
            }
        }
        if let Some(text) = &self.refusal {
            parts::failed(ui, theme, text);
        }
        let mut over = false;
        if self.confirming {
            if changes.cleared {
                ui.label("It will follow no issue.");
            }
            for id in &changes.added {
                ui.label(format!("Follow {}", name(listed.all, id)));
            }
            for id in &changes.removed {
                ui.label(format!("Stop following {}", name(listed.all, id)));
            }
            ui.horizontal(|ui| {
                if parts::button(ui, theme, plain_button, "Back", !busy) {
                    self.confirming = false;
                }
                let ready = !busy && !stale && changes.any();
                let label = if busy { "Saving…" } else { "Save" };
                if parts::button(ui, theme, parts::Weight::Primary, label, ready)
                    && let Some(save) = self.draft.ask()
                {
                    self.refusal = None;
                    self.waiting = Some(ask(draw.state, listed.env, save));
                }
            });
            return false;
        }
        if self.draft.current().is_empty() {
            parts::note(ui, theme, "It follows no issue.");
        }
        let mut removed = None;
        for id in self.draft.current() {
            ui.horizontal(|ui| {
                ui.label(name(listed.all, id));
                if parts::button(ui, theme, plain_button, "Stop following", !busy) {
                    removed = Some(id.clone());
                }
            });
        }
        if let Some(id) = removed {
            self.draft.remove(&id);
        }
        parts::field(
            ui,
            theme,
            editing,
            "Add an issue by number or title",
            &mut self.query,
            1,
        );
        let found =
            predecessors::candidates(listed.all, &issue.id, self.draft.current(), &self.query);
        if found.is_empty() {
            parts::note(ui, theme, "No issue to add.");
        }
        let mut added = None;
        for candidate in found.iter().take(CANDIDATES_SHOWN) {
            ui.horizontal(|ui| {
                let title = format!("{}{}", tag(candidate.number), plain(&candidate.title));
                if ui
                    .add_enabled(
                        !busy,
                        eframe::egui::Label::new(eframe::egui::RichText::new(title).size(13.))
                            .wrap()
                            .sense(eframe::egui::Sense::click()),
                    )
                    .clicked()
                {
                    added = Some(candidate.id.clone());
                }
                let ink = theme.tone(tone::local_issue(candidate));
                ui.colored_label(ink, candidate.standing());
            });
        }
        if found.len() > CANDIDATES_SHOWN {
            let more = found.len() - CANDIDATES_SHOWN;
            parts::note(ui, theme, &format!("{more} more; search to narrow them."));
        }
        if let Some(id) = added {
            self.draft.add(&id);
        }
        ui.horizontal(|ui| {
            let some = !self.draft.current().is_empty();
            if parts::button(ui, theme, plain_button, "Clear all", !busy && some) {
                self.draft.clear();
            }
            if parts::button(ui, theme, plain_button, "Cancel", !busy) {
                over = true;
            }
            let ready = !busy && !stale && changes.any();
            if parts::button(ui, theme, parts::Weight::Primary, "Review", ready) {
                self.confirming = true;
            }
        });
        over
    }
}
