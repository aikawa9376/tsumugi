use super::document::{self, Point, Style};
use super::rows;
use crate::{
    diagrams::{self, Kind as DiagramKind, Picture as DiagramPicture, State as DiagramState},
    emoji::{self, Emoji},
    sidebar::Draw,
    theme,
};
use eframe::egui::{
    text::{CCursor, CCursorRange},
    text_selection::visuals::paint_text_selection,
    *,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tsumugi_core::{
    content::{Area, Tab, WindowId},
    msg::Msg,
};
use tsumugi_model::conversation::Message;
use tsumugi_protocol::TranscriptRead;
use tsumugi_term::Palette;
use unicode_segmentation::UnicodeSegmentation;

/// How far each level of a list stands in.
const LIST: f32 = 28.;

/// The byte each character of `cell` as drawn is of, `start` that of its
/// first, and then its end.
pub(crate) fn bytes(cell: &str, start: usize) -> Vec<usize> {
    let mut bytes = vec![];
    for (at, g) in cell.grapheme_indices(true) {
        if emoji::gapped(g).1.is_empty() {
            bytes.extend(g.char_indices().map(|(j, _)| start + at + j))
        } else {
            bytes.push(start + at)
        }
    }
    bytes.push(start + cell.len());
    bytes
}

/// Where the piece of code `code` stands in `galley`, line by line; `bytes`
/// are those of its characters.
pub(crate) fn chips(
    galley: &eframe::egui::Galley,
    bytes: &[usize],
    code: &std::ops::Range<usize>,
) -> Vec<Rect> {
    let a = bytes.partition_point(|b| *b < code.start);
    let b = bytes.partition_point(|b| *b < code.end);
    let mut chips: Vec<Rect> = vec![];
    for k in a..b {
        // The end of a character by the next one's start, which stands on
        // another line when the text wraps there.
        let start = galley.pos_from_cursor(CCursor::new(k));
        let end = galley.pos_from_cursor(CCursor::new(k + 1));
        let right = if end.top() == start.top() {
            end.left()
        } else {
            start.left() + 8.5
        };
        // Before more text the room beside the code is in `right` already.
        let edge = if k + 1 == b && b + 1 < bytes.len() {
            -1.
        } else {
            4.
        };
        let room = (start.height() - 20.).max(0.) / 2.;
        let piece = Rect::from_min_max(
            pos2(start.left() - 4., start.top() + room),
            pos2(right + edge, start.bottom() - room),
        );
        match chips.last_mut() {
            Some(last) if last.top() == piece.top() => *last = last.union(piece),
            _ => chips.push(piece),
        }
    }
    chips
}

pub(super) fn prefix(before: usize, index: usize) -> f32 {
    if before > 0 && index == 0 { 36. } else { 0. }
}

pub fn whole(before: usize, n: usize) -> Option<usize> {
    (before > 0).then(|| before.saturating_add(n))
}

enum BlockGraphic {
    Ready {
        picture: DiagramPicture,
        size: Vec2,
        source: String,
    },
    Failed {
        note: String,
        label: &'static str,
    },
}

struct Run {
    links: super::inline::Links,
    /// The grounds of its pieces of code, a rectangle for each line of one.
    chips: Vec<Rect>,
    code: Option<String>,
    graphic: Option<BlockGraphic>,
    formulas: Vec<super::inline::InlineFormula>,
    failures: Vec<super::inline::InlineFailure>,
    pos: Pos2,
    galley: Arc<Galley>,
    bytes: Vec<usize>,
    pictures: Vec<Option<char>>,
    shaded: bool,
}

impl Run {
    fn size(&self) -> Vec2 {
        match &self.graphic {
            Some(BlockGraphic::Ready { size, .. }) => vec2(size.x, size.y + 16.),
            Some(BlockGraphic::Failed { .. }) => self.galley.size() + vec2(0., 20.),
            None => self.galley.size(),
        }
    }
}

struct Layout {
    bubble: Option<Rect>,
    header: Option<(String, tsumugi_core::icons::Icon, (usize, usize))>,
    duration: Option<String>,
    pictures_y: f32,
    footer: f32,
    work: bool,
    has_diagrams: bool,
    pictures: Vec<(super::thumb::Key, super::thumb::Thumb)>,
    source: Message,
    codes: std::collections::BTreeSet<tsumugi_model::SessionCode>,
    height: f32,
    runs: Vec<Run>,
}

#[derive(Default)]
pub struct View {
    pub thread: String,
    before: usize,
    top: usize,
    offset: f32,
    end: bool,
    grab: f32,
    width: f32,
    scale: f32,
    ink: Option<Color32>,
    palette: Palette,
    diagrams_rev: u64,
    inline: super::inline::Ink,
    cache: HashMap<usize, Layout>,
    /// Pictures of rows laid out anew, not to be read again.
    kept: HashMap<super::thumb::Key, super::thumb::Thumb>,
    expanded: HashSet<usize>,
    anchor: Point,
    head: Point,
    dragging: bool,
    copying: bool,
    keys: Vec<Key>,
    requested_prefix: bool,
    revision: Option<u64>,
    working: bool,
    groups: rows::Groups,
    known: tsumugi_model::KnownCodes,
    issues: HashSet<u64>,
}

impl View {
    pub fn new(thread: &str) -> Self {
        Self {
            thread: thread.into(),
            end: true,
            ..Default::default()
        }
    }
    fn layout(&mut self, ui: &Ui, read: &TranscriptRead, i: usize) -> &Layout {
        let m = &read.messages[i];
        let full = self.width;
        let group = self.groups.at(&read.messages, i, self.working);
        let first = group.map_or(i, |g| g.range.start);
        let expanded = self.expanded.contains(&(read.before + first));
        let working = self.working;
        let user = m.role == tsumugi_model::conversation::Role::User
            && group.is_none()
            && m.incoming.is_none();
        let width = if user {
            (full * 0.8 - 30.).max(1.)
        } else {
            full
        };
        let known = &self.known;
        let issues = &self.issues;
        let kept = &mut self.kept;
        self.cache.entry(i).or_insert_with(|| {
            let hidden = group.is_some() && !expanded && first != i;
            let header = group
                .filter(|_| first == i)
                .map(|g| (g.title.clone(), g.icon, g.lines));
            let mut doc = if group.is_some() && !expanded {
                document::Document::default()
            } else {
                document::message(m, expanded)
            };
            doc.link_issues(issues);
            let mut listed = false;
            let mut has_diagrams = false;
            let mut y = if header.is_some() {
                26f32
            } else if user {
                11.
            } else {
                0.
            };
            let mut runs = vec![];
            let palette = &self.palette;
            let scale = self.scale.max(1.);
            for (row, (range, style)) in doc.rows.into_iter().enumerate() {
                let line = &doc.text[range.clone()];
                let cells = if matches!(style, Style::Table) {
                    line.split('\t').collect::<Vec<_>>()
                } else {
                    vec![line]
                };
                // In a list the text hangs right of its mark.
                let list = doc.lists.get(&row).copied();
                // Space again between a list and the text after it.
                if std::mem::replace(&mut listed, list.is_some()) && list.is_none() {
                    y += 6.;
                }
                let hang = list.map_or(0., |(depth, _)| depth as f32 * LIST);
                if matches!(style, Style::Mermaid | Style::Math) {
                    has_diagrams = true;
                    let kind = if matches!(style, Style::Mermaid) {
                        DiagramKind::Mermaid
                    } else {
                        DiagramKind::DisplayMath
                    };
                    let label = if matches!(style, Style::Mermaid) {
                        "Diagram"
                    } else {
                        "Formula"
                    };
                    let column = if list.is_some() { width - hang } else { width };
                    let state = diagrams::get(ui.ctx(), kind, line, palette, 16., scale);
                    match state {
                        DiagramState::Ready(picture) => {
                            let fitted = diagrams::fit(picture.size, (column - 16.).max(40.));
                            let galley = ui.painter().layout_no_wrap(
                                String::new(),
                                FontId::proportional(14.),
                                Color32::TRANSPARENT,
                            );
                            let pos = pos2(hang, y);
                            runs.push(Run {
                                links: Vec::new(),
                                chips: Vec::new(),
                                code: None,
                                graphic: Some(BlockGraphic::Ready {
                                    picture,
                                    size: fitted,
                                    source: line.to_owned(),
                                }),
                                formulas: Vec::new(),
                                failures: Vec::new(),
                                pos,
                                galley,
                                bytes: vec![range.start, range.end],
                                pictures: Vec::new(),
                                shaded: false,
                            });
                            y += (fitted.y + 16.).max(28.) + if list.is_some() { 3. } else { 9. };
                            continue;
                        }
                        DiagramState::Pending | DiagramState::Failed(_) => {
                            y += 29.;
                            let laid = self.inline.layout_with_math(
                                ui,
                                line,
                                range.start,
                                &doc.spans,
                                FontId::monospace(14.),
                                (column - 10.).max(1.),
                                None,
                            );
                            let graphic = match state {
                                DiagramState::Failed(note) => {
                                    Some(BlockGraphic::Failed { note, label })
                                }
                                _ => None,
                            };
                            let extra = if graphic.is_some() { 20. } else { 0. };
                            let height = laid.galley.size().y.max(18.) + extra;
                            runs.push(Run {
                                links: laid.links,
                                chips: Vec::new(),
                                code: Some(line.to_owned()),
                                graphic,
                                formulas: Vec::new(),
                                failures: Vec::new(),
                                pos: pos2(hang, y),
                                galley: laid.galley,
                                bytes: laid.bytes,
                                pictures: laid.pictures,
                                shaded: true,
                            });
                            y += height + if list.is_some() { 3. } else { 9. };
                            continue;
                        }
                    }
                }
                if matches!(style, Style::Code) {
                    y += 29.;
                }
                let cells = match list {
                    Some((_, mark)) if mark > 0 => vec![&line[..mark], &line[mark..]],
                    _ => cells,
                };
                let marked = list.is_some_and(|(_, mark)| mark > 0);
                let column = if list.is_some() {
                    width - hang
                } else {
                    width / cells.len() as f32
                };
                let mut start = range.start;
                let mut height = 18f32;
                for (col, cell) in cells.into_iter().enumerate() {
                    let font = match style {
                        Style::Heading => theme::bold(18.),
                        Style::Code => FontId::monospace(14.),
                        _ => FontId::proportional(16.),
                    };
                    let math_palette = (!matches!(style, Style::Code)).then_some(palette);
                    let laid = self.inline.layout_with_math(
                        ui,
                        cell,
                        start,
                        &doc.spans,
                        font,
                        (column - 10.).max(1.),
                        math_palette,
                    );
                    has_diagrams |= laid.has_math;
                    start += cell.len();
                    // The tab between two cells; a mark runs on into its text.
                    start += usize::from(!marked);
                    height = height.max(laid.galley.size().y);
                    let chips = laid
                        .codes
                        .iter()
                        .flat_map(|c| chips(&laid.galley, &laid.bytes, c))
                        .collect();
                    let pos = match list {
                        Some(_) if marked && col == 0 => pos2(hang - 6. - laid.galley.size().x, y),
                        Some(_) => pos2(hang, y),
                        None => pos2(col as f32 * column, y),
                    };
                    runs.push(Run {
                        links: laid.links,
                        chips,
                        code: matches!(style, Style::Code).then(|| cell.to_owned()),
                        graphic: None,
                        formulas: laid.formulas,
                        failures: laid.failures,
                        galley: laid.galley,
                        pos,
                        bytes: laid.bytes,
                        pictures: laid.pictures,
                        shaded: matches!(style, Style::Table | Style::Code | Style::Quote),
                    });
                }
                y += height + if list.is_some() { 3. } else { 9. };
            }
            let last = group.filter(|_| !expanded).map_or(i, |g| g.range.end - 1);
            let pictures = if hidden {
                vec![]
            } else {
                (i..=last)
                    .flat_map(|k| super::thumb::keys(&read.pictures, k))
                    .collect::<Vec<_>>()
            };
            let pictures_y = y + 6.;
            if !pictures.is_empty() {
                y += 92.;
            }
            let bubble = user.then(|| {
                let used = runs
                    .iter()
                    .map(|r| r.pos.x + r.size().x)
                    .fold(0f32, f32::max)
                    .max(pictures.len() as f32 * 146.);
                let w = rows::bubble(full, used);
                for r in &mut runs {
                    r.pos.x += full - w + 15.;
                }
                y += 4.;
                Rect::from_min_size(pos2(full - w, 0.), vec2(w, y))
            });
            let footer = y;
            y += if group.is_some() { 16. } else { 48. };
            let duration = if hidden {
                None
            } else {
                rows::duration(&read.messages, last, working)
            };
            if duration.is_some() {
                y += 32.
            }
            if hidden {
                y = 0.;
            }
            let prose = tsumugi_model::code_mentions(&[tsumugi_model::Run {
                text: &m.text,
                kind: tsumugi_model::RunKind::Prose,
            }]);
            let mut codes = m
                .quoted_codes()
                .filter(|c| known.running.contains(c) || known.ended.contains(c))
                .collect::<std::collections::BTreeSet<_>>();
            codes.extend(
                prose
                    .into_iter()
                    .filter(|m| known.standing(m).is_some())
                    .map(|m| m.code),
            );
            Layout {
                codes,
                pictures: pictures
                    .into_iter()
                    .map(|k| {
                        let thumb = kept.remove(&k).unwrap_or_default();
                        (k, thumb)
                    })
                    .collect(),
                source: m.clone(),
                bubble,
                header,
                duration,
                pictures_y,
                footer,
                work: group.is_some(),
                has_diagrams,
                height: y,
                runs,
            }
        })
    }

    pub fn input(
        &mut self,
        event: &Event,
        read: &TranscriptRead,
        tab: &Tab,
        out: &mut Vec<Msg>,
    ) -> bool {
        let (key, m) = match event {
            Event::Copy => {
                self.copying = self.head != self.anchor;
                return true;
            }
            Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } => (*key, *modifiers),
            _ => return false,
        };
        match key {
            Key::A if m.command => {
                self.anchor = (0, 0);
                let n = read.messages.len();
                if let Some(messages) = whole(read.before, n) {
                    out.push(Msg::ConversationEarlier {
                        tab: tab.clone(),
                        messages,
                    });
                }
                self.head = (read.before + n - 1, usize::MAX);
            }
            Key::C if m.command => self.copying = self.head != self.anchor,
            Key::Home | Key::End | Key::PageUp | Key::PageDown => self.keys.push(key),
            _ if super::motion(key, m) => self.keys.push(key),
            _ => return false,
        }
        true
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
        read: &TranscriptRead,
        emoji: &mut Emoji,
    ) {
        let n = read.messages.len();
        if n == 0 {
            return;
        }
        let focused = draw.state.view.content.windows.focused_window() == Some(id)
            && draw.state.view.content.focus != Area::Sidebar
            && !ui.ctx().egui_wants_keyboard_input();
        let bounds = ui.available_rect_before_wrap();
        let h = bounds.height().max(1.);
        let width = rows::column(bounds.width());
        let left = bounds.center().x - width / 2.;
        let scale = ui.ctx().pixels_per_point();
        let ink = ui.visuals().text_color();
        let inline = super::inline::Ink {
            link: draw.theme.var("--accent"),
        };
        if self.inline != inline {
            self.inline = inline;
            self.cache.clear();
        }
        if self.before != read.before {
            self.top = (self.top + self.before).saturating_sub(read.before);
            self.before = read.before;
            self.cache.clear();
        }
        self.top = self.top.min(n - 1);
        if self.width != width || self.scale != scale || self.ink != Some(ink) {
            self.cache.clear();
            self.width = width;
            self.scale = scale;
            self.ink = Some(ink);
        }
        if self.palette != draw.theme.palette {
            self.palette = draw.theme.palette.clone();
            self.kept
                .extend(self.cache.drain().flat_map(|(_, l)| l.pictures));
        }
        let diagrams_rev = diagrams::poll(ui.ctx());
        if self.diagrams_rev != diagrams_rev {
            self.diagrams_rev = diagrams_rev;
            let kept = &mut self.kept;
            self.cache.retain(|_, l| {
                if l.has_diagrams {
                    kept.extend(l.pictures.drain(..));
                    false
                } else {
                    true
                }
            });
        }
        if self.revision != Some(draw.state.revision) {
            self.revision = Some(draw.state.revision);
            self.groups = Default::default();
            self.working = matches!(tab,Tab::Session(env,s) if draw.state.hosts.session(env,s).is_some_and(|(_,s)|matches!(s.state,tsumugi_model::State::Working|tsumugi_model::State::Waiting(_)|tsumugi_model::State::Starting)));
            let known = tsumugi_core::ended::known(&draw.state.hosts, &draw.state.readings, tab);
            let issues = draw
                .state
                .hosts
                .work(tab.environment())
                .map(|work| work.tree.local_issues.iter().map(|i| i.number).collect())
                .unwrap_or_default();
            if self.known != known || self.issues != issues {
                self.known = known;
                self.issues = issues;
                self.kept
                    .extend(self.cache.drain().flat_map(|(_, l)| l.pictures));
            }
            let kept = &mut self.kept;
            self.cache.retain(|i, l| {
                let stays = !l.work
                    && l.duration.is_none()
                    && i + 1 < read.messages.len()
                    && read.messages.get(*i) == Some(&l.source)
                    && l.pictures
                        .iter()
                        .map(|(k, _)| k)
                        .eq(super::thumb::keys(&read.pictures, *i).iter());
                if !stays {
                    kept.extend(l.pictures.drain(..));
                }
                stays
            });
        }
        let keys = std::mem::take(&mut self.keys);
        if focused && self.copying && self.anchor.min(self.head).0 >= read.before {
            self.copying = false;
            let relative = |(i, b): Point| {
                if i < read.before {
                    (0, 0)
                } else {
                    (i - read.before, b)
                }
            };
            ui.copy_text(document::copy(
                n,
                relative(self.anchor),
                relative(self.head),
                |i| {
                    let group = self.groups.at(&read.messages, i, self.working);
                    let expanded = self
                        .expanded
                        .contains(&(read.before + group.map_or(i, |g| g.range.start)));
                    if !expanded && let Some(g) = group {
                        return if i == g.range.start {
                            g.title.clone()
                        } else {
                            String::new()
                        };
                    }
                    document::message(&read.messages[i], expanded).text
                },
            ));
        }
        let track = Rect::from_min_max(pos2(bounds.right() - 14., bounds.top()), bounds.max);
        let thumb = (h * h / (n as f32 * 150.)).max(24.).min(h);
        let travel = (h - thumb).max(1.);
        let bar = ui.allocate_rect(track, Sense::click_and_drag());
        bar.widget_info(|| WidgetInfo::labeled(Role::ScrollBar, true, "Conversation"));
        let mut delta = 0.;
        if ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| bounds.contains(p))
        {
            delta = -ui.input(|i| i.smooth_scroll_delta().y);
        }
        for key in keys {
            match key {
                Key::Home => {
                    self.top = 0;
                    self.offset = 0.;
                    self.end = false;
                    delta = 0.;
                }
                Key::End => {
                    self.end = true;
                    delta = 0.;
                }
                Key::J => delta += 36.,
                Key::K => delta -= 36.,
                Key::PageUp => delta -= h * 0.9,
                Key::PageDown => delta += h * 0.9,
                _ => {}
            }
        }
        if bar.is_pointer_button_down_on()
            && let Some(p) = bar.interact_pointer_pos()
        {
            let y = p.y - track.top();
            let pressed = ui.input(|i| i.pointer.primary_pressed());
            let mut seek = !pressed && ui.input(|i| i.pointer.delta().y != 0.);
            if pressed {
                let d = y - self.fraction(n) * travel;
                self.grab = if (0. ..=thumb).contains(&d) {
                    d
                } else {
                    seek = true;
                    thumb / 2.
                };
            }
            if seek {
                let f = ((y - self.grab) / travel).clamp(0., 1.);
                self.top = ((f * n as f32) as usize).min(n - 1);
                self.offset = 0.;
                self.end = f >= 1.;
                delta = 0.;
            }
        }
        if self.end && delta >= 0. {
            self.top = n - 1;
            self.offset = self.layout(ui, read, n - 1).height + prefix(read.before, n - 1) - h;
        } else {
            self.offset += delta.clamp(-h * 2., h * 2.);
        }
        // Anchor the first visible item. Only a short tail needs backfilling.
        loop {
            while self.offset < 0. && self.top > 0 {
                self.top -= 1;
                let height = self.layout(ui, read, self.top).height + prefix(read.before, self.top);
                self.offset += height;
            }
            self.offset = self.offset.max(0.);
            let mut y = -self.offset;
            let mut i = self.top;
            while i < n && y < h {
                let height = self.layout(ui, read, i).height + prefix(read.before, i);
                y += height;
                i += 1;
                if y <= 0. && i < n {
                    self.top = i;
                    self.offset = -y;
                }
            }
            self.end = i == n && y <= h + 0.01;
            if self.end && y < h - 0.01 && (self.top > 0 || self.offset > 0.) {
                self.offset -= h - y;
                continue;
            }
            self.cache.retain(|k, _| (self.top..i).contains(k));
            break;
        }
        let painter = ui
            .painter()
            .with_clip_rect(bounds.intersect(ui.clip_rect()));
        painter.rect_filled(
            Rect::from_min_size(
                track.min + vec2(3., travel * self.fraction(n)),
                vec2(7., thumb),
            ),
            4,
            draw.theme.quiet,
        );
        let (pressed, down, pos, shift) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
                i.modifiers.shift,
            )
        });
        let earlier = prefix(read.before, self.top);
        let start = bounds.top() - self.offset;
        if earlier > 0.
            && start + earlier > bounds.top()
            && let Some(messages) = tsumugi_core::content::conversation_earlier(read)
        {
            let rect = Rect::from_center_size(
                pos2(bounds.center().x, start + earlier / 2.),
                vec2(184., 28.),
            );
            let button = Button::new(
                RichText::new("Show earlier messages")
                    .size(13.)
                    .color(draw.theme.quiet),
            )
            .frame(false)
            .corner_radius(6);
            if ui.put(rect, button).clicked() {
                draw.out.push(Msg::ConversationEarlier {
                    tab: tab.clone(),
                    messages,
                });
            }
        }
        if pressed {
            self.requested_prefix = false;
            self.dragging = pos.is_some_and(|p| {
                bounds.contains(p) && p.y >= start + earlier && p.x < track.left()
            }) && ui.rect_contains_pointer(bounds);
            if self.dragging {
                self.copying = false;
                draw.out.push(Msg::WindowFocus(id));
                draw.out.push(Msg::Focus(Area::Console));
            }
        }
        let dir = match tab {
            Tab::Session(env, session) => draw.state.hosts.session(env, session),
            _ => None,
        }
        .map(|(place, _)| place.worktree.clone())
        .unwrap_or_default();
        let mut closest = f32::INFINITY;
        let mut hit = None;
        let mut toggle = None;
        let mut y = start + earlier;
        for i in self.top..self.top + self.cache.len() {
            let Some(l) = self.cache.get_mut(&i) else {
                continue;
            };
            if l.height == 0. {
                continue;
            }
            let index = read.before + i;
            let m = &l.source;
            let origin = vec2(left, y);
            let row = Rect::from_min_size(pos2(left, y), vec2(width, l.height));
            let speaker = if let Some((title, ..)) = &l.header {
                title.as_str()
            } else if m.role == tsumugi_model::conversation::Role::User {
                "You"
            } else {
                "Assistant"
            };
            let entry = ui.interact(row, ui.make_persistent_id(("entry", index)), Sense::hover());
            crate::a11y::entry(&entry, speaker, &m.text);
            if let Some(rect) = l.bubble {
                painter.rect(
                    rect.translate(origin),
                    12,
                    draw.theme.var("--accent-tint"),
                    (1., draw.theme.var("--accent").gamma_multiply(0.4)),
                    StrokeKind::Inside,
                );
            }
            if draw.state.reaches(tab.environment()) && !l.pictures.is_empty() {
                let x = l
                    .bubble
                    .map_or(if l.work { 24. } else { 0. }, |r| r.left() + 15.);
                let step = ((width - x) / l.pictures.len() as f32).min(146.);
                for (j, (key, pic)) in l.pictures.iter_mut().enumerate() {
                    let p = pos2(left + x + j as f32 * step, y + l.pictures_y);
                    pic.draw(
                        draw.state,
                        tab.environment(),
                        &painter,
                        key,
                        p,
                        (step - 6.).max(1.),
                        draw.theme.var("--divider"),
                    );
                }
            }
            if let Some((title, icon, lines)) = &l.header {
                let rect = Rect::from_min_size(row.min, vec2(width, 26.));
                let response =
                    ui.interact(rect, ui.make_persistent_id(("fold", index)), Sense::click());
                crate::a11y::button(&response, title);
                if response.clicked() {
                    toggle = Some(i)
                }
                let ink = match icon {
                    tsumugi_core::icons::Icon::Check => draw.theme.var("--done"),
                    icon => theme::kind(*icon).map_or(draw.theme.quiet, |v| draw.theme.var(v)),
                };
                draw.pictures.icon(
                    ui,
                    *icon,
                    Rect::from_min_size(rect.min + vec2(0., 5.), vec2(16., 16.)),
                    ink,
                );
                let mut x = 24.
                    + emoji.line(
                        &painter,
                        rect.left_center() + vec2(24., 0.),
                        title,
                        FontId::proportional(13.),
                        draw.theme.quiet,
                        width - 100.,
                    );
                if *lines != (0, 0) {
                    use tsumugi_core::standing::Tone;
                    for (text, ink) in [
                        (format!("+{}", lines.0), Tone::Done),
                        (format!("−{}", lines.1), Tone::Error),
                    ] {
                        let at = rect.left_center() + vec2(x + 6., 0.);
                        let font = FontId::proportional(12.);
                        let ink = draw.theme.tone(ink);
                        x += 6.
                            + painter
                                .text(at, Align2::LEFT_CENTER, text, font, ink)
                                .width();
                    }
                }
            }
            if let Some(took) = &l.duration {
                draw.pictures.icon(
                    ui,
                    tsumugi_core::icons::Icon::Clock,
                    Rect::from_center_size(pos2(left + 7., row.bottom() - 24.), Vec2::splat(14.)),
                    draw.theme.quiet,
                );
                painter.text(
                    pos2(left + 22., row.bottom() - 24.),
                    Align2::LEFT_CENTER,
                    took,
                    FontId::proportional(12.),
                    draw.theme.quiet,
                );
            }
            let header = Rect::from_min_size(pos2(left, y + l.footer + 3.), vec2(100., 24.));
            if !l.work && ui.rect_contains_pointer(row) {
                let x = if l.bubble.is_some() {
                    row.right() - 154.
                } else {
                    left
                };
                if let Some(ms) = m.at_ms {
                    let time =
                        tsumugi_model::time::ago(tsumugi_model::time::now_ms().saturating_sub(ms));
                    painter.text(
                        pos2(x, header.center().y),
                        Align2::LEFT_CENTER,
                        time,
                        FontId::proportional(12.),
                        draw.theme.quiet,
                    );
                }
                let copy = Rect::from_min_size(pos2(x + 94., header.top()), vec2(58., 24.));
                if ui.put(copy, Button::new("Copy").frame(false)).clicked() {
                    ui.copy_text(m.text.clone())
                }
            }
            for (j, code) in l.codes.iter().take(5).enumerate() {
                let rect = header
                    .translate(vec2(164. + j as f32 * 64., 0.))
                    .with_max_x(header.right() + 124. + j as f32 * 64.);
                if ui.put(rect, Link::new(code.as_str())).clicked() {
                    draw.out
                        .push(Msg::EndedShow(tab.environment().clone(), code.clone()))
                }
            }
            for r in &l.runs {
                let origin = (((r.pos + origin).to_vec2() * scale).round() / scale).to_pos2();
                if let Some(BlockGraphic::Ready {
                    picture,
                    size,
                    source,
                }) = &r.graphic
                {
                    let right = l.bubble.map_or(left + width, |b| left + b.right() - 12.);
                    let block_w = (right - origin.x).max(size.x);
                    let block = Rect::from_min_size(origin, vec2(block_w, size.y + 16.));
                    let (sel_lo, sel_hi) = (self.anchor.min(self.head), self.anchor.max(self.head));
                    let start_pt = (index, r.bytes[0]);
                    let end_pt = (index, *r.bytes.last().unwrap_or(&r.bytes[0]));
                    if sel_lo != sel_hi && sel_lo < end_pt && sel_hi > start_pt {
                        painter.rect_filled(block, 6, ui.visuals().selection.bg_fill);
                    }
                    let img_min =
                        pos2(origin.x + ((block_w - size.x) * 0.5).max(0.), origin.y + 8.);
                    let snapped = ((img_min.to_vec2() * scale).round() / scale).to_pos2();
                    let img_rect = Rect::from_min_size(snapped, *size);
                    painter.image(
                        picture.texture.id(),
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    if ui.rect_contains_pointer(block) {
                        let button =
                            Rect::from_min_size(block.right_top() - vec2(58., 0.), vec2(56., 24.));
                        if ui.put(button, Button::new("Copy").frame(false)).clicked() {
                            ui.copy_text(source.clone())
                        }
                    }
                    if self.dragging
                        && let Some(p) = pos
                    {
                        let d = block.clamp(p) - p;
                        let distance = d.y.abs() * 10000. + d.x.abs();
                        if distance < closest {
                            closest = distance;
                            let byte = if p.x < block.center().x {
                                r.bytes[0]
                            } else {
                                *r.bytes.last().unwrap_or(&r.bytes[0])
                            };
                            hit = Some((index, byte));
                        }
                    }
                    continue;
                }
                let rect = Rect::from_min_size(origin, r.galley.size());
                if let Some(code) = &r.code {
                    let mut block = rect.expand(4.);
                    block.min.y -= 26.;
                    block.max.x = l.bubble.map_or(left + width, |b| left + b.right() - 12.);
                    if matches!(r.graphic, Some(BlockGraphic::Failed { .. })) {
                        block.max.y += 20.;
                    }
                    painter.rect_filled(block, 6, draw.theme.var("--raised"));
                    let button =
                        Rect::from_min_size(block.right_top() - vec2(58., 0.), vec2(56., 24.));
                    if ui.put(button, Button::new("Copy").frame(false)).clicked() {
                        ui.copy_text(code.clone())
                    }
                    if let Some(BlockGraphic::Failed { note, label }) = &r.graphic {
                        let note_text = format!("{label} not rendered: {note}");
                        let note_galley = theme::line(
                            &painter,
                            &note_text,
                            FontId::proportional(11.5),
                            draw.theme.quiet,
                            (block.width() - 12.).max(1.),
                        );
                        painter.galley(
                            pos2(block.left() + 6., block.bottom() - 17.),
                            note_galley,
                            draw.theme.quiet,
                        );
                    }
                } else if r.shaded {
                    painter.rect_filled(rect.expand(3.), 3, draw.theme.var("--surface-faint"));
                }
                for chip in &r.chips {
                    painter.rect(
                        chip.translate(origin.to_vec2()),
                        5,
                        draw.theme.var("--raised"),
                        (1., draw.theme.var("--line")),
                        eframe::egui::StrokeKind::Inside,
                    );
                }
                if !r.links.is_empty()
                    && let Some(p) = ui.pointer_hover_pos().filter(|p| rect.contains(*p))
                {
                    let cursor = r.galley.cursor_from_pos(p - origin).index.0;
                    if let Some((range, url)) = r
                        .links
                        .iter()
                        .find(|(range, _)| r.bytes.get(cursor).is_some_and(|b| range.contains(b)))
                    {
                        let a = r.bytes.partition_point(|b| *b < range.start);
                        let b = r
                            .bytes
                            .partition_point(|b| *b < range.end)
                            .min(r.bytes.len() - 1);
                        for k in a..b {
                            let start = r.galley.pos_from_cursor(CCursor::new(k)).left_bottom();
                            let end = r.galley.pos_from_cursor(CCursor::new(k + 1)).left_bottom();
                            if start.y == end.y {
                                painter.line_segment(
                                    [origin + start.to_vec2(), origin + end.to_vec2()],
                                    (1., self.inline.link),
                                );
                            }
                        }
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        // A click is one that did not move; egui no longer knows
                        // where it was pressed.
                        if ui.rect_contains_pointer(rect)
                            && ui.input(|i| i.pointer.primary_clicked())
                        {
                            match document::target(url, &dir) {
                                Some(document::Target::Web(url)) => {
                                    let modifier =
                                        ui.input(|i| i.modifiers.command || i.modifiers.shift);
                                    draw.out.push(Msg::OpenLink {
                                        environment: tab.environment().clone(),
                                        url,
                                        modifier,
                                    });
                                }
                                Some(document::Target::File(path)) => draw
                                    .out
                                    .push(Msg::OpenFile(tab.environment().clone(), path)),
                                Some(document::Target::Issue(number)) => {
                                    let env = tab.environment();
                                    let id = draw.state.hosts.work(env).and_then(|work| {
                                        let mut issues = work.tree.local_issues.iter();
                                        issues.find(|i| i.number == number).map(|i| i.id.clone())
                                    });
                                    if let Some(id) = id {
                                        draw.out.push(Msg::LocalIssueShow(env.clone(), id));
                                    }
                                }
                                None => {}
                            }
                        }
                    }
                }
                if self.dragging
                    && let Some(p) = pos
                {
                    let d = rect.clamp(p) - p;
                    let distance = d.y.abs() * 10000. + d.x.abs();
                    if distance < closest {
                        closest = distance;
                        let cursor = r.galley.cursor_from_pos(p - origin).index.0;
                        hit = Some((index, r.bytes[cursor.min(r.bytes.len() - 1)]));
                    }
                }
                let mut galley = r.galley.clone();
                let cursor = |p: Point| {
                    CCursor::new(
                        r.bytes
                            .partition_point(|b| (index, *b) < p)
                            .min(r.bytes.len() - 1),
                    )
                };
                let a = cursor(self.anchor);
                let b = cursor(self.head);
                if a != b {
                    paint_text_selection(&mut galley, ui.visuals(), &CCursorRange::two(a, b), None);
                }
                let mut pics = r.pictures.iter();
                for row in &galley.rows {
                    for g in &row.row.glyphs {
                        if g.chr == '\u{3000}'
                            && let Some(Some(c)) = pics.next()
                        {
                            emoji.alone(
                                &painter,
                                origin
                                    + row.pos.to_vec2()
                                    + vec2(g.pos.x + g.advance_width / 2., row.row.height() / 2.),
                                &c.to_string(),
                                16.,
                            );
                        }
                    }
                }
                painter.galley(origin, galley.clone(), ink);
                for formula in &r.formulas {
                    let g0 = galley.pos_from_cursor(CCursor::new(formula.glyph));
                    let center = origin + vec2(g0.left() + formula.size.x * 0.5, g0.center().y);
                    let min = ((center - formula.size * 0.5).to_vec2() * scale).round() / scale;
                    let img_rect = Rect::from_min_size(min.to_pos2(), formula.size);
                    painter.image(
                        formula.picture.texture.id(),
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                for fail in &r.failures {
                    let a = r.bytes.partition_point(|b| *b < fail.bytes.start);
                    let b = r
                        .bytes
                        .partition_point(|b| *b < fail.bytes.end)
                        .min(r.bytes.len().saturating_sub(1));
                    let mut area: Option<Rect> = None;
                    for k in a..b {
                        let start = galley.pos_from_cursor(CCursor::new(k));
                        let end = galley.pos_from_cursor(CCursor::new(k + 1));
                        let right = if end.top() == start.top() {
                            end.left()
                        } else {
                            start.left() + 8.
                        };
                        let seg = Rect::from_min_max(
                            origin + pos2(start.left(), start.top()).to_vec2(),
                            origin + pos2(right, start.bottom()).to_vec2(),
                        );
                        painter.line_segment(
                            [seg.left_bottom(), seg.right_bottom()],
                            (1., draw.theme.quiet),
                        );
                        area = Some(area.map_or(seg, |acc| acc.union(seg)));
                    }
                    if let Some(area) = area {
                        let id = ui.make_persistent_id(("math-fail", index, fail.bytes.start));
                        ui.interact(area, id, Sense::hover())
                            .on_hover_text(format!("Formula not rendered: {}", fail.note));
                    }
                }
            }
            y += l.height;
        }
        if let Some(i) = toggle {
            if !self.expanded.insert(read.before + i) {
                self.expanded.remove(&(read.before + i));
            }
            self.cache.retain(|_, l| !l.work);
            ui.ctx().request_repaint();
        }
        if let Some(point) = hit {
            if pressed && !shift {
                self.anchor = point;
            }
            if self.head != point {
                self.head = point;
                ui.ctx().request_repaint();
            }
            if down && let Some(p) = pos {
                if p.y < bounds.top() + 12. && (self.top > 0 || self.offset > 0.) {
                    self.offset -= 20.;
                    self.end = false;
                    ui.ctx().request_repaint();
                }
                if p.y > bounds.bottom() - 12. && !self.end {
                    self.offset += 20.;
                    ui.ctx().request_repaint();
                }
            }
        }
        if self.dragging
            && !self.requested_prefix
            && self.top == 0
            && self.offset <= 0.
            && read.before > 0
            && let Some(p) = pos
            && p.y <= bounds.top() + 12.
        {
            self.requested_prefix = true;
            draw.out.push(Msg::ConversationEarlier {
                tab: tab.clone(),
                messages: read.before.saturating_add(n),
            });
        }
        self.dragging &= down;
    }
    fn fraction(&self, n: usize) -> f32 {
        if self.end {
            1.
        } else {
            self.top as f32 / n as f32
        }
    }
}
