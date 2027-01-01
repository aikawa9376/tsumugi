//! What a console holds, put in the shape the reader's Neovim takes: its
//! lines as text, their colours as marks over bytes, and where its cursor is.

use tsumugi_nvim::Mark;
use tsumugi_term::{Rgb, Screen};

/// The lines of `screen`, trailing blanks dropped, the stretches not drawn
/// in `foreground` on the console's own background marked with their look,
/// and the cursor as a line and a byte.
pub fn reading(screen: &Screen, foreground: Rgb) -> (Vec<String>, Vec<Mark>, (usize, usize)) {
    marked(screen, Some(foreground))
}

/// Keep the console's ink even when Neovim's Normal has a different foreground.
pub fn coloured(screen: &Screen) -> (Vec<String>, Vec<Mark>, (usize, usize)) {
    marked(screen, None)
}

fn marked(screen: &Screen, foreground: Option<Rgb>) -> (Vec<String>, Vec<Mark>, (usize, usize)) {
    let mut lines = Vec::with_capacity(screen.lines.len());
    let mut marks = Vec::new();
    for (i, line) in screen.lines.iter().enumerate() {
        let full = line.text();
        let kept = full.trim_end().len();
        let mut at = 0;
        for run in &line.runs {
            let start = at;
            at += run.text.len();
            let end = at.min(kept);
            let s = &run.style;
            let plain = Some(s.fg) == foreground
                && s.bg.is_none()
                && !s.bold
                && !s.italic
                && !s.underline();
            if start >= end || plain {
                continue;
            }
            marks.push(Mark {
                line: i,
                start,
                end,
                fg: s.fg.hex(),
                bg: s.bg.map(Rgb::hex),
                bold: s.bold,
                italic: s.italic,
                underline_style: s.underline_style,
                underline_color: s.underline_color,
            });
        }
        lines.push(full[..kept].to_string());
    }
    let cursor = screen
        .cursor
        .map(|c| {
            let line = screen.lines.get(c.row);
            (c.row, line.map_or(0, |l| l.byte_at(c.col)))
        })
        .unwrap_or((screen.lines.len().saturating_sub(1), 0));
    (lines, marks, cursor)
}
