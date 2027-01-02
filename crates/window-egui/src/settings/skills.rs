//! The skills on the work machine: which there are and where they came from,
//! what one says, the ones tsumugi ships put in or brought up to date, and
//! skills other people published, added after the user confirmed what they
//! are. What the page decides is in `tsumugi_core::skills_page`.
use super::{values, widgets::Cx};
use crate::theme::ScrollExt;
use crate::{
    forms::parts::{self, Weight, button, failed, note, section},
    theme::Theme,
};
use eframe::egui::{self, RichText, Ui};
use std::{collections::VecDeque, sync::mpsc};
use tsumugi_core::skills_page::{self as page, Add, Filter, Form, OriginFilter};
use tsumugi_model::skills::{
    ShippedOutcome, SkillEntry, SkillInventory, SkillPreview, SkillProposal, SkillSearchResult,
};
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::link::refusal;

/// The place and the name of a skill.
type Named = (String, String);

enum Told {
    Listed(Answer),
    Previewed(Named, Answer),
    Deleted(Answer),
    Shipped(Answer),
    Added { installing: bool, answer: Answer },
    Searched(Answer),
}

/// What a change came to, told above the page until the next one.
enum Notice {
    Done(String),
    Failed(String),
}

/// A run of shipped skills, asked one place after another.
struct Run {
    left: VecDeque<Ask>,
    outcomes: Vec<ShippedOutcome>,
    /// It replaces what an earlier run left alone, whose report it amends.
    replacing: bool,
}

#[derive(Default)]
struct Search {
    query: String,
    searching: bool,
    results: Option<Result<Vec<SkillSearchResult>, String>>,
    /// Why the result picked last cannot be taken.
    refused: Option<String>,
}

pub struct Skills {
    answers: (mpsc::Sender<Told>, mpsc::Receiver<Told>),
    /// The frame the page was last drawn in: the skills are listed again
    /// when it is opened again.
    drawn: Option<u64>,
    inventory: Option<Result<SkillInventory, String>>,
    filter: Filter,
    /// The skill whose details are open.
    selected: Option<Named>,
    preview: Option<Result<SkillPreview, String>>,
    deleting: bool,
    notice: Option<Notice>,
    /// What the last run of shipped skills came to.
    report: Vec<ShippedOutcome>,
    run: Option<Run>,
    forcing: bool,
    /// The shipped skill being installed, and the places chosen for it.
    installing: Option<String>,
    chosen: Vec<String>,
    updating: bool,
    adding: Option<Add>,
    search: Search,
    /// A change is under way.
    busy: bool,
}

impl Default for Skills {
    fn default() -> Self {
        Self {
            answers: mpsc::channel(),
            drawn: None,
            inventory: None,
            filter: Filter::default(),
            selected: None,
            preview: None,
            deleting: false,
            notice: None,
            report: Vec::new(),
            run: None,
            forcing: false,
            installing: None,
            chosen: Vec::new(),
            updating: false,
            adding: None,
            search: Search::default(),
            busy: false,
        }
    }
}

/// A field with an accessible name.
fn field(ui: &mut Ui, theme: &Theme, name: &str, hint: &str, text: &mut String) -> egui::Response {
    let response = ui.add(
        egui::TextEdit::singleline(text)
            .id_salt(("skills", name))
            .hint_text(hint)
            .desired_width(320.)
            .margin(egui::Margin::ZERO)
            .frame(parts::boxed(theme)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    response
}

fn entered(ui: &Ui, response: &egui::Response) -> bool {
    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// A long text to be read, in a box that scrolls.
fn read(ui: &mut Ui, theme: &Theme, id: &str, text: &str) {
    let sides = egui::Margin::symmetric(0, 8);
    parts::boxed(theme).inner_margin(sides).show(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(320.)
            .content_margin(egui::Margin {
                left: 8,
                right: 12,
                ..Default::default()
            })
            .show_scroll(ui, theme, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(text).monospace().size(12.));
            });
    });
}

