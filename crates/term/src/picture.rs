//! Images as the window shows them: encoded as PNG, as `data:` URLs, and the
//! small copy a list draws.

use std::sync::Arc;

use base64::Engine;
use image::{DynamicImage, ImageFormat};

/// How tall a small copy is, in pixels: twice the height the list draws it
/// at, for a Retina display.
pub const THUMB_HEIGHT: u32 = 80;

/// How wide a small copy may be, so a wide image stays a strip.
pub const THUMB_WIDTH: u32 = 240;

/// `image` within the small copy's bounds, as a PNG `data:` URL.
pub fn thumb(image: &DynamicImage) -> Option<Arc<str>> {
    let small = if image.height() > THUMB_HEIGHT || image.width() > THUMB_WIDTH {
        image.thumbnail(THUMB_WIDTH, THUMB_HEIGHT)
    } else {
        image.clone()
    };
    Some(data_url("image/png", &png(&small)?))
}

/// `image` encoded as PNG.
pub fn png(image: &DynamicImage) -> Option<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// `bytes` of `mime` as a `data:` URL.
pub fn data_url(mime: &str, bytes: &[u8]) -> Arc<str> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:{mime};base64,{b64}").into()
}

/// RGBA pixels as a PNG `data:` URL.
pub(crate) fn rgba_url(width: u32, height: u32, rgba: &[u8]) -> Option<Arc<str>> {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(rgba).ok()?;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:image/png;base64,{b64}").into())
}

#[test]
fn bot_picture_crops_the_centre_and_encodes_only_square_pixels() {
    use image::GenericImageView;
    let source = DynamicImage::ImageRgb8(image::RgbImage::from_fn(12, 4, |x, _| {
        image::Rgb(if (4..8).contains(&x) { [255,0,0] } else { [0,0,255] })
    }));
    for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
        let mut bytes = std::io::Cursor::new(Vec::new());
        source.write_to(&mut bytes, format).unwrap();
        let result = bot_picture(bytes.get_ref()).unwrap();
        assert_eq!(image::guess_format(&result).unwrap(), ImageFormat::Png);
        let image = image::load_from_memory(&result).unwrap();
        assert_eq!(image.dimensions(), (256,256));
        for x in [0,128,255] {
            assert!(image.get_pixel(x, 128)[0] > 180);
        }
    }
}

#[test]
fn bot_picture_refuses_corrupt_unsupported_and_oversized_input() {
    assert!(bot_picture(b"not an image").is_err());
    assert!(bot_picture(b"GIF89a").is_err());
    assert!(bot_picture(b"\x89PNG\r\n\x1a\n").is_err());
    assert!(bot_picture(&vec![0; BOT_PICTURE_LIMIT + 1]).unwrap_err().contains("large"));
    let wide = png(&DynamicImage::new_rgb8(16385, 1)).unwrap();
    assert!(bot_picture(&wide).unwrap_err().contains("large"));
}
