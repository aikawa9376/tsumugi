//! How the issue sheets word what an issue starts as.

use tsumugi_core::settings::{Settings, Tier};
use tsumugi_model::profile::ProfileId;
use tsumugi_model::{Priority, TryAs};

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
