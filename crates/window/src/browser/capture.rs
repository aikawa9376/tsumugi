use super::annotations::Element;
use super::engine::{PageView, Region};
use tsumugi_protocol::ImageFormat;

fn crop_rect(rect: [f64; 4], viewport: [f64; 2], pixels: [u32; 2]) -> Result<[u32; 4], String> {
    if !rect.iter().chain(viewport.iter()).all(|v| v.is_finite())
        || viewport.iter().any(|v| *v <= 0.0)
        || rect[2] <= 0.0
        || rect[3] <= 0.0
        || pixels.contains(&0)
    {
        return Err("The selected element has no visible image".into());
    }
    let sx = f64::from(pixels[0]) / viewport[0];
    let sy = f64::from(pixels[1]) / viewport[1];
    let x = (rect[0].max(0.0) * sx).floor().min(f64::from(pixels[0])) as u32;
    let y = (rect[1].max(0.0) * sy).floor().min(f64::from(pixels[1])) as u32;
    let right = ((rect[0] + rect[2]).max(0.0) * sx)
        .ceil()
        .min(f64::from(pixels[0])) as u32;
    let bottom = ((rect[1] + rect[3]).max(0.0) * sy)
        .ceil()
        .min(f64::from(pixels[1])) as u32;
    if right <= x || bottom <= y {
        return Err("The selected element is outside the viewport".into());
    }
    Ok([x, y, right - x, bottom - y])
}

fn encode(image: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(bytes.into_inner())
}

/// `image` encoded as `format`.
pub(super) fn encode_as(
    image: &image::DynamicImage,
    format: ImageFormat,
) -> Result<Vec<u8>, String> {
    match format {
        ImageFormat::Png => encode(image),
        ImageFormat::Jpeg => {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(image.to_rgb8())
                .write_to(&mut bytes, image::ImageFormat::Jpeg)
                .map_err(|e| e.to_string())?;
            Ok(bytes.into_inner())
        }
    }
}

/// The part of `image`, a snapshot of the page, that `element` covers.
pub(super) fn crop(image: &image::DynamicImage, element: &Element) -> Result<Vec<u8>, String> {
    let [x, y, w, h] = crop_rect(
        element.rect,
        element.viewport,
        [image.width(), image.height()],
    )?;
    encode(&image.crop_imm(x, y, w, h))
}

/// The visible part of the page as a PNG, with the image it was made from.
/// `url` is the page it must still be showing when the image is taken.
pub(super) async fn page(
    view: &dyn PageView,
    url: &str,
) -> Result<(image::DynamicImage, Vec<u8>), String> {
    shot(view, url, Region::Visible).await
}

/// The whole document of the page, as a picture, scrolled or not. `size` is
/// the document's width and height in CSS pixels.
pub(super) async fn whole(
    view: &dyn PageView,
    url: &str,
    size: [f64; 2],
) -> Result<image::DynamicImage, String> {
    shot(view, url, Region::Whole(size))
        .await
        .map(|(image, _)| image)
}

async fn shot(
    view: &dyn PageView,
    url: &str,
    region: Region,
) -> Result<(image::DynamicImage, Vec<u8>), String> {
    if view.url().ok().as_deref() != Some(url) {
        return Err("The page changed before its image was captured".into());
    }
    let image = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        view.capture_snapshot(region),
    )
    .await
    .map_err(|_| "The browser image timed out".to_string())??;
    if view.url().ok().as_deref() != Some(url) {
        return Err("The page changed while its image was captured".into());
    }
    let png = encode(&image)?;
    Ok((image, png))
}

#[cfg(test)]
pub(super) async fn element(view: &dyn PageView, element: &Element) -> Result<Vec<u8>, String> {
    let (image, _) = page(view, &element.url).await?;
    crop(&image, element)
}

/// The page as a PDF, laid out as for print.
pub(super) async fn pdf(view: &dyn PageView) -> Result<Vec<u8>, String> {
    tokio::time::timeout(std::time::Duration::from_secs(30), view.print_to_pdf())
        .await
        .map_err(|_| "The browser did not finish the PDF in time".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_encoded_as_the_kind_the_agent_asked_for() {
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([10, 200, 30, 255]),
        ));
        let png = encode_as(&image, ImageFormat::Png).unwrap();
        assert_eq!(&png[..4], b"\x89PNG");
        // A JPEG has no transparency, which the page's picture has.
        let jpeg = encode_as(&image, ImageFormat::Jpeg).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        let back = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (4, 3));
    }

    #[test]
    fn element_images_clip_to_the_visible_viewport_and_use_snapshot_pixels() {
        assert_eq!(
            crop_rect([-10.0, 20.0, 40.0, 30.0], [100.0, 100.0], [200, 200]).unwrap(),
            [0, 40, 60, 60]
        );
        assert_eq!(
            crop_rect([90.0, 95.0, 30.0, 20.0], [100.0, 100.0], [200, 200]).unwrap(),
            [180, 190, 20, 10]
        );
        assert!(crop_rect([110.0, 0.0, 20.0, 20.0], [100.0, 100.0], [200, 200]).is_err());
        assert!(crop_rect([0.0, 0.0, f64::NAN, 20.0], [100.0, 100.0], [200, 200]).is_err());
    }
}