impl Skills {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let theme = cx.theme();
        let host = cx.draw.state.view.hosts.get(cx.env);
        if !values::writable(cx.draw.state, cx.env) {
            self.drawn = None;
            parts::card_note(ui, theme, "The work machine cannot be reached.");
            return;
        }
        if !page::supported(host.map(|host| &host.link)) {
            parts::card_note(
                ui,
                theme,
                "This work host is too old to manage skills from here. Update the work host, then open this page again.",
            );
            return;
        }
        let frame = ui.ctx().cumulative_frame_nr();
        if self.drawn.replace(frame).is_none_or(|at| at + 1 < frame) {
            self.reload(cx);
        }
        self.receive(cx);
        match &self.notice {
            Some(Notice::Done(text)) => parts::card_note(ui, theme, text),
            Some(Notice::Failed(text)) => parts::card_failed(ui, theme, text),
            None => {}
        }
        if self.updating {
            self.adding(ui, cx);
            return;
        }
        self.installed(ui, cx);
        self.shipped(ui, cx);
        self.adding(ui, cx);
    }

    fn reload(&self, cx: &Cx<'_, '_>) {
        cx.ask(&self.answers.0, Ask::ListSkills, Told::Listed);
    }

    fn receive(&mut self, cx: &Cx<'_, '_>) {
        while let Ok(told) = self.answers.1.try_recv() {
            match told {
                Told::Listed(Answer::Skills(found)) => {
                    let there = |(place, name): &Named| {
                        let mut entries = found.entries.iter();
                        entries.any(|e| e.place == *place && e.name == *name)
                    };
                    self.selected = self.selected.take().filter(there);
                    self.inventory = Some(Ok(found));
                }
                Told::Listed(other) => {
                    let text = refusal(other);
                    if matches!(self.inventory, Some(Ok(_))) {
                        self.notice = Some(Notice::Failed(text));
                    } else {
                        self.inventory = Some(Err(text));
                    }
                }
                Told::Previewed(of, answer) => {
                    // Another skill may have been opened meanwhile.
                    if self.selected.as_ref() == Some(&of) {
                        self.preview = Some(match answer {
                            Answer::SkillPreview(preview) => Ok(preview),
                            other => Err(refusal(other)),
                        });
                    }
                }
                Told::Deleted(answer) => {
                    (self.busy, self.deleting) = (false, false);
                    match answer {
                        Answer::SkillDeleted(done) => {
                            self.selected = None;
                            self.notice = Some(Notice::Done(page::deleted_notice(&done)));
                            self.reload(cx);
                        }
                        other => self.notice = Some(Notice::Failed(refusal(other))),
                    }
                }
                Told::Shipped(answer) => {
                    let Some(run) = &mut self.run else {
                        continue;
                    };
                    match answer {
                        Answer::ShippedSkills { outcomes } => run.outcomes.extend(outcomes),
                        other => {
                            self.notice = Some(Notice::Failed(refusal(other)));
                            run.left.clear();
                        }
                    }
                    self.next_shipped(cx);
                }
                Told::Added { installing, answer } => {
                    let Some(flow) = self.adding.take() else {
                        continue;
                    };
                    let next = if installing {
                        flow.installed(answer)
                    } else {
                        flow.resolved(answer)
                    };
                    let installed = matches!(next, Add::Installed(_));
                    self.adding = Some(next);
                    if installed {
                        self.reload(cx);
                    }
                }
                Told::Searched(answer) => {
                    self.search.searching = false;
                    self.search.results = Some(match answer {
                        Answer::SkillSearch { results } => Ok(results),
                        other => Err(refusal(other)),
                    });
                }
            }
        }
    }

    fn change_shipped(&mut self, cx: &Cx<'_, '_>, asks: Vec<Ask>, replacing: bool) {
        (self.busy, self.notice) = (true, None);
        self.run = Some(Run {
            left: asks.into(),
            outcomes: Vec::new(),
            replacing,
        });
        self.next_shipped(cx);
    }

    /// Asks the next of the run, or reports what came of each place.
    fn next_shipped(&mut self, cx: &Cx<'_, '_>) {
        let Some(run) = &mut self.run else {
            return;
        };
        if let Some(ask) = run.left.pop_front() {
            cx.ask(&self.answers.0, ask, Told::Shipped);
            return;
        }
        if let Some(run) = self.run.take() {
            self.report = if run.replacing {
                page::after_force(&self.report, run.outcomes)
            } else {
                run.outcomes
            };
        }
        (self.busy, self.forcing, self.installing) = (false, false, None);
        self.reload(cx);
    }

    /// Takes a step of adding a skill, and sends the ask it makes.
    fn advance(&mut self, cx: &Cx<'_, '_>, step: impl FnOnce(Add) -> (Add, Option<Ask>)) {
        let Some(current) = self.adding.take() else {
            return;
        };
        let (next, ask) = step(current);
        self.adding = Some(next);
        if let Some(ask) = ask {
            let installing = matches!(ask, Ask::InstallExternalSkill { .. });
            cx.ask(&self.answers.0, ask, move |answer| Told::Added {
                installing,
                answer,
            });
        }
    }

    fn installed(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        section(ui, theme, "Installed skills");
        let found = match &self.inventory {
            None => return parts::card_note(ui, theme, "Reading the skills on this machine…"),
            Some(Err(text)) => {
                parts::card_item(ui, theme, |ui| {
                    failed(ui, theme, &format!("Could not list the skills: {text}"));
                    if button(ui, theme, Weight::Plain, "Try again", true) {
                        self.reload(cx);
                    }
                });
                return;
            }
            Some(Ok(found)) => found,
        };
        let filter = &mut self.filter;
        let mut refresh = false;
        parts::unboxed(ui, theme, |ui| {
            ui.horizontal_wrapped(|ui| {
                let words = &mut filter.words;
                field(
                    ui,
                    theme,
                    "Search skills",
                    "Search name or description",
                    words,
                );
                let origins = OriginFilter::EVERY.map(|o| (o, o.label().to_owned()));
                parts::select(ui, theme, &mut false, "Origin", &mut filter.origin, origins);
                let every = std::iter::once((None, "All places".to_owned()));
                let places = found.places.iter();
                let places = places.map(|p| (Some(p.id.clone()), page::place_label(p)));
                let places = every.chain(places);
                parts::select(ui, theme, &mut false, "Place", &mut filter.place, places);
                refresh = button(ui, theme, Weight::Plain, "Refresh", true);
            });
        });
        let groups = page::grouped(found, filter);
        if groups.is_empty() {
            let why = if filter.narrows() {
                "No skill matches."
            } else {
                "No skills yet."
            };
            parts::card_note(ui, theme, why);
        }
        let mut check = None;
        let mut pressed = None;
        let (mut ask_delete, mut confirm, mut keep) = (false, false, false);
        let (busy, deleting) = (self.busy, self.deleting);
        for group in groups {
            let folder = group.place.folder.display();
            let unmade = if group.place.exists {
                ""
            } else {
                " · not made yet"
            };
            parts::subsection(
                ui,
                theme,
                &group.place.label,
                Some(&format!("{folder}{unmade}")),
            );
            for entry in group.entries {
                parts::card_item_compact(ui, theme, |ui| {
                    let of = (entry.place.clone(), entry.name.clone());
                    let open = self.selected.as_ref() == Some(&of);
                    let head = format!("{} · {}", entry.name, page::origin_label(&entry.origin));
                    let row = crate::forms::parts::option(ui, theme, open, head);
                    let row = match page::origin_detail(&entry.origin) {
                        Some(detail) => row.on_hover_text(detail),
                        None => row,
                    };
                    note(ui, theme, &entry.description);
                    if row.clicked() {
                        pressed = Some(of);
                    }
                    if open {
                        Self::details(ui, theme, entry, self.preview.as_ref());
                        if deleting {
                            egui::Frame::new()
                                .stroke((1., theme.var("--fail")))
                                .corner_radius(8.)
                                .inner_margin(12.)
                                .show(ui, |ui| {
                                    let asks = format!("Delete {}?", entry.name);
                                    ui.label(RichText::new(asks).font(crate::theme::bold(13.)));
                                    note(ui, theme, &page::delete_consequence(entry));
                                    ui.horizontal(|ui| {
                                        confirm =
                                            button(ui, theme, Weight::Danger, "Delete", !busy);
                                        keep = button(ui, theme, Weight::Plain, "Keep", !busy);
                                    });
                                });
                        } else {
                            if entry.updatable
                                && matches!(
                                    entry.origin,
                                    tsumugi_model::skills::Origin::External { .. }
                                )
                                && page::updates_supported(
                                    cx.draw.state.view.hosts.get(cx.env).map(|h| &h.link),
                                )
                                && button(
                                    ui,
                                    theme,
                                    Weight::Plain,
                                    "Check for updates",
                                    !busy && self.adding.is_none(),
                                )
                            {
                                check = Some((entry.place.clone(), entry.name.clone()));
                            }
                            ask_delete = button(ui, theme, Weight::Danger, "Delete…", !busy);
                        }
                    }
                });
            }
        }
        if let Some((place, name)) = check {
            self.updating = true;
            self.adding = Some(Add::Resolving {
                form: Form {
                    target: place.clone(),
                    source: name.clone(),
                    ..Form::default()
                },
            });
            cx.ask(
                &self.answers.0,
                Ask::CheckSkillUpdate { place, name },
                |answer| Told::Added {
                    installing: false,
                    answer,
                },
            );
        }
        self.deleting = (self.deleting || ask_delete) && !keep;
        if confirm && let Some((place, name)) = self.selected.clone() {
            self.busy = true;
            let delete = Ask::DeleteSkill { place, name };
            cx.ask(&self.answers.0, delete, Told::Deleted);
        }
        if let Some(of) = pressed {
            self.select(cx, of);
        }
        if refresh {
            self.reload(cx);
        }
    }

    /// Opens the details of a skill, or closes them when they are open.
    fn select(&mut self, cx: &Cx<'_, '_>, of: Named) {
        self.deleting = false;
        if self.selected.as_ref() == Some(&of) {
            self.selected = None;
            return;
        }
        self.selected = Some(of.clone());
        self.preview = None;
        let (place, name) = of.clone();
        let preview = Ask::PreviewSkill { place, name };
        cx.ask(&self.answers.0, preview, |answer| {
            Told::Previewed(of, answer)
        });
    }

    fn details(
        ui: &mut Ui,
        theme: &Theme,
        entry: &SkillEntry,
        preview: Option<&Result<SkillPreview, String>>,
    ) {
        note(ui, theme, &entry.path.display().to_string());
        if let Some(text) = page::origin_detail(&entry.origin) {
            note(ui, theme, &text);
        }
        if let Some(text) = &entry.note {
            note(ui, theme, text);
        }
        match preview {
            None => note(ui, theme, "Reading SKILL.md…"),
            Some(Err(text)) => failed(ui, theme, &format!("Could not read SKILL.md: {text}")),
            Some(Ok(preview)) => {
                read(ui, theme, "skill preview", &preview.text);
                if preview.truncated {
                    let size = page::size_label(preview.bytes);
                    let cut = format!("Only the start is shown: SKILL.md is {size}.");
                    note(ui, theme, &cut);
                }
            }
        }
    }

    /// The skills tsumugi ships: how each stands in each place.
    fn shipped(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        let Some(Ok(found)) = &self.inventory else {
            return;
        };
        section(ui, theme, "Skills that come with tsumugi");
        parts::card_note(
            ui,
            theme,
            "Each is a short note telling an agent when to use it; the guide itself follows tsumugi. A copy you changed is never touched unless you ask.",
        );
        let busy = self.busy;
        let mut run = None;
        parts::card_item(ui, theme, |ui| {
            if button(ui, theme, Weight::Plain, "Update all shipped skills", !busy) {
                run = Some((vec![page::update_all_ask()], false));
            }
        });
        for skill in &found.shipped {
            parts::card_item_compact(ui, theme, |ui| {
                ui.push_id(&skill.name, |ui| {
                    ui.label(RichText::new(&skill.name).font(crate::theme::bold(13.)));
                    note(ui, theme, &skill.description);
                    for s in &skill.places {
                        let place = page::place_of(found, &s.place);
                        let place = place.map_or(s.place.clone(), page::place_label);
                        let standing = page::standing_label(s.standing);
                        note(ui, theme, &format!("{place}: {standing}"));
                    }
                    if self.installing.as_ref() != Some(&skill.name) {
                        if button(ui, theme, Weight::Plain, "Install to…", !busy) {
                            self.chosen.clear();
                            self.installing = Some(skill.name.clone());
                        }
                        return;
                    }
                    for place in &found.places {
                        let mut on = self.chosen.contains(&place.id);
                        if parts::check(ui, &mut on, page::place_label(place)).changed() {
                            self.chosen.retain(|id| *id != place.id);
                            if on {
                                self.chosen.push(place.id.clone());
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        let ready = !busy && !self.chosen.is_empty();
                        if button(ui, theme, Weight::Primary, "Install", ready)
                            && let Some(ask) = page::install_ask(&skill.name, &self.chosen)
                        {
                            run = Some((vec![ask], false));
                        }
                        if button(ui, theme, Weight::Plain, "Cancel", true) {
                            self.installing = None;
                        }
                    });
                });
            });
        }
        for outcome in &self.report {
            let line = page::outcome_line(outcome, found);
            if page::outcome_failed(outcome) {
                parts::card_failed(ui, theme, &line);
            } else {
                parts::card_note(ui, theme, &line);
            }
        }
        let left = page::force_asks(&self.report);
        if !left.is_empty() {
            parts::card_item(ui, theme, |ui| {
                if !self.forcing {
                    let label = "Replace the copies left alone…";
                    self.forcing = button(ui, theme, Weight::Plain, label, !busy);
                } else {
                    ui.label(
                        RichText::new("Replace the copies that were left alone?")
                            .font(crate::theme::bold(13.)),
                    );
                    note(
                        ui,
                        theme,
                        "Each is moved whole to a backup first, and the result tells where, so what you changed is not lost.",
                    );
                    ui.horizontal(|ui| {
                        if button(ui, theme, Weight::Danger, "Replace", !busy) {
                            run = Some((left, true));
                        }
                        if button(ui, theme, Weight::Plain, "Keep", !busy) {
                            self.forcing = false;
                        }
                    });
                }
            });
        }
        if let Some((asks, replacing)) = run {
            self.change_shipped(cx, asks, replacing);
        }
    }

    /// Adding a skill other people published, step by step, up to the
    /// confirmation that alone installs it.
    fn adding(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        let Some(Ok(found)) = &self.inventory else {
            return;
        };
        section(
            ui,
            theme,
            if self.updating {
                "Check for updates"
            } else {
                "Add a skill from a repository"
            },
        );
        let (mut start, mut resolve, mut back, mut done) = (None, false, false, false);
        let (mut confirm, mut search, mut choose) = (false, false, None);
        match &mut self.adding {
            None => {
                parts::card_item(ui, theme, |ui| {
                    note(
                        ui,
                        theme,
                        "Skills other people published on GitHub, found here or by name. Nothing is written until you have read what it would do and confirmed.",
                    );
                    let ready = !found.places.is_empty();
                    if button(ui, theme, Weight::Plain, "Add a skill…", ready) {
                        let target = page::default_target(found).map(|p| p.id.clone());
                        start = Some(target.unwrap_or_default());
                    }
                });
            }
            Some(Add::Naming { error, .. }) if self.updating => {
                parts::card_item(ui, theme, |ui| {
                    if let Some(text) = error {
                        failed(ui, theme, text);
                    }
                    done = button(ui, theme, Weight::Plain, "Back", true);
                });
            }
            Some(Add::Naming { form, error }) => {
                if let Some(text) = error {
                    parts::card_failed(ui, theme, text);
                }
                let before = form.clone();
                (resolve, search, done) = Self::naming(ui, theme, found, form, &mut self.search);
                if *form != before {
                    *error = None;
                }
            }
            Some(Add::Resolving { form }) => {
                parts::card_note(ui, theme, &format!("Reading {}…", form.source.trim()));
            }
            Some(Add::Choosing {
                source,
                commit,
                candidates,
                ..
            }) => {
                parts::card_item(ui, theme, |ui| {
                    let asks = format!("{source} holds several skills at {commit}. Which one?");
                    note(ui, theme, &asks);
                    for candidate in candidates {
                        if button(ui, theme, Weight::Plain, &candidate.name, true) {
                            choose = Some(candidate.clone());
                        }
                        note(ui, theme, &candidate.path);
                    }
                    back = button(ui, theme, Weight::Plain, "Back", true);
                });
            }
            Some(Add::Reviewing {
                proposal, error, ..
            }) => {
                parts::card_item(ui, theme, |ui| {
                    if let Some(text) = error {
                        failed(ui, theme, text);
                    }
                    (confirm, back) = Self::review(ui, theme, proposal, false);
                });
            }
            Some(Add::Installing { proposal, .. }) => {
                parts::card_item(ui, theme, |ui| {
                    Self::review(ui, theme, proposal, true);
                });
            }
            Some(Add::Installed(installed)) => {
                parts::card_item(ui, theme, |ui| {
                    let said = format!(
                        "Installed {}: {} files, {}.",
                        installed.folder.display(),
                        installed.files,
                        page::size_label(installed.bytes)
                    );
                    note(ui, theme, &said);
                    if let Some(path) = &installed.backup {
                        note(
                            ui,
                            theme,
                            &format!("Previous copy saved at {}", path.display()),
                        );
                    }
                    done = button(ui, theme, Weight::Plain, "Done", true);
                });
            }
        }
        if let Some(target) = start {
            self.adding = Some(Add::start(target));
            self.search = Search::default();
        }
        if search {
            let query = self.search.query.trim().to_owned();
            self.search.searching = true;
            cx.ask(&self.answers.0, Ask::SearchSkills { query }, Told::Searched);
        }
        if resolve {
            self.advance(cx, Add::resolve);
        }
        if let Some(candidate) = choose {
            self.advance(cx, |flow| flow.choose(&candidate));
        }
        if confirm {
            self.advance(cx, Add::confirm);
        }
        if back && !self.updating {
            self.adding = self.adding.take().and_then(Add::back);
        }
        if done || back && self.updating {
            self.updating = false;
            self.adding = None;
        }
    }

    /// Naming the skill: typed, or found by searching skills.sh, and where
    /// it goes. Whether to read the repository, to search and to leave.
    fn naming(
        ui: &mut Ui,
        theme: &Theme,
        found: &SkillInventory,
        form: &mut Form,
        search: &mut Search,
    ) -> (bool, bool, bool) {
        let (mut resolve, mut ask, mut cancel) = (false, false, false);
        let takes = "owner/repo, owner/repo/folder, or a GitHub address";
        parts::row(ui, theme, "Repository", "", |ui| {
            let response = field(ui, theme, "Repository", takes, &mut form.source);
            if response.changed() {
                form.skill = None;
            }
            resolve = entered(ui, &response);
        });
        if let Some(skill) = &form.skill {
            parts::card_note(ui, theme, &format!("Skill: {skill}"));
        }
        parts::row(ui, theme, "Or search skills.sh", "", |ui| {
            let ready = !search.searching && !search.query.trim().is_empty();
            ask = button(ui, theme, Weight::Plain, "Search", ready);
            let name = "Search skills.sh";
            let response = field(ui, theme, name, "pdf, react, testing…", &mut search.query);
            ask |= ready && entered(ui, &response);
        });
        match &search.results {
            None => {}
            Some(Err(text)) => parts::card_failed(ui, theme, &format!("Could not search: {text}")),
            Some(Ok(list)) if list.is_empty() => parts::card_note(ui, theme, "Nothing found."),
            Some(Ok(list)) => {
                for result in list {
                    parts::card_item_compact(ui, theme, |ui| {
                        let mut name = format!("{} · {}", result.name, result.source);
                        if let Some(installs) = result.installs {
                            name += &format!(" · {installs} installs");
                        }
                        if !result.fetchable {
                            name += " · not on GitHub";
                        }
                        let picked = ui
                            .add_enabled_ui(result.fetchable, |ui| {
                                parts::option(ui, theme, false, name)
                            })
                            .inner
                            .on_disabled_hover_text("Not on GitHub, so tsumugi cannot fetch it")
                            .clicked();
                        if picked {
                            search.refused = form.pick(result).err();
                        }
                    });
                }
            }
        }
        if let Some(text) = &search.refused {
            parts::card_failed(ui, theme, text);
        }
        parts::row(ui, theme, "Place", "", |ui| {
            let places = found.places.iter();
            let places = places.map(|p| (p.id.clone(), page::place_label(p)));
            let name = "Place the skill goes to";
            parts::select(ui, theme, &mut false, name, &mut form.target, places);
        });
        parts::row(ui, theme, "Folder name", "", |ui| {
            let hint = "the skill's own, unless another is needed";
            field(ui, theme, "Folder name", hint, &mut form.name);
        });
        parts::card_item(ui, theme, |ui| {
            ui.horizontal(|ui| {
                resolve |= button(ui, theme, Weight::Primary, "Read the repository", true);
                cancel = button(ui, theme, Weight::Plain, "Cancel", true);
            });
        });
        (resolve, ask, cancel)
    }

    /// What installing would do, which only a click here sends, and the
    /// skill itself, which an agent will read as instructions. Whether to
    /// install and to go back.
    fn review(ui: &mut Ui, theme: &Theme, proposal: &SkillProposal, busy: bool) -> (bool, bool) {
        let ok = page::can_confirm(proposal);
        let token = &proposal.token;
        let asks = format!(
            "{} {}?",
            if token.update.is_some() {
                "Update"
            } else {
                "Install"
            },
            token.name
        );
        ui.label(RichText::new(asks).font(crate::theme::bold(13.)));
        let folder = proposal.folder.display().to_string();
        let mut facts = vec![
            ("Repository", token.source.to_string()),
            ("Commit", token.commit.to_string()),
        ];
        if let Some(reference) = &proposal.reference {
            facts.push(("Branch or tag", reference.to_string()));
        }
        facts.push(("Folder written", folder));
        if !proposal.description.is_empty() {
            facts.push(("Description", proposal.description.clone()));
        }
        for (label, value) in facts {
            note(ui, theme, &format!("{label}: {value}"));
        }
        if let Some(summary) = page::update_summary(proposal) {
            ui.label(RichText::new(summary).color(theme.var("--wait")));
        }
        for conflict in &proposal.conflicts {
            let blocks = if conflict.blocking {
                " — blocks the install. "
            } else {
                " — "
            };
            let label = page::conflict_label(conflict.kind);
            let line = format!("{label}{blocks}{}", conflict.message);
            if conflict.blocking {
                failed(ui, theme, &line);
            } else {
                ui.label(RichText::new(line).size(12.).color(theme.var("--wait")));
            }
        }
        let count = proposal.files.len();
        let size = page::size_label(proposal.total_bytes);
        note(ui, theme, &format!("Files ({count}, {size})"));
        for file in &proposal.files {
            ui.label(RichText::new(page::file_line(file)).monospace().size(12.));
        }
        note(ui, theme, "SKILL.md");
        read(ui, theme, "proposed skill", &proposal.skill_md);
        ui.label(
            RichText::new(
                "A skill written by someone else is read by your agents as instructions, and can tell them to do things you did not ask for, such as run commands or send what they find. Read the whole of SKILL.md and the files above before you install it.",
            )
            .size(12.)
            .color(theme.var("--wait")),
        );
        let (mut confirm, mut back) = (false, false);
        ui.horizontal(|ui| {
            let label = if busy {
                "Installing…"
            } else {
                page::confirm_label(proposal)
            };
            confirm = button(ui, theme, Weight::Primary, label, ok && !busy);
            back = button(ui, theme, Weight::Plain, "Back", !busy);
        });
        (confirm, back)
    }
}
