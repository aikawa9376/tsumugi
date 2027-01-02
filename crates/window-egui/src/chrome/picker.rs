//! The picker that goes to a session or starts one. It only draws: what is
//! listed and what a key does are the core's.
use crate::theme::ScrollExt;
use crate::{
    pictures::Portrait,
    sidebar::Draw,
    theme::{self, Theme},
};
use eframe::egui::{
    self, Align2, Color32, FontId, Key, Rect, Role, Sense, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use tsumugi_core::{
    icons::Icon,
    msg::Msg,
    picker::{
        Choice, GoPicker, Line, ListState, Mark, Mode, Narrowing, Picking, Purpose,
        commands::{Field, Stage},
        fuzzy::Query,
        go_rows, labelled_lines, layouts, short, tree_rows,
    },
    settings::PickerSource,
    state::ViewState,
};
use tsumugi_window_shared::bot_picture;

const LINE: f32 = 28.;
pub(super) const LIST_MARGIN: egui::Margin = egui::Margin {
    left: 8,
    right: 12,
    top: 0,
    bottom: 0,
};
pub(super) const PAD: f32 = 8.;

/// The picker this window draws, when it is the one open.
pub fn open(view: &ViewState) -> Option<&Picking> {
    view.picker.open.as_ref()
}

/// A key while the picker is open: whether its field types with it, or else
/// the picker takes it.
pub fn types(picking: &Picking, key: Key, m: egui::Modifiers) -> bool {
    let (select_all, multiline) = match picking {
        Picking::Go(p) if p.mode == Mode::Tree => return false,
        Picking::Go(_) => (true, false),
        Picking::Layouts(l) => match &l.stage {
            layouts::Stage::List => (false, false),
            layouts::Stage::Name { .. } => (true, false),
            layouts::Stage::Delete(_) => return false,
        },
        Picking::Commands(c) => match &c.stage {
            Stage::Run(_) | Stage::Delete(_) => return false,
            Stage::Edit(e) => (true, e.field == Field::Command),
            Stage::List => (false, false),
        },
        Picking::CatchUp(_) => return false,
        _ => (false, false),
    };
    if m.alt {
        return false;
    }
    if m.ctrl || m.command {
        return matches!(
            key,
            Key::V | Key::X | Key::Z | Key::Backspace | Key::ArrowLeft | Key::ArrowRight
        ) || (key == Key::A && select_all);
    }
    !matches!(key, Key::Escape | Key::Tab)
        && (multiline
            || !matches!(
                key,
                Key::Enter | Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown
            ))
}

/// What a key the field does not type with asks of the picker.
pub fn press(picking: &Picking, key: tsumugi_model::Key) -> Option<Msg> {
    match picking {
        Picking::CatchUp(list) => super::catch_up::press(list, key),
        _ => Some(Msg::PickerKey(key)),
    }
}

fn mark(mark: Mark) -> (Icon, Option<&'static str>) {
    match mark {
        Mark::Terminal => (Icon::Terminal2, None),
        Mark::Session => (Icon::Message, Some("--hue-session")),
        Mark::Directory => (Icon::Folder, Some("--hue-repo")),
        Mark::Clone => (Icon::FolderDown, Some("--hue-repo")),
        Mark::Worktree | Mark::Branch => (Icon::GitBranch, Some("--hue-repo")),
        Mark::NewWorktree => (Icon::FolderPlus, Some("--hue-repo")),
        Mark::Project => (Icon::LayoutDashboard, Some("--hue-project")),
        Mark::Bot => (Icon::Message, Some("--hue-bot")),
        Mark::Resource => (Icon::Link, Some("--hue-port")),
        Mark::Issue(_) => (Icon::FileText, None),
        Mark::Scratch => (Icon::Notes, None),
        Mark::Owner => (Icon::BrandGithub, None),
        Mark::Help => (Icon::InfoCircle, None),
        Mark::File => (Icon::File, None),
        Mark::Action => (Icon::Keyboard, None),
        Mark::Conversation => (Icon::Search, None),
        Mark::BotFile => (Icon::FileText, None),
        Mark::Pair => (Icon::Server, None),
    }
}

#[test]
fn list_room_reserves_the_field_and_hints() {
    assert_eq!(list_room(1080.), 352.);
    assert_eq!(list_room(480.), 264.);
}

pub(super) fn list_room(height: f32) -> f32 {
    (height - 48. - 168.).clamp(64., 352.)
}

pub fn show(ctx: &egui::Context, draw: &mut Draw<'_>) {
    let view = &draw.state.view;
    let Some(picking) = open(view) else {
        return;
    };
    let room = ctx.content_rect().size();
    let response = crate::forms::parts::modal(draw.theme, "picker")
        .frame(
            crate::forms::parts::modal_frame(draw.theme).inner_margin(egui::Margin {
                left: 0,
                right: 0,
                top: 16,
                bottom: 8,
            }),
        )
        .show(ctx, |ui| {
            let limit = if matches!(picking, Picking::CatchUp(_)) {
                740.
            } else {
                640.
            };
            ui.set_width((room.x - 48.).clamp(178., limit) - 2.);
            ui.spacing_mut().item_spacing.y = 8.;
            let mut choice = None;
            match picking {
                Picking::Go(picker) => choice = go(ui, picker, draw),
                Picking::Resume(list) => super::lists::resume(ui, list, draw),
                Picking::Interrupted(list) => super::lists::interrupted(ui, list, draw),
                Picking::Notices(list) => super::lists::notices(ui, list, draw),
                Picking::Layouts(list) => super::lists::layouts(ui, list, draw),
                Picking::Commands(list) => super::lists::commands(ui, list, draw),
                Picking::CatchUp(list) => super::catch_up::show(ui, list, draw),
            }
            ui.separator();
            inset(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(16., 6.);
                    for hint in tsumugi_core::overlay::hints::picker_for_choice(
                        &view.chrome.keymap,
                        picking,
                        choice.as_ref(),
                    ) {
                        crate::theme::hint(ui, &hint.keys, hint.does, draw.theme);
                    }
                })
            });
        });
    let label = match picking {
        Picking::Go(_) => "Go picker",
        Picking::Resume(_) => "Resume session",
        Picking::Interrupted(_) => "Interrupted sessions",
        Picking::Notices(_) => "Notices",
        Picking::Layouts(_) => "Saved layouts",
        Picking::Commands(_) => "Commands",
        Picking::CatchUp(_) => "Catch up",
    };
    crate::a11y::dialog(&response.response, label);
    if response.should_close() {
        draw.out.push(Msg::PickerClose);
    }
}

