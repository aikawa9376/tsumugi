//! Shortcuts for the selection and the keys currently being read.
use super::{Action, Agent, Chord, Context, Key, Keymap, Step};
use crate::{
    console::{Repeat, route},
    content::{Area, Tab},
    details::Component,
    sidebar::{self, Panel},
    tree::nav::Item,
};

#[derive(Debug)]
pub struct FooterHint {
    pub keys: Option<String>,
    pub label: String,
}

/// The slices read by the window, without copying the application state.
pub struct Window<'a> {
    pub floating: Option<&'a Tab>,
    pub prompt_busy: bool,
    pub content: &'a crate::content::ContentView,
    pub sidebar: &'a sidebar::Sidebar,
    pub tree: &'a crate::tree::TreeView,
    pub console: &'a crate::console::ConsoleView,
    pub prompt: &'a crate::prompt::PromptView,
    pub details: &'a crate::details::Details,
    pub hosts: &'a crate::host::Hosts,
    pub readings: &'a crate::host::Readings,
}

impl Window<'_> {
    pub fn hints(&self, km: &Keymap) -> Vec<FooterHint> {
        use crate::{details, question, tree};
        let floating = self.floating.is_some();
        let area = if floating {
            Area::Console
        } else {
            self.content.focus
        };
        let shown = self.floating.or_else(|| self.content.active());
        let (agent, question, secrets, suggestion, answering) = match shown {
            Some(Tab::Session(environment, id)) => {
                let session = self.hosts.session(environment, id).map(|(_, s)| s);
                let work = self.hosts.joined(environment, self.readings);
                let suggestion = work
                    .as_ref()
                    .and_then(|w| w.details.sessions.get(id))
                    .and_then(|s| s.suggestions.as_ref())
                    .is_some_and(|s| s.own.is_some())
                    && self.prompt.images.is_empty();
                let asked = question::pending(work, id);
                (
                    session.map(|s| s.agent),
                    asked.is_some(),
                    asked.is_some_and(|q| !q.secrets.is_empty()),
                    suggestion,
                    session.is_some_and(|s| s.state.takes_every_key()),
                )
            }
            _ => (None, false, false, false, false),
        };
        let item = self.tree.selected.as_ref();
        let (chats, can_end_chat) = match item.map(Item::own) {
            Some(Item::Bot(e, p, id)) if area == Area::Sidebar => {
                let work = self.hosts.work(e);
                tree::listed_bot(work, p, id).map_or((0, false), |bot| {
                    let count = tree::nav::home_chats(tree::listed(work), bot).len();
                    (count, count == 1 && tree::running_home_chat(work, bot))
                })
            }
            _ => (0, false),
        };
        let component = if area == Area::Details {
            details::shown_tab(self.details).and_then(|tab| {
                tab.components
                    .into_iter()
                    .map(|p| p.component)
                    .find(|c| matches!(c, Component::Changes | Component::Log))
            })
        } else {
            None
        };
        Footer {
            program: crate::console::foreground(self.console, shown),
            normal: !self.prompt_busy && self.prompt.mode == ("normal", "NORMAL"),
            floating,
            area,
            shown,
            panel: self.sidebar.panel,
            item,
            agent_selected: self
                .sidebar
                .selected
                .as_ref()
                .is_some_and(|key| matches!(key.identity, sidebar::Identity::Session(_))),
            can_end_chat,
            chats,
            waiting: self.tree.waiting().len(),
            component,
            drill: area == Area::Details && !self.details.drill.crumbs().is_empty(),
            pending: &self.console.pending,
            repeat: self.console.repeat.as_ref(),
            agent,
            conversation: !floating && self.content.reading_conversation(),
            insert: self.prompt.mode.0 == "insert",
            suggestion,
            side_chat: shown
                .is_some_and(|tab| crate::prompt::queue::offers_side_chat(self.hosts, tab)),
            question,
            secrets,
            dialog: self.console.dialog && matches!(shown, Some(Tab::Session(..))),
            answering,
            direct: !floating && self.console.direct,
            next: !floating && self.console.send_next,
            reading: !floating && self.console.reading,
            filtering: if self.sidebar.panel == Panel::Agents {
                self.sidebar.filtering
            } else {
                self.tree.filtering
            },
        }
        .hints(km)
    }
}

