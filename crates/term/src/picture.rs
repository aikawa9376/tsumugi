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

/// How far apart, of 255 a channel, two copies of one image may be on
/// average: each was made smaller in a way of its own. Of 60 screenshots
/// scaled to 600 pixels, the farthest stayed below 2 where pixels were mixed
/// and below 4 where they were only left out.
const ALIKE: f64 = 4.0;

/// The first of `copies`, each a small copy as [`thumb`] makes it, that is
/// closest to `drawn`, one image an agent made smaller by itself; all are
/// `data:` URLs. None when none shows the same.
pub fn closest<T>(drawn: &str, copies: impl IntoIterator<Item = (T, Arc<str>)>) -> Option<T> {
    let drawn = decoded(drawn)?;
    closest_with(
        drawn.width(),
        drawn.height(),
        |w, h| drawn.thumbnail_exact(w, h).to_rgba8(),
        copies,
    )
}

/// Match the displayed frame directly, without a PNG round trip.
pub fn closest_rgba<T>(
    width: u32,
    height: u32,
    rgba: &[u8],
    copies: impl IntoIterator<Item = (T, Arc<str>)>,
) -> Option<T> {
    if width == 0 || height == 0 {
        return None;
    }
    let drawn = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, rgba)?;
    closest_with(
        width,
        height,
        |w, h| image::imageops::thumbnail(&drawn, w, h),
        copies,
    )
}

fn closest_with<T>(
    width: u32,
    height: u32,
    thumbnail: impl Fn(u32, u32) -> image::RgbaImage,
    copies: impl IntoIterator<Item = (T, Arc<str>)>,
) -> Option<T> {
    let scale = |bound: u32, side: u32| f64::from(bound) / f64::from(side.max(1));
    let fit = scale(THUMB_WIDTH, width)
        .min(scale(THUMB_HEIGHT, height))
        .min(1.0);
    let side = |of: u32| ((f64::from(of) * fit).round() as u32).max(1);
    let (width, height) = (side(width), side(height));
    let mut found: Option<(f64, T)> = None;
    for (which, copy) in copies {
        let Some(copy) = decoded(&copy) else {
            continue;
        };
        // An agent may draw an image smaller than its small copy.
        let (w, h) = (copy.width().min(width), copy.height().min(height));
        let across = f64::from(copy.width()) * f64::from(height);
        let down = f64::from(copy.height()) * f64::from(width);
        let slack = f64::from(copy.width().max(width) + copy.height().max(height));
        if (across - down).abs() > slack {
            continue;
        }
        let apart = apart(&thumbnail(w, h), &copy.thumbnail_exact(w, h).to_rgba8());
        if apart <= ALIKE && found.as_ref().is_none_or(|(least, _)| apart < *least) {
            found = Some((apart, which));
        }
    }
    found.map(|(_, which)| which)
}

fn decoded(url: &str) -> Option<DynamicImage> {
    let (_, data) = url.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    image::load_from_memory(&bytes).ok()
}

/// How far two images of one size are apart on average, a channel.
fn apart(one: &image::RgbaImage, other: &image::RgbaImage) -> f64 {
    let ink = |p: &image::Rgba<u8>, at: usize| f64::from(p[at]) * f64::from(p[3]) / 255.0;
    let sum: f64 = one
        .pixels()
        .zip(other.pixels())
        .map(|(a, b)| {
            (0..3)
                .map(|at| (ink(a, at) - ink(b, at)).abs())
                .sum::<f64>()
        })
        .sum();
    sum / (f64::from(one.width()) * f64::from(one.height()) * 3.0).max(1.0)
}

/// RGBA pixels as a PNG `data:` URL.
pub fn rgba_url(width: u32, height: u32, rgba: &[u8]) -> Option<Arc<str>> {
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

pub const BOT_PICTURE_LIMIT: usize = 10 * 1024 * 1024;

/// Both ends normalise the image. The window keeps uploads small enough
/// for the request journal, and the host cannot trust a client's decoder.
pub fn bot_picture(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    use image::{ImageDecoder, ImageReader, Limits, imageops::FilterType};
    const LARGE: &str = "Image too large (maximum 10 MiB, 16384 per side and 24 megapixels)";
    const INVALID: &str = "Cannot decode this image. The file may be damaged.";
    if bytes.len() > BOT_PICTURE_LIMIT {
        return Err(LARGE);
    }
    let Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) =
        image::guess_format(bytes)
    else {
        return Err("Choose a PNG, JPEG or WebP image");
    };
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let reason = |error| match error {
        image::ImageError::Limits(_) => LARGE,
        _ => INVALID,
    };
    let mut decoder = reader.into_decoder().map_err(reason)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(INVALID);
    }
    if u64::from(w) * u64::from(h) > 24_000_000 || decoder.total_bytes() > 128 * 1024 * 1024 {
        return Err(LARGE);
    }
    let orientation = decoder.orientation().map_err(reason)?;
    let image = DynamicImage::from_decoder(decoder).map_err(reason)?;
    let side = w.min(h);
    let mut square = image.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    drop(image);
    square.apply_orientation(orientation);
    let small = square.resize_exact(256, 256, FilterType::Triangle);
    png(&DynamicImage::ImageRgba8(small.into_rgba8())).ok_or("Cannot encode this picture")
}

