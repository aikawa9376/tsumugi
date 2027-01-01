//! The keys an overlay names along its foot or on its buttons, each with
//! what it does, as the bindings in force have them.

use crate::actions::Action;
use crate::keymap::{Context, Keymap};
use crate::picker::{Mode, Picking, Purpose, commands, layouts};

/// Keys and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub keys: String,
    pub does: &'static str,
}

impl Hint {
    fn new(keys: impl AsRef<str>, does: &'static str) -> Self {
        Hint {
            keys: short(keys.as_ref()),
            does,
        }
    }
}

/// `keys` with the escape key named as short as a hint has room for; the
/// keymap's own name stays `Escape`.
fn short(keys: &str) -> String {
    let mut out = String::with_capacity(keys.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(if word == "Escape" { "Esc" } else { word });
        word.clear();
    };
    for c in keys.chars() {
        if c == '+' || c == '/' {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The first keys bound to `action` over the window, with `does`; none
/// while nothing is.
fn bound(
    keymap: &Keymap,
    contexts: &[Context],
    action: &Action,
    does: &'static str,
) -> Option<Hint> {
    keymap.keys_in(contexts, action).map(|k| Hint::new(k, does))
}

/// The keys that move down and up over the window, as one hint.
fn moving(keymap: &Keymap, does: &'static str) -> Option<Hint> {
    let down = keymap.keys_for(Context::Overlay, &Action::OverlayDown)?;
    let up = keymap.keys_for(Context::Overlay, &Action::OverlayUp)?;
    Some(Hint::new(pair(&down, &up), does))
}

/// Two keys as one: `Ctrl+n/p` for `Ctrl+n` and `Ctrl+p`, which differ only
/// in the character after their modifiers; `a/b` otherwise.
pub(crate) fn pair(a: &str, b: &str) -> String {
    let head = |k: &str| k.rsplit_once('+').map_or("", |(h, _)| h).to_string();
    let last = |k: &str| k.rsplit_once('+').map_or(k, |(_, l)| l).to_string();
    let one_char = |k: &str| last(k).chars().count() == 1;
    if !head(a).is_empty() && head(a) == head(b) && one_char(a) && one_char(b) {
        return format!("{a}/{}", last(b));
    }
    format!("{a}/{b}")
}

/// What the picker open names along its foot: the keys over the window, the
/// filer's in its file tree, and the keys of its own.
pub fn picker(keymap: &Keymap, open: &Picking) -> Vec<Hint> {
    picker_for_choice(keymap, open, None)
}

pub fn picker_for_choice(
    keymap: &Keymap,
    open: &Picking,
    choice: Option<&crate::picker::Choice>,
) -> Vec<Hint> {
    use crate::picker::Choice;
    let over = [Context::Overlay];
    let close = || bound(keymap, &over, &Action::OverlayClose, "close");
    // The keys of the picker's own are those `picker::press` reads.
    let own = |keys: &[(&str, &'static str)]| -> Vec<Hint> {
        keys.iter().map(|(k, d)| Hint::new(*k, d)).collect()
    };
    let hints: Vec<Option<Hint>> = match open {
        Picking::Go(p) if matches!(p.purpose, Purpose::AttachIssue(_)) => vec![
            moving(keymap, "move"),
            bound(keymap, &over, &Action::OverlayChoose, "insert"),
            close(),
        ],
        Picking::Go(p) => {
            let adding = p.purpose == Purpose::Add;
            let choose = match p.purpose {
                Purpose::Go => "choose",
                Purpose::Add => "add",
                Purpose::Shell => "shell",
                Purpose::Neovim => "Neovim",
                Purpose::Attach(_) => "attach",
                Purpose::AttachIssue(_) => "insert",
            };
            // A file to attach opens nothing where it is.
            let attaching = matches!(p.purpose, Purpose::Attach(_));
            let mut there = match attaching {
                true => Vec::new(),
                false => own(&[("Ctrl+s", "shell"), ("Ctrl+Shift+E", "Neovim")]),
            };
            if !adding && !attaching {
                there.push(Hint::new("Ctrl+t", "add to tree"));
            }
            let choose = match choice.filter(|_| p.mode == Mode::List) {
                Some(Choice::Project(_)) => {
                    there = own(&[("Ctrl+Enter", "new task")]);
                    "go to project"
                }
                Some(Choice::Branch(_)) => {
                    there = own(&[("Ctrl+o", "switch branch")]);
                    "worktree"
                }
                None
                | Some(
                    Choice::Directory(_)
                    | Choice::Worktree(_)
                    | Choice::Session(_)
                    | Choice::Terminal(_)
                    | Choice::Clone(_)
                    | Choice::Scratch,
                ) => choose,
                Some(_) => {
                    there.clear();
                    choose
                }
            };
            let there = there.into_iter().map(Some);
            match p.mode {
                Mode::List => [
                    moving(keymap, "move"),
                    bound(keymap, &over, &Action::OverlayChoose, choose),
                ]
                .into_iter()
                .chain(there)
                .chain(
                    (!p.purpose.directories_only())
                        .then(|| Hint::new("Ctrl+g", "next scope"))
                        .map(Some),
                )
                .chain([Some(Hint::new("Ctrl+Shift+F", "file tree")), close()])
                .collect(),
                Mode::Tree => {
                    let filer = [Context::Filer];
                    [
                        (Action::FilerDown, "down"),
                        (Action::FilerUp, "up"),
                        (Action::FilerInto, "open"),
                        (Action::FilerOut, "close"),
                        (Action::FilerHidden, "hidden"),
                        (Action::FilerOpen, choose),
                    ]
                    .iter()
                    .map(|(a, d)| bound(keymap, &filer, a, d))
                    .chain(there)
                    .chain([Some(Hint::new("Ctrl+Shift+F", "list")), close()])
                    .collect()
                }
            }
        }
        Picking::Resume(_) => vec![
            moving(keymap, "move"),
            bound(keymap, &over, &Action::OverlayChoose, "resume"),
            Some(Hint::new("Ctrl+Shift+L", "this directory or every one")),
            Some(Hint::new("Ctrl+g", "group")),
            Some(Hint::new("Ctrl+Shift+F", "fork")),
            Some(Hint::new("Ctrl+Shift+Y", "copy command")),
            Some(Hint::new("Ctrl+s", "copy ID")),
            Some(Hint::new("Ctrl+l", "copy log path")),
            Some(Hint::new("Ctrl+o", "open log")),
            close(),
        ],
        Picking::Layouts(l) => match &l.stage {
            layouts::Stage::List => vec![
                moving(keymap, "move"),
                bound(keymap, &over, &Action::OverlayChoose, "open"),
                Some(Hint::new("Ctrl+Shift+N", "save tab")),
                Some(Hint::new("Ctrl+Shift+E", "rename")),
                Some(Hint::new("Ctrl+Shift+D", "delete")),
                close(),
            ],
            layouts::Stage::Delete(_) => vec![
                bound(keymap, &over, &Action::OverlayChoose, "delete"),
                bound(keymap, &over, &Action::OverlayClose, "back"),
            ],
            layouts::Stage::Name { .. } => vec![
                Some(Hint::new("Enter", "save")),
                Some(Hint::new("Escape", "back")),
            ],
        },
        Picking::Commands(c) => match &c.stage {
            commands::Stage::List => vec![
                moving(keymap, "move"),
                bound(keymap, &over, &Action::OverlayChoose, "run"),
                Some(Hint::new("Ctrl+Shift+N", "add")),
                Some(Hint::new("Ctrl+Shift+E", "edit")),
                Some(Hint::new("Ctrl+Shift+D", "delete")),
                close(),
            ],
            commands::Stage::Run(_) => vec![
                bound(keymap, &over, &Action::OverlayChoose, "run"),
                bound(keymap, &over, &Action::OverlayClose, "back"),
            ],
            commands::Stage::Delete(_) => vec![
                bound(keymap, &over, &Action::OverlayChoose, "delete"),
                bound(keymap, &over, &Action::OverlayClose, "back"),
            ],
            commands::Stage::Edit(_) => vec![
                Some(Hint::new("Ctrl+s", "save")),
                Some(Hint::new("Tab", "next field")),
                Some(Hint::new("Escape", "back")),
            ],
        },
        Picking::Interrupted(_) => vec![
            moving(keymap, "move"),
            bound(keymap, &over, &Action::OverlayChoose, "bring back"),
            close(),
        ],
        Picking::CatchUp(_) => vec![
            moving(keymap, "move"),
            bound(keymap, &over, &Action::OverlayChoose, "open"),
            Some(Hint::new("Ctrl+r", "refresh")),
            Some(Hint::new("Ctrl+Shift+L", "acknowledge all projects")),
            close(),
        ],
        Picking::Notices(_) => vec![
            moving(keymap, "move"),
            bound(keymap, &over, &Action::OverlayChoose, "go to"),
            Some(Hint::new("Ctrl+Shift+M", "read or unread")),
            Some(Hint::new("Ctrl+Shift+L", "all read")),
            close(),
        ],
    };
    hints.into_iter().flatten().collect()
}

/// What the dialog asking for a new worktree names along its foot.
pub fn composer(keymap: &Keymap) -> Vec<Hint> {
    let over = [Context::Overlay];
    [
        Some(Hint::new("Tab", "next field")),
        moving(keymap, "start from"),
        bound(keymap, &over, &Action::OverlayChoose, "make it"),
        bound(keymap, &over, &Action::OverlayClose, "cancel"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the list of worktrees to clean up names along its foot.
pub fn cleanup(keymap: &Keymap, pins_supported: bool) -> Vec<Hint> {
    let over = [Context::Overlay];
    [
        moving(keymap, "move"),
        Some(Hint::new("Space", "choose")),
        Some(Hint::new("a", "all that lose nothing")),
        pins_supported.then_some(Hint::new("p", "pin or unpin")),
        bound(keymap, &over, &Action::OverlayChoose, "delete the chosen"),
        bound(keymap, &over, &Action::OverlayClose, "cancel"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the keys help names along its foot.
pub fn keys_help(keymap: &Keymap) -> Vec<Hint> {
    [
        moving(keymap, "scroll"),
        bound(keymap, &[Context::Overlay], &Action::OverlayClose, "close"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the sheet of a report names along its foot; `leads` when it has
/// somewhere to go.
pub fn report(keymap: &Keymap, leads: bool) -> Vec<Hint> {
    let over = [Context::Overlay];
    [
        moving(keymap, "scroll"),
        leads
            .then(|| bound(keymap, &over, &Action::OverlayChoose, "go to its source"))
            .flatten(),
        bound(keymap, &over, &Action::OverlayClose, "close"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the sheet of an ended session names along its foot; `chooses` what
/// choosing does, when it does anything.
pub fn ended(keymap: &Keymap, chooses: Option<&'static str>) -> Vec<Hint> {
    let over = [Context::Overlay];
    [
        moving(keymap, "scroll"),
        chooses.and_then(|does| bound(keymap, &over, &Action::OverlayChoose, does)),
        bound(keymap, &over, &Action::OverlayClose, "close"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The keys a question's buttons show: those that answer no, and yes.
pub fn answers(keymap: &Keymap) -> (Option<String>, Option<String>) {
    let question = [Context::Confirm, Context::Overlay];
    (
        keymap.keys_in(&question, &Action::OverlayClose),
        keymap.keys_in(&question, &Action::OverlayChoose),
    )
}

#[cfg(test)]
mod tests;
