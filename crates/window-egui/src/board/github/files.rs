use super::*;
use crate::{syntax, theme::ScrollExt};
use std::{ops::Range, path::Path};
use tsumugi_model::github::FileChange;

impl Page {
    pub(super) fn refresh_files(&mut self, next: &Thread) {
        let paths = next
            .files
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>();
        self.sync_files(&paths, !matches!(self.read, Some(Ok(_))));
        if let Some(Ok(previous)) = &self.read {
            let old = previous
                .files
                .iter()
                .map(|f| (f.path.as_str(), &f.patch))
                .collect::<std::collections::HashMap<_, _>>();
            let mut keep = std::collections::HashMap::new();
            for file in &next.files {
                if let Some(entry) = self.patches.remove(&file.path)
                    && old.get(file.path.as_str()).copied() == Some(&file.patch)
                {
                    keep.insert(file.path.clone(), entry);
                }
            }
            self.patches = keep;
        }
    }

    fn sync_files(&mut self, paths: &[&str], first: bool) {
        let present = paths
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        self.expanded_files.retain(|p| present.contains(p.as_str()));
        if first && let [only] = paths {
            self.expanded_files.insert((*only).to_owned());
        }
    }

    pub(super) fn files(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        thread: &Thread,
    ) -> Option<(String, String, bool)> {
        if thread.files.is_empty() {
            return None;
        }
        let theme = draw.theme;
        ui.add_space(space::XL);
        let viewed = thread.files.iter().filter(|f| f.viewed).count();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Files").font(theme::bold(13.)));
            ui.label(
                RichText::new(format!("{viewed} / {} viewed", thread.files.len()))
                    .size(12.)
                    .color(theme.var("--text-3")),
            );
        });
        let mut toggle = None;
        for file in &thread.files {
            ui.add_space(space::BASE);
            let open = self.expanded_files.contains(&file.path);
            let card = Frame::NONE
                .fill(theme.var("--ground"))
                .corner_radius(radius::MD)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let (clicked, viewed) =
                        header(ui, draw, file, open, !thread.pull_id.is_empty());
                    if let Some(v) = viewed {
                        toggle = Some((thread.pull_id.clone(), file.path.clone(), v));
                    }
                    if clicked {
                        if open {
                            self.expanded_files.remove(&file.path);
                        } else {
                            self.expanded_files.insert(file.path.clone());
                        }
                        ui.ctx().request_repaint();
                    }
                    if open {
                        divider(ui, theme);
                        if let Some(text) = file.patch.as_deref() {
                            let cache = self.patches.entry(file.path.clone()).or_default();
                            cache.show(ui, theme, &file.path, text);
                        } else {
                            Frame::NONE
                                .inner_margin(Margin::symmetric(12, 6))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("(patch unavailable)")
                                            .size(12.)
                                            .color(theme.var("--text-3")),
                                    );
                                });
                        }
                    }
                });
            ui.painter().rect_stroke(
                card.response.rect,
                radius::MD,
                (1., theme.var("--line")),
                StrokeKind::Inside,
            );
        }
        toggle
    }
}

fn status(word: &str) -> (&'static str, &'static str) {
    match word {
        "added" => ("A", "--done"),
        "removed" => ("D", "--fail"),
        "renamed" => ("R", "--coord"),
        _ => ("M", "--wait"),
    }
}

