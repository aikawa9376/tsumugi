//! All of one issue: what it asks, where it stands and what can be done of
//! it.
use super::{Change, Listed, Then, after, edit, held, start};
use crate::{emoji::plain, forms::parts, sidebar::Draw, theme};
use eframe::egui::{RichText, Ui};
use tsumugi_core::{content::Area, details::task_usage_facts, msg::Msg, tone, tree::issue_pulls};
use tsumugi_model::{Attempt, LocalIssue, LocalIssueState, markdown_issue_references, time};
use tsumugi_protocol::Ask;
use tsumugi_window_shared::issues::{
    inbox_mark, open_pull, priority_label, pull_label, tried_label,
};

/// What the sheet lends the card it shows.
pub(super) struct Held<'a> {
    pub change: &'a mut Change,
    pub edit: &'a mut Option<edit::Edit>,
    pub editing: &'a mut bool,
}

#[derive(Default)]
pub(super) struct Card {
    picks: Option<start::Picks>,
    /// The attempts ticked to be compared, two at most.
    chosen: Vec<u32>,
    after: after::After,
    held: held::Card,
}

impl Card {
    /// `single` is the sheet opened on this issue alone, which has its title.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
        lent: Held<'_>,
        single: bool,
    ) {
        let Held {
            change,
            edit,
            editing,
        } = lent;
        let edited = listed.sheet.editing.as_deref() == Some(issue.id.as_str());
        if edited {
            if edit.as_ref().is_none_or(|edit| edit.id != issue.id) {
                *edit = Some(edit::Edit::of(issue));
            }
            if let Some(edit) = edit {
                edit.show(ui, draw, listed, change, editing);
            }
        } else {
            if single {
                heading(ui, draw, listed, issue);
            }
            request(ui, draw, listed, issue);
        }
        self.facts(ui, draw, listed, issue);
        if !edited {
            let state = draw.state;
            let work = state.view.hosts.work(listed.env);
            if let Some(held) = tsumugi_core::held::of_issue(work, &issue.id) {
                self.held.show(ui, draw, listed.env, held, editing);
            }
            self.after.show(ui, draw, listed, issue, editing);
        }
        if let Some(text) = &issue.error {
            parts::failed(ui, draw.theme, text);
        }
        let left: Vec<String> = issue
            .orphaned()
            .into_iter()
            .map(|(member, why)| format!("{} · {} ({why})", member.alias, member.path.display()))
            .collect();
        if !left.is_empty() {
            parts::failed(
                ui,
                draw.theme,
                "Its worktrees stayed when it ended, holding work that would be lost:",
            );
            for line in left {
                parts::note(ui, draw.theme, &line);
            }
        }
        if !issue.attempts.is_empty() {
            self.attempts(ui, draw, listed, issue);
        }
        if edited {
            return;
        }
        if matches!(
            issue.state,
            LocalIssueState::Open | LocalIssueState::Failed | LocalIssueState::Cancelled
        ) {
            let picks = self.picks.get_or_insert_with(|| start::Picks::of(issue));
            ui.push_id(&issue.id, |ui| {
                picks.show(ui, draw, listed, issue, change, editing);
            });
        }
        actions(ui, draw, listed, issue, change, edit, editing);
        ui.add_space(8.);
    }

    fn facts(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, listed: &Listed<'_>, issue: &LocalIssue) {
        let state = draw.state;
        let theme = draw.theme;
        let work = state.view.hosts.work(listed.env);
        let mut directory = issue.dir.display().to_string();
        if let Some(id) = &issue.schedule {
            let schedule = work.and_then(|w| w.tree.schedules.iter().find(|s| s.id == *id));
            let from = schedule.map_or_else(|| id.clone(), |s| format!("#{} {}", s.number, s.name));
            directory = format!("{directory} · from schedule {from}");
        }
        parts::note(ui, theme, &directory);
        let pulls = issue_pulls(work, &issue.id);
        if !pulls.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for pull in pulls {
                    let mut label = pull_label(pull);
                    if let Some(mark) = inbox_mark(work, &pull.key.repository, pull.key.number) {
                        label = format!("{label} · {mark}");
                    }
                    let pressed = ui.link(label).on_hover_text(&pull.title).clicked();
                    if pressed {
                        let action = open_pull(work, listed.env, pull.clone());
                        let shows = matches!(action, Msg::Show { .. });
                        draw.out.push(Msg::LocalIssuesClose);
                        draw.out.push(action);
                        if shows {
                            draw.out.push(Msg::Focus(Area::Console));
                        }
                    }
                }
            });
        }
        let usage = work.and_then(|w| w.details.task_usage.get(&issue.id));
        if let Some(usage) = usage {
            for (label, value) in task_usage_facts(usage) {
                parts::note(ui, theme, &format!("{label}: {value}"));
            }
        }
        let waiting = issue.waiting_on(listed.all);
        if !waiting.is_empty() {
            let titles: Vec<_> = waiting.iter().map(|i| i.title.as_str()).collect();
            parts::note(ui, theme, &format!("Waits for: {}", titles.join(", ")));
        }
    }

    fn attempts(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        issue: &LocalIssue,
    ) {
        let state = draw.state;
        let theme = draw.theme;
        let settings = state
            .view
            .hosts
            .settings(listed.env, &state.view.config.settings);
        parts::section(ui, theme, "Attempts");
        for attempt in &issue.attempts {
            self.attempt(ui, draw, listed, attempt, settings);
        }
        let pair = match self.chosen.as_slice() {
            [first, second] => {
                let find = |n: &u32| issue.attempts.iter().find(|a| a.number == *n);
                find(first).zip(find(second))
            }
            _ => None,
        };
        if let Some((first, second)) = pair {
            parts::note(ui, theme, "What either has not committed is left out.");
            let label = format!("Compare #{} with #{}", first.number, second.number);
            if parts::button(ui, theme, parts::Weight::Plain, &label, true) {
                let tree = tsumugi_core::tree::listed(state.view.hosts.work(listed.env));
                match tsumugi_core::attempts::compare(listed.env, tree, first, second) {
                    Ok(open) => {
                        draw.out.push(Msg::LocalIssuesClose);
                        draw.out.push(open);
                    }
                    Err(why) => draw.out.push(Msg::Notice(why)),
                }
            }
        } else if issue.attempts.len() > 1 {
            parts::note(ui, theme, "Check two attempts to compare them.");
        }
    }

    fn attempt(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        listed: &Listed<'_>,
        attempt: &Attempt,
        settings: &tsumugi_core::settings::Settings,
    ) {
        let theme = draw.theme;
        let number = attempt.number;
        ui.horizontal(|ui| {
            let mut on = self.chosen.contains(&number);
            let text = format!("#{number} {}", tried_label(&attempt.tried_as, settings));
            let check = |ui: &mut Ui| parts::check(ui, &mut on, text);
            if ui
                .add_enabled_ui(attempt.worktree.is_some(), check)
                .inner
                .changed()
            {
                self.chosen.retain(|held| *held != number);
                if on {
                    self.chosen.push(number);
                    if self.chosen.len() > 2 {
                        self.chosen.remove(0);
                    }
                }
            }
            let ink = theme.tone(tone::local_issue_state(attempt.state));
            ui.colored_label(ink, attempt.state.word());
        });
        if let Some(path) = &attempt.worktree {
            parts::note(ui, theme, &path.display().to_string());
        }
        if let Some(text) = &attempt.error {
            parts::failed(ui, theme, text);
        }
        ui.horizontal(|ui| {
            let plain = parts::Weight::Plain;
            if let Some(session) = &attempt.session
                && parts::button(ui, theme, plain, "Open session", true)
            {
                draw.out.push(Msg::LocalIssuesClose);
                let session = session.clone();
                draw.out.push(Msg::ShowSession(listed.env.clone(), session));
            }
            if let Some(open) = tsumugi_core::attempts::change(listed.env, attempt)
                && parts::button(ui, theme, plain, "Diff", true)
            {
                draw.out.push(Msg::LocalIssuesClose);
                draw.out.push(open);
            }
            if let Some(path) = &attempt.worktree
                && parts::button(ui, theme, parts::Weight::Danger, "Discard", true)
            {
                draw.out.push(Msg::WorktreeDiscard {
                    environment: listed.env.clone(),
                    path: path.clone(),
                });
            }
        });
    }
}

