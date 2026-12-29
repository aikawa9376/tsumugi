//! Pixels for the image annotation editor and for the final, flattened attachment.

use std::io::{Cursor, Write as _};
use std::sync::{Arc, OnceLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageDecoder as _, ImageReader, RgbaImage};
use resvg::{tiny_skia, usvg};
use tsumugi_core::annotation::{Shape, Size, svg_marks};
use tsumugi_core::attach::Input;
use tsumugi_protocol::{Ask, MAX_KEPT_FILE_BYTES};

pub fn decode(bytes: &[u8]) -> image::ImageResult<RgbaImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

pub fn size(image: &RgbaImage) -> Size {
    Size {
        width: image.width(),
        height: image.height(),
    }
}

pub fn png(image: &RgbaImage) -> image::ImageResult<Vec<u8>> {
    use image::ImageEncoder as _;
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(bytes)
}

pub fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            let bundled =
                include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Bold.woff2");
            if let Ok(font) = wuff::decompress_woff2(bundled) {
                db.load_font_data(font);
            }
            // What text of a family not here, or of none named, is drawn in.
            let bundled = "JetBrainsMono Nerd Font Mono";
            let first = |db: &usvg::fontdb::Database, names: &[&'static str]| {
                let here = |name: &str| {
                    db.faces()
                        .any(|face| face.families.iter().any(|(family, _)| family == name))
                };
                names.iter().copied().find(|name| here(name))
            };
            let sans = [
                "Arial",
                "Liberation Sans",
                "DejaVu Sans",
                "Noto Sans",
                bundled,
            ];
            let serif = [
                "Times New Roman",
                "Liberation Serif",
                "DejaVu Serif",
                "Noto Serif",
            ];
            if let Some(name) = first(&db, &sans) {
                db.set_sans_serif_family(name);
            }
            if let Some(name) = first(&db, &serif).or_else(|| first(&db, &sans)) {
                db.set_serif_family(name);
            }
            Arc::new(db)
        })
        .clone()
}

pub fn flatten(
    image: &RgbaImage,
    shapes: &[Shape],
    fontdb: Arc<usvg::fontdb::Database>,
) -> Result<Vec<u8>, String> {
    let Size { width, height } = size(image);
    let marks = svg_marks(shapes, None, size(image));
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">{marks}</svg>"#,
    );
    let options = usvg::Options {
        fontdb,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg, &options).map_err(|error| error.to_string())?;
    let mut layer =
        tiny_skia::Pixmap::new(width, height).ok_or("Cannot allocate an annotation layer")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut layer.as_mut());

    let mut result = image.clone();
    for (base, mark) in result.pixels_mut().zip(layer.pixels()) {
        if mark.alpha() != 0 {
            use image::Pixel as _;
            let p = mark.demultiply();
            base.blend(&image::Rgba([p.red(), p.green(), p.blue(), p.alpha()]));
        }
    }
    png(&result).map_err(|error| error.to_string())
}

/// The ask that keeps the image of `mime`, its bytes in base64, for `input`.
pub fn keep_ask(input: Input, mime: String, data: String) -> Ask {
    match input {
        Input::Prompt => Ask::KeepImage { mime, data },
        Input::NewTask | Input::LocalIssue | Input::IssueEdit => Ask::KeepAttachment { mime, data },
    }
}

/// The ask that keeps a PNG on a remote work host, checking the upload limit.
pub fn remote_save_ask(input: Input, png: &[u8]) -> Result<Ask, String> {
    // The host's mutation limit is stricter than the transport frame limit.
    if png.len() > MAX_KEPT_FILE_BYTES as usize {
        return Err(format!(
            "The edited image is larger than the {} KiB upload limit",
            MAX_KEPT_FILE_BYTES / 1024
        ));
    }
    Ok(keep_ask(input, "image/png".into(), STANDARD.encode(png)))
}

/// Writes `png` to a temporary file so a local work host can copy it in.
pub fn write_temp_png(png: &[u8]) -> std::io::Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix("annotation-")
        .suffix(".png")
        .tempfile()?;
    file.write_all(png)?;
    Ok(file)
}

/// Decodes a `data:...,<base64>` image URL returned by a work host.
pub fn decode_data_url(url: &str) -> Result<Arc<[u8]>, String> {
    let (_, data) = url
        .split_once(',')
        .ok_or("The work host returned an invalid image")?;
    STANDARD
        .decode(data)
        .map(Arc::from)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::io::Cursor;
    use tsumugi_core::annotation::{Color, Point, Shape, Tool, Width};

    #[test]
    fn exporting_a_pin_draws_its_number_and_note() {
        let mut drawing = tsumugi_core::annotation::Drawing::default();
        drawing.add(Shape::pin(Point::new(0.3, 0.5), Color::Blue));
        drawing.set_note(0, "Here".into());
        let original = image::RgbaImage::from_pixel(500, 220, image::Rgba([10, 10, 10, 255]));
        let bytes = flatten(&original, drawing.shapes(), fonts()).unwrap();
        let image = image::load_from_memory(&bytes).unwrap().into_rgba8();
        let white = |x, y| image.get_pixel(x, y).0[..3].iter().all(|ch| *ch > 200);
        assert!((139..162).any(|x| (100..120).any(|y| white(x, y))));
        assert!((169..230).any(|x| (100..120).any(|y| white(x, y))));
    }

    #[test]
    fn flattening_draws_at_original_size_and_writes_png_regardless_of_input_format() {
        let original = DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 60, Rgb([250, 250, 250])));
        let mut source = Cursor::new(Vec::new());
        original.write_to(&mut source, ImageFormat::Jpeg).unwrap();
        let image = decode(source.get_ref()).unwrap();
        let marks = [Shape::stroke(
            Tool::Rectangle,
            Point::new(0.2, 0.2),
            Point::new(0.8, 0.8),
            Color::Red,
            Width::Thick,
        )];
        let png = flatten(&image, &marks, fonts()).unwrap();
        assert_eq!(image::guess_format(&png).unwrap(), ImageFormat::Png);
        let flattened = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(flattened.dimensions(), (120, 60));
        assert_eq!(
            *flattened.get_pixel(60, 30),
            image::Rgba([250, 250, 250, 255])
        );
        let [r, g, b, a] = flattened.get_pixel(60, 12).0;
        assert_eq!(a, 255);
        assert!(r > g + 100 && r > b + 100);
    }

    #[test]
    fn data_url_decodes_base64_payload() {
        let bytes = decode_data_url("data:image/png;base64,cG5n").unwrap();
        assert_eq!(&*bytes, b"png");
        assert!(decode_data_url("not-a-data-url").is_err());
    }
}
