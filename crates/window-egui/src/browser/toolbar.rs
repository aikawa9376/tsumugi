//! The bar over a page: where it is, how to go elsewhere, its profile and
//! size, the search of its text and its downloads.
use super::{Pool, Sheet, chromium::Link, notes};
use crate::forms::parts;
use crate::{sidebar::Draw, theme};
use eframe::egui::{
    self, Align, ComboBox, Frame, Key, Layout, Margin, Response, RichText, Sense, Stroke, TextEdit,
    Ui, vec2,
};
use tsumugi_cef::Ask;
use tsumugi_core::{
    content::{BrowserId, WindowId},
    icons::Icon,
};
use tsumugi_window_shared::browser::{
    address::{name_of, target},
    downloads::State as Way,
    find::Outcome,
    profiles, reach, viewport,
};

/// The search bar of a page.
#[derive(Default)]
pub struct Find {
    query: String,
    status: String,
    /// The search the status will be of.
    call: u64,
    /// Whether the field takes the keys when it is next drawn.
    pub asked: bool,
}

impl Find {
    pub fn answered(&mut self, call: u64, answer: Option<&str>) {
        if call != self.call {
            return;
        }
        let outcome = answer.and_then(|a| serde_json::from_str::<Outcome>(a).ok());
        self.status = match outcome {
            _ if self.query.is_empty() => String::new(),
            Some(outcome) => outcome.label(),
            None => "This page cannot be searched".into(),
        };
    }

    fn run(&mut self, link: &Link, page: u64, calls: &mut u64, backwards: bool, fresh: bool) {
        *calls += 1;
        self.call = *calls;
        let query = serde_json::Value::from(self.query.as_str());
        link.ask(&Ask::Evaluate {
            page,
            call: self.call,
            script: format!("window.tsumugiFind.run({query},{backwards},{fresh})"),
        });
    }
}

/// A quiet button of one icon.
fn tool(ui: &mut Ui, draw: &mut Draw<'_>, icon: Icon, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26., 26.), Sense::click());
    let over = response.hovered() || response.has_focus();
    if over {
        let ground = draw.theme.var("--line-strong");
        ui.painter().rect_filled(rect, 6., ground);
    }
    let ink = draw.theme.var(if over { "--text" } else { "--text-2" });
    let at = egui::Rect::from_center_size(rect.center().round(), vec2(16., 16.));
    draw.pictures.icon(ui, icon, at, ink);
    let shown = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, shown, name));
    response.on_hover_text(name)
}

fn row(ui: &mut Ui, draw: &Draw<'_>, contents: impl FnOnce(&mut Ui)) {
    let line = draw.theme.var("--line");
    let framed = Frame::NONE
        .fill(draw.theme.var("--raised"))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(contents);
        });
    let rect = framed.response.rect;
    for y in [rect.top(), rect.bottom()] {
        ui.painter().hline(rect.x_range(), y, Stroke::new(1., line));
    }
}

