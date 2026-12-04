//! Profile login values that the Android app receives over UniFFI.

use tsumugi_model::profile::LoginStanding;
use tsumugi_protocol::{PhoneLoginAsk, PhoneLoginProfile, PhoneLoginProgress};

#[derive(uniffi::Record)]
pub struct AgentLoginProfile {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub logged_out: bool,
}

impl From<PhoneLoginProfile> for AgentLoginProfile {
    fn from(profile: PhoneLoginProfile) -> Self {
        Self {
            id: profile.id.to_string(),
            name: profile.name,
            agent: profile.agent.label().into(),
            logged_out: profile.standing == LoginStanding::LoggedOut,
        }
    }
}

#[derive(uniffi::Enum)]
pub enum AgentLoginAction {
    Start { profile: String },
    Read,
    Submit { code: String },
    Cancel,
}

impl AgentLoginAction {
    pub(crate) fn request(self, attempt: String) -> Result<PhoneLoginAsk, &'static str> {
        let attempt = attempt.into();
        Ok(match self {
            Self::Start { profile } => PhoneLoginAsk::Start {
                profile: profile.parse().map_err(|_| "Invalid profile")?,
                attempt,
            },
            Self::Read => PhoneLoginAsk::Read { attempt },
            Self::Submit { code } => PhoneLoginAsk::Submit {
                attempt,
                code: code.into(),
            },
            Self::Cancel => PhoneLoginAsk::Cancel { attempt },
        })
    }
}

#[derive(uniffi::Enum)]
pub enum AgentLoginProgress {
    Preparing,
    PasteCode { url: String },
    DeviceCode { url: String, code: String },
    Verifying,
    Cancelling,
    Succeeded,
    Failed { why: String },
    Cancelled,
    TimedOut,
    Expired,
    Refused { why: String },
}

impl From<PhoneLoginProgress> for AgentLoginProgress {
    fn from(progress: PhoneLoginProgress) -> Self {
        match progress {
            PhoneLoginProgress::Preparing => Self::Preparing,
            PhoneLoginProgress::PasteCode { url } => Self::PasteCode {
                url: url.into_inner(),
            },
            PhoneLoginProgress::DeviceCode { url, code } => Self::DeviceCode {
                url: url.into_inner(),
                code: code.into_inner(),
            },
            PhoneLoginProgress::Verifying => Self::Verifying,
            PhoneLoginProgress::Cancelling => Self::Cancelling,
            PhoneLoginProgress::Succeeded => Self::Succeeded,
            PhoneLoginProgress::Failed { why } => Self::Failed { why },
            PhoneLoginProgress::Cancelled => Self::Cancelled,
            PhoneLoginProgress::TimedOut => Self::TimedOut,
            PhoneLoginProgress::Expired => Self::Expired,
        }
    }
}