pub(super) fn title(ui: &mut egui::Ui, text: &str) {
    inset(ui, |ui| {
        ui.label(egui::RichText::new(text).font(theme::bold(16.)))
    });
}

/// What stands over and under the list starts where its rows' words do.
pub(super) fn inset<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let side = egui::Margin::symmetric((8. + PAD) as i8, 0);
    egui::Frame::NONE.inner_margin(side).show(ui, add).inner
}

fn go(ui: &mut egui::Ui, picker: &GoPicker, draw: &mut Draw<'_>) -> Option<Choice> {
    let title = match picker.purpose {
        Purpose::Go => "Search sessions, directories and more",
        Purpose::Add => "Add a directory to the tree",
        Purpose::Shell => "Open a shell in a directory",
        Purpose::Neovim => "Open Neovim in a directory",
        Purpose::Attach(_) => "Attach a file of the worktree or a resource",
        Purpose::AttachIssue(_) => "Insert an issue",
    };
    self::title(ui, title);
    if picker.mode == Mode::List {
        field(ui, &picker.list, draw);
        scopes(ui, picker, draw);
        let aim = picker.aim();
        if aim.sources.contains(&PickerSource::Branches) {
            inset(ui, |ui| {
                ui.weak("Enter opens or creates the branch’s worktree · Ctrl+o switches this worktree to the branch")
            });
        }
        if aim.sources.contains(&PickerSource::Conversations) {
            inset(ui, |ui| {
                ui.weak(
                    "Search past conversations · Enter resumes a conversation or shows its session",
                )
            });
        }
    } else {
        inset(ui, |ui| {
            ui.weak("Directory tree · Click a folder icon to expand or collapse · Double-click or press Enter to choose")
        });
    }
    ui.add_space(4.);
    let height = list_room(ui.ctx().content_rect().height());
    let mut area = egui::ScrollArea::vertical();
    let id = egui::Id::unique("picker-search");
    let search = (picker.mode, picker.aim().scope, picker.list.query.clone());
    if ui
        .data(|d| d.get_temp::<(Mode, usize, String)>(id))
        .as_ref()
        != Some(&search)
    {
        ui.data_mut(|d| d.insert_temp(id, search));
        if picker.mode == Mode::List && picker.list.cursor == 0 {
            area = area.vertical_scroll_offset(0.);
        }
    }
    area.max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .content_margin(LIST_MARGIN)
        .show_scroll(ui, draw.theme, |ui| {
            let _selection = crate::motion::Selection::new(
                ui,
                "go",
                egui::Id::unique((
                    picker.mode == Mode::List,
                    picker.aim().scope,
                    &picker.list.query,
                )),
                draw.state.view.config.settings.smooth_selection,
            );
            match picker.mode {
                Mode::List => lines(ui, picker, draw),
                Mode::Tree => {
                    tree(ui, picker, draw);
                    None
                }
            }
        })
        .inner
}

