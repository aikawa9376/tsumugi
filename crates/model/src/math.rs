//! Recognition of fenced diagram/math blocks and LaTeX math delimiters
//! (`$..$`, `$$..$$`, `\(..\)`, `\[..\]`) outside code.
use pulldown_cmark::{Event, Options, Parser};
use std::borrow::Cow;

/// What kind of graphic is requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Mermaid,
    DisplayMath,
    InlineMath,
}

/// The diagram or formula kind a fenced code block's info string names.
pub fn fenced_kind(info: &str) -> Option<Kind> {
    match info.split_whitespace().next()? {
        "mermaid" => Some(Kind::Mermaid),
        "math" => Some(Kind::DisplayMath),
        _ => None,
    }
}

/// What the parser reads in `prepared`, where two shell variables or prices
/// on one line, as in `$HOME/bin:$PATH`, are no formula: what closes one is
/// not followed by a letter or a digit.
pub fn events(prepared: &str, options: Options) -> impl Iterator<Item = Event<'_>> {
    Parser::new_ext(prepared, options)
        .into_offset_iter()
        .map(|(event, at)| match event {
            Event::InlineMath(_)
                if prepared[at.end..].starts_with(|c: char| c.is_ascii_alphanumeric()) =>
            {
                Event::Text(prepared[at].into())
            }
            event => event,
        })
}

/// Rewrites unescaped `\(..\)` and `\[..\]` outside code blocks, inline code
/// spans and `$..$` math spans into `$..$` and `$$..$$` so `pulldown-cmark`
/// with `Options::ENABLE_MATH` emits `InlineMath` and `DisplayMath` events.
pub fn prepare(source: &str) -> Cow<'_, str> {
    if !source.contains("\\(") && !source.contains("\\[") {
        return Cow::Borrowed(source);
    }
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut line_start = true;
    let mut fence: Option<(u8, usize)> = None;

    while i < len {
        if line_start {
            if let Some((ch, count)) = fence {
                let end = line_end(bytes, i);
                out.push_str(&source[i..end]);
                if closes_fence(&bytes[i..end], ch, count) {
                    fence = None;
                }
                i = end;
                line_start = true;
                continue;
            }
            if let Some((ch, count)) = opens_fence(&bytes[i..]) {
                let end = line_end(bytes, i);
                out.push_str(&source[i..end]);
                fence = Some((ch, count));
                i = end;
                line_start = true;
                continue;
            }
        }
        let b = bytes[i];
        if b == b'\n' {
            out.push('\n');
            i += 1;
            line_start = true;
            continue;
        }
        line_start = false;

        if b == b'`' {
            let ticks = run_len(bytes, i, b'`');
            if let Some(close) = find_code_span_end(bytes, i + ticks, ticks) {
                out.push_str(&source[i..close]);
                i = close;
                continue;
            }
            out.push_str(&source[i..i + ticks]);
            i += ticks;
            continue;
        }

        if b == b'\\' && i + 1 < len {
            let next = bytes[i + 1];
            if next == b'\\' {
                out.push_str("\\\\");
                i += 2;
                continue;
            }
            if next == b'['
                && let Some((inner_end, after)) = find_latex_close(bytes, i + 2, b']', true)
            {
                let inner = &source[i + 2..inner_end];
                if !inner.trim().is_empty() && !inner.contains("$$") {
                    out.push_str("$$");
                    out.push_str(inner);
                    out.push_str("$$");
                    i = after;
                    continue;
                }
            }
            if next == b'('
                && let Some((inner_end, after)) = find_latex_close(bytes, i + 2, b')', false)
            {
                let inner = source[i + 2..inner_end].trim();
                if !inner.is_empty() && !inner.contains('$') {
                    out.push('$');
                    out.push_str(inner);
                    out.push('$');
                    i = after;
                    continue;
                }
            }
        }

        let ch = source[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Cow::Owned(out)
}

fn line_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn leading_spaces(line: &[u8]) -> Option<usize> {
    let mut n = 0;
    while n < line.len() && line[n] == b' ' {
        n += 1;
    }
    (n <= 3).then_some(n)
}

fn run_len(bytes: &[u8], start: usize, ch: u8) -> usize {
    let mut n = 0;
    while start + n < bytes.len() && bytes[start + n] == ch {
        n += 1;
    }
    n
}

fn opens_fence(rest: &[u8]) -> Option<(u8, usize)> {
    let indent = leading_spaces(rest)?;
    let ch = *rest.get(indent)?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = run_len(rest, indent, ch);
    if count < 3 {
        return None;
    }
    // CommonMark: backtick info strings may not contain backticks.
    if ch == b'`' {
        let end = line_end(rest, indent + count);
        if rest[indent + count..end].contains(&b'`') {
            return None;
        }
    }
    Some((ch, count))
}

fn closes_fence(line: &[u8], ch: u8, min_count: usize) -> bool {
    let Some(indent) = leading_spaces(line) else {
        return false;
    };
    let count = run_len(line, indent, ch);
    if count < min_count {
        return false;
    }
    line[indent + count..]
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
}

fn find_code_span_end(bytes: &[u8], mut i: usize, ticks: usize) -> Option<usize> {
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let n = run_len(bytes, i, b'`');
            if n == ticks {
                return Some(i + n);
            }
            i += n;
            continue;
        }
        i += 1;
    }
    None
}

