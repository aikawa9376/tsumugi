fn web(uri: &str) -> bool {
    (uri.starts_with("https://") || uri.starts_with("http://"))
        && !uri.chars().any(char::is_whitespace)
}
pub(super) fn link(screen: &felis_grid::ScreenBuffer, (row, col): (u16, u16)) -> Option<String> {
    let cell = screen.cell(row, col)?;
    if let Some(id) = cell.link {
        let uri = screen.hyperlink(id)?.uri.as_str();
        return web(uri).then(|| uri.to_owned());
    }
    let chars = screen.row_cells(row)?;
    let plain = |c: &felis_grid::Cell| match c.grapheme {
        felis_grid::Grapheme::Ascii(b) if b.is_ascii_graphic() => Some(b as char),
        felis_grid::Grapheme::Char(c) if !c.is_whitespace() => Some(c),
        _ => None,
    };
    plain(cell)?;
    let at = col as usize;
    let start = chars[..at]
        .iter()
        .rposition(|c| plain(c).is_none())
        .map_or(0, |n| n + 1);
    let token = chars[start..].iter().map_while(plain).collect::<String>();
    let uri = token.trim_matches(['(', ')', '<', '>', '"', '\'', '.', ',']);
    web(uri).then(|| uri.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_cannot_launch_local_programs() {
        assert!(!web("file:///etc/passwd"));
        assert!(!web("javascript:alert(0)"));
        assert!(web("https://example.org/test"));
    }
}
