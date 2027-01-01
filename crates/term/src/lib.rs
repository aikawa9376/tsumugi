//! Sessions kept in a felis daemon, their screens as styled runs for
//! drawing, and keys as the daemon takes them.

mod daemon;
#[cfg(unix)]
pub mod gate;
#[cfg(not(unix))]
#[path = "gate_unsupported.rs"]
pub mod gate;
mod held;
mod input;
mod palette;
mod pane;
mod permission;
pub mod picture;
mod presence;
mod screen;
pub mod tags;

pub use daemon::{
    Daemon, Error, Result, Session, Spawn, Status, detached, detached_with, listening, own_dir,
    stop_listening,
};
pub use felis_client_core::{GridPos, Selection};
pub use felis_grid::UnderlineStyle;
pub use felis_protocol::messages::{PromptJump, RegionSource};
#[cfg(windows)]
pub use held::{HOLD, hold};
pub use input::{Input, Key};
pub use palette::{Palette, Rgb};
pub use pane::{
    Drawn, Found, GridFrame, HitSpan, ImageFrame, Pane, PaneSignals, Picture, ScreenSummary,
    SearchQuery, Size,
};
pub use permission::InputPermission;
pub use presence::Presence;
pub use screen::{Cursor, CursorShape, Line, Part, Run, Screen, Style, block, set_apart};

/// The versions of the terminal protocol this build speaks: felis's wire
/// format at the revision tsumugi is built with, and the session tags tsumugi
/// keeps in it. A version is added, and one no longer spoken dropped, only
/// when what is sent changes shape, so builds that share one work together.
pub const SPEAKS: &[u32] = &[1];