struct Footer<'a> {
    program: Option<&'a str>,
    normal: bool,
    floating: bool,
    area: Area,
    shown: Option<&'a Tab>,
    panel: Panel,
    item: Option<&'a Item>,
    chats: usize,
    can_end_chat: bool,
    agent_selected: bool,
    waiting: usize,
    component: Option<Component>,
    drill: bool,
    pending: &'a [Key],
    repeat: Option<&'a Repeat>,
    agent: Option<Agent>,
    conversation: bool,
    insert: bool,
    suggestion: bool,
    side_chat: bool,
    question: bool,
    /// The question takes typed Secrets, so its digits are not picks.
    secrets: bool,
    dialog: bool,
    answering: bool,
    direct: bool,
    next: bool,
    reading: bool,
    filtering: bool,
}

struct Hints<'a> {
    km: &'a Keymap,
    contexts: Vec<Context>,
    list: Vec<FooterHint>,
}
impl Hints<'_> {
    fn add(&mut self, keys: impl Into<String>, label: &str) {
        self.list.push(FooterHint {
            keys: Some(keys.into()),
            label: label.into(),
        })
    }
    fn say(&mut self, label: String) {
        self.list.push(FooterHint { keys: None, label })
    }
    fn group(&mut self, actions: &[Action], label: &str) {
        let keys: Vec<_> = actions
            .iter()
            .filter_map(|a| self.km.visible_keys(&self.contexts, a))
            .collect();
        if keys == ["1", "2", "3", "4", "5", "6", "7", "8", "9"] {
            self.add("1-9", label)
        } else if !keys.is_empty() {
            self.add(keys.join("/"), label)
        }
    }
    fn moves(&mut self) -> bool {
        let keys: Vec<_> = [
            Action::WindowLeft,
            Action::WindowDown,
            Action::WindowUp,
            Action::WindowRight,
        ]
        .iter()
        .filter_map(|action| {
            let keys = self.km.visible_keys(&self.contexts, action)?;
            self.contexts
                .iter()
                .any(|c| {
                    matches!(
                        c,
                        Context::Terminal | Context::Program(_) | Context::PromptNormal
                    ) && self
                        .km
                        .sequences_for(*c, action)
                        .iter()
                        .any(|seq| super::show_sequence(seq) == keys)
                })
                .then_some(keys)
        })
        .collect();
        if keys.is_empty() {
            return false;
        }
        self.add(keys.join("/"), "move");
        true
    }
    fn one(&mut self, a: Action, label: &str) {
        self.group(&[a], label)
    }
    // Neovim receives an editing key only when the window has no binding for it.
    fn editing(&mut self, action: Action, key: &str, label: &str) {
        if let Some(keys) = self.km.visible_keys(&self.contexts, &action) {
            self.add(keys, label)
        } else if let Ok(chord) = Chord::parse(key)
            && self.km.resolve(&self.contexts, &[], &chord.key()) == Step::Nothing
        {
            self.add(key, label)
        }
    }
    fn unclaimed(&mut self, keys: &[&str], label: &str) {
        let free = keys
            .iter()
            .copied()
            .filter(|key| self.km.resolve(&self.contexts, &[], &Key::new(key)) == Step::Nothing)
            .collect::<Vec<_>>();
        if !free.is_empty() {
            self.add(free.join("/"), label)
        }
    }
    fn sequence(&mut self, pending: &[Key], repeat: Option<&Repeat>) {
        use Action as A;
        if repeat.is_none() {
            let prefix = pending
                .iter()
                .filter_map(|k| Chord::pressed(&k.key, k.ctrl, k.alt, k.shift, k.meta))
                .collect::<Vec<_>>()
                .join(" ");
            self.say(format!("{prefix} …"));
        }
        let mut choices = self
            .km
            .continuations(&self.contexts, pending, repeat.is_some());
        for (actions, label) in [
            (
                &[A::WindowLeft, A::WindowDown, A::WindowUp, A::WindowRight][..],
                "move",
            ),
            (&[A::WindowSplit, A::WindowVsplit], "split"),
            (&[A::WindowNext, A::WindowPrev], "cycle"),
            (&[A::WindowQuit], "close"),
            (&[A::WindowOnly], "only"),
            (&[A::ConsoleRead], "read"),
            (&[A::TabNext, A::TabPrev], "tabs"),
        ] {
            let mut keys = vec![];
            for action in actions {
                if repeat.is_some_and(|r| action.steps() != Some(r.steps)) {
                    continue;
                }
                let target = Step::Run(action.clone());
                if let Some((key, _)) = choices
                    .iter()
                    .filter(|(_, s)| *s == target)
                    .min_by_key(|(k, _)| k.len())
                {
                    keys.push(key.clone());
                    choices.retain(|(_, s)| *s != target);
                }
            }
            if !keys.is_empty() {
                self.add(keys.join("/"), label)
            }
        }
        for (key, step) in choices {
            if self.list.len() >= 8 {
                break;
            }
            match step {
                Step::Run(a) if repeat.is_none_or(|r| a.steps() == Some(r.steps)) => {
                    let label = a.label();
                    let label = if label.is_empty() {
                        a.spec().name
                    } else {
                        &label
                    };
                    if !self.list.iter().any(|h| h.label == label) {
                        self.add(key, label)
                    }
                }
                Step::Wait if repeat.is_none() => self.add(key, "…"),
                _ => {}
            }
        }
        self.add(
            "Esc",
            if repeat.is_some() {
                "end repeat"
            } else {
                "cancel"
            },
        );
    }
}

