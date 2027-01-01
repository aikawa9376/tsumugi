use super::*;
use tsumugi_core::actions::Action;
use tsumugi_term::{PromptJump, RegionSource};

pub(super) struct Pending {
    tab: Tab,
    pane: std::sync::Weak<Pane>,
    read: bool,
    reply: mpsc::Receiver<Result<String, String>>,
}

const EMPTY: &str = "No command output found. The shell may need OSC 133 integration.";

pub(super) fn copy(ctx: &egui::Context, text: String, out: &mut Vec<Msg>) {
    if text.is_empty() {
        out.push(Msg::Notice(EMPTY.into()));
    } else {
        ctx.copy_text(text);
    }
}

impl Hub {
    pub(crate) fn shell_action(&self, view: &ViewState, action: &Action) {
        if view.content.focus != Area::Console || view.floating.focused {
            return;
        }
        let Some(tab) = keys::target(view) else {
            return;
        };
        let mut store = self.0.borrow_mut();
        let Store {
            context,
            entries,
            shell,
            ..
        } = &mut *store;
        let (Some(s), Some(e)) = (context, entries.get_mut(tab)) else {
            return;
        };
        let Some(p) = e.pane.as_ref().filter(|p| !p.exited()) else {
            return;
        };
        #[cfg(unix)]
        if e.editor.is_some() {
            return;
        }
        match action {
            Action::ConsolePrevPrompt | Action::ConsoleNextPrompt if !view.console.reading => {
                e.selection = None;
                p.jump_prompt(if *action == Action::ConsolePrevPrompt {
                    PromptJump::Previous
                } else {
                    PromptJump::Next
                });
            }
            Action::ConsoleCopyLastOutput | Action::ConsoleReadLastOutput => {
                let Some(daemon) = s.daemon(tab.environment()) else {
                    return;
                };
                let (tx, reply) = mpsc::channel();
                *shell = Some(Pending {
                    tab: tab.clone(),
                    pane: Arc::downgrade(p),
                    read: *action == Action::ConsoleReadLastOutput,
                    reply,
                });
                let id = p.id();
                let ctx = s.ctx.clone();
                s.runtime.spawn(async move {
                    let result = daemon
                        .region(id, RegionSource::CommandOutput)
                        .await
                        .map_err(|e| e.to_string());
                    if tx.send(result).is_ok() {
                        ctx.request_repaint();
                    }
                });
            }
            _ => {}
        }
    }

    pub(crate) fn shell_reply(&self, view: &ViewState) -> Vec<Msg> {
        let mut store = self.0.borrow_mut();
        let mut out = Vec::new();
        let Some(pending) = store.shell.take() else {
            return out;
        };
        let tab = &pending.tab;
        let Store {
            context,
            entries,
            shell,
            ..
        } = &mut *store;
        let (Some(s), Some(e)) = (context, entries.get_mut(tab)) else {
            return out;
        };
        let Some(p) = e.pane.as_ref().filter(|p| !p.exited()) else {
            return out;
        };
        if !pending.pane.ptr_eq(&Arc::downgrade(p)) || keys::target(view) != Some(tab) {
            return out;
        }
        match pending.reply.try_recv() {
            Err(mpsc::TryRecvError::Empty) => *shell = Some(pending),
            Err(mpsc::TryRecvError::Disconnected) => {}
            Ok(Err(error)) => out.push(Msg::Notice(error)),
            Ok(Ok(text)) if !pending.read => copy(&s.ctx, text, &mut out),
            Ok(Ok(text)) if text.is_empty() => out.push(Msg::Notice(EMPTY.into())),
            Ok(Ok(text)) => {
                if view.content.focus == Area::Console
                    && !view.floating.focused
                    && let Some(daemon) = s.daemon(tab.environment())
                {
                    e.selection = None;
                    e.reader = Some(reader::Reader::start(
                        s,
                        daemon,
                        p.clone(),
                        String::new(),
                        Some(text),
                    ));
                    out.push(Msg::ReadingStarted);
                }
            }
        }
        out
    }
}
