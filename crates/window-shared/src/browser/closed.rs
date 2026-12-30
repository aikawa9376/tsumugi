//! The pages closed lately, which reopening brings back.

use std::path::{Path, PathBuf};

use tsumugi_model::EnvironmentId;

/// How many closed pages a worktree keeps to reopen.
pub const KEPT: usize = 10;

pub struct Page {
    pub environment: EnvironmentId,
    pub worktree: PathBuf,
    pub url: String,
}

/// The pages closed in this run of the window, the last closed at the end.
#[derive(Default)]
pub struct Closed(pub Vec<Page>);

impl Closed {
    /// Keep the page of `environment` under `worktree`, closed at `url`. A
    /// page that shows nothing yet is not worth coming back to.
    pub fn close(&mut self, environment: EnvironmentId, worktree: PathBuf, url: String) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        let same = |p: &Page| p.environment == environment && p.worktree == worktree;
        if self.0.iter().filter(|p| same(p)).count() >= KEPT
            && let Some(oldest) = self.0.iter().position(same)
        {
            self.0.remove(oldest);
        }
        self.0.push(Page {
            environment,
            worktree,
            url,
        });
    }

    /// The address of the page closed last under `worktree` of
    /// `environment`, which is no longer kept.
    pub fn reopen(&mut self, environment: &EnvironmentId, worktree: &Path) -> Option<String> {
        let at = self
            .0
            .iter()
            .rposition(|p| p.environment == *environment && p.worktree == worktree)?;
        Some(self.0.remove(at).url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn env(name: &str) -> EnvironmentId {
        EnvironmentId::new(name)
    }
    #[test]
    fn the_page_closed_last_in_a_worktree_comes_back_first() {
        let mut closed = Closed::default();
        closed.close(env("a"), "/w".into(), "https://one.example/".into());
        closed.close(env("a"), "/w".into(), "https://two.example/".into());

        assert_eq!(
            closed.reopen(&env("a"), Path::new("/w")).as_deref(),
            Some("https://two.example/")
        );
        assert_eq!(
            closed.reopen(&env("a"), Path::new("/w")).as_deref(),
            Some("https://one.example/")
        );
        assert_eq!(closed.reopen(&env("a"), Path::new("/w")), None);
    }

    #[test]
    fn a_worktree_gets_back_only_its_own_pages() {
        let mut closed = Closed::default();
        closed.close(env("a"), "/w".into(), "https://one.example/".into());
        closed.close(env("b"), "/w".into(), "https://two.example/".into());
        closed.close(env("a"), "/v".into(), "https://three.example/".into());

        assert_eq!(
            closed.reopen(&env("a"), Path::new("/w")).as_deref(),
            Some("https://one.example/")
        );
        assert_eq!(closed.reopen(&env("a"), Path::new("/w")), None);
    }

    #[test]
    fn a_page_that_showed_nothing_is_not_kept() {
        let mut closed = Closed::default();
        closed.close(env("a"), "/w".into(), "about:blank".into());
        closed.close(env("a"), "/w".into(), String::new());

        assert_eq!(closed.reopen(&env("a"), Path::new("/w")), None);
    }

    #[test]
    fn a_worktree_keeps_the_last_ten_pages_and_others_are_left_alone() {
        let mut closed = Closed::default();
        closed.close(env("a"), "/v".into(), "https://other.example/".into());
        for n in 0..12 {
            closed.close(env("a"), "/w".into(), format!("https://{n}.example/"));
        }

        let mut back = Vec::new();
        while let Some(url) = closed.reopen(&env("a"), Path::new("/w")) {
            back.push(url);
        }
        assert_eq!(back.len(), KEPT);
        assert_eq!(
            back.first().map(String::as_str),
            Some("https://11.example/")
        );
        assert_eq!(back.last().map(String::as_str), Some("https://2.example/"));
        assert_eq!(
            closed.reopen(&env("a"), Path::new("/v")).as_deref(),
            Some("https://other.example/")
        );
    }
}
