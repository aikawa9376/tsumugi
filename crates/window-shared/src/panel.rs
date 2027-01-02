//! What the details panel's settings offer to arrange.
use tsumugi_core::details::Subject;

/// The things the panel describes, as the pane offers them: what each is
/// called, and when the panel describes it.
pub const SUBJECTS: [(Subject, &str, &str); 5] = [
    (
        Subject::Bot,
        "Bot",
        "Start Home Chat or edit the selected bot. Its open chat is arranged under Session or file.",
    ),
    (
        Subject::Project,
        "Project",
        "Project information and editing.",
    ),
    (
        Subject::Session,
        "Session or file",
        "Shown for the window in focus: a session, a bot's chat, a shell, a draft or a file.",
    ),
    (
        Subject::Environment,
        "Status",
        "Always available at the end of the Details tabs.",
    ),
    (
        Subject::Github,
        "Pull request or issue",
        "Shown while a pull request or an issue is selected in the tree.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::details::{Component, DetailsLayout};

    #[test]
    fn details_settings_offer_project_bot_and_status_layouts() {
        for (subject, component) in [
            (Subject::Project, Component::ProjectTasks),
            (Subject::Bot, Component::BotFiles),
            (Subject::Environment, Component::Ports),
        ] {
            assert!(SUBJECTS.iter().any(|(s, _, _)| *s == subject));
            assert!(Component::placeable(subject).any(|c| c == component));
            let mut layout = DetailsLayout::default();
            let mut surface = layout.surface(subject);
            surface.tabs[0].title = "Custom".into();
            layout.set(subject, surface.clone());
            assert_eq!(layout.surface(subject), surface);
        }
    }
}
