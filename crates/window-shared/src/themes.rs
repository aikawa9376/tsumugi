//! The window's own colours, drawn from the palette of the theme the work
//! host read.

use tsumugi_core::palette::ANSI;
use tsumugi_term::{Palette, Rgb};

/// The window's colours in a theme: the stylesheet's variables, by name,
/// and whether the theme is a dark one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub vars: Vec<(&'static str, String)>,
    pub dark: bool,
}

pub struct Colours {
    pub panel: Rgb,
    pub text: Rgb,
    pub quiet: Rgb,
    pub accent: Rgb,
    pub dark: bool,
}

/// The ground of a part set off within a panel, as a lane of the board: nearer
/// the text than the panel is, so a colour that stands out from it stands out
/// from both.
fn side(p: &Palette) -> Rgb {
    mix(p.background, p.foreground, share(p, &SIDE))
}

pub fn colours(p: &Palette) -> Colours {
    Colours {
        panel: p.background,
        text: p.foreground,
        quiet: mix(p.background, p.foreground, 0.72),
        accent: legible(p.ansi[4], side(p), p.foreground),
        dark: p.is_dark(),
    }
}

/// How far a surface or a line stands from the panel: in OKLab lightness on a
/// dark and on a light theme, and the least share of the way to the text. Next
/// to black OKLab counts a step no eye sees, so there the share decides.
struct Step(f64, f64, f64);

const SIDE: Step = Step(2.6, 1.8, 0.02);
const RAISED: Step = Step(5.4, 4.0, 0.04);
const DIVIDER: Step = Step(7.5, 5.2, 0.06);
const SELECT: Step = Step(9.2, 7.2, 0.075);
const LINE: Step = Step(10.5, 7.4, 0.09);
const LINE_STRONG: Step = Step(14.5, 10.5, 0.125);

/// Where the quiet text of a label stands on the way from the panel to the
/// text; every surface and line stays short of it.
const TEXT_3: f64 = 0.55;

/// How much of the way from the panel to the text `step` is in this theme, so
/// that it looks as far in one of little contrast as in one of much.
fn share(p: &Palette, step: &Step) -> f64 {
    let wanted = if p.is_dark() { step.0 } else { step.1 };
    let (bg, fg) = (channels(p.background), channels(p.foreground));
    let from = lightness(bg);
    let (mut near, mut far) = (0.0, 0.45);
    for _ in 0..24 {
        let half = (near + far) / 2.0;
        let at = std::array::from_fn(|i| bg[i] + (fg[i] - bg[i]) * half);
        if (lightness(at) - from).abs() < wanted {
            near = half;
        } else {
            far = half;
        }
    }
    far.max(step.2)
}

fn channels(c: Rgb) -> [f64; 3] {
    [c.r, c.g, c.b].map(f64::from)
}

/// The lightness OKLab gives an sRGB colour, from 0 for black to 100.
fn lightness(c: [f64; 3]) -> f64 {
    let [r, g, b] = c.map(linear);
    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;
    100.0 * (0.2104542553 * l.cbrt() + 0.793617785 * m.cbrt() - 0.0040720468 * s.cbrt())
}

