//! How much of the account's usage limits is used.

use serde::{Deserialize, Serialize};

/// The span a limit counts usage over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Window {
    /// The current session, the few hours since usage began.
    Session,
    /// The week, every model together.
    Week,
    /// The week, for the one model or surface named.
    WeekOf(String),
    /// A limit this release of tsumugi does not know, by Claude Code's name
    /// for its kind.
    Other(String),
}

/// How near Claude Code says a limit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Normal,
    Warning,
    Critical,
}

/// One limit and how much of it is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub window: Window,
    /// Used, from 0 to 100; above 100 once the limit is passed.
    pub percent: f64,
    /// When the window starts again, in milliseconds since the Unix epoch.
    pub resets_ms: Option<u64>,
    pub severity: Severity,
}

/// What becomes of a start whose account has too little usage left.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum GuardAction {
    /// It waits, and you are asked how it goes on.
    #[default]
    Ask,
    /// It starts from the fallback profile, and you are told.
    Fallback,
    /// It waits until the limit resets.
    Pause,
}

impl GuardAction {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Fallback, Self::Pause];

    pub fn word(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Fallback => "fallback",
            Self::Pause => "pause",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.word() == word)
    }
}

/// Which of an account's usage limits the details panel shows for a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ShownLimits {
    /// Show the limit of the current session, which resets within hours.
    pub session: bool,
    /// Show the limit of the week across every model.
    pub week: bool,
    /// Show per-model weekly limits and any other limit the agent reports.
    pub models: bool,
}

impl Default for ShownLimits {
    fn default() -> Self {
        Self::ALL
    }
}

impl ShownLimits {
    /// Every usage limit category shown.
    pub const ALL: Self = Self {
        session: true,
        week: true,
        models: true,
    };

    /// Whether every category is shown.
    pub fn is_all(&self) -> bool {
        *self == Self::ALL
    }

    /// Whether at least one category is shown.
    pub fn any(&self) -> bool {
        self.session || self.week || self.models
    }

    /// Whether a limit over `window` belongs to a category that is shown.
    pub fn includes(&self, window: &Window) -> bool {
        match window {
            Window::Session => self.session,
            Window::Week => self.week,
            Window::WeekOf(_) | Window::Other(_) => self.models,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_usage_limit_categories_are_shown_by_default() {
        let shown = ShownLimits::default();
        assert_eq!(shown, ShownLimits::ALL);
        assert!(shown.session && shown.week && shown.models);
        assert!(shown.is_all());
        assert!(shown.any());
    }

    #[test]
    fn partial_deserialization_fills_unspecified_categories_as_shown_and_refuses_unknown_fields() {
        let partial: ShownLimits = serde_json::from_str(r#"{"models": false}"#).unwrap();
        assert_eq!(
            partial,
            ShownLimits {
                session: true,
                week: true,
                models: false,
            }
        );
        assert!(!partial.is_all());
        assert!(partial.any());

        let none: ShownLimits =
            serde_json::from_str(r#"{"session": false, "week": false, "models": false}"#).unwrap();
        assert!(!none.is_all());
        assert!(!none.any());

        assert!(serde_json::from_str::<ShownLimits>(r#"{"daily": false}"#).is_err());
    }

    #[test]
    fn each_category_matches_its_own_limit_windows() {
        let session = Window::Session;
        let week = Window::Week;
        let week_of = Window::WeekOf("opus".into());
        let other = Window::Other("credits".into());

        let only_session = ShownLimits {
            session: true,
            week: false,
            models: false,
        };
        assert!(only_session.includes(&session));
        assert!(!only_session.includes(&week));
        assert!(!only_session.includes(&week_of));
        assert!(!only_session.includes(&other));

        let only_week = ShownLimits {
            session: false,
            week: true,
            models: false,
        };
        assert!(!only_week.includes(&session));
        assert!(only_week.includes(&week));
        assert!(!only_week.includes(&week_of));
        assert!(!only_week.includes(&other));

        let only_models = ShownLimits {
            session: false,
            week: false,
            models: true,
        };
        assert!(!only_models.includes(&session));
        assert!(!only_models.includes(&week));
        assert!(only_models.includes(&week_of));
        assert!(only_models.includes(&other));
    }
}
