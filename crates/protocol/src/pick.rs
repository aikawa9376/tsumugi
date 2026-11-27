//! The directories the picker offers to start a session in, which the host
//! lists while a window shows the picker.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::work::set;

/// What the picker shows that the host keeps read while it is open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickSight {
    /// The directories whose entries the picker's directory tree lists.
    pub listed: BTreeSet<PathBuf>,
    /// The owners on GitHub whose repositories the picker offers to clone.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub owners: BTreeSet<String>,
    /// Whether the picker offers the owners `gh` is logged in as: the user
    /// and the organizations they belong to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accounts: bool,
    /// The worktrees whose files the picker searches.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub files: BTreeSet<PathBuf>,
    /// The worktrees whose repository's branches the picker offers.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub branches: BTreeSet<PathBuf>,
    /// What the picker searches the conversations the agents kept for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversations: Option<String>,
}

/// The directories offered, by where each was found, in the order each
/// source names them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offers {
    /// Those an agent has been used in.
    pub recent: Vec<PathBuf>,
    /// The repositories `ghq list` names.
    pub ghq: Vec<PathBuf>,
    /// Whether ghq clones a repository typed in the picker here.
    #[serde(default)]
    pub clones: bool,
    /// The folders in the roots the settings list.
    pub listed: Vec<PathBuf>,
    /// Where the directory tree starts besides the home directory: ghq's
    /// roots, then those the settings list.
    pub roots: Vec<PathBuf>,
}

/// What the host listed for the picker.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickWork {
    /// None until they are listed, and once the picker closes.
    pub offers: Option<Offers>,
    /// The names of each owner's repositories on GitHub, by the owner asked
    /// for; none of an owner until they are listed, and none once the picker
    /// closes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub owned: BTreeMap<String, Vec<String>>,
    /// The user `gh` is logged in as, then the organizations they belong to;
    /// none until they are listed, and once the picker closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accounts: Option<Vec<String>>,
    /// The files of each worktree asked for, as paths from its root; none of
    /// a worktree until they are listed, and once the picker closes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<PathBuf, Vec<String>>,
    /// The branches of the repository of each worktree asked for, newest
    /// first; none of a worktree until they are listed, and once the picker
    /// closes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub branches: BTreeMap<PathBuf, Vec<tsumugi_model::StartChoice>>,
    /// The conversations found holding what was searched for, by what was,
    /// the newest first; none for what has not been searched yet, and none
    /// once the picker closes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub conversations: BTreeMap<String, Vec<tsumugi_model::Found>>,
}

/// One change to what the host listed for the picker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PickChange {
    Offers {
        offers: Offers,
    },
    /// The repositories of `owner` on GitHub.
    Owned {
        owner: String,
        repositories: Vec<String>,
    },
    /// The owners `gh` is logged in as.
    Accounts {
        owners: Vec<String>,
    },
    /// The files of the worktree `worktree`.
    Files {
        worktree: PathBuf,
        files: Vec<String>,
    },
    /// The branches of the repository of the worktree `worktree`.
    Branches {
        worktree: PathBuf,
        branches: Vec<tsumugi_model::StartChoice>,
    },
    /// The conversations found holding `words`.
    Conversations {
        words: String,
        found: Vec<tsumugi_model::Found>,
    },
    /// The host no longer lists them.
    Left,
}

