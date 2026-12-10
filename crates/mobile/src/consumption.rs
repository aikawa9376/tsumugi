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
    pub tokens: Option<TokenCounts>,
    pub estimated_cost: Option<String>,
    pub without_tokens: u64,
    pub unpriced: u64,
}

impl Consumption {
    pub(crate) fn conversation(stats: &ConversationStats) -> Option<Self> {
        Some(Self {
            tokens: Some(stats.tokens?.into()),
            estimated_cost: stats.estimated_cost().map(tsumugi_model::cost::show),
            without_tokens: 0,
            unpriced: 0,
        })
    }

    pub(crate) fn task(usage: &TaskUsage) -> Self {
        Self {
            tokens: usage.tokens.map(Into::into),
            estimated_cost: usage.estimated_cost.map(tsumugi_model::cost::show),
            without_tokens: usage.without_tokens,
            unpriced: usage.unpriced,
        }
    }
}
