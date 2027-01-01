//! What is written in the prompts, kept by the window's own work host from
//! one run to the next: read once it answers, then sent as it changes.
use super::Editors;
use crate::client::State;
use eframe::egui;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_connect::journal::PromptContext;
use tsumugi_core::{
    content::{Tab, from_kept, kept_name},
    msg::Msg,
    prompt::send::Taken,
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask, Drafts};
use tsumugi_window_shared::link::GONE;

/// How often what is written is kept, so that a window that ends however it
/// ends loses little of it.
const EVERY: Duration = Duration::from_secs(2);
/// How long a closing window waits for its host to keep the last of it.
const CLOSING: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Keeper {
    at: Option<Instant>,
    kept: Kept,
}

#[derive(Default)]
enum Kept {
    #[default]
    Unread,
    Reading(mpsc::Receiver<Answer>),
    /// What the host keeps cannot be read, so nothing is written over it.
    Refused,
    Read {
        drafts: Drafts,
        saving: Option<(Drafts, mpsc::Receiver<Answer>)>,
    },
}

impl Keeper {
    pub(super) fn ready(&self) -> bool {
        matches!(self.kept, Kept::Read { .. })
    }

    pub fn work(&mut self, ctx: &egui::Context, state: &State) {
        let Some(own) = state.links.as_ref().map(|links| links.own_environment()) else {
            return;
        };
        let closing = ctx.input(|i| i.viewport().close_requested());
        let waited = self.at.map_or(EVERY, |at| at.elapsed());
        match &mut self.kept {
            Kept::Refused => {}
            Kept::Unread if waited < EVERY / 2 => ctx.request_repaint_after(EVERY / 2 - waited),
            Kept::Unread => {
                self.at = Some(Instant::now());
                if let Some(answer) = ask(ctx, state, own, Ask::Drafts) {
                    self.kept = Kept::Reading(answer);
                }
            }
            Kept::Reading(answer) => match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                Ok(Answer::Drafts(drafts)) => {
                    state.editors.restore(&drafts, own);
                    self.kept = Kept::Read {
                        drafts: *drafts,
                        saving: None,
                    };
                }
                Ok(Answer::Failed { text }) if text != GONE && !state.is_remote(own) => {
                    eprintln!("cannot read what was written; it is left as it is: {text}");
                    self.kept = Kept::Refused;
                }
                _ => {
                    self.kept = Kept::Unread;
                    ctx.request_repaint_after(EVERY / 2);
                }
            },
            Kept::Read { drafts, saving } => {
                if let Some((sent, answer)) = saving {
                    let answer = if closing {
                        answer.recv_timeout(CLOSING).ok()
                    } else {
                        match answer.try_recv() {
                            Err(mpsc::TryRecvError::Empty) => return,
                            answer => answer.ok(),
                        }
                    };
                    match answer {
                        Some(Answer::Done) => *drafts = std::mem::take(sent),
                        answer => eprintln!("what is written was not kept: {answer:?}"),
                    }
                    *saving = None;
                }
                let now = state.editors.written(drafts, own);
                if now == *drafts {
                    return;
                }
                if waited < EVERY && !closing {
                    ctx.request_repaint_after(EVERY - waited);
                    return;
                }
                self.at = Some(Instant::now());
                let changes = Box::new(now.since(drafts));
                let Some(answer) = ask(ctx, state, own, Ask::KeepDrafts(changes)) else {
                    ctx.request_repaint_after(EVERY);
                    return;
                };
                if closing {
                    let _ = answer.recv_timeout(CLOSING);
                    *drafts = now;
                } else {
                    *saving = Some((now, answer));
                }
            }
        }
    }
}

fn ask(
    ctx: &egui::Context,
    state: &State,
    own: &EnvironmentId,
    ask: Ask,
) -> Option<mpsc::Receiver<Answer>> {
    let answer = state.link_in(own)?.ask(ask);
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    state.runtime.as_ref()?.spawn(async move {
        let _ = tx.send(answer.await);
        ctx.request_repaint();
    });
    Some(rx)
}

impl Editors {
    /// Puts `prompt` back in `tab`, unless something else is written there;
    /// whether the tab holds it now.
    pub(crate) fn recover(
        &self,
        state: &State,
        tab: &Tab,
        prompt: &PromptContext,
        out: &mut Vec<Msg>,
    ) -> bool {
        let mut editor = self.editor(Some(tab));
        // What its Neovim wrote while the tab was out of sight.
        editor.receive_field(false, state, out);
        if editor.text.is_empty() {
            editor.text.clone_from(&prompt.text);
            if let Some(field) = &editor.field {
                field.replace(&prompt.text);
            }
        } else if editor.text != prompt.text {
            return false;
        }
        if editor.images.is_empty() {
            editor.images.clone_from(&prompt.images);
        }
        true
    }

    /// Clears `prompt`, which went, from `tab`; anything else written there
    /// stays.
    pub(crate) fn sent(&self, tab: &Tab, prompt: &PromptContext) {
        if let Some(mut editor) = self.existing(Some(tab)) {
            editor.consume_side(Taken {
                text: prompt.text.clone(),
                images: prompt.images.clone(),
                ..Default::default()
            });
        }
    }

