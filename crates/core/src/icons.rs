//! The window's icons. Which one each action is shown with, wherever it
//! appears, is told in `crate::actions`; how they are drawn is the window's.
//!
//! They are Tabler Icons 3.49.0, outline style, copied unchanged into
//! `icons/tabler/` with Tabler's MIT license beside them. The agents' marks
//! are apart, in `icons/agents/`, whose `NOTICE.md` tells where each is from.

use tsumugi_model::Agent;

macro_rules! icons {
    ($($variant:ident => $file:literal,)*) => {
        /// An icon of the set.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($variant,)*
        }

        impl Icon {
            pub const ALL: &[Icon] = &[$(Icon::$variant,)*];

            /// The icon's name in Tabler.
            pub fn name(self) -> &'static str {
                match self {
                    $(Icon::$variant => $file,)*
                }
            }

            /// The icon as Tabler ships it.
            pub fn svg(self) -> &'static str {
                match self {
                    $(Icon::$variant => include_str!(concat!("../icons/tabler/", $file, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    Activity => "activity",
    AdjustmentsHorizontal => "adjustments-horizontal",
    AlertTriangle => "alert-triangle",
    AppWindow => "app-window",
    ArrowAutofitHeight => "arrow-autofit-height",
    ArrowAutofitWidth => "arrow-autofit-width",
    ArrowBack => "arrow-back",
    ArrowBackUp => "arrow-back-up",
    ArrowBarToDown => "arrow-bar-to-down",
    ArrowBarToLeft => "arrow-bar-to-left",
    ArrowBarToRight => "arrow-bar-to-right",
    ArrowBarToUp => "arrow-bar-to-up",
    ArrowBarLeft => "arrow-bar-left",
    ArrowBarRight => "arrow-bar-right",
    ArrowDownRight => "arrow-down-right",
    ArrowForwardUp => "arrow-forward-up",
    ArrowRight => "arrow-right",
    ArrowUpLeft => "arrow-up-left",
    ArrowUpRight => "arrow-up-right",
    ArrowsExchange => "arrows-exchange",
    ArrowsExchange2 => "arrows-exchange-2",
    Bell => "bell",
    BellDown => "bell-down",
    BellOff => "bell-off",
    BellUp => "bell-up",
    Book => "book",
    BrandGithub => "brand-github",
    BrowserPlus => "browser-plus",
    Bug => "bug",
    Camera => "camera",
    Check => "check",
    ChevronDown => "chevron-down",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronUp => "chevron-up",
    Circle => "circle",
    Clock => "clock",
    Code => "code",
    ColumnInsertRight => "column-insert-right",
    ColumnRemove => "column-remove",
    Copy => "copy",
    CopyPlus => "copy-plus",
    Cpu => "cpu",
    Crosshair => "crosshair",
    Database => "database",
    DeviceDesktop => "device-desktop",
    Dots => "dots",
    CursorText => "cursor-text",
    Equal => "equal",
    Eraser => "eraser",
    Eye => "eye",
    File => "file",
    FileDiff => "file-diff",
    FilePencil => "file-pencil",
    FilePlus => "file-plus",
    FileText => "file-text",
    Filter => "filter",
    Folder => "folder",
    FolderDown => "folder-down",
    FolderOpen => "folder-open",
    FolderPlus => "folder-plus",
    FolderSearch => "folder-search",
    FolderUp => "folder-up",
    GitBranch => "git-branch",
    GitCommit => "git-commit",
    Gpu => "gpu",
    InfoCircle => "info-circle",
    Keyboard => "keyboard",
    LayoutColumns => "layout-columns",
    LayoutDashboard => "layout-dashboard",
    LayoutRows => "layout-rows",
    LayoutSidebar => "layout-sidebar",
    LayoutSidebarRight => "layout-sidebar-right",
    Link => "link",
    ListTree => "list-tree",
    Lock => "lock",
    Loader => "loader-2",
    Memory => "memory",
    Highlight => "highlight",
    Message => "message",
    MessageDown => "message-down",
    MessagePlus => "message-plus",
    MessageQuestion => "message-question",
    MessageUp => "message-up",
    Notes => "notes",
    Paperclip => "paperclip",
    Pencil => "pencil",
    Photo => "photo",
    Pointer => "pointer",
    PlayerStop => "player-stop",
    Plus => "plus",
    Refresh => "refresh",
    Restore => "restore",
    RotateClockwise => "rotate-clockwise",
    RowInsertBottom => "row-insert-bottom",
    RowRemove => "row-remove",
    Search => "search",
    Send => "send",
    Server => "server",
    ServerBolt => "server-bolt",
    Settings => "settings",
    Square => "square",
    SquareArrowDown => "square-arrow-down",
    SquareArrowLeft => "square-arrow-left",
    SquareArrowRight => "square-arrow-right",
    SquareArrowUp => "square-arrow-up",
    SquareMinus => "square-minus",
    SquarePlus => "square-plus",
    SquareX => "square-x",
    SunMoon => "sun-moon",
    SwitchHorizontal => "switch-horizontal",
    Terminal => "terminal",
    Terminal2 => "terminal-2",
    TimelineEvent => "timeline-event",
    Trash => "trash",
    TransferIn => "transfer-in",
    Typography => "typography",
    UsersGroup => "users-group",
    World => "world",
    X => "x",
    ZoomIn => "zoom-in",
    ZoomOut => "zoom-out",
    ZoomReset => "zoom-reset",
}

/// The mark of `agent` as an SVG; a command agent, which may be any program,
/// has none.
pub fn agent_svg(agent: Agent) -> Option<&'static str> {
    match agent {
        Agent::Claude => Some(include_str!("../icons/agents/claude.svg")),
        Agent::Codex => Some(include_str!("../icons/agents/codex.svg")),
        Agent::Pi => Some(include_str!("../icons/agents/pi.svg")),
        Agent::OpenCode => Some(include_str!("../icons/agents/opencode.svg")),
        Agent::Cursor => Some(include_str!("../icons/agents/cursor.svg")),
        Agent::Antigravity => Some(include_str!("../icons/agents/antigravity.svg")),
        Agent::Generic => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_tabler_outline_svg_drawn_in_the_text_s_colour() {
        for icon in Icon::ALL {
            let svg = icon.svg();
            assert!(svg.contains("viewBox=\"0 0 24 24\""), "{}", icon.name());
            assert!(svg.contains("stroke=\"currentColor\""), "{}", icon.name());
            assert!(svg.contains("fill=\"none\""), "{}", icon.name());
        }
    }

    #[test]
    fn every_agent_tsumugi_comes_with_has_a_mark_and_a_command_agent_none() {
        for agent in Agent::BUILTIN {
            let svg = agent_svg(agent).unwrap_or_else(|| panic!("{agent:?} has no mark"));
            assert!(svg.starts_with("<svg "), "{agent:?}");
            assert!(svg.contains("viewBox=\""), "{agent:?}");
        }
        assert_eq!(agent_svg(Agent::Generic), None);
    }

    #[test]
    fn claude_s_mark_keeps_its_own_colour_and_the_others_are_drawn_in_the_text_s() {
        for agent in Agent::BUILTIN {
            let svg = agent_svg(agent).unwrap();
            if agent == Agent::Claude {
                assert!(svg.contains("fill=\"#D97757\""));
                assert!(!svg.contains("currentColor"));
            } else {
                assert!(svg.contains("fill=\"currentColor\""), "{agent:?}");
                assert!(!svg.contains('#'), "{agent:?} fixes a colour");
            }
            // Android draws the same shapes, and can do no filters.
            assert!(!svg.contains("filter"), "{agent:?}");
        }
    }
}
