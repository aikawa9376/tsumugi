//! What tells a Neovim Tsumugi starts that it is one, before its
//! configuration is read.

use std::path::PathBuf;

/// Names the folder of Tsumugi's that holds the colorscheme.
pub const SITE: &str = "TSUMUGI_NVIM_SITE";

/// Names the file of the colours the colorscheme reads.
pub const THEME_FILE: &str = "TSUMUGI_THEME_FILE";

const STARTUP: &str = include_str!("../lua/tsumugi/startup.lua");

/// What a Neovim is started for, as `g:tsumugi_role` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Editor,
    Prompt,
    Reader,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Editor => "editor",
            Role::Prompt => "prompt",
            Role::Reader => "reader",
        }
    }
}

/// The colorscheme as an embedded Neovim is given it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// The folder [`SITE`] names.
    pub site: PathBuf,
    /// The file [`THEME_FILE`] names; none leaves what was inherited.
    pub file: Option<PathBuf>,
    /// Whether the colorscheme is applied without the configuration's choosing.
    pub follow: bool,
}

/// The arguments that set up a Neovim of `role`, ahead of its configuration.
/// With `follow`, it draws the colorscheme once started and keeps to it.
pub fn startup(role: Role, follow: bool) -> [String; 2] {
    [
        "--cmd".into(),
        format!(
            "lua local role, follow = '{}', {follow}\n{STARTUP}",
            role.name()
        ),
    ]
}