    /// Puts what was `kept` in the prompts it was written for, before what
    /// has been written there since the window opened.
    pub(super) fn restore(&self, kept: &Drafts, own: &EnvironmentId) {
        let mut editors = self.tabs.borrow_mut();
        for (name, text) in &kept.text {
            let Some(tab) = from_kept(name, own) else {
                continue;
            };
            let editor = editors.entry(tab).or_default();
            if editor.text.is_empty() {
                editor.text.clone_from(text);
            } else {
                editor.text = format!("{text}\n{}", editor.text);
            }
            if let Some(field) = &editor.field {
                field.replace(&editor.text);
            }
        }
        for (name, images) in &kept.images {
            if let Some(tab) = from_kept(name, own) {
                editors.entry(tab).or_default().attach(images.clone());
            }
        }
    }

    /// What is written now: `kept`, but for the prompts this window has. One
    /// kept without its environment goes by its whole name from here on.
    pub(super) fn written(&self, kept: &Drafts, own: &EnvironmentId) -> Drafts {
        let mut now = kept.clone();
        let whole = |name: &str| {
            from_kept(name, own)
                .and_then(|tab| kept_name(&tab))
                .is_none_or(|whole| whole == name)
        };
        now.text.retain(|name, _| whole(name));
        now.images.retain(|name, _| whole(name));
        for (tab, editor) in self.tabs.borrow().iter() {
            let Some(name) = kept_name(tab) else {
                continue;
            };
            if editor.text.trim().is_empty() {
                now.text.remove(&name);
            } else if now.text.get(&name) != Some(&editor.text) {
                now.text.insert(name.clone(), editor.text.clone());
            }
            if editor.images.is_empty() {
                now.images.remove(&name);
            } else if now.images.get(&name) != Some(&editor.images) {
                now.images.insert(name, editor.images.clone());
            }
        }
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drafts(text: &[(&str, &str)]) -> Drafts {
        Drafts {
            text: text
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn what_was_written_comes_back_and_only_what_this_window_changed_is_sent() {
        let own = EnvironmentId::new("here");
        let editors = Editors::default();
        let a = Tab::Session(own.clone(), "a".into());
        editors.add(&a, "typed since");
        let mut kept = drafts(&[
            ("nothing", "loose"),
            ("here@session:a", "before"),
            ("there@session:b", "other"),
        ]);
        kept.images
            .insert("here@session:a".into(), vec!["/one.png".into()]);
        editors.restore(&kept, &own);
        assert_eq!(editors.tabs.borrow()[&a].text, "before\ntyped since");
        assert_eq!(
            editors.images(Some(&a)),
            [std::path::PathBuf::from("/one.png")]
        );
        let changes = editors.written(&kept, &own).since(&kept);
        assert_eq!(changes.text.keys().collect::<Vec<_>>(), ["here@session:a"]);
        assert!(changes.images.is_empty());
        // Sent: the prompt is empty, and so is what is kept for it.
        *editors.tabs.borrow_mut().get_mut(&a).unwrap() = Default::default();
        let now = editors.written(&kept, &own);
        assert_eq!(
            now,
            drafts(&[("nothing", "loose"), ("there@session:b", "other")])
        );
    }

    #[test]
    fn a_prompt_comes_back_only_where_nothing_else_is_written() {
        let state = State::default();
        let editors = &state.editors;
        let tab = Tab::Session(EnvironmentId::new("there"), "a".into());
        let sent = PromptContext {
            target: tsumugi_connect::journal::PromptTarget::Session { id: "a".into() },
            text: "sent".into(),
            images: vec!["/one.png".into()],
        };
        let mut out = Vec::new();
        // Twice, as the tab that holds it already is left as it is.
        for _ in 0..2 {
            assert!(editors.recover(&state, &tab, &sent, &mut out));
            assert_eq!(editors.tabs.borrow()[&tab].text, "sent");
            assert_eq!(editors.images(Some(&tab)), sent.images);
        }
        editors.sent(&tab, &sent);
        assert!(editors.empty(&tab));
        for written in ["half written", " "] {
            editors.tabs.borrow_mut().get_mut(&tab).unwrap().text = written.into();
            assert!(!editors.recover(&state, &tab, &sent, &mut out));
            editors.sent(&tab, &sent);
            assert_eq!(editors.tabs.borrow()[&tab].text, written);
            assert!(editors.images(Some(&tab)).is_empty());
        }
        assert!(out.is_empty());
    }

    #[test]
    fn text_kept_without_its_environment_is_kept_once_under_its_whole_name() {
        let own = EnvironmentId::new("here");
        let editors = Editors::default();
        let kept = drafts(&[("session:a", "old")]);
        editors.restore(&kept, &own);
        assert_eq!(
            editors.written(&kept, &own),
            drafts(&[("here@session:a", "old")])
        );
    }
}
