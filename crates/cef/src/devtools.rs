//! What Chromium is asked over the protocol of its tools for developers: the
//! pictures and PDFs of a page, and its log.

use cef::*;
use serde_json::{Value, json};

use crate::pages::Own;

/// The longest side a picture has, in device pixels: Chromium draws a larger
/// one with its beginning repeated where the rest should be.
const LONGEST: f64 = 16_384.0;

/// What a picture takes in: what is in view, or the document of `whole` CSS
/// pixels, of `density` device pixels each.
fn picture(whole: Option<[f64; 2]>, density: f64) -> Value {
    let mut asked = json!({ "format": "png", "optimizeForSpeed": true });
    if let Some([width, height]) = whole {
        let scale = (LONGEST / (width.max(height) * density)).min(1.0);
        asked["captureBeyondViewport"] = true.into();
        asked["clip"] = json!({ "x": 0, "y": 0, "width": width, "height": height, "scale": scale });
    }
    asked
}

pub fn capture(own: &Own, host: &BrowserHost, call: u64, whole: Option<[f64; 2]>) {
    let density = whole.map_or(1.0, |_| density());
    ask(
        own,
        host,
        call,
        "Page.captureScreenshot",
        picture(whole, density),
    );
}

pub fn print(own: &Own, host: &BrowserHost, call: u64, [width, height]: [f64; 2]) {
    let asked = json!({
        "printBackground": true,
        "preferCSSPageSize": true,
        "paperWidth": width,
        "paperHeight": height,
    });
    ask(own, host, call, "Page.printToPDF", asked);
}

/// How many device pixels a CSS pixel takes.
fn density() -> f64 {
    let screen = display_get_primary().map_or(1.0, |display| display.device_scale_factor());
    f64::from(screen).max(1.0)
}

/// Hear what Chromium's tools tell of the page.
pub fn watch(own: &Own, host: &BrowserHost) {
    if !own.watched() {
        let watch = host.add_dev_tools_message_observer(Some(&mut Results::new(own.clone())));
        own.watch(watch);
    }
}

fn ask(own: &Own, host: &BrowserHost, call: u64, method: &str, params: Value) {
    watch(own, host);
    let Some(id) = own.making(call) else { return };
    let message = json!({ "id": id, "method": method, "params": params }).to_string();
    if host.send_dev_tools_message(Some(message.as_bytes())) != 1 {
        own.made(id, Err("Chromium did not take the request".into()));
    }
}

/// The base64 in what Chromium answered, or why there is none.
fn result(success: bool, said: &[u8]) -> Result<String, String> {
    let mut said: Value = serde_json::from_slice(said).unwrap_or_default();
    if let (true, Value::String(data)) = (success, said["data"].take()) {
        return Ok(data);
    }
    let reason = said["message"].as_str().unwrap_or("no reason given");
    Err(format!("Chromium could not make it: {reason}"))
}

wrap_dev_tools_message_observer! {
    struct Results {
        own: Own,
    }

    impl DevToolsMessageObserver {
        /// The log takes all but the answers about pictures and PDFs.
        fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            self.own.heard(message.unwrap_or_default()).into()
        }

        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: i32,
            success: i32,
            said: Option<&[u8]>,
        ) {
            self.own.made(message_id, result(success == 1, said.unwrap_or_default()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_what_is_in_view_names_no_part_of_the_page() {
        assert_eq!(picture(None, 2.0).get("clip"), None);
    }

    #[test]
    fn a_picture_of_a_long_page_is_made_smaller_rather_than_broken() {
        for (size, density, scale) in [
            ([800.0, 3000.0], 1.0, 1.0),
            ([800.0, 16_384.0], 1.0, 1.0),
            ([800.0, 16_384.0], 2.0, 0.5),
            ([16_000.0, 800.0], 2.048, 0.5),
        ] {
            let clip = &picture(Some(size), density)["clip"];
            assert_eq!([&clip["width"], &clip["height"]], size, "{size:?}");
            assert_eq!(clip["scale"], scale, "{size:?} {density}");
        }
    }

    #[test]
    fn what_chromium_made_or_why_it_did_not_is_told() {
        assert_eq!(result(true, br#"{"data":"aGk="}"#), Ok("aGk=".into()));
        let refused = result(false, br#"{"code":-32000,"message":"Printing failed"}"#);
        assert!(refused.unwrap_err().ends_with("Printing failed"));
        assert!(result(true, b"").is_err());
    }
}
