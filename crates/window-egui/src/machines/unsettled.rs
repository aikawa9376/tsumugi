//! The changes sent to a work machine that the user has to settle, and the
//! drafts saved from them: their list, what its buttons do, and how a prompt
//! is sent so that one can be listed.

use crate::theme::ScrollExt;
use std::sync::Arc;

use eframe::egui::{self, RichText, Ui};
use tsumugi_connect::journal::{PromptContext, Record};
use tsumugi_core::{
    content::{Tab, kept_name},
    msg::Msg,
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::{
    connection::label,
    link::{GONE, Link, refusal},
    unsettled::{self, Choice},
};

use crate::{client::State, forms::parts, sidebar::Draw};

const GONE_MACHINE: &str = "The work machine is no longer connected";
const OTHER_DRAFT: &str =
    "This tab holds a different draft. The recovered prompt remains in saved drafts.";

impl State {
    /// Asks `environment`'s host what sends the prompt `prompt`. Only a work
    /// machine's journal keeps the prompt, until what came of it is known.
    pub(crate) fn ask_prompt(
        &self,
        environment: &EnvironmentId,
        ask: Ask,
        prompt: Option<PromptContext>,
    ) -> impl Future<Output = Answer> + Send + use<> {
        let (give, given) = tokio::sync::oneshot::channel();
        if let Some(link) = self.link_in(environment).cloned() {
            let prompt = prompt.filter(|_| link.remote_status().is_some());
            let answer = link.ask_with_prompt(ask, prompt.clone());
            let own = self.links.as_ref().map(|links| links.own().clone());
            let environment = environment.clone();
            self.background(async move {
                let answer = answer.await;
                let problem = match (prompt, unsettled::went(&answer)) {
                    (Some(prompt), Some(went)) => {
                        finish(link, own, environment, prompt, went).await.err()
                    }
                    _ => None,
                };
                let _ = give.send(answer);
                Vec::from_iter(problem.map(Msg::Notice))
            });
        }
        async move {
            given
                .await
                .unwrap_or_else(|_| Answer::Failed { text: GONE.into() })
        }
    }

    /// Whether a record of `environment` is being settled.
    fn settling(&self, environment: &EnvironmentId) -> bool {
        self.machines.settling.borrow().contains_key(environment)
    }

    fn settle(
        &self,
        environment: &EnvironmentId,
        work: impl Future<Output = Result<(), String>> + Send + 'static,
    ) {
        let held = Arc::new(());
        self.machines
            .settling
            .borrow_mut()
            .insert(environment.clone(), Arc::downgrade(&held));
        self.background(async move {
            let done = work.await;
            drop(held);
            Vec::from_iter(done.err().map(Msg::Notice))
        });
    }

    /// Carries out `choice` about `record` of `environment`'s journal.
    fn choose(
        &self,
        environment: &EnvironmentId,
        record: &Record,
        choice: Choice,
        out: &mut Vec<Msg>,
    ) {
        let Some(link) = self.link_in(environment).cloned() else {
            out.push(Msg::Notice(GONE_MACHINE.into()));
            return;
        };
        let stamp = record.intent.stamp.clone();
        match choice {
            Choice::Check => link.query_remote(stamp),
            Choice::Delete => self.settle(environment, link.remote_draft(stamp, true, true)),
            Choice::Done { checked } => {
                self.settle(environment, link.resolve_remote(stamp, checked));
            }
            Choice::Sent { checked } => {
                let Some(prompt) = record.intent.prompt.clone() else {
                    return;
                };
                let tab = unsettled::target(&prompt, environment);
                if let Some(tab) = &tab {
                    self.editors.sent(tab, &prompt);
                }
                let own = self.links.as_ref().map(|links| links.own().clone());
                self.settle(environment, async move {
                    consume_kept(own, tab, prompt).await?;
                    link.resolve_remote(stamp, checked).await
                });
            }
            Choice::Restore { checked } => match self.restore(environment, record, out) {
                Err(text) => out.push(Msg::Notice(text)),
                Ok(restored) => self.settle(environment, async move {
                    link.remote_draft(stamp, false, checked).await?;
                    if restored {
                        Ok(())
                    } else {
                        Err(OTHER_DRAFT.into())
                    }
                }),
            },
        }
    }

    /// Shows the tab `record`'s prompt was written in and puts the prompt
    /// back there; whether the tab had room for it.
    fn restore(
        &self,
        environment: &EnvironmentId,
        record: &Record,
        out: &mut Vec<Msg>,
    ) -> Result<bool, String> {
        let prompt = (record.intent.prompt.as_ref()).ok_or("the pending change has no draft")?;
        let tab = unsettled::target(prompt, environment).ok_or("the retained prompt has no tab")?;
        out.push(Msg::Show {
            thing: tab.clone(),
            place: None,
            how: None,
        });
        let restored = self.editors.recover(self, &tab, prompt, out);
        if restored && let Some(claim) = unsettled::claim(record) {
            out.push(Msg::RestorePullRequestDraftClaim {
                draft: tab,
                claim: claim.clone(),
            });
        }
        Ok(restored)
    }
}

/// Settles the record of a prompt that `went`, or that did not.
async fn finish(
    link: Link,
    own: Option<Link>,
    environment: EnvironmentId,
    prompt: PromptContext,
    went: bool,
) -> Result<(), String> {
    let stamp = link.remote_status().and_then(|status| {
        unsettled::pending_prompt(&status, &prompt).map(|r| r.intent.stamp.clone())
    });
    // One refused before it was journaled left nothing.
    let Some(stamp) = stamp else {
        return Ok(());
    };
    if went {
        let tab = unsettled::target(&prompt, &environment);
        consume_kept(own, tab, prompt).await?;
        link.resolve_remote(stamp, false).await
    } else {
        link.remote_draft(stamp, false, false).await
    }
}

/// Has the window's own host keep the draft sent from `tab` no more, before
/// the record that could bring it back is forgotten.
async fn consume_kept(
    own: Option<Link>,
    tab: Option<Tab>,
    prompt: PromptContext,
) -> Result<(), String> {
    let Some(key) = tab.as_ref().and_then(kept_name) else {
        return Ok(());
    };
    let own = own.ok_or("The window's own work host is not connected")?;
    let ask = Ask::ConsumeDraft {
        key,
        text: prompt.text,
        images: prompt.images,
    };
    match own.ask(ask).await {
        Answer::DraftConsumed { .. } => Ok(()),
        answer => Err(format!(
            "The sent draft is retained until cleanup is confirmed: {}",
            refusal(answer)
        )),
    }
}

/// The changes and drafts of `environment` to settle; nothing while there
/// are none.
pub fn show(ui: &mut Ui, draw: &mut Draw<'_>, environment: &EnvironmentId) {
    let (state, theme) = (draw.state, draw.theme);
    let Some(status) = state.remote_status(environment) else {
        return;
    };
    let Some(count) = unsettled::count(&status) else {
        return;
    };
    let ready = !state.settling(environment);
    let mut chosen = None;
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
            ui.label(RichText::new(count).size(12.).color(theme.var("--wait")));
            for listed in unsettled::listed(&status) {
                let record = listed.record;
                ui.push_id((&record.intent.stamp.id, listed.saved), |ui| {
                    ui.add_space(4.);
                    let title = RichText::new(label(&record.intent.request))
                        .font(crate::theme::bold(13.))
                        .color(theme.var("--text"));
                    ui.add(egui::Label::new(title).wrap());
                    parts::note(ui, theme, listed.says());
                    if let Some(prompt) = &record.intent.prompt {
                        parts::boxed(theme).show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(120.)
                                .auto_shrink([false, true])
                                .content_margin(egui::Margin {
                                    right: 12,
                                    ..Default::default()
                                })
                                .show_scroll(ui, theme, |ui| {
                                    let text = RichText::new(&prompt.text)
                                        .size(12.)
                                        .color(theme.var("--text-2"));
                                    ui.add(egui::Label::new(text).wrap().selectable(true));
                                });
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (choice, label) in listed.choices() {
                            if parts::compact(ui, theme, label, ready).clicked() {
                                chosen = Some((record, choice));
                            }
                        }
                    });
                });
            }
        });
    if let Some((record, choice)) = chosen {
        state.choose(environment, record, choice, draw.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_connect::journal::Intent;
    use tsumugi_model::github::PullKey;
    use tsumugi_protocol::{MutationStamp, PullRequestCommentsDraftClaim, Request, SessionStart};
    use tsumugi_window_shared::link::RemoteStatus;

    fn there() -> EnvironmentId {
        EnvironmentId::new("there")
    }

    fn claim() -> PullRequestCommentsDraftClaim {
        PullRequestCommentsDraftClaim {
            pull: PullKey {
                repository: "org/repo".into(),
                number: 7,
            },
            revision: "r1".into(),
        }
    }

    /// A start from `draft` whose outcome is not known.
    fn start(draft: &Tab, text: &str) -> Record {
        Record {
            intent: Intent {
                stamp: MutationStamp {
                    instance: "i".into(),
                    work: "w".into(),
                    terminal: "t".into(),
                    epoch: 1,
                    id: "1".into(),
                },
                request: Request::Ask {
                    asked: 1,
                    ask: Box::new(Ask::StartSession(Box::new(SessionStart {
                        name: "a".into(),
                        pull_request_comments_draft: Some(claim()),
                        ..Default::default()
                    }))),
                },
                prompt: unsettled::context(draft, text, &[]),
            },
            outcome: None,
        }
    }

    fn restored(state: &mut State, record: &Record) -> bool {
        let mut out = Vec::new();
        let restored = state.restore(&there(), record, &mut out).unwrap();
        for msg in out {
            state.dispatch(msg);
        }
        restored
    }

    #[test]
    fn a_restored_draft_is_shown_with_the_comments_it_was_to_take() {
        let mut state = State::default();
        let draft = Tab::draft(there(), "/work");
        assert!(restored(&mut state, &start(&draft, "review this")));
        assert_eq!(state.view.content.active(), Some(&draft));
        assert!(state.editors.has_draft(&draft));
        let claims = &state.view.content.drafts.claims;
        assert_eq!(claims.get(&draft), Some(&claim()));
    }

    #[test]
    fn a_tab_with_another_draft_keeps_it_and_takes_no_comments() {
        let mut state = State::default();
        let draft = Tab::draft(there(), "/work");
        state.editors.add(&draft, "half written");
        assert!(!restored(&mut state, &start(&draft, "review this")));
        assert!(!state.view.content.drafts.claims.contains_key(&draft));
        // Still what was written there, and not what was sent.
        let mut out = Vec::new();
        let same = unsettled::context(&draft, "half written", &[]).unwrap();
        assert!(state.editors.recover(&state, &draft, &same, &mut out));
    }

    /// How tall the list of `environment` is drawn.
    fn height(state: &State, environment: &EnvironmentId) -> f32 {
        let ctx = egui::Context::default();
        let theme = crate::theme::Theme::apply(&ctx, &tsumugi_term::Palette::default());
        crate::theme::fonts(&ctx);
        let mut pictures = crate::pictures::Pictures::default();
        let (mut out, mut height) = (Vec::new(), 0.);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400., 600.),
            )),
            ..Default::default()
        };
        let mut drawn = ctx.run_ui(input, |ui| {
            let mut draw = Draw {
                state,
                gpu: None,
                theme: &theme,
                pictures: &mut pictures,
                out: &mut out,
            };
            let top = ui.cursor().top();
            show(ui, &mut draw, environment);
            height = ui.cursor().top() - top;
        });
        drawn.textures_delta.clear();
        assert!(out.is_empty());
        height
    }

    #[test]
    fn a_record_is_listed_under_its_own_machine_alone() {
        let mut state = State::default();
        let other = EnvironmentId::new("other");
        let mut status = RemoteStatus::connected("box");
        let draft = Tab::draft(there(), "/work");
        status.pending = Arc::new(vec![start(&draft, "review this")]);
        state.machines.remotes.insert(there(), status);
        (state.machines.remotes).insert(other.clone(), RemoteStatus::connected("other"));
        assert!(height(&state, &there()) > 0.);
        assert_eq!(height(&state, &other), 0.);
        assert_eq!(height(&state, &EnvironmentId::new("here")), 0.);
    }
}