pub(super) fn show(
    pool: &mut Pool,
    ui: &mut Ui,
    window: WindowId,
    id: BrowserId,
    draw: &mut Draw<'_>,
) {
    let mut load = None;
    let mut remake = None;
    let mut tool_used = None;
    let failed = pool.failed.as_ref().map(|(why, _)| why.clone());
    let starting = pool.starting.is_some();
    let Pool {
        link,
        sheets,
        shelves,
        calls,
        keys,
        fields,
        ..
    } = pool;
    let Some(sheet) = sheets.get_mut(&id) else {
        return;
    };
    let link = link.as_ref();
    Frame::NONE.inner_margin(6.).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            let page = sheet.page.name;
            let ask = |ask: Ask| {
                if let Some(link) = link.filter(|_| page != 0) {
                    link.ask(&ask);
                }
            };
            if tool(ui, draw, Icon::SquareArrowLeft, "Back").clicked() {
                ask(Ask::Back { page });
            }
            if tool(ui, draw, Icon::SquareArrowRight, "Forward").clicked() {
                ask(Ask::Forward { page });
            }
            let again = tool(
                ui,
                draw,
                Icon::Refresh,
                "Reload (Shift-click or right-click: past the cache)",
            );
            if again.clicked() || again.secondary_clicked() {
                let hard = again.secondary_clicked() || ui.input(|i| i.modifiers.shift);
                sheet.error.clear();
                let env = sheet.environment.clone();
                match reach::reload(&sheet.home, page == 0) {
                    reach::Reload::Through(home) => {
                        let home = home.to_owned();
                        match target(&home, |port| {
                            env.as_ref()
                                .map_or(Ok(port), |e| draw.state.forward_port(e, port))
                        }) {
                            Ok(url) => load = Some(url),
                            Err(why) => sheet.error = why,
                        }
                    }
                    reach::Reload::InPlace if page == 0 => {
                        load = Some(sheet.page.address.clone());
                    }
                    reach::Reload::InPlace => {
                        ask(Ask::Reload {
                            page,
                            bypass_cache: hard,
                        });
                    }
                }
            }
            let out = tool(
                ui,
                draw,
                Icon::ArrowUpRight,
                "Open this page in the system's browser",
            );
            if out.clicked() && target(&sheet.page.address, Ok).is_ok() {
                open([&sheet.page.address]);
            }
            let narrow = ui.max_rect().width() + 12. <= 760.;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if *keys == Some(page) && page != 0 && !narrow {
                    ui.label(
                        RichText::new("Ctrl+Shift+Esc: workspace")
                            .size(12.)
                            .color(draw.theme.quiet),
                    );
                }
                Frame::NONE
                    .fill(draw.theme.var("--raised"))
                    .corner_radius(6.)
                    .inner_margin(2)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        notes::tools(&mut tool_used, &sheet.feedback, ui, draw);
                    });
                ui.scope(|ui| {
                    ui.spacing_mut().interact_size.y = 26.;
                    ui.spacing_mut().button_padding = vec2(5., 3.);
                    let closed = &mut ui.visuals_mut().widgets.inactive;
                    closed.weak_bg_fill = draw.theme.var("--raised");
                    closed.bg_stroke = (1., draw.theme.var("--line")).into();
                    closed.corner_radius = 6.into();
                    sizes(ui, draw.theme, window, id);
                    if let Some(to) = profile(ui, draw.theme, window, id, sheet, fields) {
                        remake = Some(to);
                    }
                });
                let field = egui::Id::unique(("browser-address", window));
                fields.push(field);
                let typed = ui.add(
                    TextEdit::singleline(&mut sheet.typed)
                        .id(field)
                        .desired_width(ui.available_width())
                        .frame(
                            Frame::NONE
                                .inner_margin(Margin::symmetric(8, 5))
                                .fill(draw.theme.var("--raised"))
                                .stroke((1., draw.theme.var("--line")))
                                .corner_radius(6.),
                        )
                        .hint_text("Enter a URL, e.g. localhost:3000"),
                );
                if std::mem::take(&mut sheet.ask_address) {
                    typed.request_focus();
                    select_all(ui, field, &sheet.typed);
                }
                if typed.has_focus() {
                    *keys = None;
                }
                if typed.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let env = sheet.environment.clone();
                    match target(&sheet.typed, |port| {
                        env.as_ref()
                            .map_or(Ok(port), |e| draw.state.forward_port(e, port))
                    }) {
                        Ok(url) => {
                            let shown = match &env {
                                Some(env) => sheet
                                    .ports
                                    .shown(&url, |local| draw.state.work_port(env, local)),
                                None => url.clone(),
                            };
                            sheet.home = shown;
                            load = Some(url);
                        }
                        Err(why) => sheet.error = why,
                    }
                }
            });
        });
    });
    if let (Some(link), Some(mut find)) = (link, sheet.find.take()) {
        let mut open = true;
        let field = egui::Id::unique(("browser-find", window));
        fields.push(field);
        let page = sheet.page.name;
        let mut steps = Vec::new();
        ui.horizontal(|ui| {
            ui.add_space(8.);
            let said = ui.add(
                TextEdit::singleline(&mut find.query)
                    .id(field)
                    .desired_width(280.)
                    .hint_text("Find in the page"),
            );
            if std::mem::take(&mut find.asked) {
                said.request_focus();
                select_all(ui, field, &find.query);
            }
            if said.changed() {
                steps.push((false, true));
            }
            if said.lost_focus() {
                ui.input(|i| {
                    if i.key_pressed(Key::Enter) {
                        steps.push((i.modifiers.shift, false));
                    }
                    open &= !i.key_pressed(Key::Escape);
                });
                if !steps.is_empty() {
                    said.request_focus();
                }
            }
            ui.weak(&find.status);
            if tool(ui, draw, Icon::ChevronUp, "Previous match (Shift+Enter)").clicked() {
                steps.push((true, false));
            }
            if tool(ui, draw, Icon::ChevronDown, "Next match (Enter)").clicked() {
                steps.push((false, false));
            }
            if tool(ui, draw, Icon::X, "Close (Escape)").clicked() {
                open = false;
            }
        });
        for (backwards, fresh) in steps {
            find.run(link, page, calls, backwards, fresh);
        }
        if open {
            sheet.find = Some(find);
        } else {
            let script = "window.tsumugiFind?.stop()".into();
            link.ask(&Ask::Run { page, script });
            *keys = Some(page).filter(|page| *page != 0);
        }
    }
    let fail = draw.theme.var("--fail");
    if let Some(why) = failed {
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.colored_label(fail, format!("Browser could not start: {why}"));
            if parts::compact(ui, draw.theme, "Try again", true).clicked() {
                load = Some(sheet.typed.clone());
            }
        });
    } else if starting {
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.weak("Starting the browser…");
        });
    }
    if sheet.page.restore.is_some() {
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.weak("Loading again a page that was freed to save memory");
        });
    }
    if !sheet.error.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.colored_label(fail, &sheet.error);
        });
    }
    let mut dismissed = None;
    let shelf = shelves.entry(profiles::chosen(id)).or_default();
    for down in shelf.rows() {
        row(ui, draw, |ui| {
            ui.label(&down.name)
                .on_hover_text(down.path.display().to_string());
            ui.label(theme_small(match down.state {
                Way::Running => format!("Downloading from {}", name_of(&down.url)),
                Way::Done => "Downloaded".into(),
                Way::Failed => "Download failed".into(),
            }));
            let path = down.path.to_string_lossy();
            if down.state == Way::Done {
                if parts::compact(ui, draw.theme, "Open", true).clicked() {
                    open([&*path]);
                }
                if parts::compact(ui, draw.theme, "Show", true).clicked() {
                    open(["-R", &*path]);
                }
            }
            if down.state != Way::Running
                && parts::compact(ui, draw.theme, "Dismiss", true).clicked()
            {
                dismissed = Some(down.id);
            }
        });
    }
    if let Some(gone) = dismissed {
        shelf.dismiss(gone);
    }
    if let Some(to) = remake {
        let address = sheet.page.address.clone();
        let from = std::mem::take(&mut sheet.page);
        sheet.page.address.clone_from(&address);
        if let Some(link) = link.filter(|_| from.name != 0) {
            link.ask(&Ask::Close { page: from.name });
        }
        profiles::choose(id, to);
        load = Some(address).filter(|a| !a.is_empty());
    }
    if let Some(tool) = tool_used {
        notes::use_tool(pool, id, tool, draw, ui.ctx());
    }
    if let Some(url) = load {
        pool.load(id, &url);
        let page = pool.sheets.get(&id).map_or(0, |sheet| sheet.page.name);
        pool.keys = Some(page).filter(|page| *page != 0);
    }
}

