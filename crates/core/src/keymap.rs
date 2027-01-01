//! Which action a key runs, from the bindings tsumugi ships and the user's own.

use std::fmt;

use tsumugi_model::{Agent, Key};

use crate::actions::Action;

pub mod by_action;
mod chord;
pub mod edit;
pub mod footer;
pub mod help;

pub use chord::*;

/// The bindings tsumugi ships, in the format of the user's file.
pub const DEFAULTS: &str = include_str!("keymap/defaults.toml");

/// A mistake in a file of bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub(crate) String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// The areas of the window that bindings belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Every area, after its own bindings.
    Global,
    Tree,
    Agents,
    Details,
    /// The console while it shows a session.
    Console,
    Terminal,
    Program(usize),
    Prompt,
    PromptNormal,
    /// Before the area's bindings while a new session is shown.
    Draft,
    /// A viewer in the focused window.
    Viewer,
    /// A pull request or an issue in the focused window, before the
    /// viewer's bindings.
    GitHub,
    /// A check's log in the focused window, before the viewer's bindings.
    Check,
    /// A session's conversation in the focused window, before the viewer's
    /// bindings.
    Conversation,
    /// The agent board in the focused window.
    Board,
    /// The lightbox over the window, while it is open.
    Lightbox,
    /// The draft image editor over the window.
    Annotation,
    /// The floating terminal over the window, while it has the keys.
    Floating,
    /// What else is drawn over the window and holds the keys: a picker, a
    /// menu, a question, the keys help, the sheet adding an environment.
    Overlay,
    /// A question to answer, before the overlay's bindings.
    Confirm,
    /// Files and directories: the tree's, with a file or a directory
    /// selected, before its own bindings, and the picker's.
    Filer,
    /// The console while it shows a session of this agent, live or read,
    /// before the console's own bindings.
    Agent(Agent),
}

