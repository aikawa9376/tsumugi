//! Provider-reported facts about one conversation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// All input tokens, including cache reads and writes.
    pub input: u64,
    pub output: u64,
    /// Cache reads, already included in input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<u64>,
    /// Cache writes, already included in input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<u64>,
}

impl Tokens {
    pub fn reported(
        input: Option<u64>,
        output: Option<u64>,
        cached: Option<u64>,
        cache_write: Option<u64>,
    ) -> Option<Self> {
        (input.is_some() || output.is_some() || cached.is_some() || cache_write.is_some()).then(
            || Self {
                input: input.unwrap_or_default(),
                output: output.unwrap_or_default(),
                cached,
                cache_write,
            },
        )
    }

    pub fn from_fresh_input(
        input: Option<u64>,
        output: Option<u64>,
        cached: Option<u64>,
        cache_write: Option<u64>,
    ) -> Option<Self> {
        let mut tokens = Self::reported(input, output, cached, cache_write)?;
        tokens.input = tokens
            .input
            .saturating_add(cached.unwrap_or_default())
            .saturating_add(cache_write.unwrap_or_default());
        Some(tokens)
    }

    pub fn accumulate(&mut self, other: Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        let sum = |left: Option<u64>, right: Option<u64>| match (left, right) {
            (Some(left), Some(right)) => Some(left.saturating_add(right)),
            _ => left.or(right),
        };
        self.cached = sum(self.cached, other.cached);
        self.cache_write = sum(self.cache_write, other.cache_write);
    }

    pub fn total(self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationStats {
    pub tokens: Option<Tokens>,
    pub model: Option<String>,
    /// The latest effort reported for this model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// After a switch the launch effort no longer describes the current model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub model_changed: bool,
    /// The model that recorded the tokens, when the transcript attributes
    /// them to one model. None when an older reader did not track this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_pricing: Option<TokenPricing>,
    pub last_user_ms: Option<u64>,
    pub user_turns: u64,
    pub tool_calls: u64,
    /// Current context tokens and the reported context window.
    pub context: Option<(u64, u64)>,
    /// Latest single call’s input, including cache reads and writes, without a reported window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_used: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenPricing {
    Model(String),
    Unattributed,
}

impl ConversationStats {
    /// A partial record can omit effort, but it cannot carry it across a model change.
    pub fn note_model(&mut self, model: &str, effort: Option<&str>) {
        if self.model.as_deref() != Some(model) {
            self.model_changed |= self.model.is_some();
            self.model = Some(model.into());
            self.effort = None;
        }
        if let Some(level) = effort.map(str::trim).filter(|s| !s.is_empty()) {
            self.effort = Some(level.into());
        }
    }

    pub fn estimated_cost(&self) -> Option<f64> {
        let model = match self.token_pricing.as_ref() {
            Some(TokenPricing::Model(model)) => model,
            Some(TokenPricing::Unattributed) => return None,
            None => self.model.as_ref()?,
        };
        crate::cost::estimate(model, self.tokens?)
    }

    /// Attribute recorded tokens to the model reported when they were spent.
    pub fn note_token_model(&mut self) {
        match (&self.token_pricing, &self.model) {
            (None, Some(model)) => self.token_pricing = Some(TokenPricing::Model(model.clone())),
            (Some(TokenPricing::Model(previous)), Some(model)) if previous == model => {}
            _ => self.token_pricing = Some(TokenPricing::Unattributed),
        }
    }

    pub fn accumulate_tokens(&mut self, tokens: Tokens) {
        self.note_token_model();
        self.tokens
            .get_or_insert_with(Tokens::default)
            .accumulate(tokens);
    }
}

/// The recorded portions of a task's consumption and counts of what is missing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskUsage {
    pub tokens: Option<Tokens>,
    pub estimated_cost: Option<f64>,
    pub without_tokens: u64,
    pub unpriced: u64,
}

impl TaskUsage {
    pub fn count_session(&mut self, stats: &ConversationStats) {
        let Some(tokens) = stats.tokens else {
            self.without_tokens += 1;
            return;
        };
        self.tokens
            .get_or_insert_with(Tokens::default)
            .accumulate(tokens);
        if let Some(cost) = stats.estimated_cost() {
            *self.estimated_cost.get_or_insert(0.0) += cost;
        } else {
            self.unpriced += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn latest_context_is_optional_on_the_wire() {
        let mut stats = super::ConversationStats::default();
        let old = serde_json::to_value(&stats).unwrap();
        assert!(old.get("context_used").is_none());
        assert_eq!(
            serde_json::from_value::<super::ConversationStats>(old).unwrap(),
            stats
        );
        stats.context_used = Some(42);
        assert_eq!(serde_json::to_value(stats).unwrap()["context_used"], 42);
    }
    use super::*;

    #[test]
    fn old_conversations_have_no_effort_and_new_ones_round_trip() {
        let json = serde_json::to_value(ConversationStats::default()).unwrap();
        assert!(json.get("effort").is_none());
        let mut stats: ConversationStats = serde_json::from_value(json).unwrap();
        assert_eq!(stats.effort, None);
        stats.effort = Some("high".into());
        assert_eq!(
            serde_json::from_value::<ConversationStats>(serde_json::to_value(&stats).unwrap())
                .unwrap(),
            stats
        );
    }

    #[test]
    fn changing_models_leaves_usage_visible_without_misattributing_the_cost() {
        let mut stats = ConversationStats {
            model: Some("claude-opus-4-7".into()),
            ..Default::default()
        };
        let used = Tokens {
            input: 1_000_000,
            ..Default::default()
        };
        stats.accumulate_tokens(used);
        stats.model = Some("unpriced".into());
        assert_eq!(stats.estimated_cost(), Some(5.0));
        stats.accumulate_tokens(used);
        assert_eq!(stats.tokens.unwrap().input, 2_000_000);
        assert_eq!(stats.estimated_cost(), None);
    }

    #[test]
    fn task_usage_counts_unpriced_and_unrecorded_sessions_separately() {
        let mut task = TaskUsage::default();
        task.count_session(&ConversationStats::default());
        task.count_session(&ConversationStats {
            model: Some("unknown".into()),
            tokens: Some(Tokens {
                input: 10,
                output: 20,
                ..Tokens::default()
            }),
            ..ConversationStats::default()
        });
        assert_eq!(task.without_tokens, 1);
        assert_eq!(task.unpriced, 1);
        assert_eq!(task.estimated_cost, None);
        assert_eq!(task.tokens.unwrap().total(), 30);

        task.count_session(&ConversationStats {
            model: Some("claude-opus-4-7".into()),
            tokens: Some(Tokens {
                input: 1_000_000,
                cache_write: Some(0),
                ..Tokens::default()
            }),
            ..ConversationStats::default()
        });
        assert_eq!(task.estimated_cost, Some(5.0));
        let tokens = task.tokens.unwrap();
        assert_eq!(tokens.total(), 1_000_030);
        assert_eq!(tokens.cached, None);
        assert_eq!(tokens.cache_write, Some(0));
    }

    #[test]
    fn task_usage_has_no_token_or_cost_figures_when_no_session_reported_tokens() {
        let mut task = TaskUsage::default();
        task.count_session(&ConversationStats {
            model: Some("claude-opus-4-7".into()),
            ..Default::default()
        });
        assert_eq!(task.tokens, None);
        assert_eq!(task.estimated_cost, None);
        assert_eq!(task.without_tokens, 1);
        assert_eq!(task.unpriced, 0);
    }
}
