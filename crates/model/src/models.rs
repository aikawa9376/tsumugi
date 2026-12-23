//! The models each profile's provider says it accepts, and whether a model
//! chosen for a managed session is one of them.

use serde::{Deserialize, Serialize};

use crate::Agent;
use std::path::PathBuf;

use crate::profile::ProfileId;

/// One model a provider lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ProviderModel {
    /// What the provider takes as its model option.
    pub id: String,
    /// The full model `id` stands for, when the provider names one apart from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The reasoning efforts this model takes, as its agent names them; empty
    /// when it takes none. A list from an older host leaves it empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// The effort the model runs at when none is chosen, when the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
}

/// The efforts an agent takes for a model its provider has not described:
/// what its own command line accepts. Empty for an agent with no effort
/// option of its own.
pub fn agent_efforts(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &["low", "medium", "high", "xhigh", "max"],
        Agent::Codex => &["low", "medium", "high", "xhigh"],
        Agent::Pi => &["off", "minimal", "low", "medium", "high", "xhigh", "max"],
        Agent::Antigravity => &["none", "low", "medium", "high", "xhigh", "max"],
        Agent::OpenCode | Agent::Cursor | Agent::Generic => &[],
    }
}

/// Model ID endings that fix the effort even before the catalog arrives.
pub fn effort_suffixes(agent: Agent) -> &'static [String] {
    static AGY: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        agent_efforts(Agent::Antigravity)
            .iter()
            .map(|e| format!("-{e}"))
            .collect()
    });
    if agent == Agent::Antigravity {
        &AGY
    } else {
        &[]
    }
}

/// Whether the model ID already selects the effort, overriding any saved choice.
pub fn model_fixes_effort(agent: Agent, model: &str) -> bool {
    fixed_effort(agent, model).is_some()
}

/// The effort selected by the model ID itself.
pub fn fixed_effort(agent: Agent, model: &str) -> Option<&'static str> {
    effort_suffixes(agent)
        .iter()
        .find(|suffix| model.trim().ends_with(*suffix))
        .and_then(|s| s.strip_prefix('-'))
}

/// The efforts a session of `profile` can be given for `model`; `model` empty
/// is the profile's own choice. A model its provider listed answers for
/// itself, with none meaning it takes no effort; a profile with no list, or a
/// model outside it, takes what its agent accepts.
pub fn efforts_for(models: &[ProfileModels], profile: &ProfileId, model: &str) -> Vec<String> {
    let Some(entry) = models.iter().find(|p| &p.profile == profile) else {
        return Vec::new();
    };
    if model_fixes_effort(entry.agent, model) {
        return Vec::new();
    }
    let listed = entry
        .models
        .as_deref()
        .and_then(|list| find_model(list, model));
    match listed {
        Some(found) => found.efforts.clone(),
        None => agent_efforts(entry.agent)
            .iter()
            .map(|e| e.to_string())
            .collect(),
    }
}

/// The model of `list` a session asked to run as `model` runs as: a bracketed
/// suffix, as in `opus[1m]`, selects a variant of the model before it, and no
/// model is the one the provider lists as `default`.
fn find_model<'a>(list: &'a [ProviderModel], model: &str) -> Option<&'a ProviderModel> {
    let model = model.trim();
    let base = match model.strip_suffix(']').and_then(|m| m.rsplit_once('[')) {
        Some((base, _)) if !base.is_empty() => base,
        _ => model,
    };
    let wanted = if base.is_empty() { "default" } else { base };
    list.iter()
        .find(|m| m.id == wanted || m.resolved.as_deref() == Some(wanted))
}

/// Whether `effort` is one a session of `profile` takes for `model`; no
/// effort, the agent's own choice, always is.
pub fn effort_fits(
    models: &[ProfileModels],
    profile: &ProfileId,
    model: &str,
    effort: &str,
) -> bool {
    let effort = effort.trim();
    effort.is_empty()
        || efforts_for(models, profile, model)
            .iter()
            .any(|e| e == effort)
}

/// Whether the provider listed `model` for `profile` without `effort`. A model
/// it has not described yet refuses nothing.
pub fn effort_refused(
    models: &[ProfileModels],
    profile: &ProfileId,
    model: &str,
    effort: &str,
) -> bool {
    models
        .iter()
        .find(|p| &p.profile == profile)
        .and_then(|entry| find_model(entry.models.as_deref()?, model))
        .is_some_and(|found| !found.efforts.iter().any(|e| e == effort.trim()))
}

