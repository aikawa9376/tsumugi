#[path = "../support/daemon.rs"]
mod daemon_fixture;

mod agent_delivery;
mod drafts;
#[cfg(target_os = "linux")]
mod executable;
mod execution;
mod gate;
mod live_state;
mod terminals;
mod worktree_setup;
