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
pub fn bubble(width: f32, text: f32) -> f32 {
    (text + 30.).min(width * 0.8)
}
pub struct Group {
    pub range: Range<usize>,
    pub title: String,
    pub icon: Icon,
    /// The lines its edits added and removed.
    pub lines: (usize, usize),
}
#[derive(Default)]
pub struct Groups(HashMap<usize, std::sync::Arc<Group>>);
impl Groups {
    pub fn at(&mut self, messages: &[Message], i: usize, working: bool) -> Option<&Group> {
        let candidate = |m: &Message| m.tool.is_some() || m.thinking;
        if !candidate(&messages[i]) {
            return None;
        }
        if !self.0.contains_key(&i) {
            let mut a = i;
            let mut b = i + 1;
            while a > 0 && candidate(&messages[a - 1]) {
                a -= 1
            }
            while b < messages.len() && candidate(&messages[b]) {
                b += 1
            }
            for part in runs::parts(&messages[a..b]) {
                let Part::Work(work) = part else { continue };
                let range = a + work.first()?.0..a + work.last()?.0 + 1;
                let live = working && range.end == messages.len();
                let (title, icon, lines) = if let [(_, m)] = work.as_slice()
                    && let Some(tool) = &m.tool
                {
                    let phase = Phase::of(tool, live);
                    let line = tools::line(tool, phase);
                    (
                        format!("{} {}", line.verb, line.target),
                        match phase {
                            Phase::Running => Icon::Loader,
                            Phase::Failed => Icon::X,
                            Phase::Done => kind_icon(Kind::of(&tool.name)),
                        },
                        tools::edit(tool).map_or((0, 0), |c| tools::counted(tool, &c)),
                    )
                } else {
                    let h = runs::heading(&work, live);
                    (
                        h.text,
                        match h.state {
                            runs::RunState::Running => Icon::Loader,
                            runs::RunState::Failed => Icon::AlertTriangle,
                            runs::RunState::Done => Icon::Check,
                        },
                        (h.added, h.removed),
                    )
                };
                let group = std::sync::Arc::new(Group {
                    range,
                    title,
                    icon,
                    lines,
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
    let user = |m: &Message| m.role == Role::User && m.incoming.is_none() && m.tool.is_none();
    if messages.get(i + 1).map_or(working, |m| !user(m)) {
        return None;
    }
    let end = messages[i].at_ms?;
    let start = messages[..=i].iter().rev().find(|m| user(m))?.at_ms?;
    (end > start).then(|| format!("Worked for {}", tools::took(end - start)))
}
fn kind_icon(kind: Kind) -> Icon {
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
