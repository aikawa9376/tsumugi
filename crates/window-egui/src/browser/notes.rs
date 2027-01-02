//! Elements picked on a page and stills drawn on, handed to the prompt of a
//! session: the card a note is written on, the tray of notes and their going.

use super::{
    Pool,
    agent::{self, Hands},
    markup::{self, Markup},
};
use crate::theme::ScrollExt;
use crate::{
    forms::parts::{self, Weight, button},
    sidebar::Draw,
    theme,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use eframe::egui::{
    self, Align, Align2, ComboBox, Id, Key, Layout, Modifiers, Rect, RichText, ScrollArea, Stroke,
    StrokeKind, TextEdit, Ui, pos2, vec2,
};
use std::{path::PathBuf, time::Duration};
use tsumugi_cef::{Ask, PageId};
use tsumugi_core::{
    content::{Area, BrowserId, Tab, WindowId},
    icons::Icon,
    msg::Msg,
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask as HostAsk};
use tsumugi_window_shared::browser::{
    annotations::{self, Element, Intent, Note, Pick, Selection},
    capture::crop,
    feedback::{destination, sessions},
};

/// How many notes a page holds.
const MOST: usize = 20;

/// An element picked, waiting for what is to be written on it.
struct Draft {
    key: u64,
    element: Element,
    image: Option<Vec<u8>>,
    image_error: Option<String>,
    comment: String,
    intent: Intent,
    /// Whether the field takes the keys when it is next drawn.
    ask: bool,
}

/// The note being changed in the tray.
struct Edit {
    id: u64,
    text: String,
    intent: Intent,
}

/// What a page's feedback holds.
#[derive(Default)]
pub struct Feedback {
    pub selection: Selection,
    items: Vec<Note>,
    next: u64,
    draft: Option<Draft>,
    /// Whether an element, or the page, is being photographed.
    capturing: bool,
    pub drawing: Option<Markup>,
    folded: bool,
    details: bool,
    chosen: String,
    edit: Option<Edit>,
    /// Whether something is on its way to the prompt.
    busy: bool,
    error: String,
}

impl Feedback {
    /// Whether nothing would be lost with the page.
    pub fn idle(&self) -> bool {
        self.items.is_empty()
            && !self.selection.armed
            && self.draft.is_none()
            && self.drawing.is_none()
            && !self.capturing
    }

    /// Whether what lies over the page takes the pointer from it.
    pub fn covers(&self) -> bool {
        self.draft.is_some() || self.drawing.is_some()
    }

    /// The numbers the page draws on the elements picked follow the notes.
    fn marks(&self) -> String {
        let keys: Vec<_> = self.items.iter().map(|n| n.key.to_string()).collect();
        format!("window.tsumugiInspector?.marks([{}])", keys.join(","))
    }

    fn note(&mut self, note: Note) {
        self.items.push(note);
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

impl Pool {
    pub(super) fn run(&mut self, page: PageId, script: String) {
        if let Some(link) = &self.link
            && page != 0
        {
            link.ask(&Ask::Run { page, script });
        }
    }

    /// Starts or ends the picking of elements on the page of `id`.
    fn pick_on(&mut self, id: BrowserId, grab: bool, on: bool) {
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return;
        };
        if on && sheet.feedback.items.len() >= MOST {
            sheet.error = "Remove an annotation before selecting more elements".into();
            return;
        }
        if on {
            sheet.error.clear();
            sheet.feedback.selection.armed = true;
            sheet.feedback.selection.grab = grab;
        } else {
            sheet.feedback.selection.stop();
        }
        let page = sheet.page.name;
        self.run(page, format!("window.tsumugiInspector?.set({on})"));
    }
}

/// The buttons of the toolbar, drawn from the right.
pub(super) fn tools(
    chosen: &mut Option<Tool>,
    feedback: &Feedback,
    ui: &mut Ui,
    draw: &mut Draw<'_>,
) {
    let selection = &feedback.selection;
    for (tool, icon, name, on) in [
        (
            Tool::Draw,
            Icon::Pencil,
            "Draw on a screenshot of the page and add it to the prompt",
            feedback.drawing.is_some(),
        ),
        (
            Tool::Grab,
            Icon::Pointer,
            "Grab: pick one element and add it to the prompt as it is",
            selection.armed && selection.grab,
        ),
        (
            Tool::Annotate,
            Icon::Crosshair,
            "Annotate: pick page elements and write what to change for each (Escape finishes)",
            selection.armed && !selection.grab,
        ),
    ] {
        if markup::icon_button(ui, draw, icon, name, on, true) {
            *chosen = Some(tool);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Annotate,
    Grab,
    Draw,
}

/// What a button of the toolbar does.
pub(super) fn use_tool(
    pool: &mut Pool,
    id: BrowserId,
    tool: Tool,
    draw: &mut Draw<'_>,
    ctx: &egui::Context,
) {
    let Some(sheet) = pool.sheets.get(&id) else {
        return;
    };
    let selection = &sheet.feedback.selection;
    match tool {
        Tool::Annotate | Tool::Grab => {
            let grab = tool == Tool::Grab;
            let on = !(selection.armed && selection.grab == grab);
            pool.pick_on(id, grab, on);
        }
        Tool::Draw => {
            if sheet.feedback.drawing.is_some() || sheet.feedback.capturing {
                return;
            }
            let (page, url) = (sheet.page.name, sheet.page.address.clone());
            pool.pick_on(id, false, false);
            if page == 0 || url.is_empty() || url == "about:blank" {
                if let Some(sheet) = pool.sheets.get_mut(&id) {
                    sheet.error = "Open a page to draw on".into();
                }
                return;
            }
            let Some(runtime) = &draw.state.runtime else {
                return;
            };
            if let Some(sheet) = pool.sheets.get_mut(&id) {
                sheet.error.clear();
                sheet.feedback.capturing = true;
            }
            pool.keys = None;
            let hands = pool.hands(ctx);
            runtime.spawn(async move {
                let shot = agent::capture(&hands, id, page, &url, None).await;
                let _ = hands
                    .on(move |pool, _, _| {
                        let Some(sheet) = pool.sheets.get_mut(&id) else {
                            return;
                        };
                        sheet.feedback.capturing = false;
                        match shot.and_then(|png| Markup::new(&png, url)) {
                            Ok(still) => sheet.feedback.drawing = Some(still),
                            Err(why) => sheet.error = why,
                        }
                    })
                    .await;
            });
        }
    }
}

/// Takes in the next element the page told of, once the one before it has its
/// note.
pub(super) fn take_in(pool: &mut Pool, id: BrowserId, draw: &mut Draw<'_>, ctx: &egui::Context) {
    let Some(sheet) = pool.sheets.get_mut(&id) else {
        return;
    };
    let feedback = &mut sheet.feedback;
    if feedback.draft.is_some() || feedback.capturing {
        return;
    }
    let Some(runtime) = &draw.state.runtime else {
        return;
    };
    let Some(Pick { key, element }) = feedback.selection.pending.pop_front() else {
        return;
    };
    // A grab has stopped the picking; the page is told.
    let grab = feedback.selection.grab;
    feedback.capturing = true;
    let page = sheet.page.name;
    pool.keys = None;
    let hands = pool.hands(ctx);
    runtime.spawn(async move {
        let (image, image_error) = match photograph(&hands, id, page, &element).await {
            Ok(image) => (Some(image), None),
            Err(why) => (None, Some(why)),
        };
        let _ = hands
            .on(move |pool, draw, ctx| {
                let Some(sheet) = pool.sheets.get_mut(&id) else {
                    return;
                };
                sheet.feedback.capturing = false;
                if !grab {
                    sheet.feedback.draft = Some(Draft {
                        key,
                        element,
                        image,
                        image_error,
                        comment: String::new(),
                        intent: Intent::Change,
                        ask: true,
                    });
                    return;
                }
                let note = Note {
                    id: sheet.feedback.id(),
                    key,
                    element,
                    comment: String::new(),
                    intent: Intent::Change,
                    grab: true,
                    image,
                    image_error,
                };
                sheet.feedback.note(note.clone());
                sheet.feedback.selection.stop();
                let marks = sheet.feedback.marks();
                let page = sheet.page.name;
                pool.run(page, "window.tsumugiInspector?.set(false)".into());
                pool.run(page, marks);
                send(pool, id, vec![note], draw, ctx);
            })
            .await;
    });
}

/// The picture of `element` alone, without the markers of earlier picks.
async fn photograph(
    hands: &Hands,
    id: BrowserId,
    page: PageId,
    element: &Element,
) -> Result<Vec<u8>, String> {
    let cover = |on: bool| {
        hands.on(move |pool, _, _| pool.run(page, format!("window.tsumugiInspector?.cover({on})")))
    };
    cover(true).await?;
    tokio::time::sleep(Duration::from_millis(60)).await;
    let shot = agent::capture(hands, id, page, &element.url, None).await;
    cover(false).await?;
    let data = shot?;
    let element = element.clone();
    tokio::task::spawn_blocking(move || {
        let png = STANDARD.decode(data).map_err(|e| e.to_string())?;
        let image = image::load_from_memory(&png).map_err(|e| e.to_string())?;
        crop(&image, &element)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Where the page of a sheet hangs.
fn home(pool: &Pool, id: BrowserId) -> Option<(EnvironmentId, PathBuf)> {
    let sheet = pool.sheets.get(&id)?;
    Some((sheet.environment.clone()?, sheet.worktree.clone()))
}

/// What goes to the prompt.
struct Delivery {
    text: String,
    images: Vec<Vec<u8>>,
    /// The notes that are off the page once it has gone.
    sent: Vec<Note>,
    /// Whether it is the drawing, which is put away once it has gone.
    drawn: bool,
}

/// Adds `notes` to the prompt of the session chosen.
fn send(
    pool: &mut Pool,
    id: BrowserId,
    notes: Vec<Note>,
    draw: &mut Draw<'_>,
    ctx: &egui::Context,
) {
    let details = pool.sheets.get(&id).is_some_and(|s| s.feedback.details);
    let Ok(text) = annotations::instructions(&notes, details) else {
        return;
    };
    let delivery = Delivery {
        text,
        images: notes.iter().filter_map(|n| n.image.clone()).collect(),
        sent: notes,
        drawn: false,
    };
    deliver(pool, id, delivery, draw, ctx);
}

/// Adds `delivery` to the prompt of the session chosen, with its images kept
/// by the environment, then takes its notes off the page.
fn deliver(
    pool: &mut Pool,
    id: BrowserId,
    delivery: Delivery,
    draw: &mut Draw<'_>,
    ctx: &egui::Context,
) {
    let Some((environment, worktree)) = home(pool, id) else {
        return;
    };
    let choices = sessions(&draw.state.view.hosts, &environment, &worktree);
    let link = draw.state.link_in(&environment).cloned();
    let runtime = draw.state.runtime.clone();
    let hands = pool.hands(ctx);
    let Some(sheet) = pool.sheets.get_mut(&id) else {
        return;
    };
    let feedback = &mut sheet.feedback;
    if feedback.busy {
        return;
    }
    let Some(selected) = destination(&choices, &feedback.chosen) else {
        feedback.error =
            "Start a session in this environment to add the feedback to its prompt".into();
        return;
    };
    let (Some(link), Some(runtime)) = (link, runtime) else {
        return;
    };
    feedback.busy = true;
    feedback.error.clear();
    runtime.spawn(async move {
        let Delivery {
            text,
            images,
            sent,
            drawn,
        } = delivery;
        let kept = async {
            let mut paths = Vec::new();
            for image in &images {
                let ask = HostAsk::KeepImage {
                    mime: "image/png".into(),
                    data: STANDARD.encode(image),
                };
                match link.ask(ask).await {
                    Answer::Kept { path } => paths.push(path),
                    Answer::Failed { text } => return Err(text),
                    _ => return Err("The environment could not keep the image".into()),
                }
            }
            Ok::<_, String>(paths)
        }
        .await;
        let _ = hands
            .on(move |pool, draw, _| {
                let listed = draw
                    .state
                    .view
                    .hosts
                    .session(&environment, &selected)
                    .is_some();
                let Some(sheet) = pool.sheets.get_mut(&id) else {
                    return;
                };
                sheet.feedback.busy = false;
                let paths = match kept {
                    Ok(paths) if listed => paths,
                    Ok(_) => {
                        sheet.feedback.error = "The selected session is no longer available".into();
                        return;
                    }
                    Err(why) => {
                        sheet.feedback.error = why;
                        return;
                    }
                };
                let tab = Tab::Session(environment.clone(), selected.clone());
                draw.state.editors.add(&tab, &text);
                // Notes changed or picked while the images went are kept.
                sheet.feedback.items.retain(|now| !sent.contains(now));
                if drawn {
                    sheet.feedback.drawing = None;
                }
                let marks = sheet.feedback.marks();
                let page = sheet.page.name;
                pool.run(page, marks);
                pool.keys = None;
                draw.out.push(Msg::PromptAttach {
                    tab: Some(tab),
                    paths,
                });
                draw.out.push(Msg::ShowSession(environment, selected));
                draw.out.push(Msg::Focus(Area::Prompt));
            })
            .await;
    });
}

/// The line under the toolbar while elements are picked.
pub(super) fn banner(pool: &mut Pool, id: BrowserId, ui: &mut Ui, draw: &mut Draw<'_>) {
    let Some(sheet) = pool.sheets.get(&id) else {
        return;
    };
    let feedback = &sheet.feedback;
    if !feedback.selection.armed || feedback.draft.is_some() {
        return;
    }
    let hint = if feedback.selection.grab {
        "Click an element to add it to the prompt as it is."
    } else if feedback.items.is_empty() {
        "Click an element to add feedback for the agent."
    } else {
        "Select another element, or send the annotations."
    };
    let mut cancel = false;
    egui::Frame::NONE
        .fill(draw.theme.var("--raised"))
        .inner_margin(egui::Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(hint)
                        .size(12.)
                        .color(draw.theme.var("--text-2")),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = button(ui, draw.theme, Weight::Plain, "Cancel", true);
                });
            });
        });
    if cancel {
        pool.pick_on(id, false, false);
    }
}

/// The notes of the page, along the bottom of its pane.
pub(super) fn tray(
    pool: &mut Pool,
    window: WindowId,
    id: BrowserId,
    ui: &mut Ui,
    draw: &mut Draw<'_>,
) {
    let Some((environment, worktree)) = home(pool, id) else {
        return;
    };
    let ctx = ui.ctx().clone();
    let Pool { sheets, fields, .. } = pool;
    let Some(sheet) = sheets.get_mut(&id) else {
        return;
    };
    let feedback = &mut sheet.feedback;
    if feedback.items.is_empty() {
        if feedback.drawing.is_some() && !feedback.error.is_empty() {
            parts::failed(ui, draw.theme, &feedback.error);
        }
        return;
    }
    let choices = sessions(&draw.state.view.hosts, &environment, &worktree);
    let target = destination(&choices, &feedback.chosen);
    let text = annotations::instructions(&feedback.items, feedback.details);
    let (mut go, mut clear, mut remove, mut saved) = (false, false, None, false);
    egui::Panel::bottom(("browser-tray", window))
        .max_size(200.)
        .frame(
            egui::Frame::NONE
                .fill(draw.theme.var("--panel"))
                .inner_margin(egui::Margin::symmetric(0, 6)),
        )
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(10, 0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let count = feedback.items.len();
                        let fold = if feedback.folded {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        };
                        if markup::icon_button(
                            ui,
                            draw,
                            fold,
                            "Show or hide the annotations",
                            false,
                            true,
                        ) {
                            feedback.folded = !feedback.folded;
                        }
                        let many = if count == 1 { "" } else { "s" };
                        ui.label(
                            RichText::new(format!("{count} annotation{many}"))
                                .font(theme::bold(13.)),
                        );
                        let named = choices
                            .iter()
                            .find(|(session, _)| Some(session) == target.as_ref())
                            .map_or("No session in this environment", |(_, label)| {
                                label.as_str()
                            });
                        ui.add_enabled_ui(!feedback.busy, |ui| {
                            ComboBox::from_id_salt(("browser-feedback", window))
                                .selected_text(named)
                                .show_ui(ui, |ui| {
                                    for (session, label) in &choices {
                                        let on = Some(session) == target.as_ref();
                                        if parts::option(ui, draw.theme, on, label).clicked() {
                                            feedback.chosen.clone_from(session);
                                        }
                                    }
                                })
                                .response
                                .widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::ComboBox,
                                        true,
                                        "Session to send the annotations to",
                                    )
                                });
                        });
                        let can = target.is_some() && !feedback.busy && text.is_ok();
                        let label = if feedback.busy { "Adding…" } else { "Send" };
                        go = button(ui, draw.theme, Weight::Primary, label, can);
                        if button(ui, draw.theme, Weight::Plain, "Copy", text.is_ok())
                            && let Ok(text) = &text
                        {
                            ui.ctx().copy_text(text.clone());
                            draw.out.push(Msg::Notice("Annotations copied".into()));
                        }
                        clear = markup::icon_button(
                            ui,
                            draw,
                            Icon::Trash,
                            "Clear annotations",
                            false,
                            true,
                        );
                    });
                    if !feedback.error.is_empty() {
                        parts::failed(ui, draw.theme, &feedback.error);
                    }
                    if feedback.folded {
                        return;
                    }
                    parts::check(ui, &mut feedback.details, "Include page details")
                        .on_hover_text("Send each element's HTML and computed styles as well");
                });
            if feedback.folded {
                return;
            }
            ScrollArea::vertical()
                .content_margin(egui::Margin {
                    left: 10,
                    ..crate::theme::compact_scroll_margin(ui.available_width())
                })
                .show_scroll(ui, draw.theme, |ui| {
                    for (at, note) in feedback.items.iter_mut().enumerate() {
                        let number = at + 1;
                        ui.horizontal_top(|ui| {
                            ui.label(
                                RichText::new(number.to_string())
                                    .size(12.)
                                    .color(draw.theme.accent),
                            );
                            if let Some(edit) = feedback.edit.as_mut().filter(|e| e.id == note.id) {
                                ui.vertical(|ui| {
                                    let field = Id::unique(("browser-note", window));
                                    fields.push(field);
                                    let keys = ui.memory(|m| m.has_focus(field));
                                    let send = keys
                                        && ui.input_mut(|i| {
                                            i.consume_key(Modifiers::CTRL, Key::Enter)
                                        });
                                    ui.add(
                                        TextEdit::multiline(&mut edit.text)
                                            .id(field)
                                            .desired_rows(3)
                                            .desired_width(f32::INFINITY),
                                    );
                                    intent_choice(ui, draw, &mut edit.intent);
                                    let full = !edit.text.trim().is_empty();
                                    let escape = keys && ui.input(|i| i.key_pressed(Key::Escape));
                                    ui.horizontal(|ui| {
                                        if button(ui, draw.theme, Weight::Plain, "Cancel", true)
                                            || escape
                                        {
                                            edit.id = 0;
                                        }
                                        if button(ui, draw.theme, Weight::Primary, "Save", full)
                                            || send && full
                                        {
                                            note.comment = edit.text.trim().into();
                                            note.intent = edit.intent;
                                            saved = true;
                                        }
                                    });
                                });
                                return;
                            }
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(note.name()).font(theme::bold(12.)),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&note.element.selector);
                                let said = if note.grab {
                                    "Selected element, added as it is"
                                } else {
                                    &note.comment
                                };
                                ui.label(
                                    RichText::new(said)
                                        .size(12.)
                                        .color(draw.theme.var("--text-2")),
                                );
                                let mut about = Vec::new();
                                if !note.grab {
                                    about.push(note.intent.label());
                                }
                                about.push(if note.image.is_some() {
                                    "1 image"
                                } else {
                                    "No image"
                                });
                                parts::note(ui, draw.theme, &about.join(" · "));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                let name = format!("Delete annotation {number}");
                                if markup::icon_button(ui, draw, Icon::Trash, &name, false, true) {
                                    remove = Some(note.id);
                                }
                                let name = format!("Edit annotation {number}");
                                if !note.grab
                                    && markup::icon_button(
                                        ui,
                                        draw,
                                        Icon::Pencil,
                                        &name,
                                        false,
                                        true,
                                    )
                                {
                                    feedback.edit = Some(Edit {
                                        id: note.id,
                                        text: note.comment.clone(),
                                        intent: note.intent,
                                    });
                                }
                            });
                        });
                    }
                });
        });
    if saved || feedback.edit.as_ref().is_some_and(|e| e.id == 0) {
        feedback.edit = None;
    }
    if clear {
        feedback.items.clear();
    }
    if let Some(gone) = remove {
        feedback.items.retain(|n| n.id != gone);
    }
    let marks = (clear || remove.is_some()).then(|| feedback.marks());
    let notes = go.then(|| feedback.items.clone());
    let page = sheet.page.name;
    if let Some(marks) = marks {
        pool.run(page, marks);
    }
    if let Some(notes) = notes {
        send(pool, id, notes, draw, &ctx);
    }
}