#[test]
fn bot_picture_crops_the_centre_and_encodes_only_square_pixels() {
    use image::GenericImageView;
    let source = DynamicImage::ImageRgb8(image::RgbImage::from_fn(12, 4, |x, _| {
        image::Rgb(if (4..8).contains(&x) {
            [255, 0, 0]
        } else {
            [0, 0, 255]
        })
    }));
    for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
        let mut bytes = std::io::Cursor::new(Vec::new());
        source.write_to(&mut bytes, format).unwrap();
        let result = bot_picture(bytes.get_ref()).unwrap();
        assert_eq!(image::guess_format(&result).unwrap(), ImageFormat::Png);
        let image = image::load_from_memory(&result).unwrap();
        assert_eq!(image.dimensions(), (256, 256));
        for x in [0, 128, 255] {
            assert!(image.get_pixel(x, 128)[0] > 180);
        }
    }
}

#[test]
fn bot_picture_refuses_corrupt_unsupported_and_oversized_input() {
    assert!(bot_picture(b"not an image").is_err());
    assert!(bot_picture(b"GIF89a").is_err());
    assert!(bot_picture(b"\x89PNG\r\n\x1a\n").is_err());
    assert!(
        bot_picture(&vec![0; BOT_PICTURE_LIMIT + 1])
            .unwrap_err()
            .contains("large")
    );
    let wide = png(&DynamicImage::new_rgb8(16385, 1)).unwrap();
    assert!(bot_picture(&wide).unwrap_err().contains("large"));
}

#[cfg(test)]
mod closest_tests {
    use super::*;
    use image::imageops::FilterType;

    /// A page of text-like marks, `seed` telling one from another.
    fn page(width: u32, height: u32, seed: u32) -> DynamicImage {
        DynamicImage::ImageRgba8(image::RgbaImage::from_fn(width, height, |x, y| {
            let word = (x / 37).wrapping_mul(7) ^ (y / 23).wrapping_mul(13) ^ seed;
            let on = word.wrapping_mul(2_654_435_761) >> 29 == 0;
            let ink = if on { 220 } else { 24 };
            image::Rgba([ink, ink, (seed * 40 % 200) as u8, 255])
        }))
    }

    fn url(image: &DynamicImage) -> Arc<str> {
        data_url("image/png", &png(image).unwrap())
    }

    #[test]
    fn raw_pixels_find_the_original_without_encoding_the_drawing() {
        let original = page(400, 300, 2);
        let small = original.thumbnail(200, 150).into_rgba8();
        let copies = [
            (1, thumb(&page(400, 300, 1)).unwrap()),
            (2, thumb(&original).unwrap()),
        ];
        assert_eq!(closest_rgba(200, 150, &small, copies.clone()), Some(2));
        assert_eq!(closest_rgba(200, 150, &[], copies), None);
    }

    #[test]
    fn a_picture_made_smaller_finds_the_copy_of_its_original() {
        let pages: Vec<_> = (0..3).map(|seed| page(1600, 900, seed)).collect();
        let copies: Vec<_> = (pages.iter().enumerate())
            .map(|(at, page)| (at, thumb(page).unwrap()))
            .collect();
        for (filter, width) in [
            (FilterType::Nearest, 1000),
            (FilterType::Triangle, 400),
            (FilterType::Lanczos3, 1000),
        ] {
            for (at, page) in pages.iter().enumerate() {
                let small = page.resize(width, 900, filter);
                assert_eq!(
                    closest(&url(&small), copies.clone()),
                    Some(at),
                    "{filter:?} {width}"
                );
            }
        }
    }

    #[test]
    fn a_picture_of_another_shape_or_look_is_not_taken_for_a_copy() {
        let copy = thumb(&page(1600, 900, 1)).unwrap();
        let find = |image: &DynamicImage| closest(&url(image), [((), copy.clone())]);
        assert_eq!(
            find(&page(400, 225, 1).resize_exact(400, 300, FilterType::Triangle)),
            None
        );
        assert_eq!(find(&page(1600, 900, 4)), None);
        assert_eq!(closest("not an image", [((), copy.clone())]), None);
        assert_eq!(closest::<()>(&copy, []), None);
    }

    #[test]
    fn of_copies_that_look_the_same_the_first_is_taken() {
        let copy = thumb(&page(1600, 900, 1)).unwrap();
        assert_eq!(
            closest(&copy.clone(), [(1, copy.clone()), (2, copy)]),
            Some(1)
        );
    }
}
