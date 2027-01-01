//! What the view state asks of what lives in the window: the panes, the
//! prompt's Neovim and keeper, the console's reader, starting sessions and
//! shells, and the images and viewers it shows.

use dioxus::prelude::*;
use tsumugi_core::effect::Effect;
use tsumugi_nvim::notation;
use tsumugi_protocol::{Answer, Ask};

use super::Ui;
use crate::content::Tab;
use crate::prompts::Op;
use crate::viewers;
use crate::{complete, keys};

/// The words of a prompt that was not taken, as they were written.
fn restore_text(tab: Option<Tab>, text: String) -> Op {
    let lines = if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').map(String::from).collect()
    };
    Op::Add(tab, lines, None)
}

/// Hand the view state's effects that live here to `ui`, once.
pub(crate) fn use_effects(ui: &Ui) {
    let ui = ui.clone();
    use_hook(move || {
        let app = ui.app;
        app.hand_over(move |effect| ui.run(effect));
    });
}

impl Ui {
    /// Carry out `effect`, which the window holds the means of.
    fn run(&self, effect: Effect) {
        match effect {
            Effect::Resume { environment, past } => self.resume(environment, past, false),
            Effect::Fork { environment, past } => self.resume(environment, past, true),
            Effect::RestartDaemon(environment) => self.restart_daemon(environment),
            Effect::BringBack { environment, ids } => self.bring_back(environment, ids),
            Effect::LetGo { environment, ids } => self.let_go(environment, ids),
            Effect::StartTerminal(ask) => self.start_terminal(ask),
            Effect::StartFloating { environment } => self.start_floating(environment),
            Effect::SavedCommand(done) => self.saved_command(done),
            Effect::StartDiffEditor { place, spot, line } => self.start_terminal_review(
                tsumugi_core::content::TerminalAsk {
                    place,
                    runs: tsumugi_model::TerminalProgram::Neovim,
                    file: None,
                    opening: tsumugi_core::content::Opening::Tab,
                    line: None,
                    col: None,
                    focus: true,
                },
                Some((spot, line)),
            ),
            Effect::OpenLogin {
                environment,
                profile,
            } => self.open_login(environment, profile),
            Effect::Clone {
                environment,
                target,
                then,
            } => self.clone_repository(environment, target, then),
            Effect::StartDraft(start) => self.start_draft(*start),
            Effect::TypeInto { tab, typing } => self.type_into_tab(tab, typing),
            Effect::Browser { environment, call } => crate::browser::enqueue(environment, call),
            Effect::Palette(colours) => self.repaint(&colours),
            // A session no longer listed has nothing to show; its pane is
            // closed, and the images its console drew are not kept.
            Effect::KeepPanes {
                environment,
                sessions,
                terminals,
            } => self.keep_panes(&environment, &sessions, &terminals),
            Effect::EndShell { environment, id } => self.end_shell(&environment, id),
            Effect::AskInput(tab) => self.ask_input(tab),
            Effect::TakeQueued(..) | Effect::AppendQueued(..) => {}
            Effect::SideChat(tab, item) => self.start_side_chat(tab, item),
            Effect::SendQueuedNow {
                tab,
                session,
                agent,
            } => self.send_queued_now(tab, session, agent),
            Effect::TakePrompt => self.take_prompt(),
            Effect::Annotation(action) => crate::annotation::action(self, action),
            Effect::SendPrompt(taken) => self.send_prompt(*taken),
            Effect::TakeSuggestion {
                key,
                session,
                hands_back,
                no_images,
                tab,
            } => self.take_suggestion(key, session, hands_back, no_images, tab),
            Effect::ConsoleLive => self.console_live(),
            Effect::FilterFocus(on) => self.local.focus_filter(on),
            Effect::BoardSearch(on) => self.local.focus_board_search(on),
            Effect::Viewer { window, action, .. } => {
                let mut command = self.local.viewer_command;
                let seq = command.peek().as_ref().map_or(1, |(_, c)| c.seq + 1);
                command.set(Some((window, viewers::Command { seq, action })));
            }
            effect => self.run_console(effect),
        }
    }

