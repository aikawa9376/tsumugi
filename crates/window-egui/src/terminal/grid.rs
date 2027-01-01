use super::*;
use felis_grid::{
    AttrFlags, Attributes, Cell, ClusterText, Color, CursorStyle, Grapheme, ScreenBuffer,
};
use std::num::NonZeroU32;
use tsumugi_term::{CursorShape, GridFrame, Rgb};
use unicode_segmentation::UnicodeSegmentation;

fn glyph(grid: &mut ScreenBuffer, text: &str) -> Grapheme {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return Grapheme::Empty;
    };
    if chars.next().is_some()
        && let Some(cluster) = ClusterText::new(text)
        && let Some(id) = NonZeroU32::new(grid.cluster_count() as u32 + 1)
        && grid.install_cluster(id, cluster)
    {
        return Grapheme::Cluster(id);
    }
    match first {
        ' ' => Grapheme::Empty,
        '!'..='~' => Grapheme::Ascii(first as u8),
        c => Grapheme::Char(c),
    }
}

pub(super) fn frame(screen: &Screen, palette: &Palette, preedit: &str) -> GridFrame {
    let mut grid = ScreenBuffer::with_scrollback(
        screen.rows.clamp(1, 1000) as u16,
        screen.cols.clamp(1, 1000) as u16,
        0,
    );
    let rgb = |v: Rgb| Color::Rgb(v.r, v.g, v.b);
    for (row, line) in screen.lines.iter().take(grid.rows() as usize).enumerate() {
        let mut col = 0;
        for run in &line.runs {
            let s = run.style;
            let mut flags = AttrFlags::empty();
            flags.set(AttrFlags::BOLD, s.bold);
            flags.set(AttrFlags::ITALIC, s.italic);
            flags.set(AttrFlags::UNDERLINE, s.underline());
            flags.set(AttrFlags::STRIKETHROUGH, s.strike);
            let style = grid.style_table_mut().intern(Attributes {
                fg: if s.fg == palette.foreground {
                    Color::Default
                } else {
                    rgb(s.fg)
                },
                bg: s.bg.map_or(Color::Default, rgb),
                flags,
                underline_style: s.underline_style.unwrap_or_default(),
                underline_color: s.underline_color.map_or(Color::Default, rgb),
            });
            let end = (col + run.width).min(grid.cols() as usize);
            for g in run.text.graphemes(true) {
                if col >= end {
                    break;
                }
                let grapheme = glyph(&mut grid, g);
                grid.set_cell(
                    row as u16,
                    col as u16,
                    Cell {
                        style,
                        grapheme,
                        ..Default::default()
                    },
                );
                col += 1;
                if run.wide && col < end {
                    grid.set_cell(
                        row as u16,
                        col as u16,
                        Cell {
                            style,
                            grapheme: Grapheme::Spacer,
                            ..Default::default()
                        },
                    );
                    col += 1;
                }
            }
            col = end;
        }
    }
    let (row, col) = screen.caret.unwrap_or_default();
    let (row, col, shape, blink) =
        screen
            .cursor
            .map_or((row, col, CursorStyle::Block, false), |c| {
                (
                    c.row,
                    c.col,
                    match c.shape {
                        CursorShape::Block => CursorStyle::Block,
                        CursorShape::Beam => CursorStyle::Bar,
                        CursorShape::Underline => CursorStyle::Underline,
                    },
                    c.blink,
                )
            });
    let _ = grid.set_cursor_state(
        row.min(grid.rows() as usize - 1) as u16,
        col.min(grid.cols() as usize - 1) as u16,
        screen.cursor.is_some(),
        shape,
        blink,
    );
    GridFrame {
        screen: grid,
        palette: Palette {
            background: screen.background,
            ..palette.clone()
        },
        indexed: HashMap::new(),
        reverse: false,
        viewport: 0,
        viewport_max: 0,
        alternate: false,
        composed: preedit.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn underline_shapes_and_colours_reach_the_renderer() {
        use felis_grid::UnderlineStyle::*;
        use tsumugi_term::{Line, Run, Style};
        let palette = Palette::default();
        let kinds = [
            None,
            Some(Single),
            Some(Double),
            Some(Curly),
            Some(Dotted),
            Some(Dashed),
        ];
        let runs = kinds
            .into_iter()
            .map(|kind| Run {
                text: "x".into(),
                width: 1,
                wide: false,
                apart: false,
                style: Style {
                    fg: palette.foreground,
                    bg: None,
                    bold: false,
                    italic: false,
                    strike: false,
                    underline_style: kind,
                    underline_color: kind.map(|_| Rgb::new(1, 2, 3)),
                },
            })
            .collect();
        let screen = Screen {
            rows: 1,
            cols: kinds.len(),
            background: palette.background,
            caret: None,
            cursor: None,
            lines: vec![Line { runs }],
        };
        let grid = frame(&screen, &palette, "").screen;
        for (col, kind) in kinds.into_iter().enumerate() {
            let attrs = grid.style(grid.cell(0, col as u16).unwrap().style);
            assert_eq!(attrs.flags.contains(AttrFlags::UNDERLINE), kind.is_some());
            assert_eq!(attrs.underline_style, kind.unwrap_or_default());
            assert_eq!(
                attrs.underline_color,
                kind.map_or(Color::Default, |_| Color::Rgb(1, 2, 3))
            );
        }
    }

    #[test]
    fn wide_clusters_keep_the_next_column_style_and_caret() {
        use tsumugi_term::{Cursor, Line, Run, Style};
        let palette = Palette::default();
        let style = Style {
            fg: palette.foreground,
            bg: None,
            bold: false,
            italic: false,
            underline_style: None,
            underline_color: None,
            strike: false,
        };
        let screen = Screen {
            rows: 1,
            cols: 4,
            background: palette.background,
            caret: Some((0, 3)),
            cursor: Some(Cursor {
                row: 0,
                col: 3,
                shape: CursorShape::Beam,
                blink: false,
            }),
            lines: vec![Line {
                runs: vec![
                    Run {
                        text: "日".into(),
                        width: 2,
                        wide: true,
                        apart: true,
                        style,
                    },
                    Run {
                        text: "e\u{301}x".into(),
                        width: 2,
                        wide: false,
                        apart: false,
                        style: Style {
                            bg: Some(Rgb::new(1, 2, 3)),
                            bold: true,
                            italic: true,
                            underline_style: Some(tsumugi_term::UnderlineStyle::Single),
                            ..style
                        },
                    },
                ],
            }],
        };
        assert_eq!(
            tsumugi_window_shared::console_read::coloured(&screen).1[0].fg,
            palette.foreground.hex()
        );
        let grid = frame(&screen, &palette, "文").screen;
        assert_eq!(grid.cell(0, 1).unwrap().grapheme, Grapheme::Spacer);
        let Grapheme::Cluster(id) = grid.cell(0, 2).unwrap().grapheme else {
            panic!()
        };
        assert_eq!(grid.cluster_str(id), Some("e\u{301}"));
        let cell = grid.cell(0, 3).unwrap();
        assert_eq!(cell.grapheme, Grapheme::Ascii(b'x'));
        let attrs = grid.style(cell.style);
        assert_eq!(attrs.fg, Color::Default);
        assert_eq!(attrs.bg, Color::Rgb(1, 2, 3));
        assert!(
            attrs
                .flags
                .contains(AttrFlags::BOLD | AttrFlags::ITALIC | AttrFlags::UNDERLINE)
        );
        assert_eq!(grid.cursor_style(), CursorStyle::Bar);
        assert_eq!(grid.cursor().col, 3);
    }
}
