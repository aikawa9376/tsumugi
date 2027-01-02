//! All of one issue: what it asks, where it stands and what can be done of
//! it.
use super::{Change, Listed, Then, after, edit, held, start};
use crate::{
    details::rows::{self, Line},
    emoji::plain,
    forms::parts,
    pictures::Portrait,
    sidebar::Draw,
    theme,
    tokens::space,
};
use eframe::egui::{RichText, Ui, vec2};
use tsumugi_core::{
    content::Area,
    details::{Fact, IssueAgent, IssueAgents, issue_facts},
    icons::Icon,
    msg::Msg,
    standing::Tone,
    tone,
    tree::issue_pulls,
};
use tsumugi_model::{Attempt, EnvironmentId, LocalIssue, LocalIssueState, time};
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
    agents_expanded: bool,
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
        ui.spacing_mut().item_spacing.y = if single { 12. } else { 8. };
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
                heading(ui, draw, listed.env, issue);
            }
            crate::markdown::issue(ui, &issue.body, listed.env, draw);
        }
        // The heading or the row says how it stands, the choice below how
        // urgent it is.
        let state = draw.state;
        let live = state
            .view
            .hosts
            .work(listed.env)
            .filter(|_| single)
            .map(|work| IssueAgents::of(issue, work))
            .unwrap_or_default();
        for fact in known(draw, listed.env, issue) {
            if !matches!(fact.label, "State" | "Priority") {
                issue_row(ui, draw, listed.env, &fact, &live, true);
            }
        }
        pulls(ui, draw, listed.env, issue);
        live_agents(ui, draw, listed.env, &live, &mut self.agents_expanded, true);
        let waiting = issue.waiting_on(listed.all);
        if !waiting.is_empty() {
            let titles: Vec<_> = waiting.iter().map(|i| i.title.as_str()).collect();
            parts::note(ui, draw.theme, &format!("Waits for: {}", titles.join(", ")));
        }
        if !edited {
            let work = state.view.hosts.work(listed.env);
            if let Some(held) = tsumugi_core::held::of_issue(work, &issue.id) {
                self.held.show(ui, draw, listed.env, held, editing);
            }
            self.after.show(ui, draw, listed, issue, editing);
        }
        self.history(ui, draw, listed.env, issue);
        if edited {
            return;
        }
        if matches!(
            issue.state,
            LocalIssueState::Open | LocalIssueState::Failed | LocalIssueState::Cancelled
        ) {
            let picks = self.picks.get_or_insert_with(|| start::Picks::of(issue));
            ui.push_id(&issue.id, |ui| {
                picks.show(ui, draw, listed.env, issue, change, editing);
            });
        }
        actions(
            ui,
            draw,
            listed,
            issue,
            Held {
                change,
                edit,
                editing,
            },
            live.agents.is_empty(),
        );
        ui.add_space(8.);
    }

    fn history(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        issue: &LocalIssue,
    ) {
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
            self.attempts(ui, draw, env, issue);
        }
    }

    fn attempts(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        issue: &LocalIssue,
    ) {
        let state = draw.state;
        let theme = draw.theme;
        let settings = state.view.hosts.settings(env, &state.view.config.settings);
        parts::section(ui, theme, "Attempts");
        for attempt in &issue.attempts {
            self.attempt(ui, draw, env, attempt, settings);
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
            if parts::compact(ui, theme, &label, true).clicked() {
                let tree = tsumugi_core::tree::listed(state.view.hosts.work(env));
                match tsumugi_core::attempts::compare(env, tree, first, second) {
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
        env: &EnvironmentId,
        attempt: &Attempt,
        settings: &tsumugi_core::settings::Settings,
    ) {
        let theme = draw.theme;
        let number = attempt.number;
        ui.horizontal_wrapped(|ui| {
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
        ui.horizontal_wrapped(|ui| {
            if let Some(session) = &attempt.session
                && parts::compact(ui, theme, "Open session", true).clicked()
            {
                draw.out.push(Msg::LocalIssuesClose);
                let session = session.clone();
                draw.out.push(Msg::ShowSession(env.clone(), session));
            }
            if let Some(open) = tsumugi_core::attempts::change(env, attempt)
                && parts::compact(ui, theme, "Diff", true).clicked()
            {
                draw.out.push(Msg::LocalIssuesClose);
                draw.out.push(open);
            }
            if let Some(path) = &attempt.worktree
                && parts::compact_with_weight(ui, theme, parts::Weight::Danger, "Discard", true)
                    .clicked()
            {
                draw.out.push(Msg::WorktreeDiscard {
                    environment: env.clone(),
                    path: path.clone(),
                });
            }
        });
    }
}

fn known(draw: &Draw<'_>, env: &EnvironmentId, issue: &LocalIssue) -> Vec<Fact> {
    let hosts = &draw.state.view.hosts;
    // The home of a work machine is not this computer's.
    let home = hosts.is_local(env).then(tsumugi_model::paths::home);
    issue_facts(issue, hosts.work(env), home.as_deref(), time::now_ms())
}

fn row(ui: &mut Ui, draw: &Draw<'_>, fact: &Fact) {
    let told = (fact.label, fact.value.as_str(), fact.note.as_deref());
    crate::details::rows::fact_flush(ui, draw, told, fact.tone);
}

fn jump(draw: &mut Draw<'_>, env: &EnvironmentId, id: &str, sheet: bool) {
    if sheet {
        draw.out.push(Msg::LocalIssuesClose);
    }
    draw.out.extend([
        Msg::ShowSession(env.clone(), id.into()),
        Msg::Focus(Area::Console),
    ]);
}

fn issue_row(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    env: &EnvironmentId,
    fact: &Fact,
    live: &IssueAgents<'_>,
    sheet: bool,
) {
    let Some(owner) = live
        .requester_live
        .as_ref()
        .filter(|_| fact.label == "Queued by")
    else {
        return row(ui, draw, fact);
    };
    let theme = draw.theme;
    rows::row_from(ui, theme, 0., fact.label, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::MD;
            if let Some(bot) = owner.bot {
                let side = tsumugi_window_shared::bot_picture::TAB as f32;
                let (at, _) =
                    ui.allocate_exact_size(vec2(side, side), eframe::egui::Sense::hover());
                draw.pictures
                    .portrait(ui, draw.state, &Portrait::new(env, bot), theme, at);
            }
            if ui
                .link(RichText::new(&fact.value).color(theme.var("--accent")))
                .on_hover_text(owner.code.unwrap_or(owner.name))
                .clicked()
            {
                jump(draw, env, owner.session_id, sheet);
            }
            ui.label(
                RichText::new(owner.standing.word)
                    .size(11.)
                    .color(theme.var("--text-3")),
            );
        });
    });
}

fn agent_line(env: &EnvironmentId, theme: &theme::Theme, a: &IssueAgent<'_>) -> Line {
    let s = &a.standing;
    let urgent = matches!(s.tone, Tone::Attention | Tone::Error);
    let ink = if s.tone == Tone::Idle {
        theme.var("--text-3")
    } else {
        theme.tone(s.tone)
    };
    let icon = if s.tone == Tone::Error {
        Some(Icon::AlertTriangle)
    } else {
        s.icon
    };
    let mut title = if a.is_leader {
        "Task leader · ".to_owned()
    } else {
        String::new()
    };
    title.push_str(a.name);
    if let Some(code) = a.code {
        title.push_str(&format!(" · {code}"));
    }
    title.push_str(&format!(" · {}", s.tip));
    if a.depth > rows::MAX_VISUAL_DEPTH
        && let Some(parent) = a.parent_name
    {
        title.push_str(&format!(" · Parent: {parent}"));
    }
    let asleep = s.word == "hibernated";
    Line {
        depth: a.depth,
        icon: icon.map(|i| (i, ink)),
        portrait: a.bot.map(|b| Portrait::new(env, b)),
        name: a.name.into(),
        badge: a.code.map(str::to_owned),
        title,
        strong: urgent || (a.is_leader && !asleep),
        quiet: asleep || (a.depth > 0 && s.tone == Tone::Idle),
        tag: s.word.into(),
        tag_ink: Some(ink),
        accent: urgent.then_some(ink),
        ..Default::default()
    }
}

fn live_agents(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    env: &EnvironmentId,
    live: &IssueAgents<'_>,
    expanded: &mut bool,
    sheet: bool,
) {
    let n = live.agents.len();
    if n == 0 {
        return;
    }
    let theme = draw.theme;
    ui.add_space(space::MD);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::SM;
        let heading = if n == 1 {
            "Agents".to_owned()
        } else {
            format!("Agents · {n}")
        };
        ui.label(
            RichText::new(heading)
                .size(12.)
                .color(theme.var("--text-2")),
        );
        ui.spacing_mut().item_spacing.y = space::XS;
        let visible = live.visible(*expanded);
        let hidden = n - visible.len();
        for a in visible {
            let shown = &draw.state.view.details.shown;
            let selected =
                shown.environment == *env && shown.session.as_deref() == Some(a.session_id);
            if agent_line(env, theme, a)
                .agent(ui, draw, selected)
                .clicked()
            {
                jump(draw, env, a.session_id, sheet);
            }
        }
        if n > 7 && (*expanded || hidden > 0) {
            let line = Line {
                icon: Some((
                    if *expanded {
                        Icon::ChevronUp
                    } else {
                        Icon::Dots
                    },
                    theme.var("--text-3"),
                )),
                name: if *expanded { "Show fewer" } else { "Show all" }.into(),
                quiet: true,
                tag: if *expanded {
                    String::new()
                } else {
                    format!("{hidden} more")
                },
                ..Default::default()
            };
            if line.show(ui, draw, false).clicked() {
                *expanded = !*expanded;
            }
        }
    });
}

