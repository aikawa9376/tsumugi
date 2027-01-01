use super::{ContentTab, Tab};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directory {
    Local(String),
    Remote { host: String, path: String },
}

fn decode(encoded: &str) -> Option<String> {
    let mut bytes = encoded.bytes();
    let mut decoded = Vec::with_capacity(encoded.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    let text = String::from_utf8(decoded).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

impl Directory {
    pub fn parse(uri: &str, machine: Option<&str>) -> Option<Self> {
        let (scheme, rest) = uri.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("file") || rest.contains(['?', '#']) {
            return None;
        }
        let slash = rest.find('/')?;
        let host = decode(&rest[..slash])?;
        let path = decode(&rest[slash..])?;
        if host.contains(['/', '\\', '@']) || path.starts_with("//") || path.contains('\\') {
            return None;
        }
        if host.is_empty()
            || host.eq_ignore_ascii_case("localhost")
            || machine.is_some_and(|name| host.eq_ignore_ascii_case(name))
        {
            Some(Self::Local(path))
        } else {
            Some(Self::Remote { host, path })
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TerminalSignals {
    titles: HashMap<Tab, String>,
    directories: HashMap<Tab, Directory>,
    unread: HashSet<Tab>,
}

fn short(path: &str) -> String {
    let parts: Vec<_> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => "/".into(),
        ["home" | "Users", _] | ["root"] => "~".into(),
        ["home" | "Users", _, dir] | ["root", dir] => format!("~/{dir}"),
        [dir] => (*dir).into(),
        [.., parent, dir] => format!("{parent}/{dir}"),
    }
}

impl TerminalSignals {
    pub fn name(
        &self,
        env: &tsumugi_model::EnvironmentId,
        terminal: &tsumugi_model::TerminalSession,
    ) -> String {
        if terminal.name_given {
            return terminal.name.clone();
        }
        let tab = Tab::Terminal(env.clone(), terminal.id);
        if let Some(title) = self.titles.get(&tab) {
            return title.clone();
        }
        match self.cwd(&tab) {
            Some(Directory::Local(path)) => short(path),
            Some(Directory::Remote { host, path }) => format!("{host}:{}", short(path)),
            None => terminal.name.clone(),
        }
    }

    pub(crate) fn set_title(&mut self, tab: &Tab, title: String) {
        if matches!(tab, Tab::Terminal(..)) {
            if title.is_empty() {
                self.titles.remove(tab);
            } else {
                self.titles.insert(tab.clone(), title);
            }
        }
    }

    pub fn cwd(&self, tab: &Tab) -> Option<&Directory> {
        self.directories.get(tab)
    }

    pub fn set_cwd(&mut self, tab: &Tab, uri: &str, machine: Option<&str>) {
        if let Some(directory) = Directory::parse(uri, machine) {
            self.directories.insert(tab.clone(), directory);
        } else {
            self.directories.remove(tab);
        }
    }

    pub fn alert(&mut self, tab: &Tab) {
        if matches!(tab, Tab::Terminal(..)) {
            self.unread.insert(tab.clone());
        }
    }

    pub fn focus(&mut self, tab: &Tab) {
        self.unread.remove(tab);
    }

    pub fn marked(&self, tab: &ContentTab<Tab>) -> bool {
        !self.unread.is_empty() && tab.windows().iter().any(|w| self.unread.contains(&w.shows))
    }

    pub fn retain(&mut self, live: impl Fn(&Tab) -> bool) {
        self.titles.retain(|tab, _| live(tab));
        self.directories.retain(|tab, _| live(tab));
        self.unread.retain(live);
    }
}

pub(crate) fn clear_focused(state: &mut crate::state::ViewState) {
    if state.content.terminal_signals.unread.is_empty()
        || !state.chrome.focused
        || crate::overlay::holder(state).is_some()
    {
        return;
    }
    if state.floating.focused {
        if let Some(tab) = crate::floating::shown(state) {
            state.content.terminal_signals.focus(&tab);
        }
    } else if state.content.focus == super::Area::Console
        && let Some(tab) = state.content.windows.focused()
    {
        state.content.terminal_signals.focus(tab);
    }
}