fn find_latex_close(
    bytes: &[u8],
    mut i: usize,
    close_byte: u8,
    allow_blank_lines: bool,
) -> Option<(usize, usize)> {
    while i + 1 < bytes.len() {
        if !allow_blank_lines && bytes[i] == b'\n' && bytes.get(i + 1) == Some(&b'\n') {
            return None;
        }
        if bytes[i] == b'\\' {
            if bytes[i + 1] == close_byte {
                return Some((i, i + 2));
            }
            // Skip escaped character (including `\\` so `\\)` does not close).
            i += 2;
            continue;
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenced_languages_recognise_mermaid_and_math_only() {
        assert_eq!(fenced_kind("mermaid"), Some(Kind::Mermaid));
        assert_eq!(fenced_kind("mermaid title=flow"), Some(Kind::Mermaid));
        assert_eq!(fenced_kind("math"), Some(Kind::DisplayMath));
        assert_eq!(fenced_kind("rust"), None);
        assert_eq!(fenced_kind(""), None);
    }

    #[test]
    fn latex_delimiters_become_pulldown_math_events() {
        let input = "Energy \\( E = mc^2 \\) and:\n\n\\[\n\\int_0^1 x^2 dx\n\\]\n";
        let prepared = prepare(input);
        let mut inline = Vec::new();
        let mut display = Vec::new();
        for event in Parser::new_ext(&prepared, Options::ENABLE_MATH) {
            match event {
                Event::InlineMath(s) => inline.push(s.into_string()),
                Event::DisplayMath(s) => display.push(s.into_string()),
                _ => {}
            }
        }
        assert_eq!(inline, ["E = mc^2"]);
        assert_eq!(display, ["\n\\int_0^1 x^2 dx\n"]);
    }

    #[test]
    fn code_and_escaped_backslashes_are_left_untouched() {
        let input = concat!(
            "Code `\\(a + b\\)` and escaped \\\\(c\\\\).\n",
            "```tex\n\\(d\\)\n\\[e\\]\n```\n",
            "Real \\(f\\).",
        );
        let prepared = prepare(input);
        let mut inline = Vec::new();
        let mut display = Vec::new();
        for event in Parser::new_ext(&prepared, Options::ENABLE_MATH) {
            match event {
                Event::InlineMath(s) => inline.push(s.into_string()),
                Event::DisplayMath(s) => display.push(s.into_string()),
                _ => {}
            }
        }
        assert_eq!(inline, ["f"]);
        assert!(display.is_empty());
    }

    #[test]
    fn shell_variables_and_prices_are_no_formulas() {
        for text in ["PATH=$HOME/bin:$PATH", "$5-$10", "$dir/$file"] {
            let read: String = events(text, Options::ENABLE_MATH)
                .map(|event| match event {
                    Event::Text(t) => t.into_string(),
                    Event::InlineMath(t) => panic!("{t} is a formula"),
                    _ => String::new(),
                })
                .collect();
            assert_eq!(read, text);
        }
    }

    #[test]
    fn plain_text_without_latex_delimiters_is_borrowed() {
        let input = "Just $x + y$ and $$z$$.";
        assert!(matches!(prepare(input), Cow::Borrowed(_)));
    }
}
