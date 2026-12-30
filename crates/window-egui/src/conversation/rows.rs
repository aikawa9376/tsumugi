use std::{collections::HashMap, ops::Range};
use tsumugi_core::icons::Icon;
use tsumugi_model::conversation::{
    Message, Role,
    runs::{self, Part},
    tools::{self, Kind, Phase},
};

pub fn column(width: f32) -> f32 {
    (width.min(960.) - 48.).max(1.)
}
pub const USER_INDENT: f32 = crate::tokens::space::XL;

/// Space for a user's text beside the vertical rule.
pub fn user_width(width: f32) -> f32 {
    (width - USER_INDENT).max(1.)
}

/// Whether `m` belongs in a foldable work run rather than its own card.
pub fn is_work(m: &Message) -> bool {
    !m.turn_error
        && m.incoming.is_none()
        && !(m.narration && m.tool.is_none())
        && (m.thinking
            || m.tool
                .as_ref()
                .is_some_and(|t| tools::plan(t).is_none() && tools::questions(t).is_none()))
}

pub struct Group {
    pub range: Range<usize>,
    pub title: String,
    /// What the only call of the run was on, at the end of its title.
    pub target: String,
    pub icon: Icon,
    /// The lines its edits added and removed.
    pub lines: (usize, usize),
    /// Calls in this run that failed, once none is running.
    pub failed: usize,
    /// True when the run holds only one logical item (single call or merged thought).
    pub single: bool,
}
#[derive(Default)]
pub struct Groups(HashMap<usize, std::sync::Arc<Group>>);
impl Groups {
    pub fn at(&mut self, messages: &[Message], i: usize, working: bool) -> Option<&Group> {
        if !is_work(&messages[i]) {
            return None;
        }
        if !self.0.contains_key(&i) {
            let mut a = i;
            let mut b = i + 1;
            while a > 0 && is_work(&messages[a - 1]) {
                a -= 1
            }
            while b < messages.len() && is_work(&messages[b]) {
                b += 1
            }
            for part in runs::parts(&messages[a..b]) {
                let Part::Work(work) = part else { continue };
                let range = a + work.first()?.0..a + work.last()?.0 + 1;
                let live = working && range.end == messages.len();
                let single = runs::items(&work).len() == 1;
                let (title, target, icon, lines, failed) = if let [(_, m)] = work.as_slice()
                    && let Some(tool) = &m.tool
                {
                    let phase = Phase::of(tool, live);
                    let line = tools::line(tool, phase);
                    (
                        format!("{} {}", line.verb, line.target).trim().to_owned(),
                        line.target,
                        match phase {
                            Phase::Running => Icon::Loader,
                            Phase::Failed => Icon::X,
                            Phase::Done => kind_icon(Kind::of(&tool.name)),
                        },
                        tools::edit(tool).map_or((0, 0), |c| tools::counted(tool, &c)),
                        usize::from(phase == Phase::Failed),
                    )
                } else {
                    let h = runs::heading(&work, live);
                    (
                        h.text,
                        String::new(),
                        match h.state {
                            runs::RunState::Running => Icon::Loader,
                            runs::RunState::Failed => Icon::AlertTriangle,
                            runs::RunState::Done => Icon::Check,
                        },
                        (h.added, h.removed),
                        h.failed,
                    )
                };
                let group = std::sync::Arc::new(Group {
                    range,
                    title,
                    target,
                    icon,
                    lines,
                    failed,
                    single,
                });
                for at in group.range.clone() {
                    self.0.insert(at, group.clone());
                }
            }
        }
        self.0.get(&i).map(AsRef::as_ref)
    }
}
pub fn duration(messages: &[Message], i: usize, working: bool) -> Option<String> {
    let user = |m: &Message| {
        m.role == Role::User && m.incoming.is_none() && m.tool.is_none() && !m.turn_error
    };
    if messages.get(i + 1).map_or(working, |m| !user(m)) {
        return None;
    }
    let end = messages[i].at_ms?;
    let start = messages[..=i].iter().rev().find(|m| user(m))?.at_ms?;
    (end > start).then(|| format!("Worked for {}", tools::took(end - start)))
}
/// The colour each kind of work has in a conversation.
pub fn work_ink(icon: Icon) -> &'static str {
    match icon {
        Icon::Check | Icon::ListTree => "--done",
        Icon::X | Icon::AlertTriangle => "--fail",
        Icon::Terminal2 | Icon::Message => "--coord",
        Icon::File | Icon::World | Icon::Loader => "--accent",
        Icon::FilePencil => "--wait",
        Icon::Search | Icon::FolderSearch => "--hue-port",
        Icon::UsersGroup => "--hue-project",
        _ => "--text-3",
    }
}
pub fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Command => Icon::Terminal2,
        Kind::Read => Icon::File,
        Kind::Edit => Icon::FilePencil,
        Kind::Search => Icon::Search,
        Kind::List => Icon::FolderSearch,
        Kind::Web => Icon::World,
        Kind::Agent => Icon::UsersGroup,
        Kind::Plan => Icon::ListTree,
        Kind::Notice => Icon::Bell,
        Kind::Other => Icon::Dots,
    }
}