/// The two things a note can ask: a change, or an answer.
fn intent_choice(ui: &mut Ui, draw: &Draw<'_>, intent: &mut Intent) {
    ui.horizontal(|ui| {
        for choice in [Intent::Change, Intent::Question] {
            let weight = if *intent == choice {
                Weight::Primary
            } else {
                Weight::Plain
            };
            if button(ui, draw.theme, weight, choice.label(), true) {
                *intent = choice;
            }
        }
    });
}

/// The frame around the element picked and the card its note is written on,
/// over the page in `rect`.
pub(super) fn card(pool: &mut Pool, id: BrowserId, ui: &mut Ui, rect: Rect, draw: &mut Draw<'_>) {
    let Pool { sheets, fields, .. } = pool;
    let Some(sheet) = sheets.get_mut(&id) else {
        return;
    };
    let Some(draft) = &mut sheet.feedback.draft else {
        return;
    };
    let element = &draft.element;
    let [x, y, w, h] = element.rect;
    let [vw, vh] = element.viewport;
    let at = |x: f64, y: f64| {
        rect.min
            + vec2(
                (x / vw) as f32 * rect.width(),
                (y / vh) as f32 * rect.height(),
            )
    };
    let framed = Rect::from_min_max(at(x, y), at(x + w, y + h));
    let painter = ui.painter().with_clip_rect(rect);
    let accent = draw.theme.accent;
    painter.rect_filled(framed, 0., draw.theme.var("--accent-tint"));
    painter.rect_stroke(framed, 0., Stroke::new(2., accent), StrokeKind::Inside);
    let width = 352_f32.min(rect.width() - 24.);
    let left = (framed.center().x - width / 2.)
        .min(rect.right() - width - 12.)
        .max(rect.left() + 12.);
    let (pivot, top) = if element.below() {
        (Align2::LEFT_TOP, framed.bottom() + 10.)
    } else {
        (Align2::LEFT_BOTTOM, framed.top() - 10.)
    };
    let label = element
        .text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let label: String = if label.is_empty() {
        element.selector.clone()
    } else {
        label.chars().take(80).collect()
    };
    let tag = element.tag.clone();
    let frame = egui::Frame::new()
        .fill(draw.theme.var("--panel"))
        .stroke((1., draw.theme.var("--line-strong")))
        .corner_radius(10.)
        .inner_margin(12.);
    let (mut add, mut cancel) = (false, false);
    egui::Area::new(Id::unique(("browser-card", id)))
        .order(egui::Order::Foreground)
        .pivot(pivot)
        .fixed_pos(pos2(left.round(), top.round()))
        .constrain(true)
        .show(ui.ctx(), |ui| {
            frame.show(ui, |ui| {
                ui.set_width(width - 24.);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tag)
                            .monospace()
                            .size(11.)
                            .color(draw.theme.var("--text-3")),
                    );
                    ui.add(egui::Label::new(RichText::new(label).size(12.)).truncate());
                });
                let field = Id::unique(("browser-comment", id));
                fields.push(field);
                // Before the field takes Enter for a new line.
                let keys = ui.memory(|m| m.has_focus(field));
                add |= keys && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter));
                cancel |= keys && ui.input(|i| i.key_pressed(Key::Escape));
                let typed = ui.add(
                    TextEdit::multiline(&mut draft.comment)
                        .id(field)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text("Describe what the agent should change here…"),
                );
                if std::mem::take(&mut draft.ask) {
                    typed.request_focus();
                }
                intent_choice(ui, draw, &mut draft.intent);
                let full = !draft.comment.trim().is_empty();
                add &= full;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    add |= button(ui, draw.theme, Weight::Primary, "Add (Ctrl+Enter)", full);
                    cancel |= button(ui, draw.theme, Weight::Plain, "Cancel", true);
                });
            });
        });
    if !add && !cancel {
        return;
    }
    let feedback = &mut sheet.feedback;
    if add && let Some(draft) = feedback.draft.take() {
        let note = Note {
            id: feedback.id(),
            key: draft.key,
            element: draft.element,
            comment: draft.comment.trim().into(),
            intent: draft.intent,
            grab: false,
            image: draft.image,
            image_error: draft.image_error,
        };
        feedback.note(note);
    }
    feedback.draft = None;
    // The page forgets an element that has no note.
    let marks = feedback.marks();
    let page = sheet.page.name;
    pool.run(page, marks);
}

/// The still being drawn on, in place of the page.
pub(super) fn drawing(
    pool: &mut Pool,
    id: BrowserId,
    ui: &mut Ui,
    rect: Rect,
    draw: &mut Draw<'_>,
) {
    let ctx = ui.ctx().clone();
    let Pool { sheets, fields, .. } = pool;
    let Some(sheet) = sheets.get_mut(&id) else {
        return;
    };
    let busy = sheet.feedback.busy;
    let Some(still) = &mut sheet.feedback.drawing else {
        return;
    };
    match still.show(ui, draw, rect, busy, fields) {
        markup::Done::Not => {}
        markup::Done::Cancel => sheet.feedback.drawing = None,
        markup::Done::Add(png) => {
            let text = format!(
                "The user drew on a screenshot of {}. The attached image shows the page with their marks; apply what the marks point at.",
                still.url
            );
            let delivery = Delivery {
                text,
                images: vec![png],
                sent: Vec::new(),
                drawn: true,
            };
            deliver(pool, id, delivery, draw, &ctx);
        }
    }
}
