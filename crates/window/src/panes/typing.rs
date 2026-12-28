//! What is typed into the panes: a prompt taken from the prompt and sent to
//! its session, what the host composes, Tab for the prompt a session
//! suggests, and Ctrl-g, which asks a session to hand its input over.

use std::time::Duration;

use dioxus::prelude::*;
use tokio::sync::oneshot;
use tsumugi_connect::journal::{PromptContext, PromptTarget};
use tsumugi_core::console::reader;
use tsumugi_core::console::route::passes_enter;
use tsumugi_core::content::Tab;
use tsumugi_core::msg::Msg;
use tsumugi_core::prompt::queue::goes_to_host_queue;
use tsumugi_core::prompt::send::{Taken, waits};
use tsumugi_core::prompt::tab::{PromptTab, TabGoes};
use tsumugi_model::{Agent, Key};
use tsumugi_nvim::notation;
use tsumugi_protocol::{Answer, Ask, Typing};
use tsumugi_term::{Pane, Screen};

use super::{ATTACH_WAIT_STEPS, pane_for};
use crate::prompts::Op;
use crate::shell::Ui;

/// How long a session is given to repaint after Tab before its input is
/// asked for anyway.
const TAB_APPLIED_WAIT: Duration = Duration::from_millis(500);

/// Wait until `pane` shows something other than `before`, or
/// [`TAB_APPLIED_WAIT`] passes.
async fn repainted(pane: &Pane, before: &Screen) {
    let until = tokio::time::Instant::now() + TAB_APPLIED_WAIT;
    while tokio::time::Instant::now() < until && pane.screen() == *before {
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
}

async fn type_step(pane: &Pane, step: &Typing) {
    match step {
        Typing::Text { text } => pane.type_text(text),
        Typing::Paste { text } => pane.paste(text),
        Typing::Key { name } => {
            pane.key(&Key::new(name));
        }
        Typing::Pause { ms } => tokio::time::sleep(Duration::from_millis(*ms)).await,
    }
}

/// How long an image pasted is waited for to show as a chip before the
/// prompt goes on without it, as the work host waits for a phone's.
const CHIP_WAIT: Duration = Duration::from_secs(10);

fn prompt_steps(taken: &Taken) -> (Vec<&[Typing]>, &[Typing]) {
    let pictures = taken
        .images
        .iter()
        .filter(|path| tsumugi_core::attach::is_picture(path))
        .count();
    tsumugi_core::prompt::chips::image_steps(taken.agent, taken.shell, pictures, &taken.typing)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Interrupted {
    Untouched,
    Partial,
}

/// A dialog can take over during any pause, including the wait for an
/// image chip. Check again before each key, especially the final Enter.
async fn type_prompt_into(
    taken: &Taken,
    blocked: impl Fn() -> bool,
    shown: impl Fn() -> Option<u32>,
    mut type_step: impl AsyncFnMut(&Typing),
) -> Result<(), Interrupted> {
    let (pastes, rest) = prompt_steps(taken);
    let mut taken_in = if pastes.is_empty() { None } else { shown() };
    let mut progress = Interrupted::Untouched;
    let images = pastes.len();
    for (i, steps) in pastes.into_iter().chain([rest]).enumerate() {
        for step in steps {
            if blocked() {
                return Err(progress);
            }
            type_step(step).await;
            if !matches!(step, Typing::Pause { .. }) {
                progress = Interrupted::Partial;
            }
        }
        if i == images {
            break;
        }
        let until = tokio::time::Instant::now() + CHIP_WAIT;
        loop {
            if blocked() {
                return Err(progress);
            }
            let now = shown();
            if now > taken_in {
                taken_in = now;
                break;
            }
            if tokio::time::Instant::now() >= until {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    Ok(())
}

/// Why the host did not take what was asked of it; none when it did.
fn unsent(answer: Answer) -> Option<String> {
    match answer {
        Answer::Done => None,
        Answer::Failed { text } => Some(text),
        Answer::Unconfirmed { text } => Some(format!("Could not confirm it went: {text}")),
        other => Some(format!("The host answered unexpectedly: {other:?}")),
    }
}

/// Where a prompt sent through a remote connection goes.
#[derive(Debug, PartialEq, Eq)]
enum RemoteSend {
    /// To the session or draft shown.
    Here,
    /// Nothing is open: to a scratch draft made for it.
    Scratch,
    /// Nowhere; it stays in the prompt.
    Kept,
}

fn remote_send(shown: Option<&Tab>) -> RemoteSend {
    match shown {
        Some(Tab::Session(_, _) | Tab::Draft { .. }) => RemoteSend::Here,
        None => RemoteSend::Scratch,
        Some(_) => RemoteSend::Kept,
    }
}

#[derive(Debug, PartialEq)]
enum PromptInput<'a> {
    Take,
    Enter(&'a Tab),
    Empty,
}

fn prompt_input((tab, text, images): &crate::prompts::Taken, basing: bool) -> PromptInput<'_> {
    if basing || !text.trim().is_empty() || !images.is_empty() {
        PromptInput::Take
    } else if let Some(tab) = tab
        && passes_enter(Some(tab), text).is_some()
    {
        PromptInput::Enter(tab)
    } else {
        PromptInput::Empty
    }
}

fn side_chat_ask(session: &str, taken: &Taken) -> Option<Ask> {
    (!taken.text.trim().is_empty() || !taken.images.is_empty()).then(|| Ask::StartBotSideChat {
        session: session.into(),
        text: taken.sent_text(),
        images: taken.pictures(),
    })
}

impl Ui {
    pub(crate) fn start_side_chat(&self, tab: Tab, item: Option<u64>) {
        let ui = self.clone();
        spawn(async move {
            let result = ui.side_chat(tab, item).await;
            ui.app.dispatch(Msg::SideChatAnswered(result));
        });
    }

    async fn side_chat(&self, tab: Tab, item: Option<u64>) -> Result<Tab, String> {
        let Tab::Session(env, session) = &tab else {
            return Err("Open a bot session first".into());
        };
        let (ask, draft) = if let Some(item) = item {
            (
                Ask::StartBotSideChatFromQueued {
                    session: session.clone(),
                    item,
                },
                None,
            )
        } else {
            let (give, given) = oneshot::channel();
            self.consoles
                .prompts
                .send(Op::Inspect(give))
                .map_err(|_| "The prompt is unavailable")?;
            let (shown, text, images) = given.await.map_err(|_| "The prompt is unavailable")?;
            if shown.as_ref() != Some(&tab) {
                return Err("The prompt changed before sending".into());
            }
            let taken = Taken {
                tab: shown,
                text,
                images,
                ..Default::default()
            };
            let ask =
                side_chat_ask(session, &taken).ok_or("Write a prompt or attach an image first")?;
            (ask, crate::prompts::remote::context(&taken))
        };
        let answer = self.app.ask_in(env, ask).await;
        let Answer::BotChat { session } = answer else {
            return Err(unsent(answer).unwrap_or_else(|| "The host returned no side chat".into()));
        };
        if let Some(context) = draft {
            let (give, given) = oneshot::channel();
            let _ = self
                .consoles
                .prompts
                .send(Op::Consume(env.clone(), Box::new(context), give));
            if !given.await.unwrap_or(false) {
                return Err("Side chat started but the prompt could not be cleared".into());
            }
        }
        Ok(Tab::Session(env.clone(), session))
    }

    /// Take what is written from the prompt to send. Taken now, so what is
    /// typed while it is sent stays for the next prompt; it goes to the tab
    /// it was written for, though another be shown once it is taken.
    pub(crate) fn take_prompt(&self) {
        let (app, ui) = (self.app, self.clone());
        // What is shown as the user sends: another tab may be by the time the
        // prompt is taken, and its text was not asked to be sent.
        let mut sent_in = app.active();
        let basing = app.prompt.peek().taking_base();
        spawn(async move {
            let environment = app.hosts.peek().environment_of(sent_in.as_ref()).clone();
            let remote = app.remote_status_of(&environment);
            if let Some(status) = remote {
                let refused = if !status.writable || !*app.drafts_ready.peek() {
                    Some("Wait until the work machine is connected to send the prompt")
                } else {
                    match remote_send(sent_in.as_ref()) {
                        RemoteSend::Here => None,
                        RemoteSend::Scratch => match ui.move_to_scratch().await {
                            Ok(draft) => {
                                sent_in = draft;
                                None
                            }
                            Err(()) => Some(
                                "The prompt could not be moved into a scratch session; it stays here",
                            ),
                        },
                        RemoteSend::Kept => {
                            Some("Open a session or draft before sending a remote prompt")
                        }
                    }
                };
                if let Some(why) = refused {
                    app.status(Some(why.into()));
                    app.dispatch(Msg::PromptRetained);
                    return;
                }
                let nv = ui.consoles.nvim.peek().clone();
                if let Some(nv) = nv {
                    let _ = nv.freeze_prompt(true).await;
                }
            }
            let (give, given) = oneshot::channel();
            let take = Op::Take {
                only: Some(sent_in),
                reply: give,
            };
            let taken = match ui.consoles.prompts.send(take) {
                Ok(()) => given.await.ok(),
                Err(_) => None,
            };
            let Some(taken) = taken else {
                app.status(Some(
                    "Another prompt was shown before this one was sent; it stays with its session"
                        .into(),
                ));
                app.dispatch(Msg::PromptRetained);
                return;
            };
            let input = prompt_input(&taken, basing);
            if let PromptInput::Enter(tab) = input {
                let size = ui.local.console_size_for(tab);
                if let Some(p) = pane_for(app, &ui.hub, tab, size).await
                    && app.prompt.peek().still_taking(app.active().as_ref())
                    && !waits(&app.hosts.peek(), Some(tab))
                {
                    p.key(&Key::new("Enter").ctrl());
                }
            }
            if input != PromptInput::Take {
                app.dispatch(Msg::PromptEmpty);
                return;
            }
            let (shown, text, images) = taken;
            let nv = ui.consoles.nvim.peek().clone();
            if let Some(nv) = nv {
                let _ = nv.stop_writing().await;
            }
            // Sent with nothing open, a prompt starts a scratch session, as
            // a draft there would.
            let tab = match shown {
                None if !app.prompt.peek().still_taking(app.active().as_ref()) => {
                    app.dispatch(Msg::PromptTaken(Box::new(Taken {
                        text,
                        images,
                        ..Default::default()
                    })));
                    return;
                }
                None => {
                    let scratch = app.config.peek().scratch.clone();
                    app.dispatch(Msg::Draft {
                        worktree: scratch.clone(),
                        write: false,
                    });
                    app.active()
                        .unwrap_or_else(|| Tab::draft(app.environment(), scratch))
                }
                Some(shown) => shown,
            };
            let agent = app.agent_of(Some(&tab));
            let taken = Taken {
                tab: Some(tab),
                text,
                images,
                agent,
                ..Default::default()
            };
            app.dispatch(Msg::PromptTaken(Box::new(taken)));
        });
    }

    /// Move what is written with nothing open into a scratch draft opened
    /// for it, so a remote prompt is journalled against the draft its
    /// session starts from, as one written in a draft is.
    ///
    /// The draft it is written in then, or none when nothing is written.
    async fn move_to_scratch(&self) -> Result<Option<Tab>, ()> {
        let (app, prompts) = (self.app, &self.consoles.prompts);
        let (give, given) = oneshot::channel();
        // A tab opened since the send began holds its own draft, not the
        // prompt written with nothing open.
        let take = Op::Take {
            only: Some(None),
            reply: give,
        };
        prompts.send(take).map_err(drop)?;
        let (_, text, images) = given.await.map_err(drop)?;
        if text.trim().is_empty() && images.is_empty() {
            return Ok(None);
        }
        let scratch = app.config.peek().scratch.clone();
        app.dispatch(Msg::Draft {
            worktree: scratch.clone(),
            write: false,
        });
        let draft = app
            .active()
            .unwrap_or_else(|| Tab::draft(app.environment(), scratch));
        let written = |target| PromptContext {
            target,
            text: text.clone(),
            images: images.clone(),
        };
        let draft_target = match &draft {
            Tab::Draft { worktree, id, .. } => PromptTarget::Draft {
                worktree: worktree.clone(),
                id: *id,
            },
            _ => return Err(()),
        };
        let environment = draft.environment().clone();
        prompts.send(Op::Show(Some(draft.clone()))).map_err(drop)?;
        let (give, given) = oneshot::channel();
        prompts
            .send(Op::Recover(
                environment.clone(),
                Box::new(written(draft_target)),
                give,
            ))
            .map_err(drop)?;
        if !given.await.unwrap_or(false) {
            return Err(());
        }
        let (give, given) = oneshot::channel();
        prompts
            .send(Op::Consume(
                environment,
                Box::new(written(PromptTarget::Nothing)),
                give,
            ))
            .map_err(drop)?;
        let _ = given.await;
        Ok(Some(draft))
    }

    /// Send a prompt to the session it was written for, as the host composed
    /// it, once the session is ready for input.
    pub(crate) fn send_prompt(&self, taken: Taken) {
        let (app, ui) = (self.app, self.clone());
        spawn(async move {
            let environment = app.hosts.peek().environment_of(taken.tab.as_ref()).clone();
            if app.remote_status_of(&environment).is_some() {
                let Some(context) = crate::prompts::remote::context(&taken) else {
                    app.dispatch(Msg::PromptRetained);
                    return;
                };
                let Some(Tab::Session(_, session)) = taken.tab.clone() else {
                    app.dispatch(Msg::PromptRetained);
                    return;
                };
                let answer = app
                    .ask_prompt(
                        &environment,
                        Ask::SubmitPrompt {
                            session,
                            agent: taken.agent,
                            text: taken.sent_text(),
                            images: taken.pictures(),
                            wait: None,
                        },
                        context.clone(),
                    )
                    .await;
                let sent = matches!(answer, tsumugi_protocol::Answer::Done);
                if (sent || matches!(answer, tsumugi_protocol::Answer::Failed { .. }))
                    && let Err(text) = ui.finish_remote_prompt(&environment, &context, sent).await
                {
                    app.status(Some(text));
                }
                if sent {
                    app.dispatch(Msg::PromptWent(true));
                } else {
                    app.status(Some(format!("The prompt is retained: {answer:?}")));
                    app.dispatch(Msg::PromptRetained);
                }
                return;
            }
            let Some(tab) = taken.tab.clone() else {
                app.dispatch(Msg::PromptWent(false));
                return;
            };
            // The host queues it behind the turn under way, as it does a
            // phone's.
            if let Tab::Session(_, session) = &tab
                && goes_to_host_queue(&app.hosts.peek(), &app.readings.peek(), &tab, taken.agent)
            {
                let ask = Ask::SubmitPrompt {
                    session: session.clone(),
                    agent: taken.agent,
                    text: taken.sent_text(),
                    images: taken.pictures(),
                    wait: None,
                };
                let failed = unsent(app.ask_in(&environment, ask).await);
                let sent = failed.is_none();
                if let Some(why) = failed {
                    app.status(Some(why));
                }
                app.dispatch(Msg::PromptWent(sent));
                return;
            }
            let size = ui.local.console_size_for(&tab);
            let sent = match pane_for(app, &ui.hub, &tab, size).await {
                Some(p) => {
                    use tsumugi_core::prompt::chips::newest_image_number;
                    let blocked = || p.exited() || waits(&app.hosts.peek(), Some(&tab));
                    // Claude Code turns on bracketed paste once it is ready
                    // for input.
                    for _ in 0..ATTACH_WAIT_STEPS {
                        if p.bracketed_paste() || blocked() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    let result = type_prompt_into(
                        &taken,
                        blocked,
                        || newest_image_number(&p.screen().text()),
                        async |step: &Typing| type_step(&p, step).await,
                    )
                    .await;
                    if let Err(progress) = result {
                        let why = if p.exited() {
                            "The session ended before it took the prompt"
                        } else if progress == Interrupted::Partial {
                            app.dispatch(Msg::InputMayHold(tab.clone()));
                            "Part of the prompt may be in the session. Check its input before resending"
                        } else {
                            "Answer the session first; your message waits with it"
                        };
                        app.status(Some(why.into()));
                    }
                    result.is_ok()
                }
                None => {
                    app.status(Some("This session cannot be reached from here".into()));
                    false
                }
            };
            app.dispatch(Msg::PromptWent(sent));
        });
    }

    /// Ask the host of `tab` to send what waits for its session now.
    pub(crate) fn send_queued_now(&self, tab: Tab, session: String, agent: Agent) {
        let app = self.app;
        spawn(async move {
            let ask = Ask::SendQueuedNow { session, agent };
            let answer = app.ask_in(tab.environment(), ask).await;
            app.dispatch(Msg::QueuedNowAnswered {
                tab,
                failed: unsent(answer),
            });
        });
    }

    /// Type what the host asks into the pane of the session `tab` shows,
    /// attaching to it if need be.
    pub(crate) fn type_into_tab(&self, tab: Tab, typing: Vec<Typing>) {
        let (app, ui) = (self.app, self.clone());
        spawn(async move {
            let size = ui.local.console_size_for(&tab);
            if let Some(p) = pane_for(app, &ui.hub, &tab, size).await {
                for step in &typing {
                    type_step(&p, step).await;
                }
            }
        });
    }

    /// Tab pressed in the prompt as `key`: to Neovim, or to the session for
    /// the prompt it suggests once the prompt is found empty, and then the
    /// session's input back to the prompt when the session hands it over.
    pub(crate) fn take_suggestion(
        &self,
        key: Key,
        session: bool,
        hands_back: bool,
        no_images: bool,
        tab: Option<Tab>,
    ) {
        let app = self.app;
        let Some(nv) = self.consoles.nvim.peek().clone() else {
            return;
        };
        let pane = self.active_pane().filter(|_| session);
        spawn(async move {
            let empty = no_images && nv.text().await.is_ok_and(|t| t.trim().is_empty());
            let goes = PromptTab {
                session: pane.is_some(),
                empty,
                hands_back,
            }
            .goes();
            let (TabGoes::Session | TabGoes::SessionThenBack, Some(p)) = (&goes, pane) else {
                // Neovim's own key: the prompt's mapping asked for this, and
                // must not be asked again.
                if let Some(n) = notation(&key) {
                    let _ = nv.press(&n).await;
                }
                return;
            };
            // Tab may type into Claude Code's input: an accepted suggestion
            // lands there.
            if let Some(tab @ Tab::Session(_, _)) = tab {
                app.dispatch(Msg::InputMayHold(tab));
            }
            let before = p.screen();
            p.key(&key);
            if goes == TabGoes::SessionThenBack {
                // Claude Code repaints the input once it takes the
                // suggestion, from faint to plain, or shows a hint when it
                // has none. Keys reach it in order, but whether Ctrl-g sees
                // the text Tab put in rests on how it batches its updates;
                // the repaint does not.
                repainted(&p, &before).await;
                app.dispatch(Msg::AskInput);
            }
        });
    }

    /// Ask the session in this tab to hand its input over: Ctrl-g opens its
    /// external editor, which is `tsumugi editor`.
    pub(crate) fn ask_input(&self, tab: Tab) {
        let pane = self.hub.panes.borrow().get(&tab).cloned();
        if let Some(p) = pane.filter(|p| !p.exited()) {
            p.type_text("\x07");
            self.app.dispatch(Msg::InputAsked(tab));
        }
    }

    /// Show the console live again: a session left scrolled back would show
    /// its jump-to-bottom line live, moving with its layout.
    pub(crate) fn console_live(&self) {
        if let Some(p) = self.active_pane().filter(|p| p.takes_mouse()) {
            p.key(&reader::newest());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_model::EnvironmentId;

    #[tokio::test]
    async fn a_dialog_after_attachment_or_before_enter_stops_the_prompt() {
        let taken = Taken {
            typing: vec![
                Typing::Paste {
                    text: "private".into(),
                },
                Typing::Pause { ms: 40 },
                Typing::Key {
                    name: "Enter".into(),
                },
            ],
            ..Default::default()
        };
        for (after, expected) in [(0, Interrupted::Untouched), (2, Interrupted::Partial)] {
            let count = std::cell::Cell::new(0);
            let result = type_prompt_into(
                &taken,
                || count.get() == after,
                || None,
                async |step: &Typing| {
                    assert!(!matches!(step, Typing::Key { .. }));
                    count.set(count.get() + 1);
                },
            )
            .await;
            assert_eq!(result, Err(expected));
            assert_eq!(count.get(), after);
        }
    }

    #[tokio::test]
    async fn a_dialog_while_waiting_for_an_image_stops_the_remaining_keys() {
        let taken = Taken {
            agent: Agent::Claude,
            images: vec!["photo.png".into()],
            typing: vec![
                Typing::Paste {
                    text: "photo.png".into(),
                },
                Typing::Pause { ms: 80 },
                Typing::Key {
                    name: "Enter".into(),
                },
            ],
            ..Default::default()
        };
        let screen = std::cell::Cell::new(0);
        let result = type_prompt_into(
            &taken,
            || screen.get() >= 2,
            || {
                screen.set(screen.get() + 1);
                Some(screen.get())
            },
            async |step: &Typing| assert!(!matches!(step, Typing::Key { .. })),
        )
        .await;
        assert_eq!(result, Err(Interrupted::Partial));
    }

    #[test]
    fn only_pictures_require_a_chip_before_the_message() {
        let mut taken = Taken {
            agent: Agent::Claude,
            images: vec!["notes.md".into(), "https://example.org/photo.png".into()],
            typing: vec![
                Typing::Paste {
                    text: "notes".into(),
                },
                Typing::Pause { ms: 40 },
                Typing::Key {
                    name: "Enter".into(),
                },
            ],
            ..Default::default()
        };
        assert_eq!(prompt_steps(&taken), (vec![], taken.typing.as_slice()));
        taken.images.push("photo.png".into());
        taken.typing.splice(
            ..0,
            [
                Typing::Paste {
                    text: "photo.png".into(),
                },
                Typing::Pause { ms: 80 },
            ],
        );
        assert_eq!(
            prompt_steps(&taken),
            (vec![&taken.typing[..2]], &taken.typing[2..])
        );
    }

    #[test]
    fn an_empty_base_is_taken_without_passing_enter() {
        for tab in [
            Tab::Session(EnvironmentId::unbound(), "s".into()),
            Tab::draft(EnvironmentId::unbound(), "/w"),
        ] {
            let taken = (Some(tab), String::new(), Vec::new());
            assert_eq!(prompt_input(&taken, true), PromptInput::Take);
        }
    }

    #[test]
    fn empty_enter_stays_in_the_environment_of_the_taken_prompt() {
        let tab = Tab::Session(EnvironmentId::new("other"), "s".into());
        let mut taken = (Some(tab.clone()), " \n".into(), Vec::new());
        assert_eq!(prompt_input(&taken, false), PromptInput::Enter(&tab));
        taken.2.push("photo.png".into());
        assert_eq!(prompt_input(&taken, false), PromptInput::Take);
        taken.2.clear();
        taken.1 = "send".into();
        assert_eq!(prompt_input(&taken, false), PromptInput::Take);
    }

    #[test]
    fn only_a_done_answer_counts_as_taken() {
        assert_eq!(unsent(Answer::Done), None);
        let why = |answer| unsent(answer).unwrap();
        assert_eq!(why(Answer::Failed { text: "no".into() }), "no");
        assert!(
            why(Answer::Unconfirmed {
                text: "lost".into()
            })
            .contains("lost")
        );
    }

    #[test]
    fn a_remote_prompt_goes_to_the_session_or_draft_it_was_written_for() {
        assert_eq!(
            remote_send(Some(&Tab::Session(EnvironmentId::unbound(), "s".into()))),
            RemoteSend::Here
        );
        assert_eq!(
            remote_send(Some(&Tab::draft(
                EnvironmentId::unbound(),
                std::path::PathBuf::from("/w")
            ))),
            RemoteSend::Here
        );
    }

    #[test]
    fn a_remote_prompt_sent_with_nothing_open_starts_a_scratch_session() {
        assert_eq!(remote_send(None), RemoteSend::Scratch);
    }

    #[test]
    fn a_remote_prompt_is_kept_while_neither_a_session_nor_a_draft_is_shown() {
        assert_eq!(
            remote_send(Some(&Tab::Terminal(EnvironmentId::unbound(), 1))),
            RemoteSend::Kept
        );
    }
    #[test]
    fn side_chat_sends_the_prompt_and_images_but_never_an_empty_enter() {
        let mut taken = Taken::default();
        assert!(side_chat_ask("a", &taken).is_none());
        taken.text = "next".into();
        taken.images.push("photo.png".into());
        assert!(
            matches!(side_chat_ask("a",&taken), Some(Ask::StartBotSideChat{session,text,images}) if session=="a" && text=="next" && images==taken.images)
        );
    }
}
