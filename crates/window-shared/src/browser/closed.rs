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
