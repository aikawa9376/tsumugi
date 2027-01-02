//! Lua's patterns, which Neovim's queries match text with, as regular
//! expressions.

use regex::Regex;

/// `pattern` as a regular expression, or None for what one cannot say: `%b`,
/// `%f` and back references.
pub(crate) fn regex(pattern: &str) -> Option<Regex> {
    let mut out = String::from("(?s)");
    let mut rest = pattern.chars().peekable();
    if rest.next_if_eq(&'^').is_some() {
        out.push('^');
    }
    while let Some(c) = rest.next() {
        match c {
            '(' => out.push('('),
            ')' => out.push(')'),
            '$' if rest.peek().is_none() => out.push('$'),
            _ => {
                match c {
                    '.' => out.push('.'),
                    '[' => set(&mut rest, &mut out)?,
                    '%' => escaped(rest.next()?, &mut out)?,
                    _ => literal(c, &mut out),
                }
                // Only a single character repeats in Lua: after a group or
                // another repetition these stand for themselves.
                match rest.next_if(|c| matches!(c, '*' | '+' | '?' | '-')) {
                    Some('-') => out.push_str("*?"),
                    Some(c) => out.push(c),
                    None => {}
                }
            }
        }
    }
    Regex::new(&out).ok()
}

fn literal(c: char, out: &mut String) {
    out.push_str(&regex::escape(c.encode_utf8(&mut [0; 4])));
}

/// What `%` and `c` stand for; the classes are those of the C locale.
fn escaped(c: char, out: &mut String) -> Option<()> {
    let class = match c.to_ascii_lowercase() {
        'a' => "[:alpha:]",
        'c' => "[:cntrl:]",
        'd' => "[:digit:]",
        'g' => "[:graph:]",
        'l' => "[:lower:]",
        'p' => "[:punct:]",
        's' => "[:space:]",
        'u' => "[:upper:]",
        'w' => "[:alnum:]",
        'x' => "[:xdigit:]",
        _ if c.is_ascii_alphanumeric() => return None,
        _ => {
            literal(c, out);
            return Some(());
        }
    };
    out.push_str(if c.is_ascii_uppercase() { "[^" } else { "[" });
    out.push_str(class);
    out.push(']');
    Some(())
}

/// A set, from after its `[`.
fn set(rest: &mut std::iter::Peekable<std::str::Chars>, out: &mut String) -> Option<()> {
    out.push('[');
    if rest.next_if_eq(&'^').is_some() {
        out.push('^');
    }
    let mut first = true;
    loop {
        match rest.next()? {
            // First in a set, the bracket is one of its characters.
            ']' if !first => break,
            '%' => escaped(rest.next()?, out)?,
            from => {
                literal(from, out);
                let mut ahead = rest.clone();
                if ahead.next() == Some('-')
                    && let Some(to) = ahead.next().filter(|c| *c != ']')
                {
                    out.push('-');
                    literal(to, out);
                    *rest = ahead;
                }
            }
        }
        first = false;
    }
    out.push(']');
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(pattern: &str, yes: &[&str], no: &[&str]) {
        let regex = regex(pattern).unwrap_or_else(|| panic!("{pattern}"));
        for text in yes {
            assert!(regex.is_match(text), "{pattern} on {text:?}");
        }
        for text in no {
            assert!(!regex.is_match(text), "{pattern} on {text:?}");
        }
    }

    #[test]
    fn classes_are_those_of_ascii() {
        check("^%d+$", &["12"], &["", "1a", "１"]);
        check("^%a%w*$", &["a1"], &["1a", "é"]);
        check("^%u%l$", &["Ab"], &["ab", "AB"]);
        check("^%x+$", &["fF0"], &["g"]);
        check("^%s$", &[" ", "\t", "\n"], &["a"]);
        check("^%p$", &["!", "_", "~"], &["a", " "]);
        check("^%S+$", &["ab"], &["a b"]);
    }

    #[test]
    fn a_sign_after_a_percent_is_itself() {
        check("^%-%-", &["--x"], &["-x"]);
        check("^%d+%.%d+$", &["1.5"], &["1x5"]);
        check("^a%%$", &["a%"], &["a"]);
    }

    #[test]
    fn sets_hold_ranges_classes_and_their_own_brackets() {
        check("^_*[A-Z][A-Z%d_]+$", &["_MAX_1", "AB"], &["A", "Ab"]);
        check("^[-][-](%s?)@", &["--@", "-- @"], &["-@"]);
        check("^/[*][*][^*].*[*]/$", &["/** a\n */"], &["/* a */"]);
        check("^[]]$", &["]"], &["["]);
        check("^[^]]$", &["a"], &["]"]);
        check("^[a-]$", &["a", "-"], &["b"]);
        check("^[%u]", &["Ab"], &["ab"]);
        check("^[&&~]$", &["&", "~"], &["a"]);
    }

    #[test]
    fn a_minus_repeats_as_little_as_it_can() {
        assert_eq!(
            regex("<.->").unwrap().find("<a><b>").unwrap().as_str(),
            "<a>"
        );
    }

    #[test]
    fn anchors_count_only_at_the_ends() {
        check("^a$", &["a"], &["ab", "a\n"]);
        check("a$b", &["a$b"], &["ab"]);
        check("a^b", &["a^b"], &["ab"]);
    }

    #[test]
    fn a_repetition_of_a_group_is_read_as_lua_reads_it() {
        check("^(ab)?$", &["ab?"], &["", "ab"]);
    }

    #[test]
    fn what_no_regular_expression_says_gives_none() {
        for pattern in ["%bxy", "%f[a]", "(a)%1", "[a", "a%", "(a", "a)"] {
            assert!(regex(pattern).is_none(), "{pattern}");
        }
    }
}