impl Footer<'_> {
    pub fn hints(&self, km: &Keymap) -> Vec<FooterHint> {
        let session = matches!(self.shown, Some(Tab::Session(..)));
        let to_prompt = route::escape_to_prompt(self.shown, self.answering || self.dialog);
        let contexts = if self.floating {
            vec![Context::Floating, Context::Terminal, Context::Global]
        } else if self.area == Area::Console && self.conversation {
            vec![
                Context::Conversation,
                Context::Viewer,
                Context::Console,
                Context::Global,
            ]
        } else {
            let passing = (!self.conversation && (self.answering || self.dialog))
                || matches!(self.shown, Some(Tab::Terminal(..)));
            let contexts = route::contexts(
                self.area,
                self.shown,
                passing && matches!(self.area, Area::Console | Area::Prompt),
                self.reading && self.area == Area::Console,
                self.insert,
            );
            let filing = route::filing(
                contexts,
                self.area,
                matches!(self.item, Some(Item::File { .. })),
            );
            sidebar::contexts(self.panel, self.area, route::for_agent(filing, self.agent))
        };
        let contexts = route::prompt_normal(contexts, self.normal && !self.insert);
        let contexts = km.for_program(contexts, self.program);
        let mut h = Hints {
            km,
            contexts,
            list: vec![],
        };
        if !self.pending.is_empty() {
            h.sequence(self.pending, None)
        } else if let Some(r) = self.repeat {
            h.sequence(&r.before, Some(r))
        } else if self.area == Area::Sidebar && self.filtering {
            h.add("Enter", "keep filter");
            h.add("Esc", "clear filter")
        } else if self.area == Area::Console && self.direct {
            h.add("Esc", "read");
            h.add("Ctrl+c", "send Esc")
        } else if self.area == Area::Console && self.next {
            h.say("the next key goes to the session as it is".into())
        } else if self.area == Area::Console && self.reading {
            if to_prompt {
                h.add("q", "live");
                h.add("Esc", "prompt");
                h.contexts =
                    route::for_agent(route::help_contexts(self.area, self.shown), self.agent);
                h.one(Action::ConsolePassEveryKey, "type here");
            } else {
                h.add("q/Esc", "live");
            }
            h.add("v/V", "select");
            h.add("y", "copy");
            h.add("/", "search");
        } else if self.area == Area::Console && self.question && !self.conversation {
            if !self.secrets {
                h.add("1-9", "choose");
            }
            h.add("Enter", "answer");
            h.add("Esc", "keys back")
        } else if matches!(self.area, Area::Console | Area::Prompt)
            && (self.dialog || self.answering)
            && !self.conversation
        {
            h.say(
                if self.dialog {
                    "every key goes to the session's dialog"
                } else {
                    "every key answers the session"
                }
                .into(),
            );
            h.one(Action::ConsoleRead, "read")
        } else {
            if self.waiting > 0 {
                h.one(
                    Action::WaitingNext,
                    &format!("next waiting ({})", self.waiting),
                )
            }
            match self.area {
                Area::Sidebar => self.sidebar(&mut h),
                Area::Details => self.details(&mut h),
                Area::Prompt => self.prompt(&mut h),
                Area::Console => self.console(&mut h, session),
            }
            h.list.truncate(6);
            h.one(Action::KeysHelp, "help");
        }
        h.list
    }
    fn sidebar(&self, h: &mut Hints<'_>) {
        use Action::*;
        let split = |h: &mut Hints<'_>| h.group(&[CursorSplit, CursorVsplit], "split");
        let process = |h: &mut Hints<'_>| {
            h.one(CursorClose, "close tab");
            h.one(SessionStop, "end");
        };
        if self.panel == Panel::Agents {
            h.one(CursorGo, "open");
            split(h);
            if self.agent_selected {
                process(h);
            }
            h.one(Filter, "filter");
            h.one(SidebarNext, "tree");
            return;
        }
        match self.item.map(Item::own) {
            Some(Item::Session(..) | Item::Waiting(..)) => {
                h.one(CursorGo, "open");
                split(h);
                h.one(SessionRename, "rename");
                process(h);
            }
            Some(Item::Bot(..)) => {
                h.one(
                    CursorGo,
                    match self.chats {
                        0 => "start chat",
                        1 => "open chat",
                        _ => "toggle chats",
                    },
                );
                h.one(BotEdit, "edit bot");
                if self.chats == 1 && self.can_end_chat {
                    process(h)
                }
                h.one(TreeMenu, "menu");
            }
            Some(Item::Project(..) | Item::ProjectPart(..)) => {
                h.one(CursorGo, "toggle");
                h.one(CursorFold, "fold");
                h.one(SessionNew, "start work");
                h.one(ProjectOpen, "edit project");
            }
            Some(Item::Terminal(..) | Item::Browser(..)) => {
                h.one(CursorGo, "open");
                split(h);
            }
            Some(Item::File { .. }) => {
                h.one(FilerOpen, "open");
                h.one(NeovimOpen, "Neovim");
                split(h);
            }
            Some(Item::GitHubItem(..)) => {
                h.one(CursorGo, "open");
                h.one(CursorBrowse, "GitHub");
                h.one(SessionNew, "start session");
            }
            Some(Item::Task(..) | Item::LocalIssue(..)) => {
                h.one(CursorGo, "open");
                h.one(TaskStart, "start");
                h.one(TreeMenu, "menu");
            }
            _ => {
                h.one(CursorGo, "open");
                h.one(CursorFold, "fold");
                h.one(SessionNew, "new session");
                split(h)
            }
        }
        use crate::tree::nav::Heading;
        match self.item.map(Item::own) {
            Some(Item::Terminal(..)) => process(h),
            Some(Item::Heading(_, _, kind) | Item::Across(_, _, kind)) => match kind {
                Heading::Browser => h.one(SessionStop, "close all"),
                Heading::Files => {}
                _ => h.one(SessionStop, "end all"),
            },
            Some(Item::Browser(..) | Item::File { dir: false, .. } | Item::GitHubItem(..)) => {
                h.group(&[CursorClose, SessionStop], "close tab")
            }
            Some(Item::Pending(..)) => h.group(&[CursorClose, SessionStop], "dismiss"),
            _ => {}
        }
        h.one(Filter, "filter");
    }
    fn details(&self, h: &mut Hints<'_>) {
        use Action::*;
        if self.drill {
            h.one(CursorFold, "back");
            h.group(&[CursorDown, CursorUp], "scroll");
            return;
        }
        match self.component {
            Some(Component::Changes) => {
                h.one(DetailsStage, "stage");
                h.one(DetailsCommit, "commit");
                h.one(DetailsPush, "push");
                h.one(DetailsOpenDiff, "diff")
            }
            Some(Component::Log) => {
                h.one(CursorGo, "open files");
                h.one(LogCopyHash, "copy hash");
                h.one(LogOpenRemote, "open remote")
            }
            _ => {
                h.one(CursorGo, "open");
                h.one(CursorFold, "fold");
                h.one(CursorCopy, "copy")
            }
        }
        h.group(&(1..=9).map(DetailsTab).collect::<Vec<_>>(), "tabs");
    }
    fn prompt(&self, h: &mut Hints<'_>) {
        // Neovim owns the prompt's editing keys outside the window keymap.
        if !self.insert {
            h.unclaimed(&["i"], "insert")
        }
        h.editing(Action::PromptSend, "Ctrl+Enter", "send");
        if self.side_chat {
            h.one(Action::PromptSideChat, "side chat");
        }
        if self.insert {
            h.unclaimed(&["@"], "files");
            h.unclaimed(&["/"], "commands");
            if self.suggestion {
                h.editing(Action::PromptTakeSuggestion, "Tab", "accept")
            }
            h.add("Esc", "normal");
        } else {
            if !h.moves() {
                h.one(Action::WindowUp, "console");
            }
            h.one(Action::AttachMenu, "attach")
        }
    }
    fn console(&self, h: &mut Hints<'_>, session: bool) {
        use Action::*;
        let scroll = |h: &mut Hints<'_>| h.group(&[ScrollDown, ScrollUp], "scroll");
        match self.shown {
            _ if self.conversation => {
                h.one(PromptWrite, "write");
                scroll(h);
                h.group(&[ScrollTop, ScrollBottom], "ends");
                h.one(SidebarFocus, "sidebar");
                return;
            }
            Some(Tab::Board(_)) => {
                h.group(&[BoardLeft, BoardDown, BoardUp, BoardRight], "move");
                h.one(BoardEnter, "open");
                h.one(BoardSearch, "search");
                h.one(BoardGroup, "group")
            }
            Some(Tab::Diff { .. }) => {
                h.group(&[DiffNextHunk, DiffPrevHunk], "hunks");
                h.one(ReviewComment, "comment");
                h.one(DiffGuide, "guide");
                h.one(DiffFiles, "files")
            }
            Some(Tab::GitHub { .. }) => {
                h.one(GithubComment, "comment");
                h.one(CursorBrowse, "GitHub");
                scroll(h);
                h.one(GithubReply, "reply")
            }
            Some(Tab::CheckLog { .. }) => {
                h.one(CheckRerun, "rerun");
                scroll(h);
                h.group(&[ScrollTop, ScrollBottom], "ends")
            }
            Some(Tab::Viewer(..)) => {
                scroll(h);
                h.group(&[ViewerZoomIn, ViewerZoomOut], "zoom");
                h.one(ViewerCopyPath, "copy path")
            }
            _ if session => {
                let arrows: String = [
                    ("ArrowUp", '↑'),
                    ("ArrowDown", '↓'),
                    ("ArrowLeft", '←'),
                    ("ArrowRight", '→'),
                ]
                .into_iter()
                .filter_map(|(key, arrow)| {
                    (h.km.resolve(&h.contexts, &[], &Key::new(key))
                        == Step::Run(ConsoleSend(Option::None)))
                    .then_some(arrow)
                })
                .collect();
                if !arrows.is_empty() {
                    h.add(arrows, "agent");
                }
                h.unclaimed(&["j", "k"], "read");
                h.one(ConsolePassEveryKey, "type here");
                h.add("Esc", "prompt");
                h.one(ConsoleSend(Chord::parse("Escape").ok()), "send Esc");
                h.one(SessionStop, "end");
                return;
            }
            _ => {
                h.moves();
                h.one(ConsoleRead, "read");
                h.one(ConsoleSend(Chord::parse("Ctrl+q").ok()), "send Ctrl-q");
                return;
            }
        }
        h.one(WindowQuit, "close");
    }
}

#[cfg(test)]
mod tests;