pub(super) fn field(ui: &mut egui::Ui, list: &ListState, draw: &mut Draw<'_>) {
    let mut query = list.query.clone();
    let edit = egui::TextEdit::singleline(&mut query)
        .id(egui::Id::unique("picker-query"))
        .font(FontId::proportional(13.))
        .frame(
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(8, 7))
                .fill(draw.theme.var("--ground"))
                .stroke((1., draw.theme.accent))
                .corner_radius(6),
        )
        .desired_width(f32::INFINITY);
    let field = inset(ui, |ui| ui.add(edit));
    crate::a11y::field(&field, "Filter picker results");
    if !field.has_focus() {
        field.request_focus();
    }
    if query != list.query {
        draw.out.push(Msg::PickerQuery(query));
    }
}

fn scopes(ui: &mut egui::Ui, picker: &GoPicker, draw: &mut Draw<'_>) {
    if picker.purpose.directories_only() || picker.scopes.len() < 2 {
        return;
    }
    let shown = picker.aim().scope;
    inset(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (i, scope) in picker.scopes.iter().enumerate() {
                let on = i == shown;
                let theme = draw.theme;
                let name = ui.painter().layout_no_wrap(
                    scope.name.to_string(),
                    FontId::proportional(11.),
                    theme.var("--text-3"),
                );
                let prefix = ui.painter().layout_no_wrap(
                    scope.prefix.clone(),
                    FontId::proportional(11.),
                    theme.var("--text-3"),
                );
                let before = if scope.prefix.is_empty() {
                    0.
                } else {
                    prefix.size().x + 4.
                };
                let (slot, button) =
                    ui.allocate_exact_size(vec2(before + name.size().x + 18., 22.), Sense::click());
                crate::a11y::toggle(&button, on, &scope.name);
                if on {
                    ui.painter()
                        .rect_filled(slot, 10, theme.var("--accent-tint"));
                }
                let ink = if on {
                    theme.accent
                } else if button.hovered() || button.has_focus() {
                    theme.var("--text")
                } else {
                    theme.var("--text-3")
                };
                if before > 0. {
                    ui.painter().galley(
                        pos2(slot.left() + 9., slot.center().y - prefix.size().y * 0.5),
                        prefix,
                        theme.var("--text-3"),
                    );
                }
                ui.painter().galley_with_override_text_color(
                    slot.center() + vec2(before * 0.5, 0.) - name.size() * 0.5,
                    name,
                    ink,
                );
                if button.on_hover_text(&scope.prefix).clicked() {
                    draw.out.push(Msg::PickerScope(i));
                }
            }
        });
    });
}

