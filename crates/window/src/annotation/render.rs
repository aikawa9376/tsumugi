//! Pixels for the editor and for the final, flattened attachment.

use std::io::Cursor;
use std::sync::{Arc, OnceLock};

use image::{DynamicImage, ImageDecoder as _, ImageReader, RgbaImage};
use resvg::{tiny_skia, usvg};
use tsumugi_core::annotation::{Shape, Size, svg_marks};

pub(super) fn decode(bytes: &[u8]) -> image::ImageResult<RgbaImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

pub(super) fn size(image: &RgbaImage) -> Size {
    Size {
        width: image.width(),
        height: image.height(),
    }
}

pub(super) fn png(image: &RgbaImage) -> image::ImageResult<Vec<u8>> {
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

pub(super) fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            let bundled =
                include_bytes!("../../../../assets/fonts/JetBrainsMonoNerdFontMono-Bold.woff2");
            if let Ok(font) = wuff::decompress_woff2(bundled) {
                db.load_font_data(font);
            }
            for name in [
                "Arial",
                "Liberation Sans",
                "DejaVu Sans",
                "JetBrainsMono Nerd Font Mono",
            ] {
                if db
                    .faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == name))
                {
                    db.set_sans_serif_family(name);
                    break;
                }
            }
            Arc::new(db)
        })
        .clone()
}

pub(super) fn flatten(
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

#[cfg(test)]
mod tests {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::io::Cursor;
    use tsumugi_core::annotation::{Color, Point, Shape, Tool, Width};

    #[test]
    fn exporting_a_pin_draws_its_number_and_note() {
        let mut drawing = tsumugi_core::annotation::Drawing::default();
        drawing.add(Shape::pin(Point::new(0.3, 0.5), Color::Blue));
        drawing.set_note(0, "Here".into());
        let original = image::RgbaImage::from_pixel(500, 220, image::Rgba([10, 10, 10, 255]));
        let bytes = super::flatten(&original, drawing.shapes(), super::fonts()).unwrap();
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
        let image = super::decode(source.get_ref()).unwrap();
        let marks = [Shape::stroke(
            Tool::Rectangle,
            Point::new(0.2, 0.2),
            Point::new(0.8, 0.8),
            Color::Red,
            Width::Thick,
        )];
        let png = super::flatten(&image, &marks, super::fonts()).unwrap();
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
}