/// A channel of an sRGB colour, 0 to 255, as light, 0 to 1.
fn linear(v: f64) -> f64 {
    let v = v / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The window's colours drawn from a palette: its background for the panels,
/// and from there step by step toward its foreground the sides, raised parts,
/// what is chosen and the lines, in a dark theme as in a light one; the ground
/// of what is sunk in a panel a little away from it, quieter text toward the background, the states in its own
/// yellow, blue, green, red and magenta, what was given up in a red halfway
/// to the quiet text, the accent in its blue, and each kind
/// of thing in one of its colours toned toward the quiet text.
pub fn window(p: &Palette) -> Window {
    let Colours {
        panel: bg,
        text: fg,
        quiet,
        accent,
        dark,
    } = colours(p);
    let toward = |amount: f64| mix(bg, fg, amount).hex();
    let side = side(p);
    let away = mix(bg, Rgb::new(0, 0, 0), 0.25);
    // On a light background the ground darkens less, or it reads as a border.
    let ground = if dark { away } else { mix(bg, fg, -0.04) };
    let step = |step: &Step| toward(share(p, step));
    // What marks the focus lies between the strongest line and the quiet text.
    let strong = share(p, &LINE_STRONG);
    let focus = |amount: f64| toward(strong + (TEXT_3 - strong) * amount);
    let (wait, run, done, fail, coord) = (p.ansi[3], p.ansi[4], p.ansi[2], p.ansi[1], p.ansi[5]);
    let shell = mix(p.ansi[5], p.ansi[1], 0.5);
    let dropped = legible(mix(fail, quiet, 0.5), side, fg);
    // The accent is the theme's own blue: the one colour that marks
    // where you are. The kinds are many and side by side, so each is drawn a
    // little toward the quiet text to stay among the theme's tones.
    let kind = |colour: Rgb| legible(mix(colour, quiet, 0.15), side, fg);
    let kinds = [
        (
            "--hue-project",
            "--hue-project-tint",
            kind(mix(p.ansi[3], p.ansi[1], 0.25)),
        ),
        ("--hue-repo", "--hue-repo-tint", kind(p.ansi[2])),
        ("--hue-session", "--hue-session-tint", kind(p.ansi[4])),
        ("--hue-bot", "--hue-bot-tint", kind(p.ansi[5])),
        ("--hue-issue", "--hue-issue-tint", kind(p.ansi[3])),
        ("--hue-port", "--hue-port-tint", kind(p.ansi[6])),
    ];
    let white = Rgb::new(255, 255, 255);
    let on_accent = if contrast(white, accent) >= contrast(bg, accent) {
        white
    } else {
        bg
    };
    let mut vars = vec![
        ("--ground", ground.hex()),
        ("--panel", bg.hex()),
        ("--side", side.hex()),
        ("--raised", step(&RAISED)),
        ("--select", step(&SELECT)),
        ("--line", step(&LINE)),
        ("--divider", step(&DIVIDER)),
        ("--line-strong", toward(strong)),
        ("--focus-line", focus(0.2)),
        ("--focus-border", focus(0.4)),
        ("--focus-frame", mix(bg, p.ansi[5], 0.38).hex()),
        ("--text", fg.hex()),
        ("--text-2", quiet.hex()),
        ("--text-3", toward(TEXT_3)),
        ("--text-4", toward(0.375)),
        ("--wait", wait.hex()),
        ("--run", run.hex()),
        ("--done", done.hex()),
        ("--fail", fail.hex()),
        ("--dropped", dropped.hex()),
        ("--coord", coord.hex()),
        ("--shell", shell.hex()),
        ("--wait-tint", faint(wait, 0.16)),
        ("--wait-tint-soft", faint(wait, 0.12)),
        ("--run-tint", faint(run, 0.16)),
        ("--run-tint-soft", faint(run, 0.08)),
        ("--done-tint", faint(done, 0.14)),
        // Red reads darker than the other states at the same opacity.
        ("--fail-tint", faint(fail, 0.14)),
        ("--dropped-tint", faint(dropped, 0.14)),
        ("--coord-tint", faint(coord, 0.14)),
        ("--shell-tint", faint(shell, 0.14)),
        ("--veil", faint(ground, 0.92)),
        ("--track", faint(fg, 0.05)),
        ("--surface-faint", faint(fg, 0.022)),
        // A light ground dimmed as deep as a dark one turns grey.
        (
            "--scrim",
            faint(Rgb::new(8, 9, 11), if dark { 0.6 } else { 0.3 }),
        ),
        ("--usage-cpu", p.ansi[6].hex()),
        ("--usage-context", p.ansi[6].hex()),
        ("--usage-gpu", p.ansi[5].hex()),
        ("--usage-memory", p.ansi[2].hex()),
        ("--usage-storage", mix(p.ansi[3], p.ansi[1], 0.25).hex()),
        ("--kbd-text", toward(0.72)),
        // What is drawn on the run colour, as a switch's knob, is white in
        // every theme, as macOS draws it.
        ("--on-run", "#fff".to_string()),
        // A shadow as deep on a light ground as on a dark one reads as a
        // smudge rather than as depth.
        (
            "--shadow",
            format!("rgba(0,0,0,{})", if dark { 0.45 } else { 0.06 }),
        ),
    ];
    vars.extend([
        ("--accent", accent.hex()),
        ("--on-accent", on_accent.hex()),
        ("--accent-tint", faint(accent, 0.16)),
        ("--accent-tint-soft", faint(accent, 0.08)),
        // An opaque surface, as a header that stays over what scrolls under it.
        ("--accent-surface", mix(bg, accent, 0.07).hex()),
    ]);
    vars.extend(kinds.map(|(name, _, colour)| (name, colour.hex())));
    vars.extend(kinds.map(|(_, tint, colour)| (tint, faint(colour, 0.14))));
    vars.extend(
        ANSI.iter()
            .zip(p.ansi)
            .map(|(name, colour)| (*name, colour.hex())),
    );
    Window { vars, dark }
}

/// A Markdown document's colours in a theme: Arto's scheme, `light` or
/// `dark`, and the declarations of Primer's variables, which Arto's
/// stylesheet takes every colour from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub scheme: &'static str,
    pub tokens: String,
}

