//! The list of issues: found, narrowed, moved through with `j` and `k`, and
//! selected for a batch.
use super::{Listed, bar, bulk::Bulk, card};
use crate::tokens::{height, issues, space};
use crate::{client::State, forms::parts, sidebar::Draw, theme};
use eframe::egui::{self, FontId, Sense, Ui, pos2, vec2};
use std::collections::HashMap;
use tsumugi_core::{overlay::LocalIssues, tone, tree::listed_issues};
use tsumugi_model::{LocalIssue, LocalIssueState};
use tsumugi_window_shared::bulk_issues::{
    KeyAction, Selection, SheetList, key_action, sheet_group,
};

pub(super) fn hints(ui: &mut Ui, draw: &Draw<'_>) {
    let keys = |ui: &mut Ui| {
        for (key, label) in [
            ("j/k", "move"),
            ("Space", "select"),
            ("*", "all"),
            ("Enter", "open"),
            ("F2", "actions"),
        ] {
            parts::key_chip(ui, draw.theme, key);
            parts::note(ui, draw.theme, label);
        }
    };
    // The right-aligned footer reserves its previous width before drawing.
    let mut probe = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("measure-hints")
            .invisible()
            .max_rect(ui.max_rect())
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    probe.set_width(0.);
    probe.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    keys(&mut probe);
    parts::button(&mut probe, draw.theme, parts::Weight::Plain, "Close", true);
    parts::closes(&mut probe, draw);
    if probe.min_rect().width().ceil() <= ui.max_rect().width() {
        keys(ui);
    }
}

#[derive(Default)]
pub(super) struct List {
    cursor: Option<String>,
    /// Whether the issue under the cursor shows all of it.
    open: bool,
    pub selection: Selection,
    query: String,
    state: Option<LocalIssueState>,
    hidden: bool,
    reveal: bool,
}

/// Whether `issue` is what `query` looks for: its number after `#`, else
/// words of its title or description.
pub(super) fn matches(query: &str, issue: &LocalIssue) -> bool {
    let query = query.trim();
    if let Some(number) = query.strip_prefix('#') {
        return number.is_empty() || issue.number.to_string() == number;
    }
    if query.is_empty() {
        return true;
    }
    let query = query.to_lowercase();
    issue.title.to_lowercase().contains(&query) || issue.body.to_lowercase().contains(&query)
}

const STATES: [LocalIssueState; 9] = [
    LocalIssueState::Open,
    LocalIssueState::Queued,
    LocalIssueState::Starting,
    LocalIssueState::Running,
    LocalIssueState::Waiting,
    LocalIssueState::Done,
    LocalIssueState::Closed,
    LocalIssueState::Failed,
    LocalIssueState::Cancelled,
];

