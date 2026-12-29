pub use qrcodegen::QrCode;
use qrcodegen::QrCodeEcc;
use std::fmt::Write;

/// `text` as a code, to be drawn module by module.
pub fn encode(text: &str) -> Result<QrCode, String> {
    if text.is_empty() || text.len() > 7089 {
        return Err("Invalid QR input length".into());
    }
    QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|_| "Address too long for a QR code".to_owned())
}

/// The code of `text` as an SVG with its quiet border, and its side in
/// modules.
pub fn svg_path(text: &str) -> Result<(u32, String), String> {
    let qr = encode(text)?;
    let size = qr.size() as u32 + 8;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}"><rect width="100%" height="100%" fill="#fff"/><path fill="#000" shape-rendering="crispEdges" d=""##
    );
    for y in 0..qr.size() {
        let mut x = 0;
        while x < qr.size() {
            if !qr.get_module(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while x < qr.size() && qr.get_module(x, y) {
                x += 1;
            }
            write!(
                svg,
                "M{} {}h{}v1H{}z",
                start + 4,
                y + 4,
                x - start,
                start + 4
            )
            .unwrap();
        }
    }
    svg.push_str(r#""/></svg>"#);
    Ok((size, svg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_have_a_four_module_white_border_and_stable_pixels() {
        for address in [
            "192.168.1.3:47130".to_owned(),
            format!("tc{}", "abc_-".repeat(100)),
        ] {
            let (size, svg) = svg_path(&address).unwrap();
            assert_eq!(svg_path(&address).unwrap(), (size, svg.clone()));
            assert!(svg.contains(&format!("viewBox=\"0 0 {size} {size}\"")));
            assert!(svg.contains("fill=\"#fff\""));
            assert_eq!(svg.matches("<path ").count(), 1);
            assert!(svg.contains("M4 4h"));
            assert!(svg.contains(&format!("M4 {}h", size - 5)));
        }
    }

    #[test]
    fn invalid_input_is_never_echoed() {
        assert!(svg_path("").is_err());
        let long = "x".repeat(5000);
        assert!(!svg_path(&long).unwrap_err().contains(&long));
    }
}
