//! The Android app's core: everything below its interface, from pairing and
//! the pinned connection to the work protocol, which its Kotlin reaches
//! through the bindings uniffi generates.

mod agent_login;
mod bots;
mod catch_up;
mod connector_login;
pub mod consumption;
pub mod conversation;
mod ffi;
pub mod highlight;
pub mod issues;
pub mod link;
pub mod machines;
pub mod markdown;
pub mod pairing;
mod pull_comments;
pub mod readiness;
pub mod reply;
mod review;
pub mod rollup;
pub mod sessions;
mod settings;
pub mod tone;
pub mod usage;

pub use agent_login::*;
pub use bots::*;
pub use connector_login::*;
pub use ffi::*;
pub use readiness::*;
pub use settings::*;

uniffi::setup_scaffolding!();