pub(super) fn line_response(
    ui: &mut egui::Ui,
    identity: impl FnOnce() -> egui::Id,
    i: usize,
    on: bool,
    name: &str,
    theme: &Theme,
) -> (Rect, egui::Response) {
    let size = vec2(ui.available_width(), LINE);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, name));
    if on {
        crate::motion::Selection::row(
            ui,
            identity(),
            rect,
            theme.var("--select"),
            6,
            Some(theme.accent),
        );
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6, theme.var("--track"));
    }
    let id = egui::Id::unique("picker-cursor");
    if on && ui.data(|d| d.get_temp::<usize>(id)) != Some(i) {
        ui.data_mut(|d| d.insert_temp(id, i));
        ui.scroll_to_rect(rect, None);
    }
    (rect, response)
}

fn lines(ui: &mut egui::Ui, picker: &GoPicker, draw: &mut Draw<'_>) -> Option<Choice> {
    ui.spacing_mut().item_spacing.y = 0.;
    let view = &draw.state.view;
    let query = Query::new(&Narrowing::new(picker.aim().query).text);
    let choices = go_rows(picker, view);
    let rows = labelled_lines(&choices, &view.picker.home, |env| {
        (*env != view.hosts.environment).then(|| view.hosts.name(env))
    });
    if rows.is_empty() {
        let aim = picker.aim();
        if aim.sources.contains(&PickerSource::Conversations)
            && aim.query.trim().chars().count() < 2
        {
            ui.weak("Type at least two characters to search conversations");
        } else {
            ui.weak("Nothing matches");
        }
    }
    for (i, row) in rows.iter().enumerate() {
        if let Some(heading) = row.heading {
            ui.add_space(8.);
            ui.label(
                egui::RichText::new(heading)
                    .size(11.)
                    .color(draw.theme.var("--text-3")),
            );
        }
        let (rect, response) = line_response(
            ui,
            || egui::Id::unique((&row.name, &row.place, &row.badge)),
            i,
            i == picker.list.cursor,
            &row.name,
            draw.theme,
        );
        if response.clicked() {
            draw.out.push(Msg::PickerChoose(i));
        }
        if ui.is_rect_visible(rect) {
            paint(ui, rect, row, &query, draw);
        }
    }
    choices.into_iter().nth(picker.list.cursor)
}

fn paint(ui: &mut egui::Ui, rect: Rect, row: &Line, query: &Query, draw: &mut Draw<'_>) {
    let theme = draw.theme;
    let y = rect.center().y;
    if let Some(offer) = &row.bot {
        let size = bot_picture::ROW as f32;
        let slot = Rect::from_center_size(pos2(rect.left() + PAD + 8., y), vec2(size, size));
        let portrait = Portrait::new(&offer.environment, &offer.bot);
        draw.pictures
            .portrait(ui, draw.state, &portrait, theme, slot);
    } else {
        let (icon, hue) = mark(row.mark);
        let slot = Rect::from_center_size(pos2(rect.left() + PAD + 8., y), vec2(16., 16.));
        let ink = hue.map_or(theme.quiet, |h| theme.var(h));
        draw.pictures.icon(ui, icon, slot, ink);
    }
    let badge = ui.painter().text(
        pos2(rect.right() - PAD, y),
        Align2::RIGHT_CENTER,
        &row.badge,
        FontId::proportional(12.),
        match row.mark {
            Mark::Issue(state) => theme.tone(tsumugi_core::tone::local_issue_state(state)),
            _ => theme.quiet,
        },
    );
    let mut job = LayoutJob::default();
    let mut say = |text: &str, ink: Color32, font: FontId| {
        for part in query.highlight_path(text) {
            let ink = if part.matched { theme.accent } else { ink };
            let format = egui::text::TextFormat::simple(font.clone(), ink);
            job.append(&part.text, 0., format);
        }
    };
    let ink = ui.visuals().text_color();
    let font = match row.mark {
        Mark::Directory | Mark::Clone | Mark::File => FontId::monospace(13.),
        _ => FontId::proportional(13.),
    };
    if matches!(row.mark, Mark::Issue(_))
        && let Some(number) = &row.place
    {
        say(number, theme.quiet, FontId::monospace(13.));
        say("  ", ink, FontId::proportional(12.));
    }
    say(&crate::emoji::plain(&row.name), ink, font);
    if !matches!(row.mark, Mark::Issue(_))
        && let Some(place) = &row.place
    {
        say("  ", ink, FontId::proportional(12.));
        say(place, theme.quiet, FontId::proportional(12.));
    }
    let left = rect.left() + PAD + 28.;
    job.wrap = egui::text::TextWrapping::truncate_at_width((badge.left() - PAD - left).max(1.));
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(pos2(left, y - galley.size().y * 0.5), galley, ink);
}

