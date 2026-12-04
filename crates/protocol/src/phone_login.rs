//! Private asks made by a paired client while it guides a profile's login.

use std::fmt;

use serde::{Deserialize, Serialize};
use tsumugi_model::Agent;
use tsumugi_model::profile::{LoginStanding, ProfileId};

/// A value sent to the intended peer and hidden from diagnostic formatting.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LoginSecret(String);

impl LoginSecret {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

impl From<String> for LoginSecret {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for LoginSecret {
    fn from(value: &str) -> Self {
        value.to_owned().into()
    }
}

impl fmt::Debug for LoginSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PhoneLoginAsk {
    Profiles,
    Start {
        profile: ProfileId,
        attempt: LoginSecret,
    },
    Read {
        attempt: LoginSecret,
    },
    Submit {
        attempt: LoginSecret,
        code: LoginSecret,
    },
    Cancel {
        attempt: LoginSecret,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneLoginProfile {
    pub id: ProfileId,
    pub name: String,
    pub agent: Agent,
    pub standing: LoginStanding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum PhoneLoginProgress {
    Preparing,
    PasteCode { url: LoginSecret },
    DeviceCode { url: LoginSecret, code: LoginSecret },
    Verifying,
    Cancelling,
    Succeeded,
    Failed { why: String },
    Cancelled,
    TimedOut,
    Expired,
}

impl PhoneLoginProgress {
    pub fn finished(&self) -> bool {
        matches!(
            self,
            Self::Succeeded
                | Self::Failed { .. }
                | Self::Cancelled
                | Self::TimedOut
                | Self::Expired
        )
    }
}
