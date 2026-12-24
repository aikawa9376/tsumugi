//! The marks a row, a tab and a window's strip draw alike: how a session
//! stands, which agent it runs, whether it only reads, and what a terminal
//! runs.

use dioxus::prelude::*;
use tsumugi_core::settings::Settings;
use tsumugi_core::standing::{self, Standing};
use tsumugi_model::{Agent, Session, State, TerminalProgram, TerminalSession};

use crate::icons::{Icon, IconView, agent_svg};

/// A mark: the class that colours it, its icon and the tip over it.
pub(crate) type Mark = (&'static str, Icon, String);

/// The mark of a session as `standing` says how it stands, omitted while it
/// stands as idle. Every row, tab, strip and card of a session draws this one.
pub(crate) fn standing_glyph(standing: &Standing) -> Option<Mark> {
    standing.mark()
}

/// The mark of what only a state says, as a terminal's program does, omitted
/// while idle.
pub(crate) fn glyph(state: &State) -> Option<Mark> {
    standing::of_state(state).mark()
}

/// The mark of a session or a draft that only reads.
pub(crate) fn session_mark(reads_only: bool) -> Option<(Icon, &'static str)> {
    reads_only.then_some((Icon::Book, "only reads"))
}

/// The session's read-only mark, shared by rows and tabs.
#[component]
pub(crate) fn SessionMark(mark: Option<(Icon, &'static str)>) -> Element {
    rsx! {
        if let Some((icon, title)) = mark {
            span { class: "reads-only-mark", title,
                IconView { icon, size: 13 }
            }
        }
    }
}

/// The agent a row or a strip stands for, and what its icon's tip calls it:
/// the agent, and the profile the session started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentNamed {
    pub(crate) agent: Agent,
    pub(crate) name: String,
}

impl AgentNamed {
    pub(crate) fn of(settings: &Settings, session: &Session) -> Self {
        Self {
            agent: session.agent,
            name: settings.started_as(
                session.agent,
                &session.profile,
                session.home.as_deref(),
                &session.profile_name,
            ),
        }
    }
}

/// The mark of an agent, `title` naming it in its tip.
#[component]
pub(crate) fn AgentIcon(agent: Agent, title: String, #[props(default = 14)] size: u32) -> Element {
    let style = format!("--icon:{size}px");
    match agent_svg(agent) {
        Some(svg) => rsx! {
            span {
                class: "agent-icon",
                role: "img",
                aria_label: "{title}",
                title: "{title}",
                style,
                dangerous_inner_html: svg,
            }
        },
        None => rsx! {
            span {
                class: "agent-icon initial",
                role: "img",
                aria_label: "{title}",
                title: "{title}",
                style,
                {initial(&title)}
            }
        },
    }
}

/// The letter a command agent is drawn by: the first of its profile's name,
/// which tells more than the one word every command agent shares.
fn initial(title: &str) -> String {
    title
        .rsplit(" · ")
        .next()
        .and_then(|name| name.trim().chars().next())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// The mark of a session the prompt holds something written for.
#[component]
pub(crate) fn DraftMark() -> Element {
    rsx! {
        span { class: "draft-mark", title: "Something is written for it in the prompt", "✎" }
    }
}

/// A kind of thing the window tells apart by its colour, on the icon or the
/// small mark of what is of that kind; its text stays in the text's colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hue {
    Project,
    Repo,
    Session,
    Bot,
    Issue,
    Port,
}

impl Hue {
    #[cfg(test)]
    pub(crate) const ALL: [Hue; 6] = [
        Hue::Project,
        Hue::Repo,
        Hue::Session,
        Hue::Bot,
        Hue::Issue,
        Hue::Port,
    ];

    /// The classes of what is drawn in the kind's colour: `hued`, which the
    /// rules that colour it select, and the kind's own, which sets `--hue`.
    pub(crate) fn class(self) -> &'static str {
        match self {
            Hue::Project => "hued hue-project",
            Hue::Repo => "hued hue-repo",
            Hue::Session => "hued hue-session",
            Hue::Bot => "hued hue-bot",
            Hue::Issue => "hued hue-issue",
            Hue::Port => "hued hue-port",
        }
    }
}

/// The mark of a place: a workspace, a folder, a session not started yet,
/// in the colour of its kind when it has one.
#[component]
pub(crate) fn PlaceMark(
    icon: Icon,
    #[props(default = 14)] size: u32,
    #[props(default)] hue: Option<Hue>,
) -> Element {
    let class = match hue {
        Some(hue) => format!("place-mark {}", hue.class()),
        None => "place-mark".to_owned(),
    };
    rsx! {
        span { class, IconView { icon, size } }
    }
}

/// A file's icon, `glyph` of the Nerd Font, in the colour `style` gives it.
#[component]
pub(crate) fn FileGlyph(glyph: String, style: String) -> Element {
    rsx! {
        span { class: "nf", style: "{style}", "aria-hidden": "true", "{glyph}" }
    }
}

