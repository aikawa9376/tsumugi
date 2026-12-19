//! The font tsumugi draws the console, the prompt and the file tree's Nerd
//! Font glyphs in unless the user picks another, built into the binary and
//! handed to the webview, so it draws whatever fonts the user has.

use dioxus::desktop::use_asset_handler;
use dioxus::desktop::wry::http::{Response, StatusCode, header};

use crate::fonts::FAMILY;

const PREFIX: &str = "tsumugi-font";

struct Style {
    file: &'static str,
    weight: u16,
    italic: bool,
    data: &'static [u8],
}

// Only the regular and bold weights, upright and italic, are built in: each
// carries every Nerd Font glyph and costs a megabyte, and they are what the
// console draws ordinary and bold text in.
const STYLES: [Style; 4] = [
    Style {
        file: "JetBrainsMonoNerdFontMono-Regular.woff2",
        weight: 400,
        italic: false,
        data: include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Regular.woff2"),
    },
    Style {
        file: "JetBrainsMonoNerdFontMono-Bold.woff2",
        weight: 700,
        italic: false,
        data: include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Bold.woff2"),
    },
    Style {
        file: "JetBrainsMonoNerdFontMono-Italic.woff2",
        weight: 400,
        italic: true,
        data: include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-Italic.woff2"),
    },
    Style {
        file: "JetBrainsMonoNerdFontMono-BoldItalic.woff2",
        weight: 700,
        italic: true,
        data: include_bytes!("../../../assets/fonts/JetBrainsMonoNerdFontMono-BoldItalic.woff2"),
    },
];

/// The stylesheet's `@font-face` rules naming the font [`FAMILY`].
pub fn faces() -> String {
    let mut css: String = STYLES
        .iter()
        .map(|s| {
            format!(
                "@font-face {{ font-family: \"{FAMILY}\"; src: url(\"/{PREFIX}/{file}\") format(\"woff2\"); font-weight: {weight}; font-style: {style}; font-display: block; }}",
                file = s.file,
                weight = s.weight,
                style = if s.italic { "italic" } else { "normal" },
            )
        })
        .collect();
    css.push_str(&format!(r#"@font-face {{ font-family: "Inter"; src: url("/{PREFIX}/Inter.woff2") format("woff2"); font-weight: 100 900; font-display: swap; }}"#));
    css
}

/// Answer the webview's requests for the files named in [`faces`].
pub fn use_bundled_font() {
    use_asset_handler(PREFIX, |request, responder| {
        responder.respond(answer(request.uri().path()));
    });
}

/// A private Pango font map containing the bundled faces and system fonts.
/// Fontconfig reopens font paths lazily, so the anonymous files live as long
/// as the map; no font is installed in the user's directories or global config.
#[cfg(target_os = "linux")]
pub(crate) fn native_map() -> Result<gtk::pango::FontMap, String> {
    use gtk::glib::translate::from_glib_full;
    use std::cell::OnceCell;
    use std::ffi::{CString, c_void};
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};

    #[link(name = "fontconfig")]
    unsafe extern "C" {
        fn FcInitLoadConfigAndFonts() -> *mut c_void;
        fn FcConfigDestroy(config: *mut c_void);
        fn FcConfigAppFontAddFile(config: *mut c_void, file: *const u8) -> i32;
    }
    #[link(name = "pangocairo-1.0")]
    unsafe extern "C" {
        fn pango_cairo_font_map_new() -> *mut gtk::pango::ffi::PangoFontMap;
    }
    #[link(name = "pangoft2-1.0")]
    unsafe extern "C" {
        fn pango_fc_font_map_set_config(
            map: *mut gtk::pango::ffi::PangoFontMap,
            config: *mut c_void,
        );
    }
    struct Config(*mut c_void);
    impl Drop for Config {
        fn drop(&mut self) {
            // SAFETY: this owns the reference returned by Fontconfig.
            unsafe {
                FcConfigDestroy(self.0);
            }
        }
    }
    struct Fonts {
        map: gtk::pango::FontMap,
        _files: Vec<std::fs::File>,
    }
    thread_local! {
        static FONTS: OnceCell<Result<Fonts, String>> = const { OnceCell::new() };
    }
    FONTS.with(|fonts| {
        fonts
            .get_or_init(|| {
                // SAFETY: creates a private configuration with system fonts.
                let config = Config(unsafe { FcInitLoadConfigAndFonts() });
                if config.0.is_null() {
                    return Err("Cannot load native font configuration".into());
                }
                let mut files = Vec::new();
                for style in &STYLES {
                    // SAFETY: the static name is NUL-terminated. CLOEXEC keeps the
                    // font descriptors out of programs the window starts.
                    let fd =
                        unsafe { libc::memfd_create(c"tsumugi-font".as_ptr(), libc::MFD_CLOEXEC) };
                    if fd < 0 {
                        return Err(std::io::Error::last_os_error().to_string());
                    }
                    // SAFETY: memfd_create returned a new descriptor owned here.
                    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
                    // Pango filters WOFF2 faces even when Fontconfig/FreeType can
                    // read them. Present the bundled face as its TrueType data.
                    let ttf = wuff::decompress_woff2(style.data).map_err(|e| format!("{e:?}"))?;
                    file.write_all(&ttf).map_err(|e| e.to_string())?;
                    let path = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).unwrap();
                    // SAFETY: the private config and NUL-terminated path are valid;
                    // the file remains open in Fonts.
                    if unsafe { FcConfigAppFontAddFile(config.0, path.as_ptr().cast()) } == 0 {
                        return Err(format!(
                            "Cannot register bundled font {} with Fontconfig",
                            style.file
                        ));
                    }
                    files.push(file);
                }
                // SAFETY: Cairo returns an owned PangoFontMap backed by Fontconfig
                // on Linux. set_config retains its own configuration reference.
                let map = unsafe {
                    let pointer = pango_cairo_font_map_new();
                    if pointer.is_null() {
                        return Err("Cannot create native font map".into());
                    }
                    pango_fc_font_map_set_config(pointer, config.0);
                    from_glib_full(pointer)
                };
                Ok(Fonts { map, _files: files })
            })
            .as_ref()
            .map(|fonts| fonts.map.clone())
            .map_err(Clone::clone)
    })
}

