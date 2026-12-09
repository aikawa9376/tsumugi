//! The prompt Claude Code suggests for what the user says next, which it
//! draws in its input box after a turn ends, in the way a placeholder is: the
//! text is faint or coloured, where text the user typed is plain.

/// The suggestion drawn in the input box on `rows`, a screen as the terminal
/// shows it, with its styles as escape sequences. None when the box holds
/// nothing, or text typed by the user.
pub fn claude(rows: &[String]) -> Option<String> {
    let plain: Vec<String> = rows.iter().map(|row| cells(row).0).collect();
    // The input box is the last row of `❯` right under a rule across the
    // screen, as the screen rules find it.
    let at = (1..plain.len()).rev().find(|&at| {
        plain[at].starts_with('❯') && plain[at - 1].trim().starts_with("────────────────────")
    })?;
    let (_, styled) = cells(&rows[at]);
    // What follows the marker and the space after it.
    let after: Vec<(char, bool)> = styled
        .into_iter()
        .skip_while(|(c, _)| *c != '❯')
        .skip(1)
        .collect();
    let text: String = after.iter().map(|(c, _)| *c).collect();
    let text = text.trim();
    let drawn: Vec<&(char, bool)> = after.iter().filter(|(c, _)| !c.is_whitespace()).collect();
    if text.is_empty() || drawn.iter().any(|(_, styled)| !styled) {
        return None;
    }
    // The hint of an empty conversation is no suggestion.
    (!text.starts_with("Try \"")).then(|| text.to_string())
}

/// A row's text without its escapes, and each of its characters with whether
/// the row draws it faint, in reverse or in a colour of its own.
fn cells(row: &str) -> (String, Vec<(char, bool)>) {
    let (mut faint, mut reverse, mut coloured) = (false, false, false);
    let mut out = Vec::new();
    let mut chars = row.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push((c, faint || reverse || coloured));
            continue;
        }
        if chars.peek() != Some(&'[') {
            chars.next();
            continue;
        }
        chars.next();
        let mut params = String::new();
        let mut last = None;
        for c in chars.by_ref() {
            if ('\u{40}'..='\u{7e}').contains(&c) {
                last = Some(c);
                break;
            }
            params.push(c);
        }
        if last != Some('m') {
            continue;
        }
        let mut codes = params
            .split([';', ':'])
            .map(|p| p.parse::<u32>().unwrap_or(0));
        if params.is_empty() {
            (faint, reverse, coloured) = (false, false, false);
        }
        while let Some(code) = codes.next() {
            match code {
                0 => (faint, reverse, coloured) = (false, false, false),
                2 => faint = true,
                22 => faint = false,
                7 => reverse = true,
                27 => reverse = false,
                30..=37 | 90..=97 => coloured = true,
                38 => {
                    coloured = true;
                    match codes.next() {
                        Some(5) => {
                            codes.next();
                        }
                        Some(2) => {
                            for _ in 0..3 {
                                codes.next();
                            }
                        }
                        _ => {}
                    }
                }
                39 => coloured = false,
                _ => {}
            }
        }
    }
    (out.iter().map(|(c, _)| *c).collect(), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "────────────────────────────────────────────────────────────────";

    fn screen(prompt: &str) -> Vec<String> {
        ["done.", "", RULE, prompt, RULE, "  ⏵⏵ auto mode on"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn a_faint_text_after_the_marker_is_the_suggestion() {
        for prompt in [
            "❯ \x1b[2mrun the tests\x1b[0m",
            // The cursor on its first character, in reverse.
            "❯ \x1b[7mr\x1b[27m\x1b[2mun the tests\x1b[0m   ",
            // A colour of its own, as a theme draws it.
            "\x1b[38;2;153;153;153m❯\x1b[39m \x1b[38;2;153;153;153mrun the tests\x1b[39m",
        ] {
            assert_eq!(
                claude(&screen(prompt)).as_deref(),
                Some("run the tests"),
                "{prompt:?}"
            );
        }
    }

    #[test]
    fn what_the_user_typed_or_nothing_is_no_suggestion() {
        for prompt in [
            "❯ run the tests",
            "❯ run the \x1b[2mtests\x1b[0m",
            "❯ typed\x1b[7m \x1b[0m",
            "❯ ",
            "❯ \x1b[2mTry \"fix lint errors\"\x1b[0m",
        ] {
            assert_eq!(claude(&screen(prompt)), None, "{prompt:?}");
        }
    }

    #[test]
    fn only_the_input_box_is_read() {
        let mut rows = screen("❯ ");
        rows[0] = "❯ \x1b[2mnot an input box\x1b[0m".into();
        assert_eq!(claude(&rows), None);
        assert_eq!(claude(&[]), None);
    }
}