/// One profile's entry in [`ModelCatalog::view`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ProfileModels {
    pub profile: ProfileId,
    pub agent: Agent,
    /// The folder of its own its login is kept in, whose login the list is
    /// of; none for its agent's own environment.
    pub home: Option<PathBuf>,
    /// Whether a task that names neither a profile nor an agent starts from it.
    pub default: bool,
    /// `None` until the provider has answered.
    pub models: Option<Vec<ProviderModel>>,
}

impl ProfileModels {
    /// Check the model against the provider's answer, when it has one.
    pub fn check(&self, model: &str) -> Result<(), String> {
        check_model(&self.profile, Some(model), self.models.as_deref())
    }
}

/// A profile as the catalog asks of it: what it is, and what its provider
/// is asked through, which, when it changes, makes the list asked before
/// another's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub profile: ProfileId,
    pub agent: Agent,
    pub home: Option<PathBuf>,
    /// Everything that decides what the provider answers: the login's
    /// state directory and how the program is started.
    pub through: String,
}

/// One profile's place in the catalog: what it was last configured as, the
/// generation that configuration is, and the list its provider gave for it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    asked: Asked,
    generation: u64,
    models: Option<Vec<ProviderModel>>,
}

/// The last list each profile's provider gave, and the profile a task that
/// names none starts from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelCatalog {
    default: Option<ProfileId>,
    entries: Vec<Entry>,
    /// The last generation given out, so no two configurations share one.
    generations: u64,
}

impl ModelCatalog {
    /// Takes in the profiles the settings hold now, `default` being the one a
    /// task that names none starts from. A profile asked through anything
    /// other than before is a new generation with no list yet; the others
    /// keep theirs; one no longer held is forgotten. Returns whether the
    /// configuration changed.
    pub fn configure(&mut self, profiles: Vec<Asked>, default: ProfileId) -> bool {
        if self.default.as_ref() == Some(&default)
            && self.entries.iter().map(|e| &e.asked).eq(profiles.iter())
        {
            return false;
        }
        let mut entries = Vec::with_capacity(profiles.len());
        for asked in profiles {
            let kept = self
                .entries
                .iter()
                .position(|e| e.asked == asked)
                .map(|at| self.entries.swap_remove(at));
            entries.push(match kept {
                Some(entry) => entry,
                None => {
                    self.generations += 1;
                    Entry {
                        asked,
                        generation: self.generations,
                        models: None,
                    }
                }
            });
        }
        self.entries = entries;
        self.default = Some(default);
        true
    }

    /// Each profile to ask, with the generation its answer is to be learned
    /// as.
    pub fn to_ask(&self) -> Vec<(Asked, u64)> {
        self.entries
            .iter()
            .map(|e| (e.asked.clone(), e.generation))
            .collect()
    }

    /// Replace the list of the profile asked as `generation`. An answer for
    /// a generation since replaced came from an earlier configuration and
    /// is dropped; an empty answer tells nothing about what the provider
    /// accepts, so it leaves the list there was.
    pub fn learn(&mut self, generation: u64, models: Vec<ProviderModel>) {
        if models.is_empty() {
            return;
        }
        if let Some(entry) = self.entries.iter_mut().find(|e| e.generation == generation) {
            entry.models = Some(models);
        }
    }

    pub fn view(&self) -> Vec<ProfileModels> {
        self.entries
            .iter()
            .map(|e| ProfileModels {
                profile: e.asked.profile.clone(),
                agent: e.asked.agent,
                home: e.asked.home.clone(),
                default: self.default.as_ref() == Some(&e.asked.profile),
                models: e.models.clone(),
            })
            .collect()
    }