fn answer(path: &str) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    let file = path
        .trim_start_matches('/')
        .strip_prefix(PREFIX)
        .and_then(|p| p.strip_prefix('/'));
    let data: &[u8] = if file == Some("Inter.woff2") {
        include_bytes!("../../../assets/fonts/Inter.woff2")
    } else if let Some(style) = STYLES.iter().find(|s| Some(s.file) == file) {
        style.data
    } else {
        *r.status_mut() = StatusCode::NOT_FOUND;
        return r;
    };
    *r.body_mut() = data.to_vec();
    if let Ok(v) = "font/woff2".parse() {
        r.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_interface_face_is_served_locally() {
        assert!(faces().contains("font-weight: 100 900"));
        assert!(
            answer("/tsumugi-font/Inter.woff2")
                .body()
                .starts_with(b"wOF2")
        );
    }

    fn urls() -> Vec<String> {
        let faces = faces();
        faces
            .match_indices("url(\"")
            .map(|(i, _)| {
                let start = i + 5;
                faces[start..start + faces[start..].find('"').unwrap()].to_string()
            })
            .collect()
    }

    #[test]
    fn every_face_s_url_is_answered_with_its_font() {
        let urls = urls();
        assert_eq!(urls.len(), STYLES.len() + 1);
        for (url, style) in urls.iter().zip(&STYLES) {
            let r = answer(url);
            assert_eq!(r.status(), StatusCode::OK, "{url}");
            assert_eq!(r.body().as_slice(), style.data, "{url}");
            assert_eq!(r.headers()[header::CONTENT_TYPE], "font/woff2");
        }
    }

    #[test]
    fn the_faces_urls_fall_under_the_handler_s_prefix() {
        for url in urls() {
            assert!(url.starts_with(&format!("/{PREFIX}/")), "{url}");
        }
    }

    #[test]
    fn other_paths_are_not_found() {
        assert_eq!(
            answer("/tsumugi-font/other.woff2").status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            answer("/elsewhere/JetBrainsMonoNerdFontMono-Regular.woff2").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn every_built_in_style_is_the_family_it_is_named_as_in_its_weight_and_slant() {
        for style in &STYLES {
            let ttf = wuff::decompress_woff2(style.data).unwrap();
            let face = ttf_parser::Face::parse(&ttf, 0).unwrap();
            let family = face
                .names()
                .into_iter()
                .filter(|n| {
                    n.name_id == ttf_parser::name_id::TYPOGRAPHIC_FAMILY
                        || n.name_id == ttf_parser::name_id::FAMILY
                })
                .filter_map(|n| n.to_string())
                .collect::<Vec<_>>();
            assert!(
                family.iter().any(|f| f == FAMILY),
                "{}: {family:?}",
                style.file
            );
            assert_eq!(face.weight().to_number(), style.weight, "{}", style.file);
            assert_eq!(face.is_italic(), style.italic, "{}", style.file);
            assert!(face.is_monospaced(), "{}", style.file);
        }
    }

    #[test]
    fn the_file_tree_draws_its_glyphs_in_the_font() {
        let nf = crate::style::CSS
            .lines()
            .find(|l| l.starts_with(".nf {"))
            .unwrap();
        assert!(nf.contains(&format!("font-family: \"{FAMILY}\", ")), "{nf}");
    }
}