    /// Carry out an effect on the focused window's pane, the console's
    /// reader, or the prompt.
    fn run_console(&self, effect: Effect) {
        let prompts = self.consoles.prompts;
        let nvim = self.consoles.nvim.peek().clone();
        let mut frame = self.local.frame;
        match effect {
            Effect::PaneKey(key) => {
                #[cfg(unix)]
                if let Some(gui) = self.active_gui() {
                    if let Some(keys) = notation(&key) {
                        spawn(async move {
                            let _ = gui.input(&keys).await;
                        });
                    }
                    return;
                }
                if let Some(p) = self.active_pane() {
                    p.key(&key);
                }
            }
            Effect::FloatingKey(key) => {
                if let Some(pane) = self.floating_pane() {
                    pane.key(&key);
                }
            }
            Effect::FloatingText { text, pasted } => {
                if let Some(pane) = self.floating_pane() {
                    if pasted {
                        pane.paste(&text);
                    } else {
                        pane.type_text(&text);
                    }
                }
            }
            Effect::PaneScrollKey(key) => {
                #[cfg(unix)]
                if let Some(gui) = self.active_gui() {
                    if let Some(keys) = notation(&key) {
                        spawn(async move {
                            let _ = gui.input(&keys).await;
                        });
                    }
                    return;
                }
                if let Some(p) = self.active_pane() {
                    p.key(&key);
                    *frame.write() += 1;
                }
            }
            Effect::PaneText { text, pasted } => {
                #[cfg(unix)]
                if let Some(gui) = self.active_gui() {
                    spawn(async move {
                        let _ = gui.text(&text, pasted).await;
                    });
                    return;
                }
                if let Some(p) = self.active_pane() {
                    if pasted {
                        p.paste(&text);
                    } else {
                        p.type_text(&text);
                    }
                }
            }
            Effect::PaneWheel(lines) => {
                #[cfg(unix)]
                if let Some(gui) = self.active_gui() {
                    spawn(async move {
                        let _ = gui.wheel(lines, 0, 0).await;
                    });
                    return;
                }
                if let Some(p) = self.active_pane() {
                    p.wheel(lines, 0, 0);
                    *frame.write() += 1;
                }
            }
            Effect::ReaderKey(key) => {
                if let (Some(r), Some(n)) = (self.consoles.reader.peek().clone(), notation(&key)) {
                    spawn(async move {
                        let _ = r.input(&n).await;
                    });
                }
            }
            Effect::ReadConsole(keys) => {
                self.reader
                    .enter(keys.iter().filter_map(notation).collect());
            }
            Effect::StartWriting => self.consoles.start_writing(),
            Effect::PromptKey(key) => {
                if let Some(n) = notation(&key)
                    && let Some(nv) = nvim
                {
                    spawn(async move {
                        if let Err(e) = nv.input(&n).await {
                            keys::trace(|| format!("prompt refused {n}: {e}"));
                        }
                    });
                }
            }
            Effect::PromptText { text, pasted } => {
                if let Some(nv) = nvim {
                    spawn(async move {
                        if pasted {
                            let _ = nv.paste(&text).await;
                        } else {
                            let _ = nv.type_text(&text).await;
                        }
                    });
                }
            }
            Effect::InsertIssue(_, word) => {
                if let Some(nv) = nvim {
                    spawn(async move {
                        if let Ok(before) = nv.before_paste().await {
                            let _ = nv
                                .paste(&tsumugi_core::attach::issue_text(before, &word))
                                .await;
                        }
                    });
                }
            }
            Effect::PromptIssues(_) => {}
            Effect::PromptOffer(offers) => {
                if let Some(nv) = nvim {
                    let list = complete::offered(&offers);
                    spawn(async move {
                        let _ = nv.set_candidates(&list).await;
                    });
                }
            }
            Effect::PromptCommands(list) => {
                if let Some(nv) = nvim {
                    let list = complete::commands(&list);
                    spawn(async move {
                        let _ = nv.set_commands(&list).await;
                    });
                }
            }
            Effect::PromptRoot(root) => {
                if let Some(nv) = nvim {
                    spawn(async move {
                        let _ = nv.set_root(root.as_deref()).await;
                    });
                }
            }
            // Kept where the prompt shown goes, so the session it is sent
            // to can read the copy.
            Effect::KeepImage { mime, data } => {
                let app = self.app;
                let tab = app.active();
                let kept = app.ask_in(&app.active_environment(), Ask::KeepImage { mime, data });
                spawn(async move {
                    match kept.await {
                        Answer::Kept { path } => {
                            let _ = prompts.send(Op::Attach(tab, path));
                        }
                        Answer::Failed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::KeepImageFiles(paths) => {
                let app = self.app;
                let (tab, environment) = (app.active(), app.active_environment());
                let asked: Vec<_> = paths
                    .into_iter()
                    .map(|path| app.ask_in(&environment, Ask::KeepImageFile { path }))
                    .collect();
                // Attached in the order dropped, whichever copy is made first.
                spawn(async move {
                    for kept in asked {
                        match kept.await {
                            Answer::Kept { path } => {
                                let _ = prompts.send(Op::Attach(tab.clone(), path));
                            }
                            Answer::Failed { text } => app.notice(text),
                            answer => app.notice(format!("the work host answered {answer:?}")),
                        }
                    }
                });
            }
            Effect::PromptAttach { tab, paths } => {
                for path in paths {
                    let _ = prompts.send(Op::Attach(tab.clone(), path));
                }
            }
            Effect::PromptClose(to) => {
                let _ = prompts.send(Op::Close(to));
            }
            Effect::PromptShow(tab) => {
                let _ = prompts.send(Op::Show(tab));
            }
            Effect::PromptSent => {
                let _ = prompts.send(Op::Sent);
            }
            Effect::PromptRestore { tab, text, images } => {
                let environment = self.app.hosts.peek().environment_of(tab.as_ref()).clone();
                if self.app.remote_status_of(&environment).is_some() {
                    return;
                }
                let _ = prompts.send(Op::RestoreImages(tab.clone(), images));
                let _ = prompts.send(restore_text(tab, text));
            }
            Effect::RemoveImage(path) => {
                let _ = prompts.send(Op::RemoveImage(path));
            }
            Effect::PromptRecall { tab, back, sent } => {
                let _ = prompts.send(Op::Recall(tab, back, sent));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_prompt_keeps_its_leading_and_trailing_blank_lines() {
        let text = "\ntry again\n\n";
        let mut drafts = crate::prompts::Drafts::default();
        let tab = Some(Tab::Session(
            tsumugi_model::EnvironmentId::unbound(),
            "s".into(),
        ));
        let Op::Add(target, lines, _) = restore_text(tab.clone(), text.into()) else {
            panic!("expected the refused text to be put back");
        };
        assert_eq!(lines.join("\n"), text);
        assert!(!drafts.add(&target, &lines));
        assert_eq!(drafts.show(tab, String::new()).as_deref(), Some(text));
    }
}