impl PickWork {
    /// What was listed with `change` made; whether that changed it.
    pub fn apply(&mut self, change: PickChange) -> bool {
        match change {
            PickChange::Offers { offers } => set(&mut self.offers, Some(offers)),
            PickChange::Owned {
                owner,
                repositories,
            } => {
                let was = self.owned.insert(owner, repositories.clone());
                was.as_ref() != Some(&repositories)
            }
            PickChange::Accounts { owners } => set(&mut self.accounts, Some(owners)),
            PickChange::Files { worktree, files } => {
                let was = self.files.insert(worktree, files.clone());
                was.as_ref() != Some(&files)
            }
            PickChange::Branches { worktree, branches } => {
                let was = self.branches.insert(worktree, branches.clone());
                was.as_ref() != Some(&branches)
            }
            PickChange::Conversations { words, found } => {
                let was = self.conversations.insert(words, found.clone());
                was.as_ref() != Some(&found)
            }
            PickChange::Left => {
                let owned = !self.owned.is_empty();
                let files = !self.files.is_empty();
                let branches = !self.branches.is_empty();
                let conversations = !self.conversations.is_empty();
                self.owned.clear();
                self.files.clear();
                self.branches.clear();
                self.conversations.clear();
                let accounts = set(&mut self.accounts, None);
                set(&mut self.offers, None) | owned | accounts | files | branches | conversations
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn offers_replace_those_before_and_leaving_drops_them() {
        let mut work = PickWork::default();
        let offers = |dir: &str| PickChange::Offers {
            offers: Offers {
                recent: vec![dir.into()],
                ..Default::default()
            },
        };
        assert!(work.apply(offers("/a")));
        assert!(!work.apply(offers("/a")));
        assert!(work.apply(offers("/b")));
        assert_eq!(
            work.offers.as_ref().map(|o| o.recent.clone()),
            Some(vec!["/b".into()])
        );
        assert!(work.apply(PickChange::Left));
        assert!(!work.apply(PickChange::Left));
        assert_eq!(work.offers, None);
    }

    #[test]
    fn a_worktrees_files_are_kept_by_worktree_until_the_picker_closes() {
        let mut work = PickWork::default();
        let listed = |worktree: &str, names: &[&str]| PickChange::Files {
            worktree: worktree.into(),
            files: names.iter().map(|n| n.to_string()).collect(),
        };
        assert!(work.apply(listed("/w", &["a.rs", "b/c.rs"])));
        assert!(!work.apply(listed("/w", &["a.rs", "b/c.rs"])));
        assert!(work.apply(listed("/v", &[])));
        assert_eq!(work.files[Path::new("/w")], ["a.rs", "b/c.rs"]);
        assert!(work.apply(PickChange::Left));
        assert!(work.files.is_empty());
    }

    #[test]
    fn a_repositorys_branches_are_kept_by_worktree_until_the_picker_closes() {
        let mut work = PickWork::default();
        let listed = |worktree: &str, names: &[&str]| PickChange::Branches {
            worktree: worktree.into(),
            branches: names
                .iter()
                .map(|n| tsumugi_model::StartChoice {
                    point: tsumugi_model::StartPoint::Local {
                        branch: n.to_string(),
                    },
                    subject: String::new(),
                    checked_out: None,
                })
                .collect(),
        };
        assert!(work.apply(listed("/w", &["main", "topic"])));
        assert!(!work.apply(listed("/w", &["main", "topic"])));
        assert_eq!(work.branches[Path::new("/w")].len(), 2);
        assert!(work.apply(PickChange::Left));
        assert!(work.branches.is_empty());
    }

    #[test]
    fn the_conversations_found_are_kept_by_the_words_until_the_picker_closes() {
        let mut work = PickWork::default();
        let found = |words: &str, ids: &[&str]| PickChange::Conversations {
            words: words.into(),
            found: ids
                .iter()
                .map(|id| tsumugi_model::Found {
                    past: tsumugi_model::Past {
                        id: id.to_string(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .collect(),
        };
        assert!(work.apply(found("log", &["a"])));
        assert!(!work.apply(found("log", &["a"])));
        assert!(work.apply(found("login", &[])));
        assert_eq!(work.conversations["log"].len(), 1);
        assert!(work.apply(PickChange::Left));
        assert!(work.conversations.is_empty());
    }

    #[test]
    fn an_owners_repositories_are_kept_by_owner_until_the_picker_closes() {
        let mut work = PickWork::default();
        let owned = |owner: &str, names: &[&str]| PickChange::Owned {
            owner: owner.into(),
            repositories: names.iter().map(|n| n.to_string()).collect(),
        };
        assert!(work.apply(owned("o", &["a", "b"])));
        assert!(!work.apply(owned("o", &["a", "b"])));
        assert!(work.apply(owned("p", &["c"])));
        assert_eq!(
            work.owned.get("o").map(Vec::as_slice),
            Some(&["a".to_string(), "b".to_string()][..])
        );
        assert!(work.apply(PickChange::Left));
        assert!(work.owned.is_empty());
    }

    #[test]
    fn the_owners_gh_logs_in_as_are_kept_until_the_picker_closes() {
        let mut work = PickWork::default();
        let accounts = PickChange::Accounts {
            owners: vec!["me".into(), "org".into()],
        };
        assert!(work.apply(accounts.clone()));
        assert!(!work.apply(accounts));
        assert_eq!(work.accounts, Some(vec!["me".into(), "org".into()]));
        assert!(work.apply(PickChange::Left));
        assert_eq!(work.accounts, None);
    }
}