impl Context {
    pub const ALL: [Context; 27] = [
        Context::Global,
        Context::Tree,
        Context::Agents,
        Context::Filer,
        Context::Details,
        Context::Console,
        Context::Terminal,
        Context::Prompt,
        Context::PromptNormal,
        Context::Draft,
        Context::Viewer,
        Context::GitHub,
        Context::Check,
        Context::Conversation,
        Context::Board,
        Context::Lightbox,
        Context::Annotation,
        Context::Floating,
        Context::Overlay,
        Context::Confirm,
        Context::Agent(Agent::Claude),
        Context::Agent(Agent::Codex),
        Context::Agent(Agent::Pi),
        Context::Agent(Agent::OpenCode),
        Context::Agent(Agent::Cursor),
        Context::Agent(Agent::Antigravity),
        Context::Agent(Agent::Generic),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Context::Global => "global",
            Context::Tree => "tree",
            Context::Agents => "agents",
            Context::Details => "details",
            Context::Console => "console",
            Context::Terminal | Context::Program(_) => "terminal",
            Context::PromptNormal => "prompt.normal",
            Context::Prompt => "prompt",
            Context::Draft => "draft",
            Context::Viewer => "viewer",
            Context::GitHub => "github",
            Context::Check => "check",
            Context::Conversation => "conversation",
            Context::Board => "board",
            Context::Lightbox => "lightbox",
            Context::Annotation => "annotation",
            Context::Floating => "floating",
            Context::Overlay => "overlay",
            Context::Confirm => "confirm",
            Context::Filer => "filer",
            Context::Agent(Agent::Claude) => "console.claude",
            Context::Agent(Agent::Codex) => "console.codex",
            Context::Agent(Agent::Pi) => "console.pi",
            Context::Agent(Agent::OpenCode) => "console.opencode",
            Context::Agent(Agent::Cursor) => "console.cursor",
            Context::Agent(Agent::Antigravity) => "console.antigravity",
            Context::Agent(Agent::Generic) => "console.generic",
        }
    }
    /// What the Settings window heads the area's bindings with.
    pub fn title(self) -> &'static str {
        match self {
            Context::Global => "Global",
            Context::Tree => "Tree",
            Context::Agents => "Agents",
            Context::Details => "Details",
            Context::Console => "Console",
            Context::Terminal | Context::Program(_) => "Terminal",
            Context::PromptNormal => "Prompt in normal mode",
            Context::Prompt => "Prompt",
            Context::Draft => "New session",
            Context::Viewer => "Viewer",
            Context::GitHub => "Pull request or issue",
            Context::Check => "Check log",
            Context::Conversation => "Conversation",
            Context::Board => "Agent board",
            Context::Lightbox => "Lightbox",
            Context::Annotation => "Image annotation",
            Context::Floating => "Floating terminal",
            Context::Overlay => "Over the window",
            Context::Confirm => "Question",
            Context::Filer => "Files",
            Context::Agent(Agent::Claude) => "Console of Claude Code",
            Context::Agent(Agent::Codex) => "Console of Codex",
            Context::Agent(Agent::Pi) => "Console of Pi",
            Context::Agent(Agent::OpenCode) => "Console of OpenCode",
            Context::Agent(Agent::Cursor) => "Console of Cursor CLI",
            Context::Agent(Agent::Antigravity) => "Console of Antigravity",
            Context::Agent(Agent::Generic) => "Console of a command agent",
        }
    }

    /// Where in the window the area's bindings work, told in words.
    pub fn hint(self) -> &'static str {
        match self {
            Context::Global => "Everywhere, after the area's own bindings.",
            Context::Tree => "The tree of workspaces, their files and what runs in them.",
            Context::Agents => {
                "Agent sessions, grouped by project and by the parent that started them."
            }
            Context::Details => "The panel on the right.",
            Context::Console => "The console while it shows a session.",
            Context::Program(_) => "While this program is in front in a terminal.",
            Context::Terminal => "A shell, command or Neovim terminal receiving keys.",
            Context::PromptNormal => "The prompt in normal mode, outside an unfinished command.",
            Context::Prompt => "The prompt, before Neovim takes the key.",
            Context::Draft => "Before the area's bindings while a new session is shown.",
            Context::Viewer => "A viewer of an image, a movie, an HTML page or a PDF.",
            Context::GitHub => {
                "Before the viewer's bindings while a pull request or an issue is shown."
            }
            Context::Check => {
                "Before the viewer's bindings while the log of a pull request's check is shown."
            }
            Context::Conversation => {
                "Before the viewer's bindings while a session's conversation is shown."
            }
            Context::Board => "While the agent board is shown in the focused window.",
            Context::Lightbox => {
                "The lightbox of a session's images, while it is open over the window."
            }
            Context::Annotation => "While editing a draft image over the window.",
            Context::Floating => {
                "The floating terminal, while it has the keys; every other key goes to its shell."
            }
            Context::Overlay => {
                "A picker, a menu, a question, the keys help or the sheet adding an environment, while it is open over the window; a text field there types the keys it takes."
            }
            Context::Confirm => "A question to answer, before the bindings over the window.",
            Context::Filer => {
                "The tree's files and directories, before the tree's bindings, and the picker's directories."
            }
            Context::Agent(_) => {
                "The console while it shows a session of this agent, live or read, before the console's bindings."
            }
        }
    }
}

/// The tables of keys in `table`, each by its area's name: one nested in
/// another, as `[console.claude]` is in `[console]`, named by both.
pub(crate) fn areas(table: toml::Table) -> Result<Vec<(String, toml::Table)>, Error> {
    fn walk(name: String, table: toml::Table, out: &mut Vec<(String, toml::Table)>) {
        let mut keys = toml::Table::new();
        for (k, v) in table {
            match v {
                toml::Value::Table(inner) if name == "terminal" => {
                    out.push((format!("{name}.{k}"), inner))
                }
                toml::Value::Table(inner) => walk(format!("{name}.{k}"), inner, out),
                other => {
                    keys.insert(k, other);
                }
            }
        }
        out.push((name, keys));
    }
    let mut out = Vec::new();
    for (area, entries) in table {
        let toml::Value::Table(entries) = entries else {
            return Err(Error(format!("[{area}] is not a table of keys")));
        };
        walk(area, entries, &mut out);
    }
    Ok(out)
}