fn tree(ui: &mut egui::Ui, picker: &GoPicker, draw: &mut Draw<'_>) {
    ui.spacing_mut().item_spacing.y = 0.;
    let work = draw.state.view.hosts.work(&picker.environment);
    for (i, row) in tree_rows(picker, work).into_iter().enumerate() {
        let name = if row.depth == 0 {
            short(&row.path, &picker.home)
        } else {
            tsumugi_core::content::file_name(&row.path)
        };
        let on = picker.filer.cursor() == Some(&row);
        let (rect, response) =
            line_response(ui, || egui::Id::unique(&row.path), i, on, &name, draw.theme);
        let left = rect.left() + PAD + row.depth as f32 * 16.;
        let icon = if picker.filer.is_expanded(&row) {
            Icon::FolderOpen
        } else {
            Icon::Folder
        };
        let slot = Rect::from_center_size(pos2(left + 8., rect.center().y), vec2(16., 16.));
        draw.pictures
            .icon(ui, icon, slot, draw.theme.var("--hue-repo"));
        let ink = ui.visuals().text_color();
        let font = FontId::monospace(13.);
        let name = theme::line(ui.painter(), &name, font, ink, rect.right() - left - 28.);
        ui.painter().galley(
            pos2(left + 26., rect.center().y - name.size().y * 0.5),
            name,
            ink,
        );
        let toggle = response
            .interact_pointer_pos()
            .is_some_and(|p| p.x >= left && p.x < left + 24.);
        if response.double_clicked() && !toggle {
            draw.out.push(Msg::PickerDir(row.path));
        } else if response.clicked() {
            draw.out.push(Msg::PickerFolder { row, toggle });
        }
    }
}

#[test]
fn text_editing_leaves_picker_shortcuts_and_resume_select_all_to_core() {
    let mut picker = GoPicker::default();
    let ctrl = egui::Modifiers::CTRL;
    let go = Picking::Go(Box::new(picker.clone()));
    let resume = Picking::Resume(Default::default());
    for key in [
        Key::V,
        Key::X,
        Key::Z,
        Key::Backspace,
        Key::ArrowLeft,
        Key::ArrowRight,
    ] {
        assert!(types(&go, key, ctrl));
        assert!(types(&resume, key, ctrl));
    }
    assert!(types(&go, Key::A, ctrl));
    assert!(!types(&resume, Key::A, ctrl));
    for key in [
        Key::G,
        Key::Enter,
        Key::C,
        Key::N,
        Key::P,
        Key::J,
        Key::K,
        Key::S,
        Key::E,
        Key::T,
        Key::O,
    ] {
        assert!(!types(&go, key, ctrl));
    }
    picker.toggle_mode();
    assert!(!types(&Picking::Go(Box::new(picker)), Key::V, ctrl));
}

#[test]
fn a_picker_s_shifted_actions_are_not_typed_into_its_field() {
    let held = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
    let go = Picking::Go(Box::default());
    for picking in [
        go,
        Picking::Resume(Default::default()),
        Picking::Notices(Default::default()),
    ] {
        for key in [Key::D, Key::E, Key::L, Key::M, Key::N, Key::Y] {
            assert!(!types(&picking, key, held), "{key:?}");
        }
    }
    assert!(types(&Picking::Go(Box::default()), Key::A, held));
}
