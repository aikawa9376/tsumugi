//! Desktop client facilities shared by the window front ends.
pub mod alerts;
pub mod annotation;
pub mod bot_picture;
pub mod bot_sheet;
pub mod browser;
pub mod bulk_issues;
pub mod client_keys;
pub mod client_settings;
pub mod connection;
pub mod connector_callback;
pub mod console_read;
pub mod contact_sheet;
pub mod dialog;
pub mod editor;
pub mod environments;
#[cfg(target_os = "linux")]
pub mod input_context;
pub mod installed_fonts;
pub mod issues;
pub mod launch;
pub mod layout;
pub mod lesson;
pub mod link;
pub mod logins;
pub mod mcp;
pub mod menu_bar;
pub mod metrics;
pub mod model_pick;
pub mod neovim;
pub mod obsidian;
pub mod pairing;
pub mod panel;
pub mod project_sheet;
pub mod prompt;
pub mod pull_comments;
pub mod qr;
pub mod resources;
pub mod schedules;
pub mod screen_capture;
pub mod serving;
pub mod settings_edit;
pub mod themes;
pub mod unsettled;
pub mod window_socket;
pub mod worktrees;

pub mod summary;

#[cfg(test)]
#[path = "../../host/tests/support/daemon.rs"]
mod native_test_daemon;