/// What a key comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Run(Action),
    /// The keys so far start a longer binding.
    Wait,
    Nothing,
}

/// Every binding in force, area by area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    programs: Vec<String>,
    bindings: Vec<(Context, Vec<Chord>, Action)>,
}

impl Keymap {
    pub fn try_defaults() -> Result<Self, Error> {
        let mut map = Keymap {
            programs: Vec::new(),
            bindings: Vec::new(),
        };
        map.overlay(DEFAULTS)?;
        Ok(map)
    }

    pub fn defaults() -> Self {
        Self::try_defaults().expect("the default bindings read")
    }

    pub fn contexts(&self) -> impl Iterator<Item = Context> + use<> {
        Context::ALL
            .into_iter()
            .chain((0..self.programs.len()).map(Context::Program))
    }

    pub fn name(&self, context: Context) -> &str {
        match context {
            Context::Program(i) => self.programs.get(i).map_or("", String::as_str),
            other => other.name(),
        }
    }

    pub fn title(&self, context: Context) -> &str {
        match context {
            Context::Program(_) => self.name(context),
            other => other.title(),
        }
    }

    pub fn has_programs(&self) -> bool {
        !self.programs.is_empty()
    }

    pub fn for_program(&self, mut here: Vec<Context>, name: Option<&str>) -> Vec<Context> {
        if let Some(name) = name
            && let Some(at) = here.iter().position(|c| *c == Context::Terminal)
            && let Some(index) = self.programs.iter().position(|area| {
                let program = &area["terminal.".len()..];
                program.bytes().take(15).eq(name.bytes().take(15))
            })
        {
            here.insert(at, Context::Program(index));
        }
        here
    }

    pub fn has_bindings(&self, context: Context) -> bool {
        self.bindings.iter().any(|(area, _, _)| *area == context)
    }

    /// The defaults with the user's file over them.
    pub fn with_user(text: &str) -> Result<Self, Error> {
        let mut map = Self::defaults();
        map.overlay(text)?;
        Ok(map)
    }

    fn overlay(&mut self, text: &str) -> Result<(), Error> {
        let table: toml::Table = text.parse().map_err(|e| Error(format!("{e}")))?;
        for (area, entries) in areas(table)? {
            let ctx = if area
                .strip_prefix("terminal.")
                .is_some_and(|name| !name.is_empty())
            {
                let at = self.programs.len();
                self.programs.push(area.clone());
                Context::Program(at)
            } else {
                Context::ALL
                    .into_iter()
                    .find(|c| c.name() == area)
                    .ok_or_else(|| Error(format!("{area:?} is not an area of the window")))?
            };
            for (keys, action) in &entries {
                let seq = parse_sequence(keys)?;
                let name = action
                    .as_str()
                    .ok_or_else(|| Error(format!("{keys:?} in [{area}] is not bound to a name")))?;
                let action: Action = name.parse()?;
                self.bindings.retain(|(c, s, _)| !(*c == ctx && *s == seq));
                self.bindings.push((ctx, seq, action));
            }
        }
        Ok(())
    }

    /// What `key` does after `pending`, looking at `contexts` in order. A
    /// binding that ends here runs at once, before one that only starts
    /// here, and an earlier area's before a later one's. In a sequence begun
    /// with Ctrl held, a later key held with Ctrl means what it means
    /// without, as after Vim's `Ctrl-w`, unless bound so itself; Tab is
    /// left out, as Ctrl with it does not reach the window everywhere.
    pub fn resolve(&self, contexts: &[Context], pending: &[Key], key: &Key) -> Step {
        let pressed: Vec<Key> = pending.iter().chain(Some(key)).cloned().collect();
        let step = self.resolve_exactly(contexts, &pressed);
        if step != Step::Nothing || !pressed[0].ctrl {
            return step;
        }
        let loosened: Vec<Key> = pressed
            .iter()
            .enumerate()
            .map(|(at, k)| Key {
                ctrl: k.ctrl && (at == 0 || k.key == "Tab"),
                ..k.clone()
            })
            .collect();
        if loosened == pressed {
            return step;
        }
        self.resolve_exactly(contexts, &loosened)
    }

