//! A string that is sent and never shown.

use serde::{Deserialize, Serialize};

/// A secret on the wire: it serializes as the plain string, but debug output
/// says only that it is one, so that an ask carrying it can be logged. It has
/// no `Display`, so it cannot be formatted into a message by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The secret itself, for whoever must use it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<secret>")
    }
}
