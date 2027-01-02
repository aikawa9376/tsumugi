//! Format detection and parsers/renderers for the file viewer:
//! SVG (resvg), CSV/TSV tables, Jupyter notebooks (.ipynb), video preview
//! probing (ffprobe/ffmpeg), smart-case in-file search, and go-to-line.
use crate::syntax;
use base64::Engine;
use eframe::egui::{
    Color32, ColorImage, FontFamily, FontId,
    text::{LayoutJob, TextFormat, TextWrapping},
};
use std::{
    ops::Range,
    path::Path,
    process::{Command, Stdio},
};
use tsumugi_core::viewers::{FileKind, Zoom};

/// Specific viewer format derived from the file extension and `FileKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Plain,
    Markdown,
    Image,
    Svg,
    Pdf,
    Csv(char),
    Notebook,
    Movie,
    Html,
}

impl Format {
    pub(super) fn of(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("svg") => Self::Svg,
            Some("csv") => Self::Csv(','),
            Some("tsv") => Self::Csv('\t'),
            Some("ipynb") => Self::Notebook,
            _ => match FileKind::of(path) {
                FileKind::Markdown => Self::Markdown,
                FileKind::Image => Self::Image,
                FileKind::Pdf => Self::Pdf,
                FileKind::Movie => Self::Movie,
                FileKind::Html => Self::Html,
                FileKind::Text => Self::Plain,
            },
        }
    }
}

/// PDF raster width scaled with zoom, clamped so pages stay sharp without
/// excessive memory usage.
pub(super) fn pdf_width(zoom: Zoom) -> u32 {
    (1600.0 * zoom.factor()).round().clamp(800.0, 3200.0) as u32
}

/// Rasterize an SVG document into an egui `ColorImage` using `resvg` with
/// the system's fonts, and the size it says it is.
pub(super) fn render_svg(
    bytes: &[u8],
    max_side: u32,
) -> Result<(ColorImage, eframe::egui::Vec2), String> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options {
        // An embedded SVG must not widen the document’s file access.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        fontdb: tsumugi_window_shared::annotation::fonts(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).map_err(|e| e.to_string())?;
    let size = tree.size();
    let (src_w, src_h) = (size.width().max(1.), size.height().max(1.));
    let scale = (max_side.max(1) as f32 / src_w.max(src_h)).clamp(0.1, 16.);
    let w = (src_w * scale).round().clamp(1., max_side.max(1) as f32) as u32;
    let h = (src_h * scale).round().clamp(1., max_side.max(1) as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("SVG dimensions are invalid")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let image = ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixmap.data());
    Ok((image, eframe::egui::vec2(size.width(), size.height())))
}

