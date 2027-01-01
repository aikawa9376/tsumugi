use super::{GridMsg, Pane, State};
use felis_protocol::messages::{ClipboardSelection, NotifyToClientMsg};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct PaneSignals {
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub attention: bool,
    pub clipboard: Option<String>,
}

pub(super) type Wake = Box<dyn FnOnce() + Send>;

impl Pane {
    pub fn take_title(&self, wake: impl FnOnce() + Send + 'static) -> Option<String> {
        let mut state = self.state.lock().unwrap();
        state.title_wake = Some(Box::new(wake));
        state.signals.title.take()
    }

    pub fn cwd(&self) -> Option<String> {
        self.state.lock().unwrap().shadow.cwd().map(str::to_owned)
    }

    /// Drain changes and arm a single wake for the next batch, even when
    /// screen updates are suppressed for a hidden pane.
    pub fn take_signals(&self, wake: impl FnOnce() + Send + 'static) -> PaneSignals {
        let mut state = self.state.lock().unwrap();
        state.signal_wake = Some(Box::new(wake));
        state.take_signals()
    }
}

impl State {
    fn take_signals(&mut self) -> PaneSignals {
        // Title updates have a separate, slower wake than bells and clipboard writes.
        let mut signals = std::mem::take(&mut self.signals);
        self.signals.title = signals.title.take();
        signals
    }

    pub(super) fn signal_waker(&mut self) -> Option<Wake> {
        let s = &self.signals;
        let signal = (s.attention || s.clipboard.is_some() || s.cwd.is_some())
            .then(|| self.signal_wake.take())
            .flatten();
        // A prompt sets folder and title in one go: neither may hide the other.
        let title = s.title.is_some().then(|| self.title_wake.take()).flatten();
        match (signal, title) {
            (Some(signal), Some(title)) => Some(Box::new(move || {
                signal();
                title();
            })),
            (signal, title) => signal.or(title),
        }
    }

    pub(super) fn notify(&mut self, id: u128, msg: &NotifyToClientMsg) {
        if matches!(msg, NotifyToClientMsg::Event { session_id, .. } if *session_id == id)
            && !self.shadow.is_rehydrating()
        {
            self.signals.attention = true;
        }
    }

    pub(super) fn signal(&mut self, msg: &GridMsg) {
        match msg {
            GridMsg::Title { value } => {
                let clean: String = value.chars()
                    .filter(|c| !c.is_control() && !matches!(*c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                    .skip_while(|c| c.is_whitespace())
                    .take(128).collect();
                let title = clean.trim_end();
                if self.title != title {
                    self.title = title.to_owned();
                    self.signals.title = Some(self.title.clone());
                }
            }
            GridMsg::Cwd { value } => self.signals.cwd = Some(value.clone()),
            GridMsg::Attention { .. } if !self.shadow.is_rehydrating() => {
                self.signals.attention = true;
            }
            GridMsg::ClipboardSet { .. } => {
                if let Some(write) = self.shadow.take_pending_clipboard_set()
                    && !self.shadow.is_rehydrating()
                    && write.selection.contains(ClipboardSelection::CLIPBOARD)
                    && write.data.len() <= 1024 * 1024
                    && !write.data.contains(&0)
                    && let Ok(text) = String::from_utf8(write.data)
                {
                    self.signals.clipboard = Some(text);
                }
            }
            _ => {}
        }
    }
}
