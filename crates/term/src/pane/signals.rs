use super::{GridMsg, Pane, State};
use felis_protocol::messages::{ClipboardSelection, NotifyToClientMsg};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct PaneSignals {
    pub cwd: Option<String>,
    pub attention: bool,
    pub clipboard: Option<String>,
}

pub(super) type Wake = Box<dyn FnOnce() + Send>;

impl Pane {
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
        std::mem::take(&mut self.signals)
    }

    pub(super) fn signal_waker(&mut self) -> Option<Wake> {
        if self.signals.attention || self.signals.clipboard.is_some() || self.signals.cwd.is_some()
        {
            self.signal_wake.take()
        } else {
            None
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
