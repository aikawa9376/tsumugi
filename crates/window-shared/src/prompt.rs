//! What both windows make of the prompt's Neovim.
use tsumugi_core::complete::Offer;
use tsumugi_model::Command;
use tsumugi_nvim::{Candidate, UiState};

/// The prompt's mode as the window names it: a style class and a label.
pub fn mode_of(state: &UiState) -> (&'static str, &'static str) {
    let m = state.mode();
    if m.starts_with("cmdline") && state.cmdline().is_some() {
        ("cmd", "COMMAND")
    } else if m.starts_with("insert") {
        ("insert", "INSERT")
    } else if m.starts_with("visual") {
        ("normal", "VISUAL")
    } else {
        ("normal", "NORMAL")
    }
}

/// What `@` offers, as the prompt's Neovim completes it.
pub fn offered(offers: &[Offer]) -> Vec<Candidate> {
    offers
        .iter()
        .map(|o| Candidate::new(o.word.clone(), o.kind))
        .collect()
}

/// The most characters of a command's description shown beside it.
pub const DESCRIPTION_SHOWN: usize = 60;

/// What `/` offers of an agent's commands: each by name, what it does
/// shortened beside it, and while picked, its arguments and what it does whole.
pub fn commands(list: &[Command]) -> Vec<Candidate> {
    list.iter()
        .map(|c| {
            let word = if c.name.starts_with('$') {
                c.name.clone()
            } else {
                format!("/{}", c.name)
            };
            let long = c.description.chars().count() > DESCRIPTION_SHOWN;
            let menu = if long {
                let kept: String = c.description.chars().take(DESCRIPTION_SHOWN - 1).collect();
                format!("{}…", kept.trim_end())
            } else {
                c.description.clone()
            };
            let usage =
                (!c.argument_hint.is_empty()).then(|| format!("{word} {}", c.argument_hint));
            let info = match (usage, long) {
                (Some(usage), true) => format!("{usage} — {}", c.description),
                (Some(usage), false) => usage,
                (None, true) => c.description.clone(),
                (None, false) => String::new(),
            };
            Candidate::new(word, menu).with_info(info)
        })
        .collect()
}
