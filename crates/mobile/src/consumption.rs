//! Recorded conversation consumption for the phone's details.

use tsumugi_model::{ConversationStats, TaskUsage, Tokens};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TokenCounts {
    pub input: u64,
    pub output: u64,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
}

impl From<Tokens> for TokenCounts {
    fn from(tokens: Tokens) -> Self {
        Self {
            input: tokens.input,
            output: tokens.output,
            cache_read: tokens.cached,
            cache_write: tokens.cache_write,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Consumption {
    pub context: Option<String>,
    pub tokens: Option<TokenCounts>,
    pub estimated_cost: Option<String>,
    pub without_tokens: u64,
    pub unpriced: u64,
}

impl Consumption {
    pub(crate) fn conversation(stats: &ConversationStats) -> Option<Self> {
        let context = tsumugi_core::details::context_gauge(stats)
            .map(|gauge| gauge.note)
            .or_else(|| tsumugi_core::details::windowless_context(stats));
        if context.is_none() && stats.tokens.is_none() {
            return None;
        }
        Some(Self {
            context,
            tokens: stats.tokens.map(Into::into),
            estimated_cost: stats.estimated_cost().map(tsumugi_model::cost::show),
            without_tokens: 0,
            unpriced: 0,
        })
    }

    pub(crate) fn task(usage: &TaskUsage) -> Self {
        Self {
            context: None,
            tokens: usage.tokens.map(Into::into),
            estimated_cost: usage.estimated_cost.map(tsumugi_model::cost::show),
            without_tokens: usage.without_tokens,
            unpriced: usage.unpriced,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_context_needs_no_totals_and_prefers_a_reported_window() {
        let mut stats = ConversationStats {
            context_used: Some(98_500),
            ..Default::default()
        };
        let context = |stats: &ConversationStats| Consumption::conversation(stats).unwrap().context;
        assert_eq!(context(&stats).as_deref(), Some("98.5k tokens"));
        stats.context = Some((500, 2000));
        assert_eq!(
            context(&stats).as_deref(),
            Some("25% used · 500 / 2k tokens")
        );
    }
}
