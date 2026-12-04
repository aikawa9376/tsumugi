//! The Android app's core: everything below its interface, from pairing and
//! the pinned connection to the work protocol, which its Kotlin reaches
//! through the bindings uniffi generates.

mod agent_login;
mod ffi;
pub mod issues;
pub mod link;
pub mod machines;
pub mod pairing;
pub mod reply;
pub mod sessions;
pub mod usage;

pub use agent_login::*;
pub use ffi::*;

uniffi::setup_scaffolding!();
