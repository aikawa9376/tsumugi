//! What the picker asks of GitHub while a window shows it: the owners `gh`
//! is logged in as, and the repositories of each owner typed, each read
//! once while the picker stays open.

use std::collections::BTreeSet;

use tsumugi_protocol::{PickChange, Sight};
use tsumugi_vcs::github;

use super::Watched;

pub(super) async fn watch(mut watched: Watched) {
    let mut failed = Asked::default();
    loop {
        let seen = watched.seen();
        let now = asked(seen.iter().map(|s| &s.sight));
        if !now.picking {
            failed = Asked::default();
        }
        let now = pending(now, watched.host().work().pick());
        if now.accounts && !failed.accounts {
            // What failed is not asked again until the picker opens anew, so
            // a `gh` not logged in is not run on every key typed.
            match github::accounts().await {
                Ok(owners) => watched.record([PickChange::Accounts { owners }]),
                Err(error) => {
                    failed.accounts = true;
                    tracing::debug!(%error, "gh listed no accounts");
                }
            }
        }
        for owner in now
            .owners
            .difference(&failed.owners)
            .cloned()
            .collect::<Vec<_>>()
        {
            match github::repositories(&owner).await {
                Ok(repositories) => watched.record([PickChange::Owned {
                    owner,
                    repositories,
                }]),
                Err(error) => {
                    tracing::debug!(%owner, %error, "gh listed no repositories");
                    failed.owners.insert(owner);
                }
            }
        }
        watched.wait_picker(&seen).await;
    }
}

fn pending(mut now: Asked, held: &tsumugi_protocol::PickWork) -> Asked {
    now.accounts &= held.accounts.is_none();
    now.owners.retain(|owner| !held.owned.contains_key(owner));
    now
}

/// What every window's picker asks of GitHub.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    picking: bool,
    accounts: bool,
    owners: BTreeSet<String>,
}

fn asked<'a>(sights: impl Iterator<Item = &'a Sight>) -> Asked {
    let mut asked = Asked::default();
    for pick in sights.filter_map(|s| s.pick.as_ref()) {
        asked.picking = true;
        asked.accounts |= pick.accounts;
        asked.owners.extend(pick.owners.iter().cloned());
    }
    asked
}

#[cfg(test)]
mod tests {
    use tsumugi_protocol::PickSight;

    use super::*;

    #[test]
    fn what_every_picker_asks_of_github_is_asked_once() {
        let picking = |owners: &[&str], accounts: bool| Sight {
            pick: Some(PickSight {
                owners: owners.iter().map(|o| o.to_string()).collect(),
                accounts,
                ..PickSight::default()
            }),
            ..Sight::default()
        };
        let first = picking(&["a"], true);
        let mut held = tsumugi_protocol::PickWork::default();
        let initial = pending(asked(std::iter::once(&first)), &held);
        assert!(initial.accounts && initial.owners.len() == 1);
        held.accounts = Some(vec!["a".into()]);
        held.owned.insert("a".into(), vec![]);
        let both = [first.clone(), first];
        let more = pending(asked(both.iter()), &held);
        assert!(!more.accounts && more.owners.is_empty());
        let sights = [
            picking(&["a"], false),
            picking(&["a", "b"], true),
            Sight::default(),
        ];
        assert_eq!(
            asked(sights.iter()),
            Asked {
                picking: true,
                accounts: true,
                owners: ["a".to_string(), "b".to_string()].into(),
            }
        );
        assert_eq!(asked([Sight::default()].iter()), Asked::default());
    }
}
