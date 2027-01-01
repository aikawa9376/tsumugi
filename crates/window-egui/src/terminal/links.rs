use super::*;
use felis_grid::{Grapheme, ScreenBuffer, push_cell_text};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

type Cell = (u16, u16);

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Hit {
    pub first: Cell,
    pub last: Cell,
    pub text: String,
}

impl Hit {
    fn contains(&self, at: Cell) -> bool {
        (self.first..=self.last).contains(&at)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Target {
    Web,
    File(PathBuf, Option<u32>, Option<u32>),
    Text,
}
impl Target {
    pub fn open(&self, tab: &Tab, text: &str, modifier: bool) -> Option<Msg> {
        let environment = tab.environment().clone();
        Some(match self {
            Self::Web => Msg::OpenLink {
                environment,
                url: text.into(),
                modifier,
            },
            Self::File(path, line, col) => Msg::OpenFileAt {
                environment,
                path: path.clone(),
                line: *line,
                col: *col,
            },
            Self::Text => return None,
        })
    }
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{206f}')).collect()
}

fn web(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.chars().any(char::is_whitespace)
        && url::Url::parse(text).is_ok()
}

pub(super) fn hash(text: &str) -> bool {
    // A plain number or a word of these letters is no commit.
    (7..=40).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_hexdigit())
        && text.bytes().any(|b| b.is_ascii_digit())
        && text.bytes().any(|b| b.is_ascii_alphabetic())
}

fn location(text: &str) -> (&str, Option<u32>, Option<u32>) {
    let positive = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
    if let Some((path, at)) = text.strip_suffix(')').and_then(|s| s.rsplit_once('('))
        && let Some((line, col)) = at.split_once(',')
        && let (Some(line), Some(col)) = (positive(line), positive(col))
    {
        return (path, Some(line), Some(col));
    }
    if let Some((left, right)) = text.rsplit_once(':')
        && let Some(n) = positive(right)
    {
        if let Some((path, line)) = left.rsplit_once(':')
            && let Some(line) = positive(line)
        {
            return (path, Some(line), Some(n));
        }
        return (left, Some(n), None);
    }
    (text, None, None)
}

fn token(raw: &str) -> &str {
    let text = raw
        .trim_start_matches(['(', '[', '{'])
        .trim_end_matches([',', '.', ';', ']', '}']);
    let text = if !text.contains('(') {
        text.trim_end_matches(')')
    } else {
        text
    };
    if text.contains("://") {
        return text;
    }
    // rg appends a colon and the matching text without a separating space.
    let mut parts = text.split(':');
    let mut end = parts.next().unwrap().len();
    for n in parts.take(2) {
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        end += 1 + n.len();
    }
    &text[..end]
}

#[derive(Default)]
struct Run {
    text: String,
    cells: Vec<(usize, Cell)>,
    link: Option<std::num::NonZeroU16>,
}
impl Run {
    fn finish(&mut self, screen: &ScreenBuffer, hits: &mut Vec<Hit>) {
        if self.cells.is_empty() {
            return;
        }
        if let Some(id) = self.link {
            if let Some(entry) = screen.hyperlink(id) {
                let uri = entry.uri.as_str();
                if (web(uri) || uri.starts_with("file://")) && clean(uri) == uri {
                    hits.push(Hit {
                        first: self.cells[0].1,
                        last: self.cells.last().unwrap().1,
                        text: uri.to_owned(),
                    });
                }
            }
        } else {
            for raw in self.text.split(|c: char| {
                c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`' | '|')
            }) {
                let text = token(raw);
                if text.is_empty()
                    || text == ".."
                    || (!text.contains(['/', '.', ':'])
                        && !hash(text)
                        && location(text).1.is_none()
                        && !matches!(text, "Makefile" | "Dockerfile" | "README" | "LICENSE"))
                {
                    continue;
                }
                let start = text.as_ptr() as usize - self.text.as_ptr() as usize;
                let first = self.cells.partition_point(|(byte, _)| *byte < start);
                let end = self
                    .cells
                    .partition_point(|(byte, _)| *byte < start + text.len());
                if first < end && clean(text) == text {
                    hits.push(Hit {
                        first: self.cells[first].1,
                        last: self.cells[end - 1].1,
                        text: text.to_owned(),
                    });
                }
            }
        }
        self.cells.clear();
        self.text.clear();
    }
}

pub(super) fn scan(screen: &ScreenBuffer) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut run = Run::default();
    for row in 0..screen.rows() {
        if !screen.row_soft_wrap_continued(row) {
            run.finish(screen, &mut hits);
        }
        let cells = screen.row_cells(row).unwrap_or_default();
        let end = cells
            .iter()
            .rposition(|c| !matches!(c.grapheme, Grapheme::Empty))
            .map_or(0, |i| i + 1);
        for (col, cell) in cells[..end].iter().enumerate() {
            if run.link != cell.link {
                run.finish(screen, &mut hits);
                run.link = cell.link;
            }
            let byte = run.text.len();
            push_cell_text(cell, screen.cluster_table(), &mut run.text);
            let byte = if byte == run.text.len() {
                run.cells.last().map_or(byte, |c| c.0)
            } else {
                byte
            };
            run.cells.push((byte, (row, col as u16)));
        }
    }
    run.finish(screen, &mut hits);
    hits
}

pub(super) fn resolve(
    text: &str,
    base: Option<&Path>,
    is_file: impl FnOnce(&Path) -> bool,
) -> Option<Target> {
    if clean(text) != text {
        return None;
    }
    if web(text) {
        return Some(Target::Web);
    }
    if hash(text) {
        return Some(Target::Text);
    }
    let (name, line, col) = location(text);
    let Some(base) = base else {
        return Some(Target::Text);
    };
    let path = if name.starts_with("file://") {
        let content::Directory::Local(path) = content::Directory::parse(name, None)? else {
            return None;
        };
        if clean(&path) != path {
            return None;
        }
        PathBuf::from(path)
    } else if name.contains("://") {
        return None;
    } else if let Some(rest) = name.strip_prefix("~/") {
        std::env::home_dir()?.join(rest)
    } else if !base.is_absolute() && !Path::new(name).is_absolute() {
        return None;
    } else {
        base.join(name)
    };
    is_file(&path).then_some(Target::File(path, line, col))
}

#[derive(Default)]
pub(super) struct Hover {
    cell: Option<Cell>,
    pub current: Option<(Hit, Target)>,
}
impl Hover {
    pub fn update(
        &mut self,
        at: Option<Cell>,
        screen: Option<&ScreenBuffer>,
        view: &ViewState,
        tab: &Tab,
        clicked: bool,
    ) {
        if self.cell == at && !clicked {
            return;
        }
        self.cell = at;
        self.current = None;
        let (Some(at), Some(screen)) = (at, screen) else {
            return;
        };
        let Some(hit) = scan(screen).into_iter().find(|hit| hit.contains(at)) else {
            return;
        };
        let base = start::link_directory(view, tab);
        if let Some(target @ (Target::Web | Target::File(..))) =
            resolve(&hit.text, base.as_deref(), Path::is_file)
        {
            self.current = Some((hit, target));
        }
    }
}

impl Hover {
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        theme: &crate::theme::Theme,
        screen: &ScreenBuffer,
    ) {
        let Some((hit, target)) = &self.current else {
            return;
        };
        if !scan(screen).contains(hit) {
            self.current = None;
            return;
        }
        let text = match target {
            Target::File(path, line, col) => {
                let mut text = path.display().to_string();
                for n in [line, col].into_iter().flatten() {
                    text.push_str(&format!(":{n}"));
                }
                clean(&text)
            }
            _ => clean(&hit.text),
        };
        let painter = ui.painter().with_clip_rect(rect);
        let ink = theme.var("--text-2");
        let galley = painter.layout_no_wrap(text, egui::FontId::monospace(12.), ink);
        let size = galley.size() + vec2(16., 8.);
        let pill = Rect::from_min_size(rect.left_bottom() + vec2(8., -8. - size.y), size);
        painter.rect_filled(pill, 6., theme.var("--raised"));
        painter.galley(pill.min + vec2(8., 4.), galley, ink);
    }
}
