//! How the issue sheets word what an issue starts as.

use tsumugi_core::content::Opening;
use tsumugi_core::msg::Msg;
use tsumugi_core::pull_change::stage_label;
use tsumugi_core::settings::{Settings, Tier};
use tsumugi_core::tree::linked_pull_tab;
use tsumugi_model::github::LinkedPull;
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{EnvironmentId, Priority, TryAs};
use tsumugi_protocol::WorkSnapshot;

pub fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::High => "High priority",
        Priority::Normal => "Normal priority",
        Priority::Low => "Low priority",
    }
}

/// The profile `profile` names, or the default one, by the name it has.
pub fn profile_called(
    profile: Option<&tsumugi_model::profile::ProfileId>,
    settings: &Settings,
) -> String {
    profile.map_or("default profile".to_string(), |p| settings.profile_label(p))
}

/// What a tier starts, as the confirmation says it.
pub fn tier_line(tier: Tier, settings: &Settings) -> String {
    match settings.worker_tiers.resolve(tier) {
        Ok(found) => {
            let profile = profile_called(found.profile.as_ref(), settings);
            match found.model.as_str() {
                "" => format!("{profile}, its default model"),
                model => format!("{profile}, {model}"),
            }
        }
        Err(_) => "not defined".to_string(),
    }
}

/// An attempt's profile, by the name it has, and model as the sheet says
/// them.
pub fn tried_label(tried: &TryAs, settings: &Settings) -> String {
    let profile = match &tried.profile {
        None => "default profile".to_owned(),
        Some(id) => match id.parse::<ProfileId>() {
            Ok(id) => settings.profile_label(&id),
            Err(_) => id.clone(),
        },
    };
    let named = match &tried.model {
        Some(model) => format!("{profile} · {model}"),
        None => profile,
    };
    match &tried.effort {
        Some(effort) => format!("{named} · {effort}"),
        None => named,
    }
}

/// What a press on a linked pull request opens.
pub fn open_pull(
    work: Option<&WorkSnapshot>,
    environment: &EnvironmentId,
    pull: LinkedPull,
) -> Msg {
    match linked_pull_tab(work, environment, &pull) {
        Some(thing) => Msg::Show {
            thing,
            place: None,
            how: Some(Opening::Existing),
        },
        None => Msg::OpenLink {
            environment: environment.clone(),
            url: pull.url,
            modifier: false,
        },
    }
}

pub fn pull_label(pull: &LinkedPull) -> String {
    let stage = pull.stage.map_or("unavailable", stage_label);
    let last_known = if pull.stale && pull.stage.is_some() {
        " (last known)"
    } else {
        ""
    };
    format!(
        "{}#{} · {stage}{last_known}",
        pull.key.repository, pull.key.number
    )
}

pub fn inbox_mark(work: Option<&WorkSnapshot>, repository: &str, number: u64) -> Option<String> {
    let row = work?.pull_request_inbox.iter().find(|row| {
        row.pull.key.number == number && row.pull.key.repository.eq_ignore_ascii_case(repository)
    })?;
    if !row.failed_checks.is_empty() {
        return Some(format!("CI failed · {}", row.failed_checks.join(", ")));
    }
    match (row.pending, row.draft_ready) {
        (0, false) => None,
        (0, true) => Some("Draft ready".into()),
        (1, _) => Some("1 new comment".into()),
        (count, _) => Some(format!("{count} new comments")),
    }
}