    /// What `key` does after `pending` as [`Keymap::resolve`] finds it, but
    /// with a later key held with Ctrl only meaning what it is bound to.
    pub fn resolve_as_bound(&self, contexts: &[Context], pending: &[Key], key: &Key) -> Step {
        let pressed: Vec<Key> = pending.iter().chain(Some(key)).cloned().collect();
        self.resolve_exactly(contexts, &pressed)
    }

    /// Whether `key` is held with Ctrl or Alt and begins a `global` binding: the
    /// window commands' prefix, or a key that is no character bound alone,
    /// as `Ctrl+Tab` is. Ctrl with a character bound alone stays out of
    /// Neovim's insert mode, which uses those keys itself.
    pub fn prefix(&self, key: &Key) -> bool {
        let character = key.key.chars().count() == 1;
        (key.ctrl || key.alt)
            && self.bindings.iter().any(|(c, seq, a)| {
                *c == Context::Global
                    && *a != Action::None
                    && (seq.len() > 1 || key.ctrl && !character)
                    && seq[0].matches(key)
            })
    }

    fn resolve_exactly(&self, contexts: &[Context], pressed: &[Key]) -> Step {
        let mut longer = false;
        // A Command key and the window commands' prefix are the window's
        // wherever the keys are, Neovim's insert mode included, so they go
        // to the global bindings too.
        let first = &pressed[0];
        let last = &pressed[pressed.len() - 1];
        let app = |k: &Key| k.meta || Chord::held_mod(k);
        let global = ((app(first) || app(last) || self.prefix(first))
            && !contexts.contains(&Context::Global))
        .then_some(Context::Global);
        for ctx in contexts.iter().chain(global.as_ref()) {
            for (c, seq, action) in &self.bindings {
                if c != ctx || seq.len() < pressed.len() {
                    continue;
                }
                // Extending lookup for an Alt prefix must not import a
                // single-key global binding of the same chord.
                if global == Some(*ctx) && first.alt && !first.ctrl && !first.meta && seq.len() == 1
                {
                    continue;
                }
                if !seq.iter().zip(pressed).all(|(chord, k)| chord.matches(k)) {
                    continue;
                }
                if seq.len() == pressed.len() {
                    return Step::Run(action.clone());
                }
                longer = true;
            }
        }
        if longer { Step::Wait } else { Step::Nothing }
    }

    /// The next distinct keys that actually resolve here, including prefixes
    /// that lead to another choice. A nearer binding may hide a global one.
    fn continuations(
        &self,
        contexts: &[Context],
        pending: &[Key],
        repeat: bool,
    ) -> Vec<(String, Step)> {
        let mut out = Vec::new();
        for (_, seq, _) in &self.bindings {
            let Some(next) = seq.get(pending.len()) else {
                continue;
            };
            if !seq.iter().zip(pending).enumerate().all(|(i, (c, k))| {
                c.matches(k)
                    || (!repeat
                        && i > 0
                        && pending[0].ctrl
                        && k.ctrl
                        && k.key != "Tab"
                        && c.matches(&Key {
                            ctrl: false,
                            ..k.clone()
                        }))
            }) {
                continue;
            }
            let name = next.to_string();
            if out.iter().any(|(key, _)| key == &name) {
                continue;
            }
            let step = if repeat {
                self.resolve_as_bound(contexts, pending, &next.key())
            } else {
                self.resolve(contexts, pending, &next.key())
            };
            if !matches!(step, Step::Nothing | Step::Run(Action::None)) {
                out.push((name, step))
            }
        }
        out
    }

    fn visible_keys(&self, contexts: &[Context], action: &Action) -> Option<String> {
        for &ctx in contexts {
            for seq in self.sequences_for(ctx, action) {
                let keys: Vec<_> = seq.iter().map(Chord::key).collect();
                if keys.iter().enumerate().all(|(i, key)| {
                    match self.resolve(contexts, &keys[..i], key) {
                        Step::Wait => i + 1 < keys.len(),
                        Step::Run(a) => i + 1 == keys.len() && &a == action,
                        Step::Nothing => false,
                    }
                }) {
                    return Some(show_sequence(seq));
                }
            }
        }
        None
    }

