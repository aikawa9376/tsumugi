//! Where a page's feedback can go.

use std::path::Path;

use tsumugi_core::host::Hosts;
use tsumugi_model::EnvironmentId;

/// The sessions of `environment` feedback can go to, those of `worktree`
/// first: the page hangs there, so its feedback is most likely for them. The
/// list comes from the environment's host, never the page.
pub fn sessions(
    hosts: &Hosts,
    environment: &EnvironmentId,
    worktree: &Path,
) -> Vec<(String, String)> {
    let tree = tsumugi_core::tree::listed(hosts.work(environment));
    let mut here = Vec::new();
    let mut elsewhere = Vec::new();
    for w in tree.worktrees() {
        let workspace = tree
            .workspace_of(&w.worktree.path)
            .map(|ws| ws.name.clone())
            .unwrap_or_default();
        for session in &w.sessions {
            let row = (
                session.id.clone(),
                format!("{workspace} / {}", session.name),
            );
            if w.worktree.path == worktree {
                here.push(row);
            } else {
                elsewhere.push(row);
            }
        }
    }
    here.extend(elsewhere);
    here
}

/// What the notes are sent to: the session chosen while it is still listed,
/// else the first session of the page's worktree.
pub fn destination(choices: &[(String, String)], chosen: &str) -> Option<String> {
    choices
        .iter()
        .find(|(id, _)| id == chosen)
        .or(choices.first())
        .map(|(id, _)| id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_chosen_takes_the_notes_while_it_is_listed_else_the_first() {
        let choices = [("a".into(), "A".into()), ("b".into(), "B".into())];
        assert_eq!(destination(&choices, "b").as_deref(), Some("b"));
        assert_eq!(destination(&choices, "gone").as_deref(), Some("a"));
        assert_eq!(destination(&[], "a"), None);
    }
}
