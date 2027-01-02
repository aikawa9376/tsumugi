//! The Android app's core: everything below its interface, from pairing and
//! the pinned connection to the work protocol, which its Kotlin reaches
//! through the bindings uniffi generates.

mod agent_login;
mod bots;
mod catch_up;
mod connector_login;
mod console;
pub mod consumption;
pub mod conversation;
pub mod ended;
mod ffi;
mod held;
pub mod highlight;
pub mod issues;
pub mod lessons;
pub mod link;
pub mod machines;
mod manage;
pub mod markdown;
mod mcp_servers;
pub mod pairing;
mod project_secrets;
mod projects;
mod pull_comments;
pub mod readiness;
pub mod reply;
pub mod reports;
pub mod resources;
mod review;
mod review_resume;
pub mod rollup;
pub mod sessions;
mod settings;
mod skills;
pub mod subagents;
pub mod tone;
pub mod usage;
mod voice_input;

pub use agent_login::*;
pub use bots::*;
pub use connector_login::*;
pub use console::*;
pub use ffi::*;
pub use mcp_servers::*;
pub use readiness::*;
pub use settings::*;
pub use skills::*;
pub use voice_input::*;

uniffi::setup_scaffolding!();