fn header(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    file: &FileChange,
    open: bool,
    can_view: bool,
) -> (bool, Option<bool>) {
    let theme = draw.theme;
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    a11y::toggle(&row, open, &file.path);
    ui.painter().rect_filled(
        rect,
        if open {
            TOP
        } else {
            CornerRadius::same(radius::MD as u8)
        },
        theme.var("--raised"),
    );
    let mut left = rect.left_center() + vec2(space::LG, 0.);
    let mut toggle = None;
    if can_view {
        let slot = Rect::from_center_size(left + vec2(8., 0.), vec2(16., 16.));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot));
        child.spacing_mut().interact_size = vec2(16., 16.);
        child.spacing_mut().button_padding = vec2(0., 0.);
        let mut v = file.viewed;
        let r = parts::check(&mut child, &mut v, "");
        a11y::toggle(&r, file.viewed, &format!("Mark {} viewed", file.path));
        if r.changed() {
            toggle = Some(v);
        }
        left.x = r.rect.right() + space::BASE;
    }
    draw.pictures.icon(
        ui,
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        Rect::from_center_size(left + vec2(6., 0.), vec2(12., 12.)),
        theme.var("--text-3"),
    );
    left.x += 12. + space::MD;
    let (letter, color) = status(&file.status);
    let bounds = ui.painter().text(
        left,
        egui::Align2::LEFT_CENTER,
        letter,
        FontId::new(11.5, egui::FontFamily::Name("Bold Code".into())),
        theme.var(color),
    );
    left.x = bounds.right() + space::MD;
    let mut right = rect.right() - space::LG;
    let painter = ui.painter_at(Rect::from_min_max(
        egui::pos2(left.x.min(right), rect.top()),
        egui::pos2(right, rect.bottom()),
    ));
    for (count, color) in [
        (format!("−{}", file.deletions), "--fail"),
        (format!("+{}", file.additions), "--done"),
    ] {
        let bounds = painter.text(
            egui::pos2(right, left.y),
            egui::Align2::RIGHT_CENTER,
            count,
            FontId::monospace(12.),
            theme.var(color),
        );
        right = bounds.left() - space::SM;
    }
    let width = label_width(left.x, right + space::SM);
    if width > 12. {
        let ink = theme.var(if file.viewed { "--text-3" } else { "--text" });
        let path = theme::line(&painter, &file.path, FontId::monospace(12.5), ink, width);
        painter.galley(left - vec2(0., path.size().y / 2.), path, ink);
    }
    (
        row.on_hover_text(&file.path).clicked() && toggle.is_none(),
        toggle,
    )
}

fn split(patch: &str) -> (String, Vec<Range<usize>>) {
    let mut code = String::with_capacity(patch.len());
    let mut rows = Vec::new();
    let mut offset = 0;
    for raw in patch.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        rows.push(offset..offset + line.len());
        offset += raw.len();
        if let Some(body) = line.strip_prefix(['+', '-', ' ']) {
            code.push_str(body);
        }
        code.push('\n');
    }
    (code, rows)
}

#[derive(Default)]
pub(super) struct Patch {
    rows: Vec<Range<usize>>,
    width: f32,
    revision: Option<u64>,
    pending: Option<mpsc::Receiver<syntax::Lines>>,
    spans: syntax::Lines,
}

impl Patch {
    fn prepare(&mut self, ui: &Ui, path: &str, text: &str) {
        let rev = syntax::rev();
        if self.revision == Some(rev) {
            return;
        }
        let (code, rows) = split(text);
        self.rows = rows;
        self.width = ui
            .fonts_mut(|fonts| {
                let font = FontId::monospace(12.);
                let cell = fonts.glyph_width(&font, ' ');
                text.lines()
                    .map(|line| {
                        line.chars()
                            .map(|c| match c {
                                '\t' => 4. * cell,
                                c if c.is_ascii() => cell,
                                c => fonts.glyph_width(&font, c),
                            })
                            .sum::<f32>()
                    })
                    .fold(0., f32::max)
            })
            .ceil()
            + 2. * space::LG;
        self.revision = Some(rev);
        self.spans.clear();
        self.pending = None;
        if let Some(language) = syntax::of_path(Path::new(path)) {
            let (tx, rx) = mpsc::channel();
            let ctx = ui.ctx().clone();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                if tx.send(syntax::highlight(&code, &language)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
    }

    fn show(&mut self, ui: &mut Ui, theme: &theme::Theme, path: &str, text: &str) {
        self.prepare(ui, path, text);
        if let Some(rx) = &self.pending
            && let Ok(lines) = rx.try_recv()
        {
            self.spans = lines;
            self.pending = None;
        }
        let width = self.width.max(ui.available_width());
        let h = height::DIFF_LINE;
        let palette = syntax::palette(theme);
        // The bar lies below the last line, not over it.
        let below = if self.width > ui.available_width() {
            space::SM as i8
        } else {
            0
        };
        ScrollArea::horizontal()
            .id_salt(("patch", path))
            .auto_shrink([false, true])
            .content_margin(egui::Margin {
                bottom: below,
                ..egui::Margin::ZERO
            })
            .show_scroll(ui, theme, |ui| {
                let origin = ui.cursor().min;
                ui.set_min_size(vec2(width, h * self.rows.len() as f32));
                let start = ((ui.clip_rect().top() - origin.y) / h).floor() as usize;
                let end = ((ui.clip_rect().bottom() - origin.y) / h).ceil() as usize;
                ui.skip_ahead_auto_ids(start.min(self.rows.len()));
                for i in start..end.min(self.rows.len()) {
                    let rect = Rect::from_min_size(origin + vec2(0., i as f32 * h), vec2(width, h));
                    let line = &text[self.rows[i].clone()];
                    let dark = ui.visuals().dark_mode;
                    let (ink, fill) = if line.starts_with("@@") {
                        (theme.var("--coord"), theme.var("--surface-faint"))
                    } else if line.starts_with('+') {
                        let ink = theme.var("--done");
                        (ink, ink.gamma_multiply(if dark { 0.12 } else { 0.11 }))
                    } else if line.starts_with('-') {
                        let ink = theme.var("--fail");
                        (ink, ink.gamma_multiply(if dark { 0.13 } else { 0.11 }))
                    } else {
                        (theme.var("--text-2"), Color32::TRANSPARENT)
                    };
                    let bottom = i + 1 == self.rows.len();
                    let radius = if bottom {
                        CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: TOP.nw,
                            se: TOP.ne,
                        }
                    } else {
                        CornerRadius::ZERO
                    };
                    ui.painter().rect_filled(rect, radius, fill);
                    let spans = self.spans.get(i).map(Vec::as_slice).unwrap_or_default();
                    let job = coloured(line, ink, spans, &palette);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(space::LG, 0.)))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            ui.add(egui::Label::new(job).extend().selectable(true));
                        },
                    );
                }
            });
    }
}