fn heading(ui: &mut Ui, draw: &Draw<'_>, listed: &Listed<'_>, issue: &LocalIssue) {
    let theme = draw.theme;
    let status = tone::issue_status(issue, draw.state.view.hosts.work(listed.env));
    ui.horizontal_wrapped(|ui| {
        if let Some(number) = issue.tag() {
            ui.colored_label(theme.quiet, number);
        }
        let mut state = status.display();
        if let Some(since) = status.since {
            let ago = time::ago(time::now_ms().saturating_sub(since));
            state = format!("{state} · since {ago}");
        }
        ui.colored_label(theme.tone(status.tone), state);
        if !issue.priority.is_normal() {
            let ink = theme.tone(tone::priority(issue.priority));
            ui.colored_label(ink, priority_label(issue.priority));
        }
    });
    ui.label(RichText::new(plain(&issue.title)).font(theme::bold(17.)));
}

/// The description, and the issues it names.
fn request(ui: &mut Ui, draw: &mut Draw<'_>, listed: &Listed<'_>, issue: &LocalIssue) {
    crate::chrome::issue::body(ui, &issue.body, draw);
    let named: Vec<_> = markdown_issue_references(&issue.body)
        .into_iter()
        .filter_map(|(_, number)| {
            let named = listed
                .all
                .iter()
                .find(|i| number != 0 && i.number == number)?;
            Some((number, named))
        })
        .collect();
    if named.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        parts::note(ui, draw.theme, "Names");
        let mut seen = std::collections::BTreeSet::new();
        for (number, named) in named {
            if seen.insert(number)
                && ui
                    .link(format!("#{number}"))
                    .on_hover_text(&named.title)
                    .clicked()
            {
                draw.out
                    .push(Msg::LocalIssueShow(listed.env.clone(), named.id.clone()));
            }
        }
    });
}

