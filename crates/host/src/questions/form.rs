use super::*;

const CLOSED: &str = "↑/↓ to navigate · backspace to unset · → to expand · esc to cancel";
const OPEN: &str = "↑/↓ to navigate · backspace to unset · space to select · esc to cancel";
const DONE: &str = "↑/↓ to navigate · esc to cancel";

fn parse(screen: &[String], footer: &str) -> Option<(ChoiceQuestion, String, Vec<String>)> {
    let start = screen
        .iter()
        .rposition(|s| s.trim().starts_with("MCP server "))?;
    let lines: Vec<_> = screen[start..]
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let [title, description, field, rows @ .., buttons, end] = lines.as_slice() else {
        return None;
    };
    let server = title
        .strip_prefix("MCP server “")?
        .strip_suffix("” requests your input")?;
    if server.is_empty() || *end != footer || description.contains(':') || description.contains('❯')
    {
        return None;
    }
    let field = if footer == DONE {
        if *buttons != "❯ Accept    Decline" {
            return None;
        }
        *field
    } else {
        if *buttons != "Accept    Decline" {
            return None;
        }
        field.strip_prefix("❯ ")?
    };
    let (prompt, value) = field.split_once("?*: ")?;
    if prompt.is_empty() {
        return None;
    }
    Some((
        ChoiceQuestion {
            header: server.into(),
            text: format!("{description}\n{prompt}?"),
            options: vec![],
            multiple: false,
            allows_own: false,
        },
        value.into(),
        rows.iter().map(|s| s.to_string()).collect(),
    ))
}
fn closed(s: &[String]) -> Option<ChoiceQuestion> {
    let (q, v, r) = parse(s, CLOSED)?;
    (v == "▸ not set" && r.is_empty()).then_some(q)
}
pub(super) fn expanded(s: &[String]) -> Option<Live> {
    let (mut q, v, r) = parse(s, OPEN)?;
    if v != "▾" || !(1..=7).contains(&r.len()) {
        return None;
    }
    let mut selected = None;
    for (i, row) in r.iter().enumerate() {
        let row = if let Some(row) = row.strip_prefix("❯ ") {
            if selected.replace(i as u8 + 1).is_some() {
                return None;
            }
            row
        } else {
            row
        };
        let label = row.strip_prefix("○ ")?;
        if label.is_empty() || label == "Decline" || q.options.iter().any(|o| o.label == label) {
            return None;
        }
        q.options.push(option(label, ""));
    }
    selected?;
    q.options.push(option("Decline", ""));
    Some(Live {
        active: Active {
            source: Source::Form,
            questions: vec![q],
        },
        selected,
    })
}
pub(super) async fn show(id: u128, s: &[String]) -> Option<Active> {
    let q = closed(s)?;
    if closed(&visible(id).await?)? != q {
        return None;
    }
    crate::asks::type_prompt(id, &[key("ArrowRight")])
        .await
        .ok()?;
    pause().await;
    let a = expanded(&visible(id).await?)?.active;
    let mut check = a.questions[0].clone();
    check.options.clear();
    (check == q).then_some(a)
}
async fn pause() {
    tokio::time::sleep(Duration::from_millis(250)).await
}
fn next(l: &Live, n: u8) -> Option<&'static str> {
    let len = l.active.questions[0].options.len();
    if n == 0 || usize::from(n) > len {
        return None;
    }
    if usize::from(n) == len {
        return Some("Escape");
    }
    Some(match n.cmp(&l.selected?) {
        std::cmp::Ordering::Less => "ArrowUp",
        std::cmp::Ordering::Greater => "ArrowDown",
        std::cmp::Ordering::Equal => " ",
    })
}
fn accept(s: &[String], l: &Live, n: u8) -> bool {
    let Some((mut q, v, r)) = parse(s, DONE) else {
        return false;
    };
    let expected = &l.active.questions[0];
    q.options.clone_from(&expected.options);
    r.is_empty() && q == *expected && v == expected.options[usize::from(n) - 1].label
}
pub(crate) async fn answer(id: u128, l: &Live, n: u8) -> Result<(), String> {
    let changed = "the MCP request changed";
    for _ in 0..8 {
        let current = expanded(&visible(id).await.ok_or(changed)?).ok_or(changed)?;
        if current.active != l.active {
            return Err(changed.into());
        }
        let k = next(&current, n).ok_or(changed)?;
        crate::asks::type_prompt(id, &[key(k)]).await?;
        if k == "Escape" {
            return Ok(());
        }
        pause().await;
        if k == " " {
            if !accept(&visible(id).await.ok_or(changed)?, l, n) {
                return Err(changed.into());
            }
            return crate::asks::type_prompt(id, &[key("Enter")]).await;
        }
    }
    Err(changed.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(body: &str, footer: &str) -> Vec<String> {
        format!("MCP server “drive” requests your input\nTrash file\n\n{body}\n\n{footer}")
            .lines()
            .map(String::from)
            .collect()
    }
    #[test]
    fn only_single_choice_forms_expand() {
        let mut s = screen("❯ Allow?*: ▸ not set\nAccept    Decline", CLOSED);
        assert!(closed(&s).is_some());
        s.insert(4, "Note:".into());
        assert!(closed(&s).is_none());
        s.remove(4);
        s[0] = "other".into();
        assert!(closed(&s).is_none());
    }
    #[test]
    fn accept_requires_the_chosen_label() {
        let live = expanded(&screen(
            "❯ Allow?*: ▾\n❯ ○ Yes\n○ No\nAccept    Decline",
            OPEN,
        ))
        .unwrap();
        assert_eq!(next(&live, 2), Some("ArrowDown"));
        assert_eq!(next(&live, 1), Some(" "));
        assert_eq!(next(&live, 3), Some("Escape"));
        let picked = screen("Allow?*: Yes\n❯ Accept    Decline", DONE);
        assert!(accept(&picked, &live, 1));
        assert!(!accept(&picked, &live, 2));
    }
}