impl List {
    /// The rows drawn, higher priorities first and in the order of saving
    /// within one.
    fn rows<'a>(&self, all: &'a [LocalIssue]) -> Vec<&'a LocalIssue> {
        let mut rows: Vec<_> = all
            .iter()
            .filter(|issue| self.hidden || !issue.hidden)
            .filter(|issue| self.state.is_none_or(|state| issue.state == state))
            .filter(|issue| matches(&self.query, issue))
            .collect();
        rows.sort_by_key(|issue| issue.priority);
        rows
    }

    fn sheet_list(&self, listed_in: &LocalIssues, rows: &[&LocalIssue]) -> SheetList {
        let env = &listed_in.place.environment;
        let group = self.selection.group();
        SheetList::of(env, self.cursor.clone(), rows, group)
    }

    fn step(&mut self, rows: &[&LocalIssue], down: bool) {
        let at = rows
            .iter()
            .position(|i| Some(&i.id) == self.cursor.as_ref());
        let next = match at {
            None => 0,
            Some(at) if down => (at + 1).min(rows.len().saturating_sub(1)),
            Some(at) => at.saturating_sub(1),
        };
        self.cursor = rows.get(next).map(|issue| issue.id.clone());
        self.reveal = true;
    }

    /// The keys the list takes while no field has them.
    pub fn key(
        &mut self,
        state: &State,
        sheet: &LocalIssues,
        event: &egui::Event,
        bulk: &mut Option<Bulk>,
    ) -> bool {
        let (key, modifiers) = match event {
            egui::Event::Text(text) if text == "*" => (None, egui::Modifiers::SHIFT),
            egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } => (Some(*key), *modifiers),
            _ => return false,
        };
        if key == Some(egui::Key::Enter) && !modifiers.any() {
            self.open = !self.open;
            self.reveal = true;
            return true;
        }
        let code = key.map_or_else(
            || tsumugi_model::Key::new("*"),
            |key| crate::input::key(key, modifiers),
        );
        let env = &sheet.place.environment;
        let rows = self.rows(listed_issues(state.view.hosts.work(env)));
        let list = self.sheet_list(sheet, &rows);
        let action = key_action(
            &code,
            true,
            !list.rows.is_empty(),
            list.cursor.is_some(),
            !self.selection.is_empty(),
        );
        let Some(action) = action else {
            return false;
        };
        match action {
            KeyAction::Next | KeyAction::Previous => {
                self.step(&rows, action == KeyAction::Next);
            }
            KeyAction::Toggle => {
                if let (Some(group), Some(id)) = (&list.cursor_group, &list.cursor) {
                    self.cursor = Some(id.clone());
                    self.selection.toggle(group, id);
                }
            }
            KeyAction::All => {
                if let Some(group) = &list.group {
                    self.selection.select_all(group, &list.rows);
                }
            }
            KeyAction::Clear => self.selection.clear(),
            KeyAction::Menu => *bulk = Bulk::of(&self.selection, &list),
        }
        true
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        cards: &mut HashMap<String, card::Card>,
        held: card::Held<'_>,
        bulk: &mut Option<Bulk>,
    ) {
        ui.spacing_mut().item_spacing.y = space::MD;
        self.filters(ui, draw, held.editing);
        let rows = self.rows(listed.all);
        if !rows
            .iter()
            .any(|issue| Some(&issue.id) == self.cursor.as_ref())
        {
            self.cursor = rows.first().map(|issue| issue.id.clone());
        }
        let list = self.sheet_list(listed.sheet, &rows);
        // What left the list is not acted on unseen.
        self.selection.reconcile(list.group.as_ref(), &list.rows);
        let visible = self.actions(ui, draw, &list, bulk);
        if rows.is_empty() {
            let none = if listed.all.iter().all(|issue| issue.hidden) {
                "No local issues yet."
            } else {
                "No issue matches."
            };
            parts::note(ui, draw.theme, none);
        }
        let card::Held {
            change,
            edit,
            editing,
        } = held;
        let edited = listed.sheet.editing.as_deref();
        for issue in rows {
            let current = Some(&issue.id) == self.cursor.as_ref();
            if current
                && !visible
                && let Some(dialog) = bulk
            {
                dialog.anchor = egui::Rect::from_min_size(
                    ui.next_widget_position(),
                    vec2(ui.available_width(), height::ISSUE),
                );
            }
            self.row(ui, draw, listed, issue, current);
            if (current && self.open) || edited == Some(issue.id.as_str()) {
                let held = card::Held {
                    change: &mut *change,
                    edit: &mut *edit,
                    editing: &mut *editing,
                };
                let card = cards.entry(issue.id.clone()).or_default();
                ui.indent(("issue", &issue.id), |ui| {
                    card.show(ui, draw, listed, issue, held, false);
                });
            }
        }
    }

    fn filters(&mut self, ui: &mut Ui, draw: &Draw<'_>, editing: &mut bool) {
        let theme = draw.theme;
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height::COMPACT), Sense::hover());
        let hidden = ui
            .painter()
            .layout_no_wrap("Hidden".into(), FontId::proportional(12.), theme.quiet)
            .size()
            .x;
        let rest = issues::STATE_WIDTH + parts::SWITCH_WIDTH + hidden + 3. * space::MD;
        let width = (rect.width() - rest).max(issues::MIN_SEARCH);
        bar::scroll(ui, rect, "issue-filters", theme, false, |ui| {
            ui.set_width(width + rest);
            ui.spacing_mut().item_spacing.x = space::MD;
            let find = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Find by words or #number")
                    .desired_width(width)
                    .min_size(vec2(width, height::COMPACT))
                    .margin(egui::Margin::ZERO)
                    .frame(parts::boxed(theme).inner_margin(egui::Margin::symmetric(8, 4))),
            );
            find.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Find an issue")
            });
            if find.gained_focus() {
                find.scroll_to_me(None);
            }
            *editing |= find.has_focus();
            let states = std::iter::once((None, "Every state".to_string()))
                .chain(STATES.map(|state| (Some(state), state.word().to_string())));
            parts::select_sized(
                ui,
                theme,
                editing,
                "issue-state",
                &mut self.state,
                states,
                vec2(issues::STATE_WIDTH, height::COMPACT),
            );
            let switch = parts::switch_response(ui, theme, "Show hidden issues", &mut self.hidden);
            if switch.gained_focus() {
                switch.scroll_to_me(None);
            }
            parts::note(ui, theme, "Hidden");
        });
    }

    fn actions(
        &mut self,
        ui: &mut Ui,
        draw: &Draw<'_>,
        list: &SheetList,
        bulk: &mut Option<Bulk>,
    ) -> bool {
        let group = list.group.as_ref().filter(|_| !list.rows.is_empty());
        let count = group.map_or(0, |group| self.selection.ordered(group, &list.rows).len());
        let bar = bar::selection(ui, draw.theme, count, group.is_some(), false);
        if bar.all
            && let Some(group) = group
        {
            self.selection.select_all(group, &list.rows);
        }
        if bar.clear {
            self.selection.clear();
        }
        if bar.actions.clicked() {
            *bulk = Bulk::of(&self.selection, list);
        }
        if let Some(dialog) = bulk {
            dialog.anchor = bar.actions.rect;
        }
        ui.is_rect_visible(bar.actions.rect)
    }

    /// One issue in two lines of fixed height, painted only where it shows.
    fn row(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
        current: bool,
    ) {
        let width = ui.available_width();
        let (rect, r) = ui.allocate_exact_size(vec2(width, height::ISSUE), Sense::click());
        if current && std::mem::take(&mut self.reveal) {
            r.scroll_to_me(None);
        }
        let group = sheet_group(listed.env, issue);
        let checked = self.selection.contains(&group, &issue.id);
        let named = issue.tag().unwrap_or_default();
        r.widget_info(|| {
            let label = format!("Issue {named} {}", issue.title);
            egui::WidgetInfo::selected(egui::Role::Button, true, current, label)
        });
        let (mark, rect) = issue_rects(rect);
        let checkbox = ui.interact(mark.expand(4.), r.id.with("select"), Sense::click());
        checkbox.widget_info(|| {
            let label = format!("Select issue {named}");
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, checked, label)
        });
        if checkbox.clicked() {
            self.cursor = Some(issue.id.clone());
            self.selection.toggle(&group, &issue.id);
        } else if r.clicked() {
            self.open = !(current && self.open);
            self.cursor = Some(issue.id.clone());
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        let theme = draw.theme;
        let painter = ui.painter();
        if r.hovered() {
            painter.rect_filled(rect, 6., theme.var("--raised"));
        }
        let edge = if r.has_focus() {
            theme.accent
        } else if current {
            theme.var("--focus-border")
        } else {
            theme.var("--line-strong")
        };
        painter.rect_stroke(rect, 6., (1., edge), egui::StrokeKind::Inside);
        painter.rect_stroke(
            mark,
            3.,
            (
                1.,
                if checkbox.has_focus() {
                    theme.accent
                } else {
                    theme.var("--line-strong")
                },
            ),
            egui::StrokeKind::Inside,
        );
        if checked {
            painter.rect_filled(mark.shrink(3.), 2., theme.accent);
        }
        let work = draw.state.view.hosts.work(listed.env);
        let status = tone::issue_status(issue, work);
        let ink = theme.tone(status.tone);
        let running = status.tone.class() == "run";
        let state = painter.layout_no_wrap(status.display(), FontId::proportional(11.), ink);
        let y = rect.top() + issues::TITLE_Y;
        let right = rect.right() - 12. - state.size().x - if running { 8. } else { 0. };
        if running {
            let pill = egui::Rect::from_min_size(
                pos2(right - 21., y - 10.),
                vec2(state.size().x + 29., 20.),
            );
            painter.rect_filled(pill, 10., theme.var("--run-tint"));
            painter.circle_filled(pos2(right - 9.5, y), 3.5, ink);
        }
        painter.galley(pos2(right, y - state.size().y / 2.), state, ink);
        let left = rect.left() + 12.;
        let mut x = left;
        if !named.is_empty() {
            x = painter
                .text(
                    pos2(left, y),
                    egui::Align2::LEFT_CENTER,
                    named,
                    FontId::proportional(13.),
                    theme.var("--text-3"),
                )
                .right()
                + 8.;
        }
        let title = theme::line(
            painter,
            &crate::emoji::plain(&issue.title),
            theme::bold(13.),
            theme.var("--text"),
            right - x - if running { 29. } else { 8. },
        );
        painter.galley(pos2(x, y - title.size().y / 2.), title, theme.var("--text"));
        let mut about = Vec::new();
        if !issue.priority.is_normal() {
            about.push(format!("{} priority", issue.priority.word()));
        }
        about.push(issue.dir.display().to_string());
        let waiting = issue.waiting_on(listed.all);
        if !waiting.is_empty() {
            let titles: Vec<_> = waiting.iter().map(|i| i.title.as_str()).collect();
            about.push(format!("Waits for: {}", titles.join(", ")));
        }
        if issue.hidden {
            about.push("hidden".into());
        }
        let about = theme::line(
            painter,
            &about.join(" · "),
            FontId::monospace(11.),
            theme.var("--text-3"),
            (rect.right() - left - 12.).max(1.),
        );
        painter.galley(
            pos2(left, rect.top() + issues::ABOUT_Y),
            about,
            theme.var("--text-3"),
        );
    }
}