/// A document's colours drawn from a palette as the window's are: it lies on
/// the window's panel in its text, its lines and raised parts are the
/// window's, and its links, alerts and code take the palette's own colours.
pub fn document(p: &Palette) -> Document {
    let w = window(p);
    let of = |name: &str| {
        w.vars
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let ansi = |i: usize| p.ansi[i].hex();
    let tint = |i: usize| mix(p.background, p.ansi[i], 0.18).hex();
    let tokens: Vec<(&str, String)> = vec![
        ("--bgColor-default", of("--panel")),
        ("--bgColor-muted", of("--raised")),
        ("--bgColor-neutral-muted", of("--select")),
        ("--bgColor-inset", of("--ground")),
        ("--fgColor-default", of("--text")),
        ("--fgColor-muted", of("--text-2")),
        ("--fgColor-accent", ansi(4)),
        ("--fgColor-success", ansi(2)),
        ("--fgColor-attention", ansi(3)),
        ("--fgColor-danger", ansi(1)),
        ("--fgColor-done", ansi(5)),
        ("--fgColor-severe", mix(p.ansi[3], p.ansi[1], 0.5).hex()),
        ("--borderColor-default", of("--line-strong")),
        ("--borderColor-muted", of("--line")),
        ("--borderColor-accent-emphasis", ansi(4)),
        ("--borderColor-success-emphasis", ansi(2)),
        ("--borderColor-attention-emphasis", ansi(3)),
        ("--borderColor-danger-emphasis", ansi(1)),
        ("--borderColor-done-emphasis", ansi(5)),
        ("--bgColor-accent-muted", tint(4)),
        ("--bgColor-success-muted", tint(2)),
        ("--bgColor-attention-muted", tint(3)),
        ("--bgColor-danger-muted", tint(1)),
        ("--bgColor-done-muted", tint(5)),
        ("--prettylights-syntax-comment", of("--text-3")),
        ("--prettylights-syntax-keyword", ansi(5)),
        ("--prettylights-syntax-entity", ansi(4)),
        ("--prettylights-syntax-entityTag", ansi(2)),
        ("--prettylights-syntax-constant", ansi(6)),
        ("--prettylights-syntax-string", ansi(2)),
        ("--prettylights-syntax-stringRegexp", ansi(6)),
        ("--prettylights-syntax-variable", ansi(3)),
        ("--prettylights-syntax-storageModifierImport", of("--text")),
        ("--prettylights-syntax-markup-heading", ansi(4)),
        ("--prettylights-syntax-markup-list", ansi(3)),
        ("--prettylights-syntax-markup-bold", of("--text")),
        ("--prettylights-syntax-markup-italic", of("--text")),
        ("--prettylights-syntax-markup-inserted-text", ansi(2)),
        ("--prettylights-syntax-markup-inserted-bg", tint(2)),
        ("--prettylights-syntax-markup-deleted-text", ansi(1)),
        ("--prettylights-syntax-markup-deleted-bg", tint(1)),
        ("--prettylights-syntax-markup-changed-text", ansi(3)),
        ("--prettylights-syntax-markup-changed-bg", tint(3)),
        // A diagram lies on the raised block code lies on; its shapes are
        // filled with the panel and outlined in the quiet text, as a light
        // theme's lines are too faint to outline them.
        ("--pele-surface", of("--panel")),
        ("--pele-border", of("--text-3")),
        ("--pele-accent", ansi(4)),
    ];
    Document {
        scheme: if w.dark { "dark" } else { "light" },
        tokens: tokens
            .into_iter()
            .map(|(name, value)| format!("{name}:{value};"))
            .collect(),
    }
}

/// `from` moved `amount` of the way to `to`; a negative amount moves away.
pub fn mix(from: Rgb, to: Rgb, amount: f64) -> Rgb {
    let at = |a: u8, b: u8| {
        (a as f64 + (b as f64 - a as f64) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgb::new(at(from.r, to.r), at(from.g, to.g), at(from.b, to.b))
}

/// The contrast between two colours, as WCAG measures it: from 1 for the
/// same luminance to 21 for black on white.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |c: Rgb| {
        let [r, g, b] = channels(c).map(linear);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `colour`, drawn toward `text` by as few steps as make it stand out from
/// `ground` as WCAG asks of an icon, 3:1. A light theme's yellow, made for
/// text on its own background in a terminal, is often fainter than that.
pub fn legible(colour: Rgb, ground: Rgb, text: Rgb) -> Rgb {
    (0..=20)
        .map(|step| mix(colour, text, step as f64 / 20.0))
        .find(|c| contrast(*c, ground) >= 3.0)
        .unwrap_or(text)
}

/// `colour` seen through at `alpha`, over whatever lies behind it.
fn faint(colour: Rgb, alpha: f64) -> String {
    format!("rgba({},{},{},{alpha})", colour.r, colour.g, colour.b)
}

/// `window`'s colours as declarations for the stylesheet's root.
pub fn css(window: &Window) -> String {
    let mut out: String = window
        .vars
        .iter()
        .map(|(name, value)| format!("{name}:{value};"))
        .collect();
    let scheme = if window.dark { "dark" } else { "light" };
    out.push_str(&format!("color-scheme:{scheme};"));
    out
}

/// The palette of `colours`, as the host read them.
pub fn palette_of(colours: &tsumugi_protocol::Colours) -> Palette {
    match colours {
        tsumugi_protocol::Colours::Theme { text } => {
            Palette::from_ghostty(text).unwrap_or_default()
        }
        tsumugi_protocol::Colours::Own | tsumugi_protocol::Colours::Unreadable { .. } => {
            Palette::default()
        }
    }
}

#[test]
fn native_and_web_accents_match() {
    let p = Palette::default();
    let native = colours(&p);
    assert!(window(&p).vars.contains(&("--accent", native.accent.hex())));
}

#[cfg(test)]
mod tests {
    use tsumugi_term::Rgb;

    use super::*;

    /// A theme tsumugi comes with, as the work host reads it.
    fn preset(name: &str) -> Palette {
        let text = match name {
            "Nightfox" => include_str!("../../host/themes/Nightfox"),
            "Catppuccin Latte" => include_str!("../../host/themes/Catppuccin Latte"),
            _ => unreachable!("no preset {name}"),
        };
        Palette::from_ghostty(text).unwrap()
    }

    fn var<'a>(window: &'a Window, name: &str) -> &'a str {
        window
            .vars
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
            .unwrap()
    }

    #[test]
    fn until_a_theme_is_read_the_window_is_drawn_as_nightfox_draws_it() {
        let tokens = include_str!("../tests/fixtures/nightfox.txt");
        let w = window(&Palette::default());
        for (name, value) in w.vars.iter().filter(|(n, _)| !n.starts_with("--ansi-")) {
            let declared = format!("{name}: {value};");
            assert!(tokens.contains(&declared), "{declared}");
        }
        assert!(w.dark);
    }

    /// How much lighter than the panel a colour is, or darker in a light theme.
    fn off_panel(w: &Window, name: &str) -> f64 {
        let of = |name| lightness(channels(colour(w, name)));
        let off = of(name) - of("--panel");
        if w.dark { off } else { -off }
    }

    /// From the panel the work is in to the text, the same way in every theme.
    const STEPS: [&str; 12] = [
        "--panel",
        "--side",
        "--raised",
        "--divider",
        "--select",
        "--line",
        "--line-strong",
        "--focus-line",
        "--focus-border",
        "--text-3",
        "--text-2",
        "--text",
    ];

    #[test]
    fn every_surface_and_line_is_a_step_nearer_the_text_than_the_one_before_it() {
        let mut all = presets();
        for (name, bg, fg) in [
            ("white on black", 0, 255),
            ("grey on black", 0, 128),
            ("black on white", 255, 0),
            ("grey on white", 255, 120),
        ] {
            let p = Palette {
                background: Rgb::new(bg, bg, bg),
                foreground: Rgb::new(fg, fg, fg),
                ..Palette::default()
            };
            all.push((name.into(), p));
        }
        for (name, p) in all {
            let w = window(&p);
            assert_eq!(colour(&w, "--panel"), p.background, "{name}");
            for pair in STEPS.windows(2) {
                let (a, b) = (off_panel(&w, pair[0]), off_panel(&w, pair[1]));
                assert!(a < b, "{name}: {pair:?} {a:.1} {b:.1}");
            }
            assert!(off_panel(&w, "--ground") <= 0.0, "{name}");
        }
    }

    #[test]
    fn a_step_looks_as_wide_in_every_theme_tsumugi_comes_with() {
        for (name, p) in presets() {
            let w = window(&p);
            for (v, step) in [
                ("--side", SIDE),
                ("--raised", RAISED),
                ("--divider", DIVIDER),
                ("--select", SELECT),
                ("--line", LINE),
                ("--line-strong", LINE_STRONG),
            ] {
                let wanted = if w.dark { step.0 } else { step.1 };
                let off = off_panel(&w, v);
                assert!((off - wanted).abs() < 0.35, "{name}: {v} {off:.2}");
            }
        }
    }

    #[test]
    fn the_focused_panel_is_framed_in_the_theme_s_magenta_toned_toward_its_panels() {
        for name in ["Nightfox", "Catppuccin Latte"] {
            let p = preset(name);
            let w = window(&p);
            let frame = Rgb::parse(var(&w, "--focus-frame")).unwrap();
            let (bg, magenta) = (p.background, p.ansi[5]);
            let between = |a: u8, f: u8, b: u8| a.min(b) <= f && f <= a.max(b);
            assert!(
                between(bg.r, frame.r, magenta.r)
                    && between(bg.g, frame.g, magenta.g)
                    && between(bg.b, frame.b, magenta.b),
                "{name}"
            );
            assert_ne!(frame, magenta, "{name}");
            assert_ne!(frame, bg, "{name}");
        }
    }

    #[test]
    fn the_window_is_drawn_on_the_theme_s_background_in_its_foreground() {
        let p = preset("Nightfox");
        let w = window(&p);
        assert_eq!(var(&w, "--panel"), "#192330");
        assert_eq!(var(&w, "--text"), "#cdcecf");
        assert_eq!(var(&w, "--wait"), p.ansi[3].hex());
        assert_eq!(var(&w, "--fail"), p.ansi[1].hex());
        assert!(w.dark);
    }

    #[test]
    fn every_ansi_colour_of_the_theme_is_a_variable_of_its_number() {
        let p = preset("Nightfox");
        let w = window(&p);
        for (n, colour) in p.ansi.iter().enumerate() {
            assert_eq!(var(&w, ANSI[n]), colour.hex(), "{n}");
            assert_eq!(ANSI[n], format!("--ansi-{n}"));
        }
    }

    /// The colour and the opacity of `rgba(r,g,b,a)`.
    fn rgba(s: &str) -> (Rgb, f64) {
        let inner = s
            .strip_prefix("rgba(")
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or_else(|| panic!("{s} is not rgba()"));
        let parts: Vec<&str> = inner.split(',').collect();
        let channel = |i: usize| parts[i].trim().parse::<u8>().unwrap();
        (
            Rgb::new(channel(0), channel(1), channel(2)),
            parts[3].trim().parse().unwrap(),
        )
    }

    #[test]
    fn each_tint_is_its_colour_of_the_theme_seen_faintly() {
        let tints = [
            ("--wait-tint", "--wait"),
            ("--wait-tint-soft", "--wait"),
            ("--run-tint", "--run"),
            ("--run-tint-soft", "--run"),
            ("--done-tint", "--done"),
            ("--fail-tint", "--fail"),
            ("--coord-tint", "--coord"),
            ("--shell-tint", "--shell"),
            ("--accent-tint", "--accent"),
            ("--accent-tint-soft", "--accent"),
            ("--hue-project-tint", "--hue-project"),
            ("--hue-repo-tint", "--hue-repo"),
            ("--hue-session-tint", "--hue-session"),
            ("--hue-bot-tint", "--hue-bot"),
            ("--hue-issue-tint", "--hue-issue"),
            ("--hue-port-tint", "--hue-port"),
        ];
        for name in ["Nightfox", "Catppuccin Latte"] {
            let w = window(&preset(name));
            for (tint, base) in tints {
                let (colour, alpha) = rgba(var(&w, tint));
                assert_eq!(colour.hex(), var(&w, base), "{name}: {tint}");
                assert!(alpha > 0.0 && alpha <= 0.2, "{name}: {tint}");
            }
        }
    }

    #[test]
    fn a_soft_tint_is_fainter_than_its_tint() {
        let w = window(&preset("Nightfox"));
        for (soft, tint) in [
            ("--wait-tint-soft", "--wait-tint"),
            ("--run-tint-soft", "--run-tint"),
            ("--accent-tint-soft", "--accent-tint"),
        ] {
            assert!(rgba(var(&w, soft)).1 < rgba(var(&w, tint)).1, "{soft}");
        }
    }

    #[test]
    fn the_shell_is_drawn_between_the_theme_s_magenta_and_red() {
        let p = preset("Catppuccin Latte");
        let w = window(&p);
        let shell = Rgb::parse(var(&w, "--shell")).unwrap();
        let between = |c: u8, a: u8, b: u8| a.min(b) <= c && c <= a.max(b);
        let (m, r) = (p.ansi[5], p.ansi[1]);
        assert!(
            between(shell.r, m.r, r.r) && between(shell.g, m.g, r.g) && between(shell.b, m.b, r.b)
        );
    }

    #[test]
    fn the_veil_over_a_detached_console_is_the_theme_s_ground_nearly_opaque() {
        for name in ["Nightfox", "Catppuccin Latte"] {
            let w = window(&preset(name));
            let (colour, alpha) = rgba(var(&w, "--veil"));
            assert_eq!(colour.hex(), var(&w, "--ground"), "{name}");
            assert!(alpha > 0.8, "{name}");
        }
    }

    #[test]
    fn a_light_theme_dims_what_is_behind_a_dialog_less() {
        let alpha = |name: &str| rgba(var(&window(&preset(name)), "--scrim")).1;
        assert!(alpha("Catppuccin Latte") < alpha("Nightfox"));
    }

    #[test]
    fn a_light_theme_casts_fainter_shadows_and_its_key_caps_read_in_its_text() {
        let alpha = |w: &Window| {
            let s = var(w, "--shadow");
            s.trim_end_matches(')')
                .rsplit(',')
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        let (dark, light) = (
            window(&preset("Nightfox")),
            window(&preset("Catppuccin Latte")),
        );
        assert!(alpha(&light) * 6.0 <= alpha(&dark), "{light:?}");
        assert_eq!(var(&light, "--kbd-text"), var(&light, "--text-2"));
    }

    #[test]
    fn the_window_s_colours_are_declarations_for_the_stylesheet() {
        let w = Window {
            vars: vec![("--panel", "#192330".into()), ("--text", "#cdcecf".into())],
            dark: true,
        };
        assert_eq!(css(&w), "--panel:#192330;--text:#cdcecf;color-scheme:dark;");
        let light = Window { dark: false, ..w };
        assert!(css(&light).ends_with("color-scheme:light;"));
    }

    fn token<'a>(d: &'a Document, name: &str) -> &'a str {
        let at = d.tokens.find(&format!("{name}:")).unwrap() + name.len() + 1;
        let rest = &d.tokens[at..];
        &rest[..rest.find(';').unwrap()]
    }

    #[test]
    fn a_document_is_painted_on_the_window_s_panel_in_its_text_and_lines() {
        for name in ["Nightfox", "Catppuccin Latte"] {
            let p = preset(name);
            let (w, d) = (window(&p), document(&p));
            assert_eq!(token(&d, "--bgColor-default"), var(&w, "--panel"), "{name}");
            assert_eq!(token(&d, "--fgColor-default"), var(&w, "--text"), "{name}");
            assert_eq!(token(&d, "--fgColor-muted"), var(&w, "--text-2"), "{name}");
            assert_eq!(
                token(&d, "--borderColor-default"),
                var(&w, "--line-strong"),
                "{name}"
            );
            assert_eq!(token(&d, "--bgColor-muted"), var(&w, "--raised"), "{name}");
            assert_eq!(d.scheme, if p.is_dark() { "dark" } else { "light" });
        }
    }

    #[test]
    fn links_alerts_and_code_take_the_theme_s_own_colours() {
        let p = preset("Nightfox");
        let d = document(&p);
        for (name, ansi) in [
            ("--fgColor-accent", 4),
            ("--fgColor-success", 2),
            ("--fgColor-attention", 3),
            ("--fgColor-danger", 1),
            ("--fgColor-done", 5),
            ("--prettylights-syntax-keyword", 5),
            ("--prettylights-syntax-string", 2),
            ("--prettylights-syntax-entity", 4),
            ("--prettylights-syntax-constant", 6),
            ("--prettylights-syntax-variable", 3),
        ] {
            assert_eq!(token(&d, name), p.ansi[ansi].hex(), "{name}");
        }
        assert_eq!(
            token(&d, "--prettylights-syntax-comment"),
            var(&window(&p), "--text-3")
        );
    }

    #[test]
    fn a_diagram_s_shapes_stand_out_from_its_block_in_a_light_theme_as_in_a_dark_one() {
        for name in ["Nightfox", "Catppuccin Latte"] {
            let p = preset(name);
            let (w, d) = (window(&p), document(&p));
            // The shapes are outlined in the quiet text, not the lines, which
            // a light theme draws too faint to outline anything.
            assert_eq!(token(&d, "--pele-border"), var(&w, "--text-3"), "{name}");
            assert_eq!(token(&d, "--pele-surface"), var(&w, "--panel"), "{name}");
            assert_eq!(token(&d, "--pele-accent"), p.ansi[4].hex(), "{name}");
        }
    }

    /// Every theme tsumugi comes with, by name, as the work host reads it.
    fn presets() -> Vec<(String, Palette)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/themes");
        let mut all: Vec<(String, Palette)> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name()?.to_str()?.to_string();
                let text = std::fs::read_to_string(&path).ok()?;
                Some((name, Palette::from_ghostty(&text).ok()?))
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        assert!(all.len() > 20, "{} themes", all.len());
        all
    }

    const KINDS: [&str; 6] = [
        "--hue-project",
        "--hue-repo",
        "--hue-session",
        "--hue-bot",
        "--hue-issue",
        "--hue-port",
    ];

    fn colour(w: &Window, name: &str) -> Rgb {
        Rgb::parse(var(w, name)).unwrap()
    }

    #[test]
    fn the_accent_and_each_kind_take_a_colour_of_the_theme_s_own() {
        let p = preset("Nightfox");
        let w = window(&p);
        assert_eq!(colour(&w, "--accent"), p.ansi[4]);
        // The kinds are drawn a little toward the quiet text, so many of them
        // side by side read as the theme's tones rather than as signs.
        let quiet = colour(&w, "--text-2");
        let amber = mix(p.ansi[3], p.ansi[1], 0.25);
        for (name, own) in [
            ("--hue-project", amber),
            ("--hue-repo", p.ansi[2]),
            ("--hue-session", p.ansi[4]),
            ("--hue-bot", p.ansi[5]),
            ("--hue-issue", p.ansi[3]),
            ("--hue-port", p.ansi[6]),
        ] {
            assert_eq!(colour(&w, name), mix(own, quiet, 0.15), "{name}");
        }
    }

    #[test]
    fn the_accent_and_each_kind_stand_out_from_panel_and_side_as_an_icon_must_in_every_theme() {
        for (name, p) in presets() {
            let w = window(&p);
            for v in std::iter::once("--accent").chain(KINDS) {
                for under in ["--panel", "--side"] {
                    let c = contrast(colour(&w, v), colour(&w, under));
                    assert!(c >= 3.0, "{name}: {v} on {under} {c:.2}");
                }
            }
        }
    }

    #[test]
    fn a_colour_too_faint_on_its_panels_is_drawn_toward_the_text_just_enough() {
        let p = preset("Catppuccin Latte");
        let w = window(&p);
        let own = mix(p.ansi[5], colour(&w, "--text-2"), 0.15);
        let drawn = colour(&w, "--hue-bot");
        assert!(contrast(own, p.background) < 3.0);
        assert_ne!(drawn, own);
        let between = |a: u8, c: u8, b: u8| a.min(b) <= c && c <= a.max(b);
        let fg = p.foreground;
        assert!(
            between(own.r, drawn.r, fg.r)
                && between(own.g, drawn.g, fg.g)
                && between(own.b, drawn.b, fg.b)
        );
        assert!(contrast(drawn, colour(&w, "--side")) < 3.3, "{drawn:?}");
    }

    #[test]
    fn the_kinds_have_hues_apart_from_one_another_in_every_theme() {
        for (name, p) in presets() {
            let w = window(&p);
            for (i, a) in KINDS.iter().enumerate() {
                for b in &KINDS[i + 1..] {
                    assert_ne!(colour(&w, a), colour(&w, b), "{name}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn what_is_drawn_on_the_accent_is_white_or_the_panel_whichever_stands_out_more() {
        for (name, p) in presets() {
            let w = window(&p);
            let (accent, on) = (colour(&w, "--accent"), colour(&w, "--on-accent"));
            let white = Rgb::new(255, 255, 255);
            assert!(on == white || on == p.background, "{name}");
            let other = if on == white { p.background } else { white };
            assert!(contrast(on, accent) >= contrast(other, accent), "{name}");
        }
    }

    #[test]
    fn a_surface_in_the_accent_s_tint_stays_close_to_the_panel() {
        for name in ["Nightfox", "Catppuccin Latte"] {
            let p = preset(name);
            let w = window(&p);
            let (panel, accent) = (p.background, colour(&w, "--accent"));
            let surface = colour(&w, "--accent-surface");
            let far = |a: Rgb, b: Rgb| {
                (a.r as i32 - b.r as i32).abs()
                    + (a.g as i32 - b.g as i32).abs()
                    + (a.b as i32 - b.b as i32).abs()
            };
            assert_ne!(surface, panel, "{name}");
            assert!(far(surface, panel) * 8 < far(surface, accent), "{name}");
        }
    }
}