    /// Whether `effort`, chosen for a session of `profile` running `model`, is
    /// one the provider says that model takes. What the provider has not
    /// said, a profile it has not answered for or a model it does not list,
    /// is not refused.
    pub fn check_effort(
        &self,
        profile: &ProfileId,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<(), String> {
        let Some(effort) = effort.map(str::trim).filter(|e| !e.is_empty()) else {
            return Ok(());
        };
        let Some(entry) = self.entries.iter().find(|e| &e.asked.profile == profile) else {
            return Ok(());
        };
        let Some(listed) = entry
            .models
            .as_deref()
            .and_then(|list| find_model(list, model.unwrap_or_default()))
        else {
            return Ok(());
        };
        // A saved bot or tier can still carry an effort the launcher ignores.
        if model_fixes_effort(entry.asked.agent, &listed.id) {
            return Ok(());
        }
        if listed.efforts.iter().any(|e| e == effort) {
            return Ok(());
        }
        let takes = match listed.efforts.as_slice() {
            [] => "it takes no effort".to_string(),
            some => format!("choose one of: {}", some.join(", ")),
        };
        Err(format!(
            "profile `{profile}` does not list the effort `{effort}` for the model `{}`; {takes}",
            listed.id
        ))
    }

    /// Whether `model`, chosen for a session of `profile`, is one its
    /// provider lists. A bracketed suffix, as in `opus[1m]`, selects a
    /// variant of the listed model before it.
    pub fn check(&self, profile: &ProfileId, model: Option<&str>) -> Result<(), String> {
        let entry = self.entries.iter().find(|e| &e.asked.profile == profile);
        check_model(profile, model, entry.and_then(|e| e.models.as_deref()))
    }
}

fn check_model(
    profile: &ProfileId,
    model: Option<&str>,
    list: Option<&[ProviderModel]>,
) -> Result<(), String> {
    let (Some(model), Some(list)) = (model, list) else {
        return Ok(());
    };
    let model = model.trim();
    let base = match model.strip_suffix(']').and_then(|m| m.rsplit_once('[')) {
        Some((base, _)) if !base.is_empty() => base,
        _ => model,
    };
    if list
        .iter()
        .any(|m| m.id == base || m.resolved.as_deref() == Some(base))
    {
        return Ok(());
    }
    let listed = list
        .iter()
        .map(|m| m.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "profile `{profile}` does not list the model `{model}`; choose one of: {listed}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, resolved: Option<&str>) -> ProviderModel {
        ProviderModel {
            id: id.into(),
            resolved: resolved.map(Into::into),
            name: id.into(),
            ..ProviderModel::default()
        }
    }

    fn effortful(id: &str, efforts: &[&str]) -> ProviderModel {
        ProviderModel {
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            ..model(id, None)
        }
    }

    fn id(text: &str) -> ProfileId {
        text.parse().unwrap()
    }

    fn asked(profile: &str, agent: Agent, home: Option<&str>, through: &str) -> Asked {
        Asked {
            profile: id(profile),
            agent,
            home: home.map(PathBuf::from),
            through: through.into(),
        }
    }

    /// The generation `profile` is asked as now.
    fn generation(catalog: &ModelCatalog, profile: &str) -> u64 {
        catalog
            .to_ask()
            .into_iter()
            .find(|(a, _)| a.profile == id(profile))
            .unwrap()
            .1
    }

    fn profiles() -> Vec<Asked> {
        vec![
            asked("claude", Agent::Claude, None, "own"),
            asked("claude-work", Agent::Claude, Some("/w"), "/w"),
            asked("codex", Agent::Codex, None, "own"),
        ]
    }

    fn catalog() -> ModelCatalog {
        let mut catalog = ModelCatalog::default();
        catalog.configure(profiles(), id("claude"));
        let claude = generation(&catalog, "claude");
        catalog.learn(
            claude,
            vec![
                model("opus", Some("claude-opus-5-5")),
                model("claude-sonnet-4-6", None),
            ],
        );
        let codex = generation(&catalog, "codex");
        catalog.learn(codex, vec![model("gpt-6-sol", None)]);
        catalog
    }

    #[test]
    fn a_listed_model_its_resolved_name_or_no_model_at_all_is_accepted() {
        let catalog = catalog();
        assert_eq!(catalog.check(&id("claude"), Some("opus")), Ok(()));
        assert_eq!(
            catalog.check(&id("claude"), Some("claude-opus-5-5")),
            Ok(())
        );
        assert_eq!(catalog.check(&id("claude"), None), Ok(()));
    }

    #[test]
    fn a_model_outside_the_list_is_refused_naming_the_listed_ones() {
        let error = catalog().check(&id("claude"), Some("opsu")).unwrap_err();
        assert!(error.contains("profile `claude`"), "{error}");
        assert!(error.contains("`opsu`"), "{error}");
        assert!(error.contains("opus, claude-sonnet-4-6"), "{error}");
    }

    #[test]
    fn each_profile_is_checked_against_its_own_list() {
        let catalog = catalog();
        assert!(catalog.check(&id("codex"), Some("opus")).is_err());
        assert_eq!(catalog.check(&id("codex"), Some("gpt-6-sol")), Ok(()));
    }

    #[test]
    fn two_profiles_of_one_agent_keep_lists_of_their_own() {
        let mut catalog = catalog();
        let work = generation(&catalog, "claude-work");
        catalog.learn(work, vec![model("haiku", None)]);
        assert_eq!(catalog.check(&id("claude-work"), Some("haiku")), Ok(()));
        assert!(catalog.check(&id("claude-work"), Some("opus")).is_err());
        assert!(catalog.check(&id("claude"), Some("haiku")).is_err());
    }

    #[test]
    fn an_answer_for_a_profile_configured_since_is_dropped() {
        let mut catalog = catalog();
        let before = generation(&catalog, "claude-work");
        let mut moved = profiles();
        moved[1].through = "/elsewhere".into();
        catalog.configure(moved, id("claude"));
        catalog.learn(before, vec![model("stale", None)]);
        let view = catalog.view();
        assert_eq!(
            view[1].models, None,
            "a late answer of the old configuration"
        );
        let now = generation(&catalog, "claude-work");
        assert_ne!(now, before);
        catalog.learn(now, vec![model("fresh", None)]);
        assert_eq!(catalog.check(&id("claude-work"), Some("fresh")), Ok(()));
    }

    #[test]
    fn changing_one_profile_leaves_the_others_lists_alone() {
        let mut catalog = catalog();
        let mut changed = profiles();
        changed[1].through = "/elsewhere".into();
        catalog.configure(changed, id("claude"));
        assert!(catalog.check(&id("claude"), Some("opsu")).is_err());
        assert_eq!(catalog.check(&id("codex"), Some("gpt-6-sol")), Ok(()));
        // A profile no longer held is forgotten, and comes back with no list.
        catalog.configure(profiles()[..1].to_vec(), id("claude"));
        catalog.configure(profiles(), id("claude"));
        assert_eq!(catalog.view()[2].models, None);
    }

    #[test]
    fn a_profile_whose_provider_has_not_answered_is_not_checked() {
        let mut catalog = ModelCatalog::default();
        assert_eq!(catalog.check(&id("claude"), Some("anything")), Ok(()));
        catalog.configure(profiles(), id("claude"));
        let claude = generation(&catalog, "claude");
        catalog.learn(claude, Vec::new());
        assert_eq!(catalog.check(&id("claude"), Some("anything")), Ok(()));
    }

    #[test]
    fn an_empty_answer_keeps_the_list_there_was() {
        let mut catalog = catalog();
        let claude = generation(&catalog, "claude");
        catalog.learn(claude, Vec::new());
        assert!(catalog.check(&id("claude"), Some("opsu")).is_err());
    }

    #[test]
    fn a_bracketed_variant_of_a_listed_model_is_accepted() {
        let catalog = catalog();
        assert_eq!(catalog.check(&id("claude"), Some("opus[1m]")), Ok(()));
        assert_eq!(
            catalog.check(&id("claude"), Some("claude-sonnet-4-6[1m]")),
            Ok(())
        );
        assert!(catalog.check(&id("claude"), Some("opsu[1m]")).is_err());
        assert!(catalog.check(&id("claude"), Some("[1m]")).is_err());
    }

    #[test]
    fn surrounding_whitespace_is_not_part_of_the_model() {
        assert_eq!(catalog().check(&id("claude"), Some(" opus ")), Ok(()));
    }

    #[test]
    fn the_view_shows_every_profile_with_its_login_list_and_the_default() {
        let mut catalog = catalog();
        catalog.configure(profiles(), id("codex"));
        let view = catalog.view();
        let shown: Vec<(&str, Option<&std::path::Path>, bool, bool)> = view
            .iter()
            .map(|p| {
                (
                    p.profile.as_str(),
                    p.home.as_deref(),
                    p.default,
                    p.models.is_some(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("claude", None, false, true),
                (
                    "claude-work",
                    Some(std::path::Path::new("/w")),
                    false,
                    false
                ),
                ("codex", None, true, true),
            ]
        );
    }

    #[test]
    fn a_list_without_efforts_reads_and_writes_as_before() {
        let old = r#"{"id":"opus","name":"opus"}"#;
        let read: ProviderModel = serde_json::from_str(old).unwrap();
        assert_eq!(read, model("opus", None));
        assert_eq!(serde_json::to_string(&read).unwrap(), old);
        let with = ProviderModel {
            default_effort: Some("high".into()),
            ..effortful("opus", &["low", "high"])
        };
        let back: ProviderModel =
            serde_json::from_str(&serde_json::to_string(&with).unwrap()).unwrap();
        assert_eq!(back, with);
    }

    fn view() -> Vec<ProfileModels> {
        let mut catalog = ModelCatalog::default();
        catalog.configure(profiles(), id("claude"));
        let claude = generation(&catalog, "claude");
        catalog.learn(
            claude,
            vec![
                effortful("default", &["low", "high"]),
                effortful("opus", &["low", "medium", "high", "max"]),
                model("haiku", Some("claude-haiku-4-5")),
            ],
        );
        catalog.view()
    }

    #[test]
    fn efforts_are_the_listed_models_own_and_the_agents_when_unlisted() {
        let view = view();
        let of = |profile: &str, model: &str| efforts_for(&view, &id(profile), model);
        assert_eq!(of("claude", "opus"), ["low", "medium", "high", "max"]);
        assert_eq!(of("claude", "opus[1m]"), ["low", "medium", "high", "max"]);
        // The profile's own choice is the model listed as `default`.
        assert_eq!(of("claude", ""), ["low", "high"]);
        // A listed model that takes none, and an unknown profile.
        assert!(of("claude", "claude-haiku-4-5").is_empty());
        assert!(of("nobody", "opus").is_empty());
        // A profile whose provider has not answered, or a model outside the
        // list, takes what its agent accepts.
        assert_eq!(of("codex", "gpt-6-sol"), ["low", "medium", "high", "xhigh"]);
        assert_eq!(of("claude", "unlisted").len(), 5);
        assert!(of("claude-work", "x").len() == 5);
    }

    #[test]
    fn a_saved_effort_cannot_block_an_antigravity_model_with_its_own_effort() {
        let mut catalog = ModelCatalog::default();
        catalog.configure(
            vec![asked("agy", Agent::Antigravity, None, "own")],
            id("agy"),
        );
        let model = "gemini-4-neon-high";
        let generation = generation(&catalog, "agy");
        assert!(efforts_for(&catalog.view(), &id("agy"), model).is_empty());
        catalog.learn(generation, vec![effortful(model, &[])]);
        assert_eq!(
            catalog.check_effort(&id("agy"), Some(model), Some("xhigh")),
            Ok(())
        );
    }

    #[test]
    fn an_effort_the_provider_says_a_model_does_not_take_is_refused_naming_the_ones_it_does() {
        let mut catalog = ModelCatalog::default();
        catalog.configure(profiles(), id("claude"));
        let claude = generation(&catalog, "claude");
        catalog.learn(
            claude,
            vec![effortful("opus", &["low", "high"]), effortful("haiku", &[])],
        );
        let check = |model: &str, effort: &str| {
            catalog.check_effort(&id("claude"), Some(model), Some(effort))
        };
        assert_eq!(check("opus", "high"), Ok(()));
        let error = check("opus", "max").unwrap_err();
        assert!(
            error.contains("`max`") && error.contains("low, high"),
            "{error}"
        );
        assert!(
            check("haiku", "low")
                .unwrap_err()
                .contains("takes no effort")
        );
        // What the provider has not said is not refused, nor is no effort.
        assert_eq!(check("unlisted", "max"), Ok(()));
        assert_eq!(
            catalog.check_effort(&id("codex"), None, Some("max")),
            Ok(())
        );
        assert_eq!(
            catalog.check_effort(&id("claude"), Some("haiku"), None),
            Ok(())
        );
    }

    #[test]
    fn an_effort_fits_when_empty_or_among_the_models_efforts() {
        let view = view();
        let fits = |model: &str, effort: &str| effort_fits(&view, &id("claude"), model, effort);
        assert!(fits("opus", ""));
        assert!(fits("opus", " max "));
        assert!(!fits("opus", "xhigh"));
        assert!(!fits("haiku", "low"));
    }
}