fn issue_rects(row: egui::Rect) -> (egui::Rect, egui::Rect) {
    let mark = egui::Rect::from_min_size(row.min + vec2(0., issues::CHECK_Y), vec2(14., 14.));
    let card = egui::Rect::from_min_max(pos2(mark.right() + 8., row.top()), row.max);
    (mark, card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_is_outside_the_issue_card_aligned_with_its_first_line() {
        let row = egui::Rect::from_min_size(pos2(10., 20.), vec2(400., 52.));
        let (mark, card) = issue_rects(row);
        assert_eq!(mark.top() - row.top(), 10.);
        assert_eq!(card.left() - mark.right(), 8.);
        assert_eq!(card.right(), row.right());
    }

    fn issue(number: u64, title: &str, body: &str, priority: &str) -> LocalIssue {
        serde_json::from_value(serde_json::json!({
            "id": format!("id-{number}"), "number": number, "dir": "/r", "title": title,
            "body": body, "state": "open", "record": null, "session": null, "error": null,
            "schedule": null, "priority": priority,
        }))
        .unwrap()
    }

    #[test]
    fn a_query_finds_a_number_or_words_of_the_title_and_description() {
        let found = issue(42, "Title", "The Body", "normal");
        assert!(matches("#42", &found));
        assert!(!matches("#4", &found));
        assert!(matches("body", &found));
        assert!(matches(" tit ", &found));
        assert!(!matches("other", &found));
    }

    #[test]
    fn higher_priorities_come_first_and_hidden_issues_wait_to_be_asked_for() {
        let mut hidden = issue(3, "c", "", "high");
        hidden.hidden = true;
        let all = [
            issue(1, "a", "", "low"),
            issue(2, "b", "", "normal"),
            hidden,
        ];
        let numbers = |list: &List| list.rows(&all).iter().map(|i| i.number).collect::<Vec<_>>();
        let mut list = List::default();
        assert_eq!(numbers(&list), [2, 1]);
        list.hidden = true;
        assert_eq!(numbers(&list), [3, 2, 1]);
    }
}
