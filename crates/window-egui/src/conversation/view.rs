use super::document::{self, Point, Style};
use crate::{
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
use unicode_segmentation::UnicodeSegmentation;

pub fn whole(before: usize, n: usize) -> Option<usize> {
    (before > 0).then(|| before.saturating_add(n))
}

struct Run {
    pos: Pos2,
    galley: Arc<Galley>,
    bytes: Vec<usize>,
    pictures: Vec<Option<char>>,
    shaded: bool,
}
struct Layout {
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
    cache: HashMap<usize, Layout>,
    expanded: HashSet<usize>,
    anchor: Point,
    head: Point,
    dragging: bool,
    copying: bool,
    keys: Vec<Key>,
    requested_prefix: bool,
    revision: Option<u64>,
    known: tsumugi_model::KnownCodes,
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
        let width = self.width;
        let expanded = self.expanded.contains(&(read.before + i));
        let known = &self.known;
        self.cache.entry(i).or_insert_with(|| {
            let doc = document::message(m, expanded);
            let mut y = 32f32;
            let mut runs = vec![];
            for (range, style) in doc.rows {
                let line = &doc.text[range.clone()];
                let cells = if matches!(style, Style::Table) {
                    line.split('\t').collect::<Vec<_>>()
                } else {
                    vec![line]
                };
                let column = width / cells.len() as f32;
                let mut start = range.start;
                let mut height = 18f32;
                for (col, cell) in cells.into_iter().enumerate() {
                    let font = match style {
                        Style::Heading => theme::bold(18.),
                        Style::Code => FontId::monospace(14.),
                        _ => FontId::proportional(15.),
                    };
                    let (text, pictures) = emoji::gapped(cell);
                    let mut bytes = vec![];
                    for (at, g) in cell.grapheme_indices(true) {
                        if emoji::gapped(g).1.is_empty() {
                            bytes.extend(g.char_indices().map(|(j, _)| start + at + j))
                        } else {
                            bytes.push(start + at)
                        }
                    }
                    start += cell.len();
                    bytes.push(start);
                    start += 1;
                    let galley = ui.painter().layout(
                        text.into_owned(),
                        font,
                        ui.visuals().text_color(),
                        (column - 10.).max(1.),
                    );
                    height = height.max(galley.size().y);
                    runs.push(Run {
                        galley,
                        pos: pos2(18. + col as f32 * column, y),
                        bytes,
                        pictures,
                        shaded: matches!(style, Style::Table | Style::Code | Style::Quote),
                    });
                }
                y += height + 9.;
            }
            let pictures = super::thumb::keys(&read.pictures, i);
            y += 120. * pictures.len() as f32;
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
                    .map(|k| (k, Default::default()))
                    .collect(),
                source: m.clone(),
                height: y + 10.,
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
        let width = (bounds.width() - 48.).max(1.);
        let scale = ui.ctx().pixels_per_point();
        let ink = ui.visuals().text_color();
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
        if self.revision != Some(draw.state.revision) {
            self.revision = Some(draw.state.revision);
            let known = tsumugi_core::ended::known(&draw.state.hosts, &draw.state.readings, tab);
            if self.known != known {
                self.known = known;
                self.cache.clear();
            }
            self.cache.retain(|i, l| {
                read.messages.get(*i) == Some(&l.source)
                    && l.pictures
                        .iter()
                        .map(|(k, _)| k)
                        .eq(super::thumb::keys(&read.pictures, *i).iter())
            });
        }
        let keys = std::mem::take(&mut self.keys);
        if focused {
            if self.copying && self.anchor.min(self.head).0 >= read.before {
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
                        document::message(
                            &read.messages[i],
                            self.expanded.contains(&(read.before + i)),
                        )
                        .text
                    },
                ));
            }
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
            self.offset = self.layout(ui, read, n - 1).height - h;
        } else {
            self.offset += delta.clamp(-h * 2., h * 2.);
        }
        // Anchor the first visible item. Only a short tail needs backfilling.
        loop {
            while self.offset < 0. && self.top > 0 {
                self.top -= 1;
                let height = self.layout(ui, read, self.top).height;
                self.offset += height;
            }
            self.offset = self.offset.max(0.);
            let mut y = -self.offset;
            let mut i = self.top;
            while i < n && y < h {
                let height = self.layout(ui, read, i).height;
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
        if pressed {
            self.requested_prefix = false;
            self.dragging = pos.is_some_and(|p| bounds.contains(p) && p.x < track.left())
                && ui.rect_contains_pointer(bounds);
            if self.dragging {
                self.copying = false;
                draw.out.push(Msg::WindowFocus(id));
                draw.out.push(Msg::Focus(Area::Console));
            }
        }
        let mut closest = f32::INFINITY;
        let mut hit = None;
        let mut toggle = None;
        let mut y = bounds.top() - self.offset;
        for i in self.top..self.top + self.cache.len() {
            let Some(l) = self.cache.get_mut(&i) else {
                continue;
            };
            if tab.environment() == &draw.state.hosts.environment {
                let mut top = y + l.height - 10. - l.pictures.len() as f32 * 120.;
                for (key, pic) in &mut l.pictures {
                    pic.draw(
                        draw.state,
                        &painter,
                        key,
                        pos2(bounds.left() + 18., top),
                        width,
                    );
                    top += 120.;
                }
            }
            let index = read.before + i;
            let m = &l.source;
            let fold = m.tool.is_some() && m.incoming.is_none() || m.thinking && !m.narration;
            let title = if fold {
                if self.expanded.contains(&index) {
                    "▾ Details"
                } else {
                    "▸ Details"
                }
            } else if m.incoming.is_some() {
                "Received"
            } else {
                match m.role {
                    tsumugi_model::conversation::Role::User => "You",
                    _ => "Assistant",
                }
            };
            let header = Rect::from_min_size(pos2(bounds.left() + 14., y), vec2(100., 28.));
            painter.text(
                header.left_center(),
                Align2::LEFT_CENTER,
                title,
                theme::bold(14.),
                draw.theme.accent,
            );
            if fold {
                let response = ui.interact(
                    header,
                    ui.make_persistent_id(("fold", index)),
                    Sense::click(),
                );
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, title));
                if response.clicked() {
                    toggle = Some(i)
                }
            }
            for (j, code) in l.codes.iter().take(5).enumerate() {
                let rect = header
                    .translate(vec2(100. + j as f32 * 64., 0.))
                    .with_max_x(header.right() + 60. + j as f32 * 64.);
                if ui.put(rect, Link::new(code.as_str())).clicked() {
                    draw.out
                        .push(Msg::EndedShow(tab.environment().clone(), code.clone()))
                }
            }
            for r in &l.runs {
                let origin = (((r.pos + vec2(bounds.left(), y)).to_vec2() * scale).round() / scale)
                    .to_pos2();
                let rect = Rect::from_min_size(origin, r.galley.size());
                if r.shaded {
                    painter.rect_filled(rect.expand(3.), 3, draw.theme.var("--surface-faint"));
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
                painter.galley(origin, galley, ink);
            }
            y += l.height;
        }
        if let Some(i) = toggle {
            if !self.expanded.insert(read.before + i) {
                self.expanded.remove(&(read.before + i));
            }
            self.cache.remove(&i);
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