/// What the shell `id` runs; a shell when it is not among `terminals`.
pub(crate) fn runs_of(terminals: &[TerminalSession], id: u128) -> TerminalProgram {
    terminals
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.program)
        .unwrap_or_default()
}

/// The mark of a shell's row or tab, by what it runs.
#[component]
pub(crate) fn TerminalMark(runs: TerminalProgram) -> Element {
    let (icon, title) = match runs {
        TerminalProgram::Shell => (Icon::Terminal2, "shell"),
        TerminalProgram::Neovim => (Icon::Code, "Neovim"),
        TerminalProgram::Command => (Icon::Terminal, "program"),
    };
    rsx! {
        span { class: "shell-mark", title,
            IconView { icon }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::Rest;

    #[test]
    fn each_kind_is_drawn_in_a_colour_the_theme_gives_it() {
        let tokens = include_str!("../../assets/css/tokens.css");
        let theme = crate::themes::window(&tsumugi_term::Palette::default());
        for hue in Hue::ALL {
            let class = hue.class();
            assert!(class.starts_with("hued "), "{class}");
            let own = class.trim_start_matches("hued ");
            let colour = format!("--{own}");
            assert!(
                theme.vars.iter().any(|(name, _)| *name == colour),
                "{colour}"
            );
            let rule = format!(".{own} {{ --hue: var({colour}); }}");
            assert!(tokens.contains(&rule), "{rule}");
        }
    }

    fn of(state: State, rest: Option<Rest>, replies: &[&str]) -> Option<Mark> {
        let mut session = tsumugi_model::testing::session("s").cwd("/r").state(state);
        if let Some(rest) = rest {
            session = session.rest(rest);
        }
        let replies: std::collections::BTreeSet<String> =
            replies.iter().map(|id| id.to_string()).collect();
        standing_glyph(&standing::of(&session.build(), Some(&replies)))
    }

    #[test]
    fn a_session_is_marked_as_the_phone_marks_it() {
        let wait = tsumugi_model::Wait::Input;
        assert_eq!(of(State::Idle, None, &[]), None);
        assert_eq!(of(State::Awaiting, None, &[]), None);
        // A report is no check; only a turn waiting for a reply is a bell.
        assert_eq!(of(State::Done, None, &[]), None);
        let (class, icon, tip) = of(State::Done, None, &["s"]).unwrap();
        assert_eq!(
            (class, icon, tip.as_str()),
            ("state-glyph wait", Icon::Bell, "Waiting for your reply")
        );
        for (state, class, icon) in [
            (State::Starting, "state-glyph run", Icon::Loader),
            (State::Working, "state-glyph run", Icon::Loader),
            (State::Background, "state-glyph behind", Icon::Dots),
            (State::Waiting(wait.clone()), "state-glyph wait", Icon::Bell),
            (
                State::Waiting(tsumugi_model::Wait::Permission),
                "state-glyph wait",
                Icon::Bell,
            ),
            (State::Failed, "state-glyph fail", Icon::AlertTriangle),
        ] {
            let (c, i, _) = of(state.clone(), None, &[]).unwrap();
            assert_eq!((c, i), (class, icon), "{state:?}");
        }
    }

    #[test]
    fn a_session_whose_program_exited_is_red_and_one_asleep_muted_whatever_their_state_was() {
        let (class, icon, tip) = of(State::Done, Some(Rest::Exited), &["s"]).unwrap();
        assert_eq!((class, icon), ("state-glyph fail", Icon::PlayerStop));
        assert_eq!(tip, "Its program exited");
        let (class, icon, _) = of(State::Idle, Some(Rest::Hibernated), &[]).unwrap();
        assert_eq!((class, icon), ("state-glyph idle", Icon::SunMoon));
    }

    #[test]
    fn a_terminal_s_program_that_finished_keeps_its_check() {
        let (class, icon, _) = glyph(&State::Done).unwrap();
        assert_eq!((class, icon), ("state-glyph done", Icon::Check));
        assert_eq!(glyph(&State::Idle), None);
    }

    #[test]
    fn every_agent_s_mark_can_be_drawn() {
        use resvg::{tiny_skia, usvg};
        for agent in Agent::BUILTIN {
            let svg = agent_svg(agent).unwrap();
            let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
            let mut pixmap = tiny_skia::Pixmap::new(36, 36).unwrap();
            let scale = 36.0 / tree.size().width();
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
            let drawn = pixmap.data().chunks(4).filter(|p| p[3] > 0).count();
            assert!(drawn > 36 && drawn < 36 * 36, "{agent:?}: {drawn}");
        }
    }

    #[test]
    fn a_command_agent_is_drawn_by_the_initial_of_what_it_is_called() {
        assert_eq!(initial("Command · aider"), "A");
        assert_eq!(initial("Command"), "C");
        assert_eq!(initial(" "), "?");
    }

    #[test]
    fn sessions_and_drafts_that_only_read_are_marked() {
        assert_eq!(session_mark(true), Some((Icon::Book, "only reads")));
        assert_eq!(session_mark(false), None);
    }
}