fn actions(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    listed: &Listed<'_>,
    issue: &LocalIssue,
    change: &mut Change,
    edit: &mut Option<edit::Edit>,
    editing: &mut bool,
) {
    let theme = draw.theme;
    let id = issue.id.clone();
    let free = !change.busy();
    let mut ask = None;
    ui.horizontal_wrapped(|ui| {
        let plain = parts::Weight::Plain;
        let mut priority = issue.priority;
        ui.add_enabled_ui(free, |ui| {
            let key = ("issue-priority", &issue.id);
            if parts::select(ui, theme, editing, key, &mut priority, edit::priorities()) {
                let order = Ask::OrderLocalIssue {
                    id: id.clone(),
                    priority: Some(priority),
                    after: None,
                    expected_after: None,
                };
                ask = Some((order, Then::Nothing));
            }
        });
        if issue.state == LocalIssueState::Open && parts::button(ui, theme, plain, "Edit", free) {
            *edit = Some(edit::Edit::of(issue));
            draw.out.push(Msg::IssueEdit(Some(id.clone())));
        }
        if let Some(session) = &issue.session
            && parts::button(ui, theme, plain, "Open session", true)
        {
            draw.out.push(Msg::LocalIssuesClose);
            let session = session.clone();
            draw.out.push(Msg::ShowSession(listed.env.clone(), session));
        }
        if matches!(issue.state, LocalIssueState::Open | LocalIssueState::Queued)
            && parts::button(ui, theme, plain, "Cancel", free)
        {
            ask = Some((Ask::CancelLocalIssue { id: id.clone() }, Then::Nothing));
        }
        if issue.state.can_close() {
            if parts::button(ui, theme, plain, "Done", free) {
                ask = Some((Ask::DoneLocalIssue { id: id.clone() }, Then::Nothing));
            }
            if parts::button(ui, theme, plain, "Close issue", free) {
                ask = Some((Ask::CloseLocalIssue { id: id.clone() }, Then::Nothing));
            }
        }
        if issue.state.can_reopen() && parts::button(ui, theme, plain, "Reopen", free) {
            ask = Some((Ask::ReopenLocalIssue { id: id.clone() }, Then::Nothing));
        }
        // The sheet opened on an issue that leaves the lists has nothing left.
        let alone = listed.sheet.selected.as_ref() == Some(&issue.id);
        if issue.state.can_hide() {
            let label = if issue.hidden { "Unhide" } else { "Hide" };
            if parts::button(ui, theme, plain, label, free) {
                let hidden = !issue.hidden;
                let then = if hidden && alone {
                    Then::Close
                } else {
                    Then::Nothing
                };
                let hide = Ask::HideLocalIssue {
                    id: id.clone(),
                    hidden,
                };
                ask = Some((hide, then));
            }
        }
        if issue.state.can_delete()
            && parts::button(ui, theme, parts::Weight::Danger, "Delete issue", free)
        {
            let then = if alone { Then::Close } else { Then::Nothing };
            ask = Some((Ask::DeleteLocalIssue { id: id.clone() }, then));
        }
    });
    if let Some((ask, then)) = ask {
        change.send(draw.state, listed.env, ask, then);
    }
}
