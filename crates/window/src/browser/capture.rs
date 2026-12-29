#[cfg(test)]
use super::annotations::Element;
use super::engine::{PageView, Region};
use tsumugi_window_shared::browser::capture::encode;
pub(super) use tsumugi_window_shared::browser::capture::{crop, encode_as};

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