    /// The first keys bound to `action` in `ctx`, written as in the file.
    pub fn keys_for(&self, ctx: Context, action: &Action) -> Option<String> {
        self.first_bound(ctx, action).map(|seq| show_sequence(seq))
    }

    /// The first sequence bound to `action` in `ctx`.
    fn first_bound(&self, ctx: Context, action: &Action) -> Option<&Vec<Chord>> {
        self.bindings
            .iter()
            .find(|(c, _, a)| *c == ctx && a == action)
            .map(|(_, seq, _)| seq)
    }

    /// Every sequence bound to `action` in `ctx`, in the order of the file.
    pub fn sequences_for(&self, ctx: Context, action: &Action) -> Vec<&[Chord]> {
        self.bindings
            .iter()
            .filter(|(c, _, a)| *c == ctx && a == action)
            .map(|(_, seq, _)| seq.as_slice())
            .collect()
    }

    /// The keys of `action` in the first of `contexts` that binds it: what
    /// works in an area that reads those contexts.
    pub fn keys_in(&self, contexts: &[Context], action: &Action) -> Option<String> {
        contexts.iter().find_map(|&c| self.keys_for(c, action))
    }

    /// The keys of several actions in one: the shared first key once, then
    /// the key each adds, as in `Ctrl+q h j k l`; each in full otherwise.
    pub fn keys_for_all(&self, ctx: Context, actions: &[Action]) -> Option<String> {
        let seqs: Vec<&Vec<Chord>> = actions
            .iter()
            .map(|a| self.first_bound(ctx, a))
            .collect::<Option<_>>()?;
        let first = &seqs.first()?[0];
        if seqs.iter().all(|s| s.len() == 2 && s[0] == *first) {
            let rest: Vec<String> = seqs.iter().map(|s| s[1].to_string()).collect();
            return Some(format!("{first} {}", rest.join(" ")));
        }
        Some(
            seqs.iter()
                .map(|s| show_sequence(s))
                .collect::<Vec<_>>()
                .join(" "),
        )
    }

    /// What binding `keys` in `ctx` would collide with, told in words: the
    /// same keys bound there, keys that start one or that one starts, and
    /// a global binding it would win over. `except` is the keys of the
    /// binding being changed, which is no clash with itself.
    pub fn clashes(&self, ctx: Context, keys: &str, except: Option<&str>) -> Vec<String> {
        let Ok(seq) = parse_sequence(keys) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (c, s, a) in &self.bindings {
            if *a == Action::None || except == Some(show_sequence(s).as_str()) {
                continue;
            }
            let shared = s.iter().zip(&seq).take_while(|(x, y)| x == y).count();
            if shared < s.len().min(seq.len()) {
                continue;
            }
            let shown = show_sequence(s);
            if *c == ctx {
                out.push(format!("{shown} is {a}"));
            } else if *c == Context::Global && ctx != Context::Global && s.len() == seq.len() {
                out.push(format!(
                    "{shown} is {a} everywhere; this one wins in {}",
                    self.name(ctx)
                ));
            }
        }
        out
    }

    /// Every binding that does something, area by area in the order the
    /// file names them: the area, the keys and the action, as written there.
    pub fn listed(&self) -> Vec<(&str, String, String)> {
        self.rows()
            .map(|(ctx, keys, action)| (self.name(ctx), keys, action))
            .collect()
    }

    fn rows(&self) -> impl Iterator<Item = (Context, String, String)> {
        self.contexts().flat_map(move |ctx| {
            self.bindings
                .iter()
                .filter(move |(c, _, a)| *c == ctx && *a != Action::None)
                .map(move |(_, seq, a)| (ctx, show_sequence(seq), a.to_string()))
        })
    }
}

#[cfg(test)]
mod tests;