fn theme_small(text: String) -> RichText {
    RichText::new(text).size(12.)
}

fn select_all(ui: &Ui, field: egui::Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), field);
}

fn sizes(ui: &mut Ui, theme: &theme::Theme, window: WindowId, id: BrowserId) {
    let now = viewport::chosen(id).unwrap_or("responsive");
    let mut to = now;
    let label = viewport::preset(now).map_or("Responsive", |p| p.label);
    ComboBox::from_id_salt(("browser-size", window))
        .selected_text(theme_small(label.into()))
        .show_ui(ui, |ui| {
            if parts::option(ui, theme, to == "responsive", "Responsive").clicked() {
                to = "responsive";
            }
            for preset in viewport::PRESETS {
                if parts::option(ui, theme, to == preset.id, preset.label).clicked() {
                    to = preset.id;
                }
            }
        });
    if to != now {
        viewport::choose(id, to);
    }
}

/// The profile the page is moved to, once another is chosen.
fn profile(
    ui: &mut Ui,
    theme: &theme::Theme,
    window: WindowId,
    id: BrowserId,
    sheet: &mut Sheet,
    fields: &mut Vec<egui::Id>,
) -> Option<Option<String>> {
    let now = profiles::chosen(id);
    if let Some(name) = &mut sheet.naming {
        let field = egui::Id::unique(("browser-profile-name", window));
        fields.push(field);
        let typed = ui.add(
            TextEdit::singleline(name)
                .id(field)
                .desired_width(140.)
                .hint_text("Profile name"),
        );
        if !typed.lost_focus() {
            if !typed.has_focus() {
                typed.request_focus();
            }
            return None;
        }
        if !ui.input(|i| i.key_pressed(Key::Enter)) {
            sheet.naming = None;
            return None;
        }
        return match profiles::make(name) {
            Ok(name) => {
                sheet.naming = None;
                sheet.error.clear();
                Some(Some(name))
            }
            Err(why) => {
                sheet.error = why;
                None
            }
        };
    }
    let mut to = now.clone();
    ComboBox::from_id_salt(("browser-profile", window))
        .selected_text(theme_small(
            now.clone().unwrap_or_else(|| profiles::DEFAULT.into()),
        ))
        .show_ui(ui, |ui| {
            if parts::option(ui, theme, to.is_none(), profiles::DEFAULT).clicked() {
                to = None;
            }
            for name in profiles::made() {
                if parts::option(ui, theme, to.as_ref() == Some(&name), &name).clicked() {
                    to = Some(name);
                }
            }
            if parts::option(ui, theme, false, "New profile…").clicked() {
                sheet.naming = Some(String::new());
            }
        });
    (to != now).then_some(to)
}

/// Opens local files and addresses through the desktop's own handlers.
fn open<const N: usize>(args: [&str; N]) {
    let args = args.map(std::ffi::OsString::from);
    let Some(mut command) = crate::open_command(&args) else {
        return;
    };
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// The bar of a window a script opened: the site it is at.
pub fn popup_title(address: &str, theme: &theme::Theme) -> RichText {
    RichText::new(name_of(address)).color(theme.var("--text-2"))
}
