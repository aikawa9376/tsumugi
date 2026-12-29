//! The tsumugi window.

pub use tsumugi_core::actions;
mod adding;
use tsumugi_window_shared::alerts;
mod annotation;
mod attach;
mod bridge;
mod browser;
mod build;
mod bundled_font;
mod clipboard;
use tsumugi_core::completion;
mod complete;
mod components;
mod connection;
mod connector_callback {
    pub(crate) use tsumugi_window_shared::connector_callback::{Ended, Listener, WAIT};

    pub(crate) async fn open(url: &str) -> Option<Listener> {
        let listener = tsumugi_window_shared::connector_callback::bind(url).await;
        crate::bridge::open_args([url]);
        listener
    }
}
mod console;
mod console_read;
mod content;
pub use tsumugi_core::file_icons;
use tsumugi_core::fonts;
pub use tsumugi_model::files;
mod details;
pub use tsumugi_window_shared::editor;
mod environments;
mod feed;
mod hosts;
mod icons;
mod input;
#[cfg(target_os = "linux")]
mod input_context;
pub use tsumugi_core::keymap;
mod keys;
use tsumugi_core::keymap::by_action as keys_by_action;
use tsumugi_core::keymap::edit as keys_edit;
use tsumugi_core::keymap::help as keys_help;
mod bot_picture;
mod bot_sheet;
mod bulk_issues;
mod ended_sheet;
mod keys_help_view;
mod keys_pane;
use tsumugi_window_shared::layout;
mod lesson_sheet;
use tsumugi_window_shared::link;
mod local_issues;
mod logins;
pub mod menu_bar;
pub mod metrics;
#[cfg(target_os = "linux")]
mod native_layer;
mod native_terminal;
mod new_task;
mod project_sheet;
mod report_sheet;
mod resources;
mod schedules;
#[cfg(target_os = "linux")]
pub fn kitty_display(args: &[String]) -> i32 {
    native_terminal::kitty_display(args)
}
mod picker;
pub use tsumugi_core::tree::nav;
use tsumugi_model::paths;
use tsumugi_window_shared::client_keys;
use tsumugi_window_shared::client_settings;
use tsumugi_window_shared::installed_fonts;
use tsumugi_window_shared::qr;
mod panes;
mod pictures;
pub mod prompts;
mod pull_comments;
mod pull_links;
pub mod rename;
mod review;
use tsumugi_core::settings;
mod scaling;
mod screen_capture;
mod serving_pane;
mod settings_window;
mod shell;
mod sidebar;
mod style;
use tsumugi_window_shared::themes;
mod tree;
mod view;
pub mod viewers;
pub use tsumugi_core::zoom;
use tsumugi_window_shared::window_socket;

pub use build::Build;
pub use shell::launch;
pub use window_socket::open_window;

#[cfg(test)]
#[path = "../../host/tests/support/daemon.rs"]
mod native_test_daemon;