fn coloured(
    line: &str,
    ink: Color32,
    spans: &[syntax::Span],
    palette: &syntax::Palette,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut append = |text: &str, color| {
        job.append(
            text,
            0.,
            egui::TextFormat::simple(FontId::monospace(12.), color),
        );
    };
    if spans.is_empty() {
        append(line, ink);
    } else {
        let body = &line[1..];
        append(&line[..1], ink);
        let mut at = 0;
        for span in spans {
            append(
                &body[at..span.range.start],
                palette[syntax::Role::Plain as usize],
            );
            append(&body[span.range.clone()], palette[span.role as usize]);
            at = span.range.end;
        }
        append(&body[at..], palette[syntax::Role::Plain as usize]);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_has_a_letter_and_semantic_ink_even_for_unknown_changes() {
        assert_eq!(status("added"), ("A", "--done"));
        assert_eq!(status("removed"), ("D", "--fail"));
        assert_eq!(status("renamed"), ("R", "--coord"));
        assert_eq!(status("modified"), ("M", "--wait"));
        assert_eq!(status("changed"), ("M", "--wait"));
    }

    #[test]
    fn patch_keeps_row_indices_and_strips_only_the_diff_marker() {
        let patch = "@@ -1 +1 @@\n---x\n+++x\n context\n+\n";
        let (code, rows) = split(patch);
        assert_eq!(code, "\n--x\n++x\ncontext\n\n");
        assert_eq!(rows.len(), 5);
        assert_eq!(&patch[rows[0].clone()], "@@ -1 +1 @@");
        assert_eq!(&patch[rows[3].clone()], " context");
    }

    #[test]
    fn a_single_file_opens_once_and_refresh_preserves_manual_collapse() {
        let mut page = Page::default();
        page.sync_files(&["only"], true);
        assert!(page.expanded_files.remove("only"));
        page.sync_files(&["only"], false);
        assert!(page.expanded_files.is_empty());
        page.sync_files(&["one", "two"], true);
        assert!(page.expanded_files.is_empty());
        page.expanded_files.insert("one".into());
        page.sync_files(&["two"], false);
        assert!(!page.expanded_files.contains("one"));
    }

    #[test]
    fn only_the_same_patch_at_the_same_path_keeps_its_colours() {
        let mut page = Page::default();
        let mut old = Thread::default();
        for path in ["keep", "change", "gone"] {
            old.files.push(FileChange {
                path: path.into(),
                patch: Some("+old".into()),
                ..Default::default()
            });
            page.patches.insert(path.into(), Patch::default());
        }
        let mut next = old.clone();
        next.files[0].viewed = true;
        next.files[1].patch = Some("+new".into());
        next.files[2].path = "new".into();
        page.read = Some(Ok(Box::new(old)));
        page.refresh_files(&next);
        assert_eq!(page.patches.len(), 1);
        assert!(page.patches.contains_key("keep"));
    }
}