fn pulls(ui: &mut Ui, draw: &mut Draw<'_>, env: &EnvironmentId, issue: &LocalIssue) {
    let work = draw.state.view.hosts.work(env);
    let pulls = issue_pulls(work, &issue.id);
    if pulls.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for pull in pulls {
            let mut label = pull_label(pull);
            if let Some(mark) = inbox_mark(work, &pull.key.repository, pull.key.number) {
                label = format!("{label} · {mark}");
            }
            if ui.link(label).on_hover_text(&pull.title).clicked() {
                let action = open_pull(work, env, pull.clone());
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

/// The issue's number, and what else `with` draws beside it, over its title.
fn titled(ui: &mut Ui, draw: &Draw<'_>, issue: &LocalIssue, with: impl FnOnce(&mut Ui)) {
    ui.horizontal_wrapped(|ui| {
        if let Some(number) = issue.tag() {
            ui.colored_label(draw.theme.quiet, number);
        }
        with(ui);
    });
    ui.label(RichText::new(plain(&issue.title)).font(theme::bold(14.)));
}

fn heading(ui: &mut Ui, draw: &Draw<'_>, env: &EnvironmentId, issue: &LocalIssue) {
    let theme = draw.theme;
    let status = tone::issue_status(issue, draw.state.view.hosts.work(env));
    let stands = known(draw, env, issue).into_iter().next();
    titled(ui, draw, issue, |ui| {
        let ink = theme.tone(status.tone);
        let label = RichText::new(status.display()).size(11.).color(ink);
        if status.tone.class() == "run" {
            eframe::egui::Frame::NONE
                .fill(theme.var("--run-tint"))
                .corner_radius(10.)
                .inner_margin(eframe::egui::Margin::symmetric(8, 1))
                .show(ui, |ui| ui.label(label));
        } else {
            ui.label(label);
        }
        if let Some(since) = stands.and_then(|fact| fact.note) {
            ui.colored_label(theme.quiet, since);
        }
        let ink = theme.tone(tone::priority(issue.priority));
        ui.label(
            RichText::new(priority_label(issue.priority))
                .size(11.)
                .color(ink),
        );
    });
}

fn actions(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    listed: &Listed<'_>,
    issue: &LocalIssue,
    lent: Held<'_>,
    show_session: bool,
) {
    let Held {
        change,
        edit,
        editing,
    } = lent;
    let theme = draw.theme;
    let id = issue.id.clone();
    let free = !change.busy();
    let mut ask = None;
    ui.horizontal(|ui| {
        let mut priority = issue.priority;
        ui.add_enabled_ui(free, |ui| {
            let key = ("issue-priority", &issue.id);
            let of = edit::priorities();
            if parts::select_sized(ui, theme, editing, key, &mut priority, of, vec2(160., 28.)) {
                let order = Ask::OrderLocalIssue {
                    id: id.clone(),
                    priority: Some(priority),
                    after: None,
                    expected_after: None,
                };
                ask = Some((order, Then::Nothing));
            }
        });
        parts::to_right(ui, "actions", |ui| {
            if issue.state == LocalIssueState::Open
                && parts::compact(ui, theme, "Edit", free).clicked()
            {
                *edit = Some(edit::Edit::of(issue));
                draw.out.push(Msg::IssueEdit(Some(id.clone())));
            }
            if show_session
                && let Some(session) = &issue.session
                && parts::compact(ui, theme, "Open session", true).clicked()
            {
                draw.out.push(Msg::LocalIssuesClose);
                let session = session.clone();
                draw.out.push(Msg::ShowSession(listed.env.clone(), session));
            }
            if let Some(action) = lifecycle(ui, draw, issue, free) {
                ask = Some((action, Then::Nothing));
            }
            // The sheet opened on an issue that leaves the lists has nothing left.
            let alone = listed.sheet.selected.as_ref() == Some(&issue.id);
            if issue.state.can_hide() {
                let label = if issue.hidden { "Unhide" } else { "Hide" };
                if parts::compact(ui, theme, label, free).clicked() {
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
                && parts::compact_with_weight(
                    ui,
                    theme,
                    parts::Weight::Danger,
                    "Delete issue",
                    free,
                )
                .clicked()
            {
                let then = if alone { Then::Close } else { Then::Nothing };
                ask = Some((Ask::DeleteLocalIssue { id: id.clone() }, then));
            }
        });
    });
    if let Some((ask, then)) = ask {
        change.send(draw.state, listed.env, ask, then);
    }
}

fn lifecycle(ui: &mut Ui, draw: &Draw<'_>, issue: &LocalIssue, free: bool) -> Option<Ask> {
    let theme = draw.theme;
    let id = &issue.id;
    let mut ask = None;
    if matches!(issue.state, LocalIssueState::Open | LocalIssueState::Queued)
        && parts::compact(ui, theme, "Cancel", free).clicked()
    {
        ask = Some(Ask::CancelLocalIssue { id: id.clone() });
    }
    if issue.state.can_close() {
        if parts::compact(ui, theme, "Done", free).clicked() {
            ask = Some(Ask::DoneLocalIssue { id: id.clone() });
        }
        if parts::compact(ui, theme, "Close issue", free).clicked() {
            ask = Some(Ask::CloseLocalIssue { id: id.clone() });
        }
    }
    if issue.state.can_reopen() && parts::compact(ui, theme, "Reopen", free).clicked() {
        ask = Some(Ask::ReopenLocalIssue { id: id.clone() });
    }
    ask
}

#[derive(Default)]
pub(crate) struct Overview {
    target: Option<(EnvironmentId, String)>,
    card: Card,
    change: Change,
}

impl Overview {
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        env: &EnvironmentId,
        overview: &tsumugi_core::details::IssueOverview<'_>,
    ) {
        let issue = overview.record;
        if self
            .target
            .as_ref()
            .is_none_or(|(machine, id)| machine != env || *id != issue.id)
        {
            *self = Self {
                target: Some((env.clone(), issue.id.clone())),
                ..Default::default()
            };
        }
        let theme = draw.theme;
        self.change.pending.done();
        let free = !self.change.busy();
        titled(ui, draw, issue, |_| {});
        for fact in known(draw, env, issue) {
            issue_row(ui, draw, env, &fact, &overview.live, false);
        }
        if let Some(bot) = overview.bot {
            ui.horizontal(|ui| {
                let portrait = crate::pictures::Portrait::new(env, bot);
                let (rect, _) = ui.allocate_exact_size(
                    eframe::egui::Vec2::splat(20.),
                    eframe::egui::Sense::hover(),
                );
                draw.pictures
                    .portrait(ui, draw.state, &portrait, theme, rect);
                ui.strong(&bot.name);
            });
        } else if let Some(id) = &issue.bot {
            parts::note(ui, theme, id);
        }
        ui.horizontal_wrapped(|ui| {
            if overview.live.agents.is_empty()
                && matches!(
                    issue.state,
                    LocalIssueState::Done
                        | LocalIssueState::Closed
                        | LocalIssueState::Failed
                        | LocalIssueState::Cancelled
                )
                && let Some(id) = &issue.session
                && parts::compact(ui, theme, "Open session", true).clicked()
            {
                jump(draw, env, id, false);
            }
            let open = || Msg::LocalIssueShow(env.clone(), issue.id.clone());
            if parts::compact(ui, theme, "Open", true).clicked() {
                draw.out.push(open());
            }
            if issue.state == LocalIssueState::Open
                && parts::compact(ui, theme, "Edit", free).clicked()
            {
                draw.out
                    .extend([open(), Msg::IssueEdit(Some(issue.id.clone()))]);
            }
            if let Some(ask) = lifecycle(ui, draw, issue, free) {
                self.change.send(draw.state, env, ask, Then::Nothing);
            }
        });
        if matches!(
            issue.state,
            LocalIssueState::Open | LocalIssueState::Failed | LocalIssueState::Cancelled
        ) {
            let label = if issue.state == LocalIssueState::Open {
                "Start"
            } else {
                "Retry"
            };
            if super::expanded(ui, draw, issue, label) {
                let picks = self
                    .card
                    .picks
                    .get_or_insert_with(|| start::Picks::of(issue));
                picks.show(ui, draw, env, issue, &mut self.change, &mut false);
            }
        }
        self.change.pending.status(ui, theme);
        live_agents(
            ui,
            draw,
            env,
            &overview.live,
            &mut self.card.agents_expanded,
            false,
        );
        for dependency in &overview.after {
            let relation = if dependency.holds_back() {
                "Waits for"
            } else {
                "After"
            };
            let tag = dependency.tag().unwrap_or_default();
            if ui
                .link(format!("{relation}: {tag} {}", plain(&dependency.title)))
                .clicked()
            {
                draw.out
                    .push(Msg::LocalIssueShow(env.clone(), dependency.id.clone()));
            }
        }
        pulls(ui, draw, env, issue);
        ui.separator();
        crate::markdown::issue(ui, &issue.body, env, draw);
        self.card.history(ui, draw, env, issue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Shape};
    #[test]
    fn issue_agents_overview_only_shortens_long_trees_and_links_the_requester() {
        let issue: LocalIssue = serde_json::from_value(serde_json::json!({
            "id":"task","number":1,"dir":"/w","title":"Task","body":"","state":"done",
            "record":null,"session":null,"error":null,"schedule":null,
            "requester":{"session":tsumugi_model::SessionId::new(),"name":"Caller"}
        }))
        .unwrap();
        let agent = || IssueAgent {
            session_id: "a",
            name: "Worker",
            code: None,
            standing: tsumugi_core::standing::of_state(&tsumugi_model::State::Idle),
            is_leader: false,
            bot: None,
            depth: 0,
            parent_name: None,
        };
        for n in [0, 1, 9] {
            let overview = tsumugi_core::details::IssueOverview {
                record: &issue,
                bot: None,
                after: vec![],
                live: IssueAgents {
                    agents: (0..n).map(|_| agent()).collect(),
                    requester_live: Some(agent()),
                },
            };
            let state = crate::issues::State::default();
            let ctx = egui::Context::default();
            let theme = theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
            let mut pictures = crate::pictures::Pictures::default();
            theme::fonts(&ctx);
            let mut out = Vec::new();
            let mut panel = Overview::default();
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(400., 900.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let mut draw = Draw {
                            state: &state,
                            gpu: None,
                            theme: &theme,
                            pictures: &mut pictures,
                            out: &mut out,
                        };
                        panel.show(ui, &mut draw, &EnvironmentId::default(), &overview);
                    },
                );
                output.textures_delta.clear();
                output
            };
            let _ = frame(vec![]);
            let output = frame(vec![]);
            let texts: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect();
            assert_eq!(texts.contains(&"Agents"), n == 1);
            assert_eq!(texts.contains(&"Agents · 9"), n == 9);
            assert_eq!(texts.contains(&"3 more"), n == 9);
            assert!(texts.contains(&"idle"));
            let at = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "Caller" => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap();
            let _ = frame(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                let _ = frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            assert!(
                matches!(out.as_slice(),[Msg::ShowSession(_,id),Msg::Focus(Area::Console)] if id=="a")
            );
        }
    }

    #[test]
    fn facts_stand_below_one_another_in_line_with_the_text() {
        let state = crate::issues::State::default();
        let ctx = egui::Context::default();
        let theme = theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
        let mut pictures = crate::pictures::Pictures::default();
        let names = ["State", "Priority", "Created", "Edited", "Project", "Dir"];
        let mut left = 0.;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let draw = Draw {
                state: &state,
                gpu: None,
                theme: &theme,
                pictures: &mut pictures,
                out: &mut Vec::new(),
            };
            left = ui.max_rect().left();
            for label in names {
                let fact = Fact {
                    label,
                    value: "value".into(),
                    tone: (label == "State").then_some("run"),
                    note: None,
                };
                row(ui, &draw, &fact);
                assert_eq!(ui.max_rect().left(), left, "after {label}");
                assert_eq!(ui.min_rect().left(), left, "after {label}");
            }
        });
        let drawn: Vec<_> = (output.shapes.iter())
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos.x)),
                _ => None,
            })
            .collect();
        for label in names {
            let at = drawn.iter().find(|(text, _)| text == label);
            assert_eq!(at.map(|(_, x)| *x), Some(left), "{label} in {drawn:?}");
        }
        output.textures_delta.clear();
    }
}
