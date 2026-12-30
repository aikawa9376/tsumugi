//! Local file images are read alongside their document, off the UI thread.
use super::{Document, Format, Read, formats, shown};
use eframe::egui::{self, TextureHandle, Vec2, vec2};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub(super) fn markdown_path(file: &Path, root: &Path, url: &str) -> Option<PathBuf> {
    let raw = url.split(['?', '#']).next()?;
    let mut bytes = raw.bytes();
    let mut path = Vec::new();
    while let Some(byte) = bytes.next() {
        path.push(if byte == b'%' {
            let hex = |b: u8| char::from(b).to_digit(16).map(|v| v as u8);
            hex(bytes.next()?)? * 16 + hex(bytes.next()?)?
        } else {
            byte
        });
    }
    let path = std::str::from_utf8(&path).ok()?;
    if path.contains(':') || Path::new(path).is_absolute() {
        return None;
    }
    let found = file.parent()?.join(path).canonicalize().ok()?;
    (found.starts_with(root.canonicalize().ok()?) && found.is_file()).then_some(found)
}

pub(super) fn read(file: &Path, root: &Path, ctx: &egui::Context) -> Read {
    if !file.is_file() {
        return Err("Not a regular file".into());
    }
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut loaded = HashMap::<PathBuf, (TextureHandle, Vec2)>::new();
    let mut remaining = super::MOVING;
    let doc = crate::markdown::file(&text, |url| {
        let path = markdown_path(file, root, url)?;
        if let Some(image) = loaded.get(&path) {
            return Some(image.clone());
        }
        if remaining == 0 || std::fs::metadata(&path).ok()?.len() > 32 << 20 {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        let (pixels, size) = match Format::of(&path) {
            Format::Svg => formats::render_svg(&bytes, 1600).ok()?,
            Format::Image => {
                let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
                    .with_guessed_format()
                    .ok()?;
                let (w, h) = reader.into_dimensions().ok()?;
                if u64::from(w) * u64::from(h) > (remaining / 4) as u64 {
                    return None;
                }
                let picture = image::load_from_memory(&bytes).ok()?;
                let max = ctx.input(|i| i.max_texture_side) as u32;
                let picture = if w.max(h) > max {
                    picture.thumbnail(max, max)
                } else {
                    picture
                };
                (shown(&picture.into_rgba8()), vec2(w as f32, h as f32))
            }
            _ => return None,
        };
        remaining = remaining.checked_sub(pixels.pixels().len() * 4)?;
        let image = (
            ctx.load_texture("markdown-image", pixels, Default::default()),
            size,
        );
        loaded.insert(path, image.clone());
        Some(image)
    });
    Ok(Document::Markdown(text, doc))
}
