//! Viewers for files the window draws itself: images, movies, HTML pages,
//! Markdown documents and PDFs, each only reading its file.

mod conversation;
mod markdown;
#[path = "../../window-egui/src/viewers/pdf.rs"]
mod pdf;
mod serve;
mod session_codes;
mod thread;
mod trial;
mod view;

pub use conversation::*;
pub use markdown::*;
pub use pdf::*;
pub use serve::*;
pub use thread::*;
pub use trial::launch as try_in_window;
pub use trial::{Resolved, resolve};
pub use tsumugi_core::viewers::*;
pub use view::*;
