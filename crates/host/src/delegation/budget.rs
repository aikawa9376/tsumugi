//! The allowance a supervised session has until someone explicitly continues it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tsumugi_model::{ConversationStats, SessionId, Tokens};

use super::MessageId;

/// Running guarded sessions, with a reason while stopped.
pub(crate) type Statuses = HashMap<SessionId, Option<String>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Maximum conversation turns allowed before continuation. Zero disables the limit.
    pub turns: Option<u64>,
    /// Maximum reported input and output tokens. Zero disables the limit.
    pub tokens: Option<u64>,
    /// Maximum estimated cost in US dollars for priced models. Zero disables the limit.
    pub cost_usd: Option<f64>,
}

impl Limits {
    pub fn resolve(self, defaults: &tsumugi_core::settings::DelegationSettings) -> Self {
        Self {
            turns: self.turns.or(defaults.worker_max_turns).filter(|n| *n > 0),
            tokens: self
                .tokens
                .or(defaults.worker_max_tokens)
                .filter(|n| *n > 0),
            cost_usd: self
                .cost_usd
                .or(defaults.worker_max_cost_usd)
                .filter(|n| *n > 0.0),
        }
    }

    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    pub fn valid(self) -> bool {
        self.cost_usd.is_none_or(|n| n.is_finite() && n >= 0.0)
    }

    pub fn launch_note(self) -> Option<String> {
        self.cost_usd.map(|limit| format!(
            "The estimated cost limit is ${limit} USD when the agent reports tokens and the model has a known price. Otherwise the cost limit does not apply."
        ))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Budget {
    pub limits: Limits,
    pub stopped: Option<String>,
    #[serde(default)]
    pub pending_notice: bool,
    pub continuation: Option<MessageId>,
    conversation: String,
    turns: u64,
    tokens: Option<Tokens>,
    allowance: Usage,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Usage {
    turns: u64,
    tokens: u64,
    cost_usd: f64,
}

impl Budget {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn note_peer_turn(&mut self) {
        self.allowance.turns = self.allowance.turns.saturating_add(1);
    }

    pub fn permits_delivery(&self) -> bool {
        self.stopped.is_none()
            && self
                .limits
                .turns
                .is_none_or(|limit| self.allowance.turns < limit)
    }

    pub fn renew(&mut self) {
        self.stopped = None;
        self.pending_notice = false;
        self.continuation = None;
        self.allowance = Usage::default();
    }

    /// Observe one cumulative transcript. Switching conversations starts a
    /// fresh counter but keeps what the session has spent from its allowance.
    pub fn observe(
        &mut self,
        conversation: &str,
        stats: &ConversationStats,
        boundary: bool,
    ) -> Option<&str> {
        if self.conversation != conversation {
            self.conversation = conversation.to_owned();
            self.turns = 0;
            self.tokens = None;
        }
        let turns = stats.user_turns.saturating_sub(self.turns);
        self.turns = self.turns.max(stats.user_turns);
        if self.stopped.is_some() && turns != 0 {
            self.renew();
        }
        self.allowance.turns = self.allowance.turns.saturating_add(turns);
        let cost = stats.tokens.and_then(|tokens| {
            let previous = self.tokens.unwrap_or_default();
            // A watcher can have read its sample before a Stop hook read a
            // newer one. Keep the high-water counts of this conversation.
            self.tokens = Some(greater_tokens(tokens, previous));
            let added = added_tokens(tokens, previous);
            self.allowance.tokens = self.allowance.tokens.saturating_add(added.total());
            ConversationStats {
                tokens: Some(added),
                ..stats.clone()
            }
            .estimated_cost()
        });
        if let Some(cost) = cost {
            self.allowance.cost_usd += cost;
        }
        if self.stopped.is_some() {
            return None;
        }
        let measured = &self.allowance;
        let mut reached = Vec::new();
        if let Some(limit) = self
            .limits
            .turns
            .filter(|limit| boundary && measured.turns >= *limit)
        {
            reached.push(format!("{} / {limit} turns", measured.turns));
        }
        if let Some(limit) = self.limits.tokens.filter(|limit| measured.tokens >= *limit) {
            reached.push(format!("{} / {limit} tokens", measured.tokens));
        }
        if let Some(limit) = self
            .limits
            .cost_usd
            .filter(|limit| cost.is_some() && measured.cost_usd >= *limit)
        {
            reached.push(format!("${} / ${limit} estimated USD", measured.cost_usd));
        }
        if reached.is_empty() {
            return None;
        }
        if self.limits.cost_usd.is_some() && cost.is_none() {
            reached
                .push("cost limit unavailable without reported tokens and a priced model".into());
        }
        Some(
            self.stopped
                .insert(format!("Usage limit reached ({}).", reached.join(", ")))
                .as_str(),
        )
    }
}

fn greater_tokens(current: Tokens, previous: Tokens) -> Tokens {
    Tokens {
        input: current.input.max(previous.input),
        output: current.output.max(previous.output),
        cached: current.cached.max(previous.cached),
        cache_write: current.cache_write.max(previous.cache_write),
    }
}

fn added_tokens(current: Tokens, previous: Tokens) -> Tokens {
    Tokens {
        input: current.input.saturating_sub(previous.input),
        output: current.output.saturating_sub(previous.output),
        cached: current
            .cached
            .map(|count| count.saturating_sub(previous.cached.unwrap_or_default())),
        cache_write: current
            .cache_write
            .map(|count| count.saturating_sub(previous.cache_write.unwrap_or_default())),
    }
}
