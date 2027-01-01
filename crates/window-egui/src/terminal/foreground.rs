use super::*;
use tsumugi_protocol::{Answer, Ask};

const QUIET: Duration = Duration::from_millis(150);
/// A program that never stops drawing is read this often all the same.
const BURST: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Watch {
    target: Option<Tab>,
    due: Option<Instant>,
    /// When the output not yet read for began.
    burst: Option<Instant>,
    pending: Option<mpsc::Receiver<Answer>>,
    obsolete: bool,
    warned: BTreeSet<EnvironmentId>,
}

impl Watch {
    fn focus(&mut self, target: Option<Tab>, output: bool, now: Instant) -> bool {
        if target != self.target {
            self.target = target;
            self.due = self.target.as_ref().map(|_| now);
            self.burst = None;
            self.obsolete = self.pending.is_some();
            return true;
        }
        if output {
            let since = *self.burst.get_or_insert(now);
            self.due = Some((now + QUIET).min(since + BURST));
        }
        false
    }

    fn take(&mut self) -> Option<Answer> {
        let answer = match self.pending.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Answer::TerminalForeground { name: None },
        };
        self.pending = None;
        (!std::mem::take(&mut self.obsolete)).then_some(answer)
    }
}

fn target(view: &ViewState) -> Option<Tab> {
    if !view.chrome.keymap.has_programs()
        || !view.chrome.focused
        || tsumugi_core::overlay::holder(view).is_some()
    {
        return None;
    }
    if view.floating.focused {
        return tsumugi_core::floating::shown(view);
    }
    if view.content.focus != Area::Console || view.console.reading {
        return None;
    }
    view.content
        .active()
        .filter(|tab| matches!(tab, Tab::Terminal(..)))
        .cloned()
}

impl Hub {
    pub(crate) fn foreground(
        &self,
        state: &mut State,
        ctx: &egui::Context,
        now: Instant,
    ) -> Option<String> {
        let mut store = self.0.borrow_mut();
        let target = target(&state.view).filter(|tab| {
            store
                .entries
                .get(tab)
                .and_then(|e| e.pane.as_ref())
                .is_some_and(|pane| !pane.exited())
        });
        let output = target
            .as_ref()
            .and_then(|tab| store.entries.get(tab))
            .is_some_and(|e| e.output.swap(false, Ordering::Relaxed));
        let watch = &mut store.foreground;
        if watch.focus(target.clone(), output, now) {
            state.view.console.foreground = None;
        }
        let answer = watch.take();
        let tab = target?;
        let Tab::Terminal(env, id) = &tab else {
            return None;
        };
        let mut notice = None;
        if let Some(answer) = answer {
            state.view.console.foreground = match answer {
                Answer::TerminalForeground { name } => name.map(|name| (tab.clone(), name)),
                Answer::Failed { text }
                    if text.starts_with("Update the work machine")
                        && watch.warned.insert(env.clone()) =>
                {
                    notice = Some(text);
                    None
                }
                _ => None,
            };
        }
        if watch.pending.is_none()
            && let Some(due) = watch.due
        {
            if due > now {
                ctx.request_repaint_after(due - now);
            } else if let (Some(link), Some(runtime)) = (state.link_in(env), &state.runtime) {
                watch.due = None;
                watch.burst = None;
                let (tx, rx) = mpsc::channel();
                watch.pending = Some(rx);
                let reply = link.ask(Ask::ReadTerminalForeground { id: *id });
                let ctx = ctx.clone();
                runtime.spawn(async move {
                    let _ = tx.send(reply.await);
                    ctx.request_repaint();
                });
            }
        }
        notice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_is_read_on_focus_and_once_after_each_burst() {
        let mut watch = Watch::default();
        let tab = Tab::Terminal(EnvironmentId::default(), 1);
        let now = Instant::now();
        assert!(watch.focus(Some(tab.clone()), true, now));
        assert_eq!(watch.due, Some(now));
        watch.due = None;
        assert!(!watch.focus(Some(tab.clone()), false, now));
        assert!(watch.due.is_none());
        watch.focus(Some(tab.clone()), true, now);
        watch.focus(Some(tab.clone()), true, now + QUIET);
        assert_eq!(watch.due, Some(now + QUIET + QUIET));
        watch.focus(Some(tab.clone()), true, now + BURST);
        assert_eq!(watch.due, Some(now + BURST));
        let (tx, rx) = mpsc::channel();
        watch.pending = Some(rx);
        assert!(watch.focus(None, false, now));
        assert!(watch.focus(Some(tab), false, now));
        assert!(watch.pending.is_some());
        tx.send(Answer::TerminalForeground {
            name: Some("br".into()),
        })
        .unwrap();
        assert_eq!(watch.take(), None);
        assert!(watch.pending.is_none());
        assert_eq!(watch.due, Some(now));
    }
}