/// RFC-4180 CSV / TSV parser supporting quoted fields, doubled quotes, and
/// embedded delimiters or newlines.
pub(super) fn parse_csv(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
        } else if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else if c == '\n' {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Parsed Jupyter notebook (`.ipynb`).
pub(super) struct Notebook {
    pub(super) cells: Vec<NotebookCell>,
}

pub(super) struct NotebookCell {
    pub(super) kind: CellKind,
    pub(super) execution: Option<u64>,
    pub(super) source: String,
    pub(super) outputs: Vec<CellOutput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CellKind {
    Markdown,
    Code,
    Raw,
}

pub(super) enum CellOutput {
    Text(String),
    Error(String),
    Image(ColorImage),
}

fn json_lines(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect::<String>(),
        _ => String::new(),
    }
}

fn decode_notebook_image(b64: &str) -> Option<ColorImage> {
    let cleaned: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .ok()?;
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}

pub(super) fn parse_notebook(text: &str) -> Result<Notebook, String> {
    let root: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let cells_arr = root
        .get("cells")
        .and_then(serde_json::Value::as_array)
        .ok_or("Not a valid Jupyter notebook (missing cells array)")?;
    let mut cells = Vec::with_capacity(cells_arr.len());
    for cell in cells_arr {
        let kind = match cell
            .get("cell_type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("raw")
        {
            "markdown" => CellKind::Markdown,
            "code" => CellKind::Code,
            _ => CellKind::Raw,
        };
        let execution = cell
            .get("execution_count")
            .and_then(serde_json::Value::as_u64);
        let source = cell.get("source").map(json_lines).unwrap_or_default();
        let mut outputs = Vec::new();
        if let Some(arr) = cell.get("outputs").and_then(serde_json::Value::as_array) {
            for out in arr {
                let otype = out
                    .get("output_type")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                match otype {
                    "stream" => {
                        if let Some(t) = out.get("text") {
                            let s = json_lines(t);
                            if !s.is_empty() {
                                outputs.push(CellOutput::Text(s));
                            }
                        }
                    }
                    "error" => {
                        let ename = out
                            .get("ename")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("Error");
                        let evalue = out
                            .get("evalue")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        let tb = out
                            .get("traceback")
                            .and_then(serde_json::Value::as_array)
                            .map(|lines| {
                                lines
                                    .iter()
                                    .filter_map(serde_json::Value::as_str)
                                    .map(strip_ansi)
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                            .unwrap_or_default();
                        let msg = if tb.is_empty() {
                            format!("{ename}: {evalue}")
                        } else {
                            tb
                        };
                        outputs.push(CellOutput::Error(msg));
                    }
                    "execute_result" | "display_data" => {
                        if let Some(data) = out.get("data").and_then(serde_json::Value::as_object) {
                            let mut pushed_img = false;
                            for mime in ["image/png", "image/jpeg"] {
                                if let Some(val) = data.get(mime)
                                    && let Some(img) = decode_notebook_image(&json_lines(val))
                                {
                                    outputs.push(CellOutput::Image(img));
                                    pushed_img = true;
                                    break;
                                }
                            }
                            if !pushed_img && let Some(val) = data.get("text/plain") {
                                let s = json_lines(val);
                                if !s.is_empty() {
                                    outputs.push(CellOutput::Text(s));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        cells.push(NotebookCell {
            kind,
            execution,
            source,
            outputs,
        });
    }
    Ok(Notebook { cells })
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for x in chars.by_ref() {
                    if ('@'..='~').contains(&x) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Probed video metadata and optional poster frame extracted by `ffprobe`/`ffmpeg`.
pub(super) struct VideoInfo {
    pub(super) duration: Option<f64>,
    pub(super) dimensions: Option<(u32, u32)>,
    pub(super) poster: Option<ColorImage>,
}

pub(super) fn probe_video(path: &Path) -> VideoInfo {
    let mut duration = None;
    let mut dimensions = None;
    if let Ok(out) = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
        && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
    {
        if let Some(stream) = val
            .get("streams")
            .and_then(serde_json::Value::as_array)
            .and_then(|a| a.first())
            && let (Some(w), Some(h)) = (
                stream.get("width").and_then(serde_json::Value::as_u64),
                stream.get("height").and_then(serde_json::Value::as_u64),
            )
        {
            dimensions = Some((w as u32, h as u32));
        }
        duration = val
            .get("format")
            .and_then(|f| f.get("duration"))
            .and_then(serde_json::Value::as_str)
            .and_then(|s| s.parse::<f64>().ok());
    }
    let poster = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", "00:00:00.5", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale='min(1280,iw)':-1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success() && !o.stdout.is_empty())
        .and_then(|o| image::load_from_memory(&o.stdout).ok())
        .map(|img| {
            let rgba = img.into_rgba8();
            ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            )
        });
    VideoInfo {
        duration,
        dimensions,
        poster,
    }
}

pub(super) fn format_duration(seconds: f64) -> String {
    let secs = seconds.max(0.).round() as u64;
    let mins = secs / 60;
    let rem = secs % 60;
    if mins >= 60 {
        format!("{}:{:02}:{:02}", mins / 60, mins % 60, rem)
    } else {
        format!("{mins}:{rem:02}")
    }
}

/// Smart-case search across indexed lines: case-sensitive when `query` has any
/// uppercase letter, case-insensitive otherwise. Returns 0-based line indices.
pub(super) fn find_matches(text: &str, lines: &[Range<usize>], query: &str) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let careful = query.chars().any(char::is_uppercase);
    let needle = if careful {
        query.to_owned()
    } else {
        query.to_lowercase()
    };
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, range)| {
            let line = &text[range.clone()];
            let hit = if careful {
                line.contains(&needle)
            } else {
                line.to_lowercase().contains(&needle)
            };
            hit.then_some(i)
        })
        .collect()
}

/// `line` on one line with its colours, its tabs spread, and every smart-case
/// occurrence of `query` in Bold Code on `wait`, stronger on the `current`
/// match's line.
pub(super) fn highlighted_line(
    line: &str,
    spans: &[syntax::Span],
    query: &str,
    font: FontId,
    palette: &syntax::Palette,
    wait: Color32,
    current: bool,
) -> LayoutJob {
    let mut job = LayoutJob {
        wrap: TextWrapping {
            max_width: f32::INFINITY,
            max_rows: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let expanded = line.replace('\t', "    ");
    let ink = palette[syntax::Role::Plain as usize];
    if expanded.is_empty() {
        job.append("", 0., TextFormat::simple(font, ink));
        return job;
    }
    // Spans count the bytes of the line before its tabs were spread.
    let (mut seen, mut tabs) = (0, 0);
    let mut shifted = |at: usize| {
        let at = at.clamp(seen, line.len());
        tabs += line.as_bytes()[seen..at]
            .iter()
            .filter(|byte| **byte == b'\t')
            .count();
        seen = at;
        at + 3 * tabs
    };
    let coloured: Vec<(Range<usize>, syntax::Role)> = spans
        .iter()
        .map(|span| {
            let start = shifted(span.range.start);
            (start..shifted(span.range.end), span.role)
        })
        .filter(|(range, _)| {
            expanded.is_char_boundary(range.start) && expanded.is_char_boundary(range.end)
        })
        .collect();
    let found = wait.gamma_multiply(if current { 0.42 } else { 0.24 });
    let matches = found_in(&expanded, query);
    let mut cuts = vec![0, expanded.len()];
    for range in coloured.iter().map(|(range, _)| range).chain(&matches) {
        cuts.extend([range.start, range.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let (mut span, mut hit) = (0, 0);
    for piece in cuts.windows(2) {
        let (start, end) = (piece[0], piece[1]);
        while coloured
            .get(span)
            .is_some_and(|(range, _)| range.end <= start)
        {
            span += 1;
        }
        while matches.get(hit).is_some_and(|range| range.end <= start) {
            hit += 1;
        }
        let role = coloured
            .get(span)
            .filter(|(range, _)| range.start <= start)
            .map_or(syntax::Role::Plain, |(_, role)| *role);
        let mut format = TextFormat::simple(font.clone(), palette[role as usize]);
        if matches.get(hit).is_some_and(|range| range.start <= start) {
            format.font_id.family = FontFamily::Name("Bold Code".into());
            format.color = ink;
            format.background = found;
        } else {
            format.italics = role == syntax::Role::Comment;
        }
        job.append(&expanded[start..end], 0., format);
    }
    job
}

/// Where `query` stands in `text`, by smart case.
fn found_in(text: &str, query: &str) -> Vec<Range<usize>> {
    let careful = query.chars().any(char::is_uppercase);
    let (haystack, needle) = if careful {
        (text.to_owned(), query.to_owned())
    } else {
        (text.to_lowercase(), query.to_lowercase())
    };
    // Lower case of another length would put the matches elsewhere.
    if needle.is_empty() || haystack.len() != text.len() {
        return Vec::new();
    }
    haystack
        .match_indices(&needle)
        .map(|(at, found)| at..at + found.len())
        .filter(|range| text.is_char_boundary(range.start) && text.is_char_boundary(range.end))
        .collect()
}

/// Parses a 1-based user line input into a clamped 0-based line index.
pub(super) fn parse_line_number(input: &str, total: usize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    let n: usize = input.trim().parse().ok()?;
    if n == 0 {
        return Some(0);
    }
    Some(n.saturating_sub(1).min(total - 1))
}

/// Converts a local filesystem path into a `file://` URL.
pub(super) fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy();
    let encoded: String = text
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}
